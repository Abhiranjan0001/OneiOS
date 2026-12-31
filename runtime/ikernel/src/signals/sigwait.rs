// SPDX-License-Identifier: GPL-3.0-or-later

//! Synchronous signal receipt. Prefer the lowest Darwin number, then thread,
//! process and host delivery in that order. Never dispatch a guest handler here.

use super::*;

pub(super) fn ignored(dsig: c_int, handler: u64, host_ignored: bool) -> bool {
    dsig != 19 && (handler == 1 || (handler == 0 && (host_ignored || matches!(dsig, 16 | 20 | 23 | 28 | 29))))
}

fn host(dsig: c_int) -> c_int {
    if is_deliverable_darwin_sig(dsig) {
        proc::darwin_signal_to_linux(dsig)
    } else {
        0
    }
}

fn discard(dsig: c_int) -> bool {
    let handler = {
        let _guard = SigActHold::new();
        // SAFETY: the signal is in 1..=31, under the action lock.
        unsafe { (*g_guest_actions.get())[dsig as usize].handler }
    };
    let lsig = host(dsig);
    // SAFETY: query only, using local output storage.
    let inherited = unsafe {
        let mut action: libc::sigaction = core::mem::zeroed();
        handler == 0
            && lsig > 0
            && libc::sigaction(lsig, null(), &mut action) == 0
            && action.sa_sigaction == libc::SIG_IGN
    };
    ignored(dsig, handler, inherited)
}

fn take(th: *mut ThreadHost, set: u32, waitable: &libc::sigset_t) -> Result<c_int, c_int> {
    // SAFETY: th is null or the thread's current block, all signal sets are local.
    unsafe {
        let thread = if th.is_null() { None } else { Some(AtomicU32::from_ptr(&raw mut (*th).pending_sigs)) };
        'wait: loop {
            if !th.is_null() && (*th).terminating.load(Ordering::Acquire) != 0 {
                return Err(d::EINTR_);
            }
            let mut held = core::mem::zeroed();
            if libc::sigpending(&mut held) != 0 {
                return Err(d::err(errno()));
            }
            let mut ready = 0;
            for dsig in 1..=31 {
                let bit = 1u32 << (dsig - 1);
                if set & bit == 0 {
                    continue;
                }
                for pending in [thread, Some(&g_pending_guest_sigs)].into_iter().flatten() {
                    if pending.load(Ordering::Acquire) & bit == 0 {
                        continue;
                    }
                    if pending.fetch_and(!bit, Ordering::AcqRel) & bit == 0 || discard(dsig) {
                        continue 'wait;
                    }
                    return Ok(dsig);
                }
                let lsig = host(dsig);
                if lsig > 0 && libc::sigismember(&held, lsig) == 1 {
                    ready = lsig;
                    break;
                }
            }
            // A pending process signal can race another waiter. Use a zero
            // timeout only to claim that specific notification, otherwise block.
            let lsig = if ready > 0 {
                let mut one = core::mem::zeroed();
                libc::sigemptyset(&mut one);
                libc::sigaddset(&mut one, ready);
                libc::sigtimedwait(&one, null_mut(), &libc::timespec { tv_sec: 0, tv_nsec: 0 })
            } else {
                libc::sigtimedwait(waitable, null_mut(), null())
            };
            if lsig <= 0 {
                let err = errno();
                if matches!(err, libc::EINTR | libc::EAGAIN) {
                    continue;
                }
                return Err(d::err(err));
            }
            let dsig = deliverable_linux_to_darwin(lsig);
            if dsig <= 0 || dsig > 31 || set & (1 << (dsig - 1)) == 0 {
                continue;
            }
            if dsig == 20 && guest_sigchld_autoreap() {
                proc::reap_auto_reaped_children()
            }
            if !discard(dsig) {
                return Ok(dsig);
            }
        }
    }
}

pub(crate) fn wait(th: *mut ThreadHost, addr: u64, out: u64) -> trap::Sys {
    if addr == 0 {
        return trap::Sys::fail(d::EINVAL_);
    }
    let mut set = 0u32;
    if !trap::copy_in((&raw mut set).cast(), addr, 4) {
        return trap::Sys::fail(d::EFAULT_);
    }
    set &= !kUncatchableDarwinMask;
    if set == 0 {
        return trap::Sys::fail(d::EINVAL_);
    }
    // Block all deliverable signals before checking software queues so that
    // arrivals during the check are visible to the kernel wait.
    // SAFETY: local signal sets. Restore the prior mask on every return path.
    let result = unsafe {
        let (mut all, mut waitable, mut saved) = (core::mem::zeroed(), core::mem::zeroed(), core::mem::zeroed());
        libc::sigemptyset(&mut all);
        libc::sigemptyset(&mut waitable);
        for dsig in kDeliverableDarwinSigs {
            let lsig = host(dsig);
            if lsig > 0 {
                libc::sigaddset(&mut all, lsig);
                if set & (1 << (dsig - 1)) != 0 {
                    libc::sigaddset(&mut waitable, lsig);
                }
            }
        }
        let err = libc::pthread_sigmask(libc::SIG_BLOCK, &all, &mut saved);
        if err != 0 {
            return trap::Sys::fail(d::err(err));
        }
        let result = take(th, set, &waitable);
        libc::pthread_sigmask(libc::SIG_SETMASK, &saved, null_mut());
        result
    };
    match result {
        Err(e) => trap::Sys::fail(e),
        Ok(sig) if out != 0 && !trap::copy_out(out, (&raw const sig).cast(), 4) => trap::Sys::fail(d::EFAULT_),
        _ => trap::Sys::ok(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sigwait_claims_only_the_lowest_requested_signal() {
        let page = vm::test_guest_page();
        // SAFETY: this test owns the signal record and guest page.
        unsafe {
            let mut th: ThreadHost = core::mem::zeroed();
            let mut ctx = trap::Ctx { th: &raw mut th, uc: null_mut() };
            let before = read_host_sigmask_darwin();
            let set = (1 << 29) | (1 << 30);
            th.pending_sigs = set | 1;
            let input = page as *mut u32;
            assert_eq!(wait(ctx.th, 0, 0), trap::Sys::fail(d::EINVAL_));
            assert_eq!(wait(ctx.th, u64::MAX, 0), trap::Sys::fail(d::EFAULT_));
            input.write(kUncatchableDarwinMask);
            assert_eq!(wait(ctx.th, page, 0), trap::Sys::fail(d::EINVAL_));
            input.write(set);
            assert_eq!(crate::bsd::bsd(&mut ctx, crate::gen::B___sigwait, &[page, page + 4]), trap::Sys::ok(0));
            assert_eq!(input.add(1).read(), 30);
            assert_eq!(th.pending_sigs, (1 << 30) | 1);
            assert_eq!(
                crate::bsd::bsd(&mut ctx, crate::gen::B___sigwait_nocancel, &[page, u64::MAX]),
                trap::Sys::fail(d::EFAULT_)
            );
            assert_eq!(th.pending_sigs, 1);
            th.terminating.store(1, Ordering::Release);
            assert_eq!(wait(ctx.th, page, 0), trap::Sys::fail(d::EINTR_));
            assert_eq!(read_host_sigmask_darwin(), before);
        }
        assert!(ignored(20, 0, false));
        assert!(!ignored(19, 1, true));
        assert!(!ignored(20, 2, false));
    }
}
