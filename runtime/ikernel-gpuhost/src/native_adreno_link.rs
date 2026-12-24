// SPDX-License-Identifier: GPL-3.0-or-later

//! Opt-in `gpulink` (`SOCK_SEQPACKET`) dispatcher for [`NativeAdrenoSession`].
//!
//! Routes `gpulink::OPEN` and `gpulink::METHOD` (selectors `1..=21` from `NativeAdrenoABI.h`)
//! directly into a [`NativeAdrenoSession`], including optional `SCM_RIGHTS` `dma-buf` fds on
//! `METHOD_BO_IMPORT` via [`recv_fd_msg`](crate::native_adreno_kgsl::recv_fd_msg).
//! Kept completely separate from the default `reims-vgpu` `--gpu` host path.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::os::fd::{AsFd, AsRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Instant;

use crate::gpulink;
use crate::native_adreno::{
    AbiBoAlloc, AbiBoImport, AbiBoMap, AbiDeviceInfo, AbiParams, AbiWaitFence, METHOD_BO_ALLOC, METHOD_BO_CPU_MAP,
    METHOD_BO_CPU_UNMAP, METHOD_BO_FREE, METHOD_BO_IMPORT, METHOD_BO_MAP, METHOD_CLOSE_QUEUE, METHOD_CREATE_QUEUE,
    METHOD_GET_DEVICE_INFO, METHOD_GET_METADATA, METHOD_GET_STATUS, METHOD_GET_TIMESTAMP, METHOD_NOTE,
    METHOD_PANEL_COPY, METHOD_QUERY, METHOD_SET_METADATA, METHOD_SET_PRIORITY, METHOD_SUBMIT,
    METHOD_SUBMIT_MANIFEST_FLEX, METHOD_WAIT_FENCE,
};
use crate::native_adreno_backend::{KgslBackend, NativeAdrenoSession};
use crate::native_adreno_kgsl::recv_fd_msg;

const K_IO_RETURN_SUCCESS: i32 = 0;
const K_IO_RETURN_ERROR: i32 = 0xe000_02bc_u32 as i32;
const K_IO_RETURN_BAD_ARGUMENT: i32 = 0xe000_02c2_u32 as i32;
const K_IO_RETURN_UNSUPPORTED: i32 = 0xe000_02c7_u32 as i32;
const K_IO_RETURN_NOT_OPEN: i32 = 0xe000_02cd_u32 as i32;
const K_IO_RETURN_NOT_FOUND: i32 = 0xe000_02f0_u32 as i32;
const K_IO_RETURN_TIMEOUT: i32 = 0xe000_02d6_u32 as i32;
const K_IO_RETURN_BUSY: i32 = 0xe000_02d5_u32 as i32;
const MAP_MEMORY: u32 = 15;
const IMPORT_SURFACE: u32 = 16;
const CLOSE_SESSION: u32 = 17;
/// The client's second socket, sent with SCM_RIGHTS: on it the host serves only Method 6 fence waits, without the
/// session's lock, so one guest thread can wait for the GPU while another submits.
const WAIT_CHANNEL: u32 = 18;
/// `NativeAdrenoAbiNote`: kind, count, then up to 30 words.
const NOTE_WORDS: usize = 30;
const NOTE_BYTES: usize = 8 + NOTE_WORDS * 4;
/// `NativeAdrenoAbiPriority` levels UniXNU's driver takes (KGSL's own context priorities are 0..=15).
const MAX_PRIORITY: u32 = 15;

fn le_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

fn le_u64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

/// Refusals a gpu-host logs in full before it keeps to every 1024th: enough to name each cause in a session.
const REFUSALS_LOGGED: u64 = 64;
static REFUSALS: AtomicU64 = AtomicU64::new(0);

/// A lasting `native-adreno refused` line with the reason a client only sees as an IOReturn code.
fn note_refusal(what: std::fmt::Arguments<'_>) {
    let n = REFUSALS.fetch_add(1, Ordering::Relaxed);
    if n < REFUSALS_LOGGED || n % 1024 == 0 {
        crate::host::say(&format!("native-adreno refused #{}: {what}", n + 1));
    }
}

fn io_err_to_ioret(err: &io::Error) -> i32 {
    let code = match err.kind() {
        io::ErrorKind::InvalidInput => K_IO_RETURN_BAD_ARGUMENT,
        io::ErrorKind::NotFound => K_IO_RETURN_NOT_FOUND,
        io::ErrorKind::Unsupported => K_IO_RETURN_UNSUPPORTED,
        io::ErrorKind::TimedOut => K_IO_RETURN_TIMEOUT,
        io::ErrorKind::WouldBlock | io::ErrorKind::ResourceBusy => K_IO_RETURN_BUSY,
        _ => K_IO_RETURN_ERROR,
    };
    note_refusal(format_args!("{err} ({:#x})", code as u32));
    code
}

fn encode_params(p: &AbiParams) -> [u8; 24] {
    let mut b = [0u8; 24];
    b[0..4].copy_from_slice(&p.abi_version.to_le_bytes());
    b[4..8].copy_from_slice(&p.input_bits.to_le_bytes());
    b[8..12].copy_from_slice(&p.output_bits.to_le_bytes());
    b[12..16].copy_from_slice(&p.flags.to_le_bytes());
    b[16..24].copy_from_slice(&p.max_bo_bytes.to_le_bytes());
    b
}

fn encode_device_info(d: &AbiDeviceInfo) -> [u8; 64] {
    let mut b = [0u8; 64];
    b[0..4].copy_from_slice(&d.chip_id.to_le_bytes());
    b[4..8].copy_from_slice(&d.gmem_bytes.to_le_bytes());
    b[8..16].copy_from_slice(&d.gmem_base.to_le_bytes());
    b[16..24].copy_from_slice(&d.uche_trap_base.to_le_bytes());
    b[24..32].copy_from_slice(&d.va_start.to_le_bytes());
    b[32..40].copy_from_slice(&d.va_size.to_le_bytes());
    b[40..44].copy_from_slice(&d.highest_bank_bit.to_le_bytes());
    b[44..48].copy_from_slice(&d.ubwc_swizzle.to_le_bytes());
    b[48..52].copy_from_slice(&d.macrotile_mode.to_le_bytes());
    b[52..56].copy_from_slice(&d.ubwc_version.to_le_bytes());
    b[56..60].copy_from_slice(&d.flags.to_le_bytes());
    b[60..64].copy_from_slice(&d.reserved.to_le_bytes());
    b
}

#[derive(Default)]
struct Connection {
    opened: bool,
    cpu_tokens: BTreeSet<u32>,
    metadata: BTreeMap<u64, Vec<u8>>,
    /// Method 17's last `(foreground, background)`: kept for the connection. KGSL fixes a draw context's priority
    /// when it is created, so it does not move a running queue.
    priority: Option<(u32, u32)>,
    /// Method 18 notes received (a client's diagnostics; their words are not kept).
    notes: u64,
}

/// Dispatch one `gpulink::Request` (+ optional `SCM_RIGHTS` fd) into a [`NativeAdrenoSession`].
#[allow(clippy::too_many_arguments)]
fn dispatch_request<B: KgslBackend>(
    session: &mut NativeAdrenoSession<B>,
    connection: &mut Connection,
    client_id: u64,
    client_key: u64,
    rq: &gpulink::Request,
    struct_in: &[u8],
    dmabuf_fd: Option<&OwnedFd>,
    struct_out: &mut Vec<u8>,
) -> gpulink::Reply {
    let mut rp = gpulink::Reply::default();
    struct_out.clear();

    match rq.op {
        gpulink::OPEN => {
            if connection.opened || rq.struct_in_size != 0 || rq.scalars_in != 0 || dmabuf_fd.is_some() {
                rp.result = K_IO_RETURN_BAD_ARGUMENT;
            } else {
                connection.opened = true;
                rp.client = client_id;
                rp.key = client_key;
            }
        }
        gpulink::METHOD => {
            if !connection.opened || rq.client != client_id || rq.key != client_key {
                rp.result = K_IO_RETURN_NOT_OPEN;
            } else {
                rp.result = dispatch_method(session, connection, rq, struct_in, dmabuf_fd, struct_out);
                // Unsupported selectors are the client's probe for a fallback (19, 20), not a fault.
                if rp.result != K_IO_RETURN_SUCCESS && rp.result != K_IO_RETURN_UNSUPPORTED {
                    note_refusal(format_args!("method {} -> {:#x}", rq.selector, rp.result as u32));
                }
            }
        }
        IMPORT_SURFACE => {
            rp.result = if !connection.opened || rq.client != client_id || rq.key != client_key {
                K_IO_RETURN_NOT_OPEN
            } else if rq.selector != 0 || rq.scalars_in != 0 || struct_in.len() != 16 || rq.struct_out_max < 8 {
                K_IO_RETURN_BAD_ARGUMENT
            } else if let Some(fd) = dmabuf_fd {
                let offset = le_u64(struct_in, 0);
                let bytes = le_u64(struct_in, 8);
                match session.import_surface(fd.as_fd(), offset, bytes) {
                    Ok(handle) => {
                        struct_out.extend_from_slice(&handle.to_le_bytes());
                        K_IO_RETURN_SUCCESS
                    }
                    Err(e) => io_err_to_ioret(&e),
                }
            } else {
                K_IO_RETURN_BAD_ARGUMENT
            };
        }
        _ => {
            rp.result = K_IO_RETURN_UNSUPPORTED;
        }
    }

    rp.struct_out_size = struct_out.len() as u32;
    rp
}

fn dispatch_method<B: KgslBackend>(
    session: &mut NativeAdrenoSession<B>,
    connection: &mut Connection,
    rq: &gpulink::Request,
    struct_in: &[u8],
    dmabuf_fd: Option<&OwnedFd>,
    struct_out: &mut Vec<u8>,
) -> i32 {
    let (input_size, output_size) = match rq.selector {
        METHOD_QUERY => (Some(0), 24),
        METHOD_GET_DEVICE_INFO => (Some(0), 64),
        METHOD_GET_STATUS => (Some(0), 16),
        METHOD_GET_TIMESTAMP => (Some(0), 8),
        METHOD_GET_METADATA => (Some(80), 80),
        METHOD_SET_METADATA => (Some(80), 0),
        METHOD_BO_ALLOC => (Some(16), 8),
        METHOD_BO_IMPORT => (Some(16), 8),
        METHOD_BO_MAP => (Some(32), 8),
        METHOD_BO_FREE | METHOD_CLOSE_QUEUE => (Some(8), 0),
        METHOD_CREATE_QUEUE => (Some(8), 8),
        METHOD_WAIT_FENCE | METHOD_BO_CPU_UNMAP => (Some(16), 0),
        METHOD_BO_CPU_MAP => (Some(8), 16),
        METHOD_SUBMIT | METHOD_SUBMIT_MANIFEST_FLEX => (None, 8),
        METHOD_SET_PRIORITY => (Some(8), 0),
        METHOD_NOTE => (Some(NOTE_BYTES), 0),
        METHOD_PANEL_COPY => (Some(24), 8),
        // 19 (SUBMIT_MANIFEST) and 20 (GET_SURFACE_GEN) stay unsupported: clients fall back to 5 and 21 on this reply.
        _ => return K_IO_RETURN_UNSUPPORTED,
    };
    if rq.scalars_in != 0
        || input_size.is_some_and(|n| n != struct_in.len())
        || rq.struct_out_max < output_size
        || (dmabuf_fd.is_some() && rq.selector != METHOD_BO_IMPORT)
    {
        return K_IO_RETURN_BAD_ARGUMENT;
    }
    match rq.selector {
        METHOD_QUERY => {
            let p = session.query_params();
            struct_out.extend_from_slice(&encode_params(&p));
            K_IO_RETURN_SUCCESS
        }
        METHOD_GET_DEVICE_INFO => {
            let info = session.device_info();
            struct_out.extend_from_slice(&encode_device_info(&info));
            K_IO_RETURN_SUCCESS
        }
        METHOD_SET_PRIORITY => {
            let (foreground, background) = (le_u32(struct_in, 0), le_u32(struct_in, 4));
            if foreground > MAX_PRIORITY || background > MAX_PRIORITY {
                return K_IO_RETURN_BAD_ARGUMENT;
            }
            connection.priority = Some((foreground, background));
            K_IO_RETURN_SUCCESS
        }
        METHOD_NOTE => {
            if le_u32(struct_in, 4) as usize > NOTE_WORDS {
                return K_IO_RETURN_BAD_ARGUMENT;
            }
            connection.notes += 1;
            K_IO_RETURN_SUCCESS
        }
        METHOD_GET_STATUS => {
            let st = session.backend().status();
            struct_out.extend_from_slice(&st.faults.to_le_bytes());
            struct_out.extend_from_slice(&st.suspends.to_le_bytes());
            K_IO_RETURN_SUCCESS
        }
        METHOD_GET_TIMESTAMP => match session.timestamp() {
            Ok(ts) => {
                struct_out.extend_from_slice(&ts.to_le_bytes());
                K_IO_RETURN_SUCCESS
            }
            Err(e) => io_err_to_ioret(&e),
        },
        METHOD_GET_METADATA | METHOD_SET_METADATA => {
            let handle = le_u64(struct_in, 0);
            let size = le_u32(struct_in, 8) as usize;
            if size > 64 || le_u32(struct_in, 12) != 0 || !session.has_bo(handle) {
                return K_IO_RETURN_BAD_ARGUMENT;
            }
            if rq.selector == METHOD_SET_METADATA {
                let value = &struct_in[16..16 + size];
                // Reims shares linear IOSurface pixels. UBWC registration changes the underlying layout: refused, but
                // for V2 compressing the Tab S9 framebuffer in place, which only the panel copy reads (`note_ubwc`).
                let ubw4 = |at: usize| u32::from_le_bytes(value[at..at + 4].try_into().unwrap());
                let ubwc = if value.starts_with(b"UBW4") && size >= 20 {
                    Some((ubw4(4), ubw4(8), ubw4(12), ubw4(16)))
                } else {
                    None
                };
                if !session.note_ubwc(handle, ubwc) {
                    return K_IO_RETURN_UNSUPPORTED;
                }
                if ubwc.is_none() && (value.starts_with(b"UBWC") || value.starts_with(b"UBW4")) {
                    return K_IO_RETURN_UNSUPPORTED;
                }
                if value.is_empty() {
                    connection.metadata.remove(&handle);
                } else {
                    connection.metadata.insert(handle, value.to_vec());
                }
            } else {
                let value = connection.metadata.get(&handle).map_or(&[][..], Vec::as_slice);
                if value.len() > size {
                    return K_IO_RETURN_BAD_ARGUMENT;
                }
                struct_out.extend_from_slice(&handle.to_le_bytes());
                struct_out.extend_from_slice(&(value.len() as u32).to_le_bytes());
                struct_out.extend_from_slice(&0u32.to_le_bytes());
                struct_out.extend_from_slice(value);
                struct_out.resize(80, 0);
            }
            K_IO_RETURN_SUCCESS
        }
        METHOD_BO_ALLOC => {
            if struct_in.len() != 16 {
                return K_IO_RETURN_BAD_ARGUMENT;
            }
            let req = AbiBoAlloc {
                bytes: le_u64(struct_in, 0),
                align_log2: le_u32(struct_in, 8),
                contiguous: le_u32(struct_in, 12),
            };
            match session.bo_alloc(req) {
                Ok(handle) => {
                    struct_out.extend_from_slice(&handle.to_le_bytes());
                    K_IO_RETURN_SUCCESS
                }
                Err(e) => io_err_to_ioret(&e),
            }
        }
        METHOD_BO_IMPORT => {
            if struct_in.len() != 16 {
                return K_IO_RETURN_BAD_ARGUMENT;
            }
            let req = AbiBoImport { address: le_u64(struct_in, 0), bytes: le_u64(struct_in, 8) };
            if let Some(fd) = dmabuf_fd {
                match session.bo_import_fd(fd.as_raw_fd(), req) {
                    Ok((handle, _)) => {
                        struct_out.extend_from_slice(&handle.to_le_bytes());
                        K_IO_RETURN_SUCCESS
                    }
                    Err(e) => io_err_to_ioret(&e),
                }
            } else {
                match session.bo_import(req) {
                    Ok(handle) => {
                        struct_out.extend_from_slice(&handle.to_le_bytes());
                        K_IO_RETURN_SUCCESS
                    }
                    Err(e) => io_err_to_ioret(&e),
                }
            }
        }
        METHOD_BO_MAP => {
            if struct_in.len() != 32 {
                return K_IO_RETURN_BAD_ARGUMENT;
            }
            let req = AbiBoMap {
                handle: le_u64(struct_in, 0),
                iova: le_u64(struct_in, 8),
                permissions: le_u32(struct_in, 16),
                writeback: le_u32(struct_in, 20),
                shareability: le_u32(struct_in, 24),
                reserved: le_u32(struct_in, 28),
            };
            match session.bo_map(req) {
                Ok(iova) => {
                    struct_out.extend_from_slice(&iova.to_le_bytes());
                    K_IO_RETURN_SUCCESS
                }
                Err(e) => io_err_to_ioret(&e),
            }
        }
        METHOD_BO_CPU_MAP => {
            let handle = le_u64(struct_in, 0);
            let Ok(token @ 1..) = u32::try_from(handle) else { return K_IO_RETURN_BAD_ARGUMENT };
            match session.cpu_backing(handle) {
                Ok((_, bytes)) => {
                    if !connection.cpu_tokens.insert(token) {
                        return K_IO_RETURN_BUSY;
                    }
                    struct_out.extend_from_slice(&token.to_le_bytes());
                    struct_out.extend_from_slice(&0u32.to_le_bytes());
                    struct_out.extend_from_slice(&bytes.to_le_bytes());
                    K_IO_RETURN_SUCCESS
                }
                Err(e) => io_err_to_ioret(&e),
            }
        }
        METHOD_BO_CPU_UNMAP => {
            let handle = le_u64(struct_in, 0);
            let token = le_u32(struct_in, 8);
            if handle != u64::from(token) || le_u32(struct_in, 12) != 0 || !connection.cpu_tokens.remove(&token) {
                return K_IO_RETURN_BAD_ARGUMENT;
            }
            K_IO_RETURN_SUCCESS
        }
        METHOD_BO_FREE => {
            let handle = le_u64(struct_in, 0);
            if u32::try_from(handle).is_ok_and(|token| connection.cpu_tokens.contains(&token)) {
                return K_IO_RETURN_BUSY;
            }
            match session.bo_free(handle) {
                Ok(()) => {
                    connection.metadata.remove(&handle);
                    K_IO_RETURN_SUCCESS
                }
                Err(e) => io_err_to_ioret(&e),
            }
        }
        METHOD_CREATE_QUEUE if le_u64(struct_in, 0) == 0 => match session.create_queue() {
            Ok(q) => {
                struct_out.extend_from_slice(&q.to_le_bytes());
                K_IO_RETURN_SUCCESS
            }
            Err(e) => io_err_to_ioret(&e),
        },
        METHOD_CLOSE_QUEUE => match session.close_queue(le_u64(struct_in, 0)) {
            Ok(()) => K_IO_RETURN_SUCCESS,
            Err(e) => io_err_to_ioret(&e),
        },
        METHOD_SUBMIT => match session.submit_method_5(struct_in) {
            Ok(fence) => {
                struct_out.extend_from_slice(&fence.to_le_bytes());
                K_IO_RETURN_SUCCESS
            }
            Err(e) => io_err_to_ioret(&e),
        },
        METHOD_SUBMIT_MANIFEST_FLEX => match session.submit_method_21(struct_in) {
            Ok(fence) => {
                struct_out.extend_from_slice(&fence.to_le_bytes());
                K_IO_RETURN_SUCCESS
            }
            Err(e) => io_err_to_ioret(&e),
        },
        METHOD_WAIT_FENCE => {
            if struct_in.len() != 16 {
                return K_IO_RETURN_BAD_ARGUMENT;
            }
            let req = AbiWaitFence { fence: le_u64(struct_in, 0), timeout_ns: le_u64(struct_in, 8) };
            match session.wait_fence(req) {
                Ok(true) => K_IO_RETURN_SUCCESS,
                Ok(false) => K_IO_RETURN_TIMEOUT,
                Err(e) => io_err_to_ioret(&e),
            }
        }
        METHOD_PANEL_COPY => {
            let Some(ring) = crate::panel_copy::ring() else { return K_IO_RETURN_UNSUPPORTED };
            let (src, after, swap_ns) = (le_u64(struct_in, 0), le_u64(struct_in, 8), le_u64(struct_in, 16));
            match crate::panel_copy::copy_and_show(ring, session, src, after, swap_ns) {
                Ok(fence) => {
                    struct_out.extend_from_slice(&fence.to_le_bytes());
                    K_IO_RETURN_SUCCESS
                }
                Err(e) => io_err_to_ioret(&e),
            }
        }
        _ => K_IO_RETURN_UNSUPPORTED,
    }
}

fn send_reply(fd: RawFd, rp: &gpulink::Reply, struct_out: &[u8], backing: Option<&OwnedFd>) -> bool {
    let header = rp.encode();
    let iov = [
        libc::iovec { iov_base: header.as_ptr() as *mut _, iov_len: header.len() },
        libc::iovec { iov_base: struct_out.as_ptr() as *mut _, iov_len: struct_out.len() },
    ];
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = iov.as_ptr() as *mut _;
    msg.msg_iovlen = if struct_out.is_empty() { 1 } else { 2 };
    let mut control = [0usize; 4];
    if let Some(backing) = backing {
        // SAFETY: The aligned buffer has room for the SCM_RIGHTS header and one fd.
        unsafe {
            msg.msg_control = control.as_mut_ptr().cast();
            msg.msg_controllen = libc::CMSG_SPACE(size_of::<RawFd>() as _) as _;
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            (*cmsg).cmsg_len = libc::CMSG_LEN(size_of::<RawFd>() as _) as _;
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            libc::CMSG_DATA(cmsg).cast::<RawFd>().write_unaligned(backing.as_raw_fd());
        }
    }
    // SAFETY: Valid connected SOCK_SEQPACKET fd and stack-backed iovec slices.
    let n = unsafe { libc::sendmsg(fd, &msg, libc::MSG_NOSIGNAL) };
    n == (gpulink::REPLY_SIZE + struct_out.len()) as isize
}

/// Writes the client's `native-adreno client N:` summary line when one is due (or at once with `force`).
fn report_stats<B: KgslBackend>(session: &mut NativeAdrenoSession<B>, client_id: u64, force: bool) {
    if let Some(line) = session.take_report(Instant::now(), force) {
        crate::host::say(&format!("native-adreno client {client_id}: {line}"));
    }
}

fn is_wait(rq: &gpulink::Request, client_id: u64, client_key: u64) -> bool {
    rq.op == gpulink::METHOD
        && rq.selector == METHOD_WAIT_FENCE
        && rq.client == client_id
        && rq.key == client_key
        && rq.scalars_in == 0
}

/// Method 6 on a shared session: the KGSL wait runs without its lock.
fn wait_method<B: KgslBackend>(session: &Mutex<NativeAdrenoSession<B>>, struct_in: &[u8]) -> i32 {
    if struct_in.len() != 16 {
        return K_IO_RETURN_BAD_ARGUMENT;
    }
    let req = AbiWaitFence { fence: le_u64(struct_in, 0), timeout_ns: le_u64(struct_in, 8) };
    let result = match NativeAdrenoSession::wait_fence_shared(session, req) {
        Ok(true) => K_IO_RETURN_SUCCESS,
        Ok(false) => K_IO_RETURN_TIMEOUT,
        Err(e) => io_err_to_ioret(&e),
    };
    if result != K_IO_RETURN_SUCCESS {
        note_refusal(format_args!("method {METHOD_WAIT_FENCE} -> {:#x}", result as u32));
    }
    result
}

/// The wait channel (operation 18): Method 6 requests only, until EOF or anything else.
fn serve_waits<B: KgslBackend>(fd: &OwnedFd, session: &Mutex<NativeAdrenoSession<B>>, client_id: u64, client_key: u64) {
    let mut packet = [0u8; gpulink::REQUEST_SIZE + 16];
    loop {
        let n = match recv_fd_msg(fd.as_raw_fd(), &mut packet) {
            Ok((0, _)) | Ok((_, Some(_))) => break,
            Ok((n, None)) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let Some(rq) = gpulink::Request::decode(&packet[..n]) else { break };
        if rq.magic != gpulink::MAGIC
            || !is_wait(&rq, client_id, client_key)
            || gpulink::REQUEST_SIZE + rq.struct_in_size as usize != n
        {
            break;
        }
        let reply =
            gpulink::Reply { result: wait_method(session, &packet[gpulink::REQUEST_SIZE..n]), ..Default::default() };
        if !send_reply(fd.as_raw_fd(), &reply, &[], None) {
            break;
        }
    }
}

/// A wait channel's socket and the thread serving it.
struct WaitChannel {
    fd: Arc<OwnedFd>,
    thread: JoinHandle<()>,
}

impl WaitChannel {
    /// Ends the channel and waits for its thread (a KGSL wait in progress ends within its 2 s cap).
    fn stop(self) {
        // SAFETY: `fd` is open while this Arc holds it; shutdown only ends the thread's receive.
        unsafe { libc::shutdown(self.fd.as_raw_fd(), libc::SHUT_RDWR) };
        let _ = self.thread.join();
    }
}

/// Serve one `SOCK_SEQPACKET` connection until EOF or malformed framing.
pub fn serve_connection<B: KgslBackend + Send + 'static>(
    fd: RawFd,
    session: NativeAdrenoSession<B>,
    client_id: u64,
    client_key: u64,
) {
    let session = Arc::new(Mutex::new(session));
    let lock = || session.lock().unwrap_or_else(PoisonError::into_inner);
    let mut waits: Option<WaitChannel> = None;
    let mut connection = Connection::default();
    let mut packet = vec![0u8; gpulink::REQUEST_SIZE + gpulink::STRUCT_MAX];
    let mut struct_out = Vec::new();
    loop {
        let (n, dmabuf_fd) = match recv_fd_msg(fd, &mut packet) {
            Ok((0, _)) => break,
            Ok(v) => v,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let Some(rq) = gpulink::Request::decode(&packet[..n]) else { break };
        if rq.magic != gpulink::MAGIC
            || rq.scalars_in as usize > gpulink::SCALARS
            || rq.scalars_out as usize > gpulink::SCALARS
            || gpulink::REQUEST_SIZE + rq.struct_in_size as usize != n
        {
            break;
        }
        let struct_in = &packet[gpulink::REQUEST_SIZE..n];
        if rq.op == CLOSE_SESSION
            && connection.opened
            && rq.client == client_id
            && rq.key == client_key
            && rq.selector == 0
            && rq.scalars_in == 0
            && struct_in.is_empty()
            && dmabuf_fd.is_none()
        {
            // KGSL owns imported pages until its contexts have been destroyed. Only then can the guest
            // release its IOSurface references and let its allocator reuse the ranges.
            let result = lock().drain().err().as_ref().map_or(0, io_err_to_ioret);
            if let Some(waits) = waits.take() {
                waits.stop();
            }
            report_stats(&mut lock(), client_id, true);
            drop(session);
            let reply = gpulink::Reply { result, ..Default::default() };
            let _ = send_reply(fd, &reply, &[], None);
            return;
        }
        if rq.op == MAP_MEMORY {
            let mut reply = gpulink::Reply::default();
            let mut backing = None;
            if !connection.opened || rq.client != client_id || rq.key != client_key {
                reply.result = K_IO_RETURN_NOT_OPEN;
            } else if !connection.cpu_tokens.contains(&rq.selector)
                || !struct_in.is_empty()
                || rq.scalars_in != 0
                || dmabuf_fd.is_some()
            {
                reply.result = K_IO_RETURN_BAD_ARGUMENT;
            } else {
                match lock().cpu_backing(u64::from(rq.selector)) {
                    Ok((fd, bytes)) => {
                        reply.map_size = bytes;
                        backing = Some(fd);
                    }
                    Err(e) => reply.result = io_err_to_ioret(&e),
                }
            }
            if !send_reply(fd, &reply, &[], backing.as_ref()) {
                break;
            }
            continue;
        }
        if rq.op == WAIT_CHANNEL {
            let mut reply = gpulink::Reply::default();
            match dmabuf_fd {
                Some(channel)
                    if connection.opened
                        && rq.client == client_id
                        && rq.key == client_key
                        && rq.selector == 0
                        && rq.scalars_in == 0
                        && struct_in.is_empty()
                        && waits.is_none() =>
                {
                    let channel = Arc::new(channel);
                    let (thread_fd, thread_session) = (Arc::clone(&channel), Arc::clone(&session));
                    let spawned = std::thread::Builder::new()
                        .name("native-adreno-waits".into())
                        .spawn(move || serve_waits(&thread_fd, &thread_session, client_id, client_key));
                    match spawned {
                        Ok(thread) => waits = Some(WaitChannel { fd: channel, thread }),
                        Err(_) => reply.result = K_IO_RETURN_ERROR,
                    }
                }
                _ => reply.result = K_IO_RETURN_BAD_ARGUMENT,
            }
            if !send_reply(fd, &reply, &[], None) {
                break;
            }
            continue;
        }
        if connection.opened && is_wait(&rq, client_id, client_key) && dmabuf_fd.is_none() {
            let reply = gpulink::Reply { result: wait_method(&session, struct_in), ..Default::default() };
            if !send_reply(fd, &reply, &[], None) {
                break;
            }
            report_stats(&mut lock(), client_id, false);
            continue;
        }
        let rp = dispatch_request(
            &mut lock(),
            &mut connection,
            client_id,
            client_key,
            &rq,
            struct_in,
            dmabuf_fd.as_ref(),
            &mut struct_out,
        );
        if !send_reply(fd, &rp, &struct_out, None) {
            break;
        }
        report_stats(&mut lock(), client_id, false);
    }
    if let Some(waits) = waits.take() {
        waits.stop();
    }
    report_stats(&mut lock(), client_id, true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_adreno::{
        ABI_VERSION, ENTRY_BYTES, FLEX_HEADER_BYTES, MANIFEST_FLAG_COMPLETE, MANIFEST_FLAG_HAS_MANIFEST,
        PARAMS_HOST_IMPORT, PARAMS_STATUS_PAGE, PARAMS_SUBMIT_MANIFEST_FLEX,
    };
    use crate::native_adreno_backend::BackendStatus;
    use std::os::fd::FromRawFd;

    #[derive(Default)]
    struct MockKgsl {
        next_bo: u64,
        next_q: u64,
        next_fence: u64,
    }

    impl KgslBackend for MockKgsl {
        fn device_info(&self) -> AbiDeviceInfo {
            AbiDeviceInfo {
                chip_id: 0x4305_0a01,
                gmem_bytes: 3 * 1024 * 1024,
                va_start: 0x1_0000_0000,
                va_size: 0x1_0000_0000,
                ..Default::default()
            }
        }

        fn params(&self) -> AbiParams {
            AbiParams {
                abi_version: ABI_VERSION,
                input_bits: 33,
                output_bits: 36,
                flags: PARAMS_HOST_IMPORT | PARAMS_STATUS_PAGE | PARAMS_SUBMIT_MANIFEST_FLEX,
                max_bo_bytes: 256 << 20,
            }
        }

        fn alloc_bo(&mut self, _req: AbiBoAlloc) -> io::Result<u64> {
            self.next_bo += 1;
            Ok(self.next_bo)
        }

        fn import_bo(&mut self, _req: AbiBoImport) -> io::Result<u64> {
            self.next_bo += 1;
            Ok(self.next_bo)
        }

        fn import_dmabuf_fd(&mut self, _fd: RawFd, _req: AbiBoImport) -> io::Result<(u64, u64)> {
            self.next_bo += 1;
            Ok((self.next_bo, 0x1_0002_0000))
        }

        fn map_bo(&mut self, _backend_handle: u64, req: AbiBoMap) -> io::Result<u64> {
            Ok(req.iova)
        }

        fn free_bo(&mut self, _backend_handle: u64) -> io::Result<()> {
            Ok(())
        }

        fn cpu_backing(&self, _backend_handle: u64) -> io::Result<(OwnedFd, u64)> {
            Ok((std::fs::File::open("/dev/zero")?.into(), 16384))
        }

        fn create_queue(&mut self) -> io::Result<u64> {
            self.next_q += 1;
            Ok(self.next_q)
        }

        fn close_queue(&mut self, _backend_queue: u64) -> io::Result<()> {
            Ok(())
        }

        fn submit_ibs(
            &mut self,
            _backend_queue: u64,
            _ibs: &[crate::native_adreno::Ib],
            _wait: u64,
        ) -> io::Result<u64> {
            self.next_fence += 1;
            Ok(self.next_fence)
        }

        fn wait_fence(&mut self, _fence: u64, _timeout_ns: u64) -> io::Result<bool> {
            Ok(true)
        }

        fn timestamp(&self) -> io::Result<u64> {
            Ok(42_000)
        }

        fn status(&self) -> BackendStatus {
            BackendStatus::default()
        }
    }

    #[test]
    fn dispatches_open_import_fd_and_method_21() {
        let mut session = NativeAdrenoSession::new(MockKgsl::default(), 9);
        let mut connection = Connection::default();
        let mut out = Vec::new();

        // METHOD before OPEN fails with NOT_OPEN.
        let q_req = gpulink::Request {
            magic: gpulink::MAGIC,
            op: gpulink::METHOD,
            selector: METHOD_QUERY,
            client: 1,
            key: 7,
            struct_out_max: 24,
            ..Default::default()
        };
        let rp = dispatch_request(&mut session, &mut connection, 1, 7, &q_req, &[], None, &mut out);
        assert_eq!(rp.result, K_IO_RETURN_NOT_OPEN);

        // OPEN succeeds.
        let open_req = gpulink::Request { magic: gpulink::MAGIC, op: gpulink::OPEN, ..Default::default() };
        let rp = dispatch_request(&mut session, &mut connection, 1, 7, &open_req, &[], None, &mut out);
        assert_eq!((rp.result, rp.client, rp.key), (K_IO_RETURN_SUCCESS, 1, 7));

        // QUERY returns 24-byte AbiParams.
        let rp = dispatch_request(&mut session, &mut connection, 1, 7, &q_req, &[], None, &mut out);
        assert_eq!(rp.result, K_IO_RETURN_SUCCESS);
        assert_eq!(out.len(), 24);
        assert_eq!(le_u32(&out, 0), ABI_VERSION);

        // BO_IMPORT with an SCM_RIGHTS fd returns an ABI buffer handle.
        let mut pipe_fds = [-1 as RawFd; 2];
        assert_eq!(unsafe { libc::pipe(pipe_fds.as_mut_ptr()) }, 0);
        let (r_fd, w_fd) = unsafe { (OwnedFd::from_raw_fd(pipe_fds[0]), OwnedFd::from_raw_fd(pipe_fds[1])) };
        drop(w_fd);
        let mut import_in = [0u8; 16];
        import_in[8..16].copy_from_slice(&8192u64.to_le_bytes());
        let imp_req = gpulink::Request {
            magic: gpulink::MAGIC,
            op: gpulink::METHOD,
            selector: METHOD_BO_IMPORT,
            client: 1,
            key: 7,
            struct_in_size: 16,
            struct_out_max: 8,
            ..Default::default()
        };
        let rp = dispatch_request(&mut session, &mut connection, 1, 7, &imp_req, &import_in, Some(&r_fd), &mut out);
        assert_eq!(rp.result, K_IO_RETURN_SUCCESS);
        let handle = le_u64(&out, 0);

        // METHOD_SUBMIT_MANIFEST_FLEX submits and returns fence 1.
        let mut m21 = vec![0u8; FLEX_HEADER_BYTES + ENTRY_BYTES];
        m21[0..4].copy_from_slice(&1u32.to_le_bytes());
        m21[8..12].copy_from_slice(&(MANIFEST_FLAG_HAS_MANIFEST | MANIFEST_FLAG_COMPLETE).to_le_bytes());
        m21[48..56].copy_from_slice(&handle.to_le_bytes());
        m21[56..64].copy_from_slice(&0x1_0002_0000u64.to_le_bytes());
        m21[64..72].copy_from_slice(&64u64.to_le_bytes());
        let sub_req = gpulink::Request {
            magic: gpulink::MAGIC,
            op: gpulink::METHOD,
            selector: METHOD_SUBMIT_MANIFEST_FLEX,
            client: 1,
            key: 7,
            struct_out_max: 8,
            struct_in_size: m21.len() as u32,
            ..Default::default()
        };
        let rp = dispatch_request(&mut session, &mut connection, 1, 7, &sub_req, &m21, None, &mut out);
        assert_eq!(rp.result, K_IO_RETURN_SUCCESS);
        assert_eq!(le_u64(&out, 0), 1);
    }

    #[test]
    fn answers_priority_and_notes_and_leaves_19_and_20_to_the_fallback() {
        let mut session = NativeAdrenoSession::new(MockKgsl::default(), 9);
        let mut connection = Connection::default();
        let mut out = Vec::new();
        let open_req = gpulink::Request { magic: gpulink::MAGIC, op: gpulink::OPEN, ..Default::default() };
        let rp = dispatch_request(&mut session, &mut connection, 1, 7, &open_req, &[], None, &mut out);
        assert_eq!(rp.result, K_IO_RETURN_SUCCESS);
        fn call(
            selector: u32,
            input: &[u8],
            session: &mut NativeAdrenoSession<MockKgsl>,
            connection: &mut Connection,
        ) -> i32 {
            let rq = gpulink::Request {
                magic: gpulink::MAGIC,
                op: gpulink::METHOD,
                selector,
                client: 1,
                key: 7,
                struct_in_size: input.len() as u32,
                ..Default::default()
            };
            let mut out = Vec::new();
            dispatch_request(session, connection, 1, 7, &rq, input, None, &mut out).result
        }

        let mut prio = [0u8; 8];
        prio[0..4].copy_from_slice(&1u32.to_le_bytes());
        prio[4..8].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(call(METHOD_SET_PRIORITY, &prio, &mut session, &mut connection), K_IO_RETURN_SUCCESS);
        assert_eq!(connection.priority, Some((1, 2)));
        prio[0..4].copy_from_slice(&16u32.to_le_bytes());
        assert_eq!(call(METHOD_SET_PRIORITY, &prio, &mut session, &mut connection), K_IO_RETURN_BAD_ARGUMENT);
        assert_eq!(call(METHOD_SET_PRIORITY, &prio[..4], &mut session, &mut connection), K_IO_RETURN_BAD_ARGUMENT);

        let mut note = [0u8; NOTE_BYTES];
        note[4..8].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(call(METHOD_NOTE, &note, &mut session, &mut connection), K_IO_RETURN_SUCCESS);
        note[4..8].copy_from_slice(&31u32.to_le_bytes());
        assert_eq!(call(METHOD_NOTE, &note, &mut session, &mut connection), K_IO_RETURN_BAD_ARGUMENT);
        assert_eq!(connection.notes, 1);

        // NativeMetal V2 falls back from 19 to 5 on exactly this reply.
        assert_eq!(call(19, &[0u8; 8], &mut session, &mut connection), K_IO_RETURN_UNSUPPORTED);
        assert_eq!(call(20, &[0u8; 8], &mut session, &mut connection), K_IO_RETURN_UNSUPPORTED);
        // The panel copy: 24 bytes in; with no panel ring in a host test it is unsupported, so iKernel shows the
        // frame the old way.
        assert_eq!(call(METHOD_PANEL_COPY, &[0u8; 16], &mut session, &mut connection), K_IO_RETURN_BAD_ARGUMENT);
        let rq = gpulink::Request {
            magic: gpulink::MAGIC,
            op: gpulink::METHOD,
            selector: METHOD_PANEL_COPY,
            client: 1,
            key: 7,
            struct_in_size: 24,
            struct_out_max: 8,
            ..Default::default()
        };
        let rp = dispatch_request(&mut session, &mut connection, 1, 7, &rq, &[0u8; 24], None, &mut out);
        assert_eq!(rp.result, K_IO_RETURN_UNSUPPORTED);
    }

    #[test]
    fn cpu_map_lease_before_the_gpu_map_transfers_backing_and_blocks_free() {
        let mut session = NativeAdrenoSession::new(MockKgsl::default(), 9);
        // UniXNU's driver takes the CPU view first (BO_ALLOC, BO_CPU_MAP, map memory) and calls BO_MAP last.
        let handle = session.bo_alloc(AbiBoAlloc { bytes: 16384, align_log2: 14, contiguous: 0 }).unwrap();
        let mut sockets = [-1; 2];
        // SAFETY: The array provides two writable fd slots.
        assert_eq!(unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET, 0, sockets.as_mut_ptr()) }, 0);
        // SAFETY: Each fd is newly owned by a single OwnedFd.
        let [client, server] = sockets.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) });
        let client_fd = client.as_raw_fd();
        std::thread::scope(|scope| {
            scope.spawn(move || serve_connection(server.as_raw_fd(), session, 1, 7));
            let call = |op, selector, payload: &[u8], out_max| {
                let req = gpulink::Request {
                    magic: gpulink::MAGIC,
                    op,
                    selector,
                    client: 1,
                    key: 7,
                    struct_out_max: out_max,
                    struct_in_size: payload.len() as u32,
                    ..Default::default()
                };
                let bytes = [req.encode().as_slice(), payload].concat();
                // SAFETY: The socket is live and bytes is readable for the specified length.
                assert_eq!(
                    unsafe { libc::send(client_fd, bytes.as_ptr().cast(), bytes.len(), 0) },
                    bytes.len() as isize
                );
                let mut data = [0; gpulink::REPLY_SIZE + 16];
                let (n, fd) = recv_fd_msg(client_fd, &mut data).unwrap();
                let reply = gpulink::Reply::decode(&data[..n]).unwrap();
                (reply, data[gpulink::REPLY_SIZE..n].to_vec(), fd)
            };
            assert_eq!(call(gpulink::OPEN, 0, &[], 0).0.result, 0);
            let (lease, body, _) = call(gpulink::METHOD, METHOD_BO_CPU_MAP, &handle.to_le_bytes(), 16);
            assert_eq!(lease.result, 0);
            let token = le_u32(&body, 0);
            let (mapping, _, fd) = call(MAP_MEMORY, token, &[], 0);
            assert_eq!((mapping.result, mapping.map_offset, mapping.map_size), (0, 0, 16384));
            assert!(fd.is_some());
            let mut map = [0; 32];
            map[..8].copy_from_slice(&handle.to_le_bytes());
            map[8..16].copy_from_slice(&0x1_0000_0000u64.to_le_bytes());
            map[16..20].copy_from_slice(&3u32.to_le_bytes());
            map[24..28].copy_from_slice(&2u32.to_le_bytes());
            let (mapped, iova, _) = call(gpulink::METHOD, METHOD_BO_MAP, &map, 8);
            assert_eq!((mapped.result, le_u64(&iova, 0)), (0, 0x1_0000_0000));
            let mut metadata = [0; 80];
            metadata[..8].copy_from_slice(&handle.to_le_bytes());
            metadata[8..12].copy_from_slice(&4u32.to_le_bytes());
            metadata[16..20].copy_from_slice(b"test");
            assert_eq!(call(gpulink::METHOD, METHOD_SET_METADATA, &metadata, 0).0.result, 0);
            assert_eq!(call(gpulink::METHOD, METHOD_GET_METADATA, &metadata, 80).0.result, K_IO_RETURN_SUCCESS);
            metadata[16..20].copy_from_slice(b"UBWC");
            assert_eq!(call(gpulink::METHOD, METHOD_SET_METADATA, &metadata, 0).0.result, K_IO_RETURN_UNSUPPORTED);
            assert_eq!(call(gpulink::METHOD, METHOD_BO_FREE, &handle.to_le_bytes(), 0).0.result, K_IO_RETURN_BUSY);
            let mut release = [0; 16];
            release[..8].copy_from_slice(&handle.to_le_bytes());
            release[8..12].copy_from_slice(&token.to_le_bytes());
            assert_eq!(call(gpulink::METHOD, METHOD_BO_CPU_UNMAP, &release, 0).0.result, 0);
            assert_eq!(call(MAP_MEMORY, token, &[], 0).0.result, K_IO_RETURN_BAD_ARGUMENT);
            assert_eq!(call(gpulink::METHOD, METHOD_BO_FREE, &handle.to_le_bytes(), 0).0.result, 0);
            assert_eq!(call(CLOSE_SESSION, 0, &[], 0).0.result, K_IO_RETURN_SUCCESS);
            drop(client);
        });
    }
}
