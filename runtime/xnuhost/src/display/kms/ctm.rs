// SPDX-License-Identifier: MIT
//! DRM/KMS CRTC `"CTM"` (Colour Transformation Matrix) property lifecycle for Night Shift and True Tone.
//!
//! Discovers a writable `"CTM"` `DRM_MODE_PROP_BLOB` property on the active CRTC at DRM init. When active,
//! encodes a 3x3 row-major linear-RGB matrix into Linux `struct drm_color_ctm` (`[u64; 9]` S31.32 sign-magnitude),
//! commits it atomically onto the CRTC, and destroys the previously held blob only after the replacement commit
//! succeeds so blobs never leak. On `None` or `display::close()`, resets `"CTM"` to blob ID `0` (identity) and
//! destroys any held blob before `DROP_MASTER` so One UI never inherits a warm tint.

use super::*;

// Linux `struct drm_color_ctm { __u64 matrix[9]; }`.
const _: () = assert!(std::mem::size_of::<[u64; 9]>() == 72);

/// Low-level DRM blob & CRTC atomic commit operations (real KMS ioctls in production, mocked in unit tests).
pub(super) trait CtmOps {
    fn create_blob(&mut self, data: &[u64; 9]) -> std::io::Result<u32>;
    fn destroy_blob(&mut self, blob_id: u32);
    fn commit_crtc_ctm(&mut self, crtc: u32, prop_id: u32, blob_id: u32, flags: u32) -> std::io::Result<()>;
}

struct KmsCtmOps(RawFd);

impl CtmOps for KmsCtmOps {
    fn create_blob(&mut self, data: &[u64; 9]) -> std::io::Result<u32> {
        let mut blob =
            CreateBlob { data: data.as_ptr() as u64, length: std::mem::size_of::<[u64; 9]>() as u32, blob_id: 0 };
        if !call(self.0, CREATEPROPBLOB, &mut blob) {
            return Err(std::io::Error::last_os_error());
        }
        if blob.blob_id == 0 {
            return Err(std::io::Error::other("DRM CREATEPROPBLOB returned blob_id 0"));
        }
        Ok(blob.blob_id)
    }

    fn destroy_blob(&mut self, blob_id: u32) {
        if blob_id != 0 {
            let mut destroy = DestroyBlob { blob_id };
            let _ = call(self.0, DESTROYPROPBLOB, &mut destroy);
        }
    }

    fn commit_crtc_ctm(&mut self, crtc: u32, prop_id: u32, blob_id: u32, flags: u32) -> std::io::Result<()> {
        let mut obj = crtc;
        let mut count = 1u32;
        let mut prop = prop_id;
        let mut val = u64::from(blob_id);
        let mut req = Atomic {
            flags,
            count_objs: 1,
            objs_ptr: &mut obj as *mut u32 as u64,
            count_props_ptr: &mut count as *mut u32 as u64,
            props_ptr: &mut prop as *mut u32 as u64,
            prop_values_ptr: &mut val as *mut u64 as u64,
            reserved: 0,
            user_data: 0,
        };
        if !call(self.0, ATOMIC, &mut req) {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
}

/// Validates a DRM property descriptor `(prop_id, flags, name)` as a writable `"CTM"` blob property.
pub(super) fn is_valid_ctm_prop(prop_id: u32, flags: u32, name: &str) -> bool {
    prop_id != 0 && name == "CTM" && (flags & PROP_BLOB != 0) && (flags & PROP_IMMUTABLE == 0)
}

/// Discovers a writable CRTC `"CTM"` blob property using caller-supplied property lookup hooks.
pub(super) fn discover_with<F>(crtc: u32, props: &[PropEntry], mut get_prop_flags: F) -> Option<CtmState>
where
    F: FnMut(u32) -> Option<(u32, String)>,
{
    let (prop_id, _) = find_prop_opt(props, "CTM")?;
    let (flags, name) = get_prop_flags(prop_id)?;
    is_valid_ctm_prop(prop_id, flags, &name).then(|| CtmState::new(crtc, prop_id))
}

/// Active CRTC `"CTM"` state held inside `Drm`.
#[derive(Debug)]
pub(crate) struct CtmState {
    crtc: u32,
    prop_id: u32,
    /// Userspace blob ID currently committed to CRTC `"CTM"`, destroyed after a replacement commit or on reset/close.
    active_blob: Option<u32>,
    /// Last S31.32 matrix committed to CRTC `"CTM"` (for exact deduplication).
    active_ctm: Option<[u64; 9]>,
    /// True once a non-identity CTM has been committed and not yet confirmed cleared by a synchronous `CTM = 0` commit.
    needs_sync_reset: bool,
    /// Rate-limits commit failure logs to once per failure streak.
    commit_err_logged: bool,
}

impl CtmState {
    pub(super) fn new(crtc: u32, prop_id: u32) -> Self {
        Self { crtc, prop_id, active_blob: None, active_ctm: None, needs_sync_reset: false, commit_err_logged: false }
    }

    /// Discovers a writable `"CTM"` `DRM_MODE_PROP_BLOB` property on `crtc`.
    /// Returns `None` cleanly if absent, immutable, or not a blob property.
    pub(crate) fn discover(raw: RawFd, crtc: u32) -> Option<Self> {
        let props = object_props(raw, crtc, OBJECT_CRTC);
        discover_with(crtc, &props, |prop_id| {
            let mut gp = GetProperty { prop_id, ..Default::default() };
            call(raw, GETPROPERTY, &mut gp).then(|| (gp.flags, prop_name(&gp.name).to_owned()))
        })
    }

    pub(crate) fn prop_id(&self) -> u32 {
        self.prop_id
    }

    /// Commits CRTC `CTM = blob_id` atomically: tries `ATOMIC_NONBLOCK` first so idle updates do not stall behind
    /// vblank, falling back to a synchronous commit (`flags = 0`) when a flip is in flight (`EBUSY`) or the driver
    /// rejects non-blocking CRTC-only updates (`EINVAL`). Returns `Ok(used_sync)`.
    fn commit_runtime(&self, ops: &mut impl CtmOps, blob_id: u32) -> std::io::Result<bool> {
        match ops.commit_crtc_ctm(self.crtc, self.prop_id, blob_id, ATOMIC_NONBLOCK) {
            Ok(()) => Ok(false),
            Err(e) if matches!(e.raw_os_error(), Some(libc::EBUSY | libc::EINVAL)) => {
                ops.commit_crtc_ctm(self.crtc, self.prop_id, blob_id, 0).map(|()| true)
            }
            Err(e) => Err(e),
        }
    }

    /// Applies `Some(matrix)` via a new `DRM_MODE_PROP_BLOB` or clears `"CTM"` back to `0` (identity) on `None`.
    pub(crate) fn apply(&mut self, raw: RawFd, matrix: Option<[f32; 9]>) -> std::io::Result<()> {
        let mut ops = KmsCtmOps(raw);
        let res = self.apply_with(&mut ops, matrix);
        match &res {
            Ok(()) => {
                self.commit_err_logged = false;
            }
            Err(e) => {
                if !self.commit_err_logged {
                    self.commit_err_logged = true;
                    xh_core::loge!(
                        "display: KMS CRTC {} CTM update failed ({}); continuing without hardware colour matrix",
                        self.crtc,
                        e
                    );
                }
            }
        }
        res
    }

    pub(super) fn apply_with(&mut self, ops: &mut impl CtmOps, matrix: Option<[f32; 9]>) -> std::io::Result<()> {
        match matrix {
            Some(m) => {
                let ctm = crate::ikernel_host::color_transform::to_drm_ctm(&m);
                if self.active_ctm == Some(ctm) && self.active_blob.is_some() {
                    return Ok(());
                }
                let new_blob = ops.create_blob(&ctm)?;
                match self.commit_runtime(ops, new_blob) {
                    Ok(_) => {
                        let prev = self.active_blob.replace(new_blob);
                        self.active_ctm = Some(ctm);
                        self.needs_sync_reset = true;
                        if let Some(old_id) = prev {
                            ops.destroy_blob(old_id);
                        }
                        Ok(())
                    }
                    Err(e) => {
                        ops.destroy_blob(new_blob);
                        Err(e)
                    }
                }
            }
            None => {
                if self.active_blob.is_none() && self.active_ctm.is_none() {
                    return Ok(());
                }
                let used_sync = self.commit_runtime(ops, 0)?;
                let prev = self.active_blob.take();
                self.active_ctm = None;
                if used_sync {
                    self.needs_sync_reset = false;
                }
                if let Some(old_id) = prev {
                    ops.destroy_blob(old_id);
                }
                Ok(())
            }
        }
    }

    /// Always resets CRTC `"CTM"` to `0` (identity) and destroys any held blob during `display::close()` before
    /// `DROP_MASTER`, so One UI never inherits a warm tint.
    ///
    /// During a normal close (`aborted == false`), commits `CTM = 0` synchronously (`flags = 0`) so hardware finishes
    /// latching identity before `DROP_MASTER`. If KMS already aborted (`aborted == true`), only issues a best-effort
    /// `ATOMIC_NONBLOCK` reset when a CTM was active/unconfirmed so return to One UI can never hang, while still
    /// destroying any held blob unconditionally.
    pub(crate) fn reset_on_close(&mut self, raw: RawFd, aborted: bool) {
        let mut ops = KmsCtmOps(raw);
        if let Err(e) = self.reset_on_close_with(&mut ops, aborted) {
            xh_core::loge!("display: KMS CRTC {} CTM reset failed before DROP_MASTER: {}", self.crtc, e);
        }
    }

    pub(super) fn reset_on_close_with(&mut self, ops: &mut impl CtmOps, aborted: bool) -> std::io::Result<()> {
        let prev = self.active_blob.take();
        let was_active = prev.is_some() || self.needs_sync_reset;
        self.active_ctm = None;
        self.needs_sync_reset = false;
        let res = if !aborted {
            ops.commit_crtc_ctm(self.crtc, self.prop_id, 0, 0)
        } else if was_active {
            ops.commit_crtc_ctm(self.crtc, self.prop_id, 0, ATOMIC_NONBLOCK)
        } else {
            Ok(())
        };
        if let Some(old_id) = prev {
            ops.destroy_blob(old_id);
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, VecDeque};

    #[derive(Debug, PartialEq, Eq)]
    enum Op {
        Create { id: u32, data: [u64; 9] },
        Commit { crtc: u32, prop_id: u32, blob_id: u32, flags: u32 },
        Destroy { id: u32 },
    }

    struct MockCtmOps {
        next_blob: u32,
        live_blobs: BTreeMap<u32, [u64; 9]>,
        ops: Vec<Op>,
        create_results: VecDeque<std::io::Result<()>>,
        commit_results: VecDeque<std::io::Result<()>>,
        double_destroys: usize,
    }

    impl MockCtmOps {
        fn new() -> Self {
            Self {
                next_blob: 100,
                live_blobs: BTreeMap::new(),
                ops: Vec::new(),
                create_results: VecDeque::new(),
                commit_results: VecDeque::new(),
                double_destroys: 0,
            }
        }
    }

    impl CtmOps for MockCtmOps {
        fn create_blob(&mut self, data: &[u64; 9]) -> std::io::Result<u32> {
            if let Some(res) = self.create_results.pop_front() {
                res?;
            }
            let id = self.next_blob;
            self.next_blob += 1;
            self.live_blobs.insert(id, *data);
            self.ops.push(Op::Create { id, data: *data });
            Ok(id)
        }

        fn destroy_blob(&mut self, blob_id: u32) {
            if self.live_blobs.remove(&blob_id).is_none() {
                self.double_destroys += 1;
            }
            self.ops.push(Op::Destroy { id: blob_id });
        }

        fn commit_crtc_ctm(&mut self, crtc: u32, prop_id: u32, blob_id: u32, flags: u32) -> std::io::Result<()> {
            self.ops.push(Op::Commit { crtc, prop_id, blob_id, flags });
            if let Some(res) = self.commit_results.pop_front() {
                res?;
            }
            Ok(())
        }
    }

    #[test]
    fn discovery_requires_writable_ctm_blob_and_handles_missing_ctm() {
        assert!(is_valid_ctm_prop(55, PROP_BLOB, "CTM"));
        assert!(is_valid_ctm_prop(55, PROP_BLOB | 0x8000_0000, "CTM"));
        assert!(!is_valid_ctm_prop(0, PROP_BLOB, "CTM"));
        assert!(!is_valid_ctm_prop(55, PROP_BLOB, "GAMMA_LUT"));
        assert!(!is_valid_ctm_prop(55, PROP_RANGE, "CTM"));
        assert!(!is_valid_ctm_prop(55, PROP_BLOB | PROP_IMMUTABLE, "CTM"));

        // Missing CTM on CRTC degrades cleanly to None.
        let without_ctm = vec![(10, 1, "ACTIVE".to_owned()), (11, 2, "MODE_ID".to_owned())];
        assert!(discover_with(41, &without_ctm, |_| Some((PROP_BLOB, "CTM".to_owned()))).is_none());

        // Immutable CTM is rejected cleanly.
        let with_ctm = vec![(10, 1, "ACTIVE".to_owned()), (77, 0, "CTM".to_owned())];
        assert!(discover_with(41, &with_ctm, |id| {
            assert_eq!(id, 77);
            Some((PROP_BLOB | PROP_IMMUTABLE, "CTM".to_owned()))
        })
        .is_none());

        // Writable blob CTM is discovered cleanly.
        let state = discover_with(41, &with_ctm, |id| {
            assert_eq!(id, 77);
            Some((PROP_BLOB, "CTM".to_owned()))
        })
        .expect("writable CTM blob must be discovered");
        assert_eq!(state.crtc, 41);
        assert_eq!(state.prop_id(), 77);
        assert_eq!(state.active_blob, None);
    }

    #[test]
    fn blob_lifecycle_commits_replaces_dedups_and_destroys_without_leaks() {
        let mut ctm = CtmState::new(41, 77);
        let mut ops = MockCtmOps::new();

        let warm1 = [1.0f32, 0.0, 0.0, 0.0, 0.88, 0.0, 0.0, 0.0, 0.62];
        let warm2 = [1.0f32, 0.0, 0.0, 0.0, 0.80, 0.0, 0.0, 0.0, 0.50];
        let ctm1 = crate::ikernel_host::color_transform::to_drm_ctm(&warm1);
        let ctm2 = crate::ikernel_host::color_transform::to_drm_ctm(&warm2);

        // Initial neutral is a no-op.
        ctm.apply_with(&mut ops, None).unwrap();
        assert!(ops.ops.is_empty());

        // 1. Apply warm1 -> creates blob 100, commits it, holds it.
        ctm.apply_with(&mut ops, Some(warm1)).unwrap();
        assert_eq!(ctm.active_blob, Some(100));
        assert_eq!(ops.live_blobs.len(), 1);
        assert_eq!(ops.live_blobs[&100], ctm1);
        assert_eq!(
            ops.ops,
            vec![
                Op::Create { id: 100, data: ctm1 },
                Op::Commit { crtc: 41, prop_id: 77, blob_id: 100, flags: ATOMIC_NONBLOCK },
            ]
        );

        // 2. Re-applying identical warm1 is deduplicated (zero extra ioctls or blobs).
        ops.ops.clear();
        ctm.apply_with(&mut ops, Some(warm1)).unwrap();
        assert!(ops.ops.is_empty());
        assert_eq!(ctm.active_blob, Some(100));

        // 3. Apply warm2 -> creates blob 101, commits 101, THEN destroys previous blob 100.
        ctm.apply_with(&mut ops, Some(warm2)).unwrap();
        assert_eq!(ctm.active_blob, Some(101));
        assert_eq!(ops.live_blobs.len(), 1);
        assert_eq!(ops.live_blobs[&101], ctm2);
        assert_eq!(
            ops.ops,
            vec![
                Op::Create { id: 101, data: ctm2 },
                Op::Commit { crtc: 41, prop_id: 77, blob_id: 101, flags: ATOMIC_NONBLOCK },
                Op::Destroy { id: 100 },
            ]
        );

        // 4. Reset to None -> commits CTM = 0, THEN destroys blob 101.
        ops.ops.clear();
        ctm.apply_with(&mut ops, None).unwrap();
        assert_eq!(ctm.active_blob, None);
        assert!(ops.live_blobs.is_empty(), "all blobs must be destroyed on reset");
        assert_eq!(
            ops.ops,
            vec![Op::Commit { crtc: 41, prop_id: 77, blob_id: 0, flags: ATOMIC_NONBLOCK }, Op::Destroy { id: 101 },]
        );

        // 5. Redundant None does not issue another commit.
        ops.ops.clear();
        ctm.apply_with(&mut ops, None).unwrap();
        assert!(ops.ops.is_empty());
        assert_eq!(ops.double_destroys, 0);
    }

    #[test]
    fn runtime_commit_falls_back_to_sync_on_ebusy_and_einval() {
        let mut ctm = CtmState::new(41, 77);
        let mut ops = MockCtmOps::new();
        let warm1 = [1.0f32, 0.0, 0.0, 0.0, 0.85, 0.0, 0.0, 0.0, 0.55];
        let warm2 = [1.0f32, 0.0, 0.0, 0.0, 0.78, 0.0, 0.0, 0.0, 0.45];

        // EBUSY on ATOMIC_NONBLOCK falls back to synchronous commit (flags = 0).
        ops.commit_results.push_back(Err(std::io::Error::from_raw_os_error(libc::EBUSY)));
        ops.commit_results.push_back(Ok(()));
        ctm.apply_with(&mut ops, Some(warm1)).unwrap();
        assert_eq!(ctm.active_blob, Some(100));
        assert_eq!(
            ops.ops[1..],
            [
                Op::Commit { crtc: 41, prop_id: 77, blob_id: 100, flags: ATOMIC_NONBLOCK },
                Op::Commit { crtc: 41, prop_id: 77, blob_id: 100, flags: 0 },
            ]
        );

        // EINVAL on ATOMIC_NONBLOCK falls back to synchronous commit and destroys previous blob.
        ops.ops.clear();
        ops.commit_results.push_back(Err(std::io::Error::from_raw_os_error(libc::EINVAL)));
        ops.commit_results.push_back(Ok(()));
        ctm.apply_with(&mut ops, Some(warm2)).unwrap();
        assert_eq!(ctm.active_blob, Some(101));
        assert_eq!(
            ops.ops[1..],
            [
                Op::Commit { crtc: 41, prop_id: 77, blob_id: 101, flags: ATOMIC_NONBLOCK },
                Op::Commit { crtc: 41, prop_id: 77, blob_id: 101, flags: 0 },
                Op::Destroy { id: 100 },
            ]
        );

        // Sync fallback on None clears needs_sync_reset and destroys blob 101.
        ops.ops.clear();
        ops.commit_results.push_back(Err(std::io::Error::from_raw_os_error(libc::EBUSY)));
        ops.commit_results.push_back(Ok(()));
        ctm.apply_with(&mut ops, None).unwrap();
        assert_eq!(ctm.active_blob, None);
        assert!(!ctm.needs_sync_reset);
        assert!(ops.live_blobs.is_empty());
        assert_eq!(ops.double_destroys, 0);
    }

    #[test]
    fn failed_commit_destroys_new_blob_and_preserves_existing_active_blob() {
        let mut ctm = CtmState::new(41, 77);
        let mut ops = MockCtmOps::new();
        let warm1 = [1.0f32, 0.0, 0.0, 0.0, 0.88, 0.0, 0.0, 0.0, 0.62];
        let warm2 = [1.0f32, 0.0, 0.0, 0.0, 0.75, 0.0, 0.0, 0.0, 0.40];

        ctm.apply_with(&mut ops, Some(warm1)).unwrap();
        assert_eq!(ctm.active_blob, Some(100));
        ops.ops.clear();

        // Permanent commit error (EIO): new blob 101 must be destroyed immediately, blob 100 stays held.
        ops.commit_results.push_back(Err(std::io::Error::from_raw_os_error(libc::EIO)));
        assert!(ctm.apply_with(&mut ops, Some(warm2)).is_err());
        assert_eq!(ctm.active_blob, Some(100));
        assert_eq!(ops.live_blobs.keys().copied().collect::<Vec<_>>(), vec![100]);
        assert_eq!(
            ops.ops,
            vec![
                Op::Create { id: 101, data: crate::ikernel_host::color_transform::to_drm_ctm(&warm2) },
                Op::Commit { crtc: 41, prop_id: 77, blob_id: 101, flags: ATOMIC_NONBLOCK },
                Op::Destroy { id: 101 },
            ]
        );

        // Failed create_blob leaves active blob 100 intact.
        ops.ops.clear();
        ops.create_results.push_back(Err(std::io::Error::from_raw_os_error(libc::ENOMEM)));
        assert!(ctm.apply_with(&mut ops, Some(warm2)).is_err());
        assert_eq!(ctm.active_blob, Some(100));
        assert_eq!(ops.live_blobs.keys().copied().collect::<Vec<_>>(), vec![100]);

        // Failed None commit retains blob 100 so close() still retries and cleans it up.
        ops.ops.clear();
        ops.commit_results.push_back(Err(std::io::Error::from_raw_os_error(libc::EIO)));
        assert!(ctm.apply_with(&mut ops, None).is_err());
        assert_eq!(ctm.active_blob, Some(100));
        assert_eq!(ops.live_blobs.keys().copied().collect::<Vec<_>>(), vec![100]);
        assert_eq!(ops.double_destroys, 0);
    }

    #[test]
    fn reset_on_close_always_commits_identity_and_destroys_held_blob() {
        let warm = [1.0f32, 0.0, 0.0, 0.0, 0.84, 0.0, 0.0, 0.0, 0.52];

        // 1. Normal close while Night Shift is active: synchronous CTM = 0, then destroy held blob.
        let mut ctm = CtmState::new(41, 77);
        let mut ops = MockCtmOps::new();
        ctm.apply_with(&mut ops, Some(warm)).unwrap();
        ops.ops.clear();
        ctm.reset_on_close_with(&mut ops, false).unwrap();
        assert_eq!(ctm.active_blob, None);
        assert!(ops.live_blobs.is_empty());
        assert_eq!(ops.ops, vec![Op::Commit { crtc: 41, prop_id: 77, blob_id: 0, flags: 0 }, Op::Destroy { id: 100 },]);

        // Double close never double-destroys.
        ops.ops.clear();
        ctm.reset_on_close_with(&mut ops, false).unwrap();
        assert_eq!(ops.ops, vec![Op::Commit { crtc: 41, prop_id: 77, blob_id: 0, flags: 0 }]);
        assert_eq!(ops.double_destroys, 0);

        // 2. Even if close commit returns an error, held blob is STILL destroyed (zero leak).
        let mut ctm = CtmState::new(41, 77);
        let mut ops = MockCtmOps::new();
        ctm.apply_with(&mut ops, Some(warm)).unwrap();
        ops.ops.clear();
        ops.commit_results.push_back(Err(std::io::Error::from_raw_os_error(libc::EIO)));
        assert!(ctm.reset_on_close_with(&mut ops, false).is_err());
        assert_eq!(ctm.active_blob, None);
        assert!(ops.live_blobs.is_empty(), "held blob must be destroyed even when close commit fails");
        assert_eq!(ops.double_destroys, 0);

        // 3. Normal close after non-blocking None still issues synchronous CTM = 0 before DROP_MASTER.
        let mut ctm = CtmState::new(41, 77);
        let mut ops = MockCtmOps::new();
        ctm.apply_with(&mut ops, Some(warm)).unwrap();
        ctm.apply_with(&mut ops, None).unwrap();
        ops.ops.clear();
        ctm.reset_on_close_with(&mut ops, false).unwrap();
        assert_eq!(ops.ops, vec![Op::Commit { crtc: 41, prop_id: 77, blob_id: 0, flags: 0 }]);
        assert!(ops.live_blobs.is_empty());

        // 4. Normal close on untouched CRTC still commits synchronous CTM = 0.
        let mut ctm = CtmState::new(41, 77);
        let mut ops = MockCtmOps::new();
        ctm.reset_on_close_with(&mut ops, false).unwrap();
        assert_eq!(ops.ops, vec![Op::Commit { crtc: 41, prop_id: 77, blob_id: 0, flags: 0 }]);

        // 5. Aborted close with active blob uses non-blocking reset (never blocks return to One UI) and destroys blob.
        let mut ctm = CtmState::new(41, 77);
        let mut ops = MockCtmOps::new();
        ctm.apply_with(&mut ops, Some(warm)).unwrap();
        ops.ops.clear();
        ctm.reset_on_close_with(&mut ops, true).unwrap();
        assert_eq!(ctm.active_blob, None);
        assert!(ops.live_blobs.is_empty());
        assert_eq!(
            ops.ops,
            vec![Op::Commit { crtc: 41, prop_id: 77, blob_id: 0, flags: ATOMIC_NONBLOCK }, Op::Destroy { id: 100 },]
        );

        // 6. Aborted close when CTM was never touched issues zero ioctls.
        let mut ctm = CtmState::new(41, 77);
        let mut ops = MockCtmOps::new();
        ctm.reset_on_close_with(&mut ops, true).unwrap();
        assert!(ops.ops.is_empty());
        assert_eq!(ops.double_destroys, 0);
    }
}
