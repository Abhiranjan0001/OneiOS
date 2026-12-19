// SPDX-License-Identifier: GPL-3.0-or-later

//! Opt-in `gpulink` (`SOCK_SEQPACKET`) dispatcher for [`NativeAdrenoSession`].
//!
//! Routes `gpulink::OPEN` and `gpulink::METHOD` (selectors `1..=21` from `NativeAdrenoABI.h`)
//! directly into a [`NativeAdrenoSession`], including optional `SCM_RIGHTS` `dma-buf` fds on
//! `METHOD_BO_IMPORT` via [`recv_fd_msg`](crate::native_adreno_kgsl::recv_fd_msg).
//! Kept completely separate from the default `reims-vgpu` `--gpu` host path.

use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};

use crate::gpulink;
use crate::native_adreno::{
    AbiBoAlloc, AbiBoImport, AbiBoMap, AbiDeviceInfo, AbiParams, AbiWaitFence, SharedStatus, METHOD_BO_ALLOC,
    METHOD_BO_FREE, METHOD_BO_IMPORT, METHOD_BO_MAP, METHOD_CLOSE_QUEUE, METHOD_CREATE_QUEUE, METHOD_GET_DEVICE_INFO,
    METHOD_GET_STATUS, METHOD_GET_TIMESTAMP, METHOD_QUERY, METHOD_SUBMIT, METHOD_SUBMIT_MANIFEST_FLEX,
    METHOD_WAIT_FENCE,
};
use crate::native_adreno_backend::{KgslBackend, NativeAdrenoSession};
use crate::native_adreno_kgsl::recv_fd_msg;

const K_IO_RETURN_SUCCESS: i32 = 0;
const K_IO_RETURN_ERROR: i32 = 0xe000_02bc_u32 as i32;
const K_IO_RETURN_BAD_ARGUMENT: i32 = 0xe000_02c2_u32 as i32;
const K_IO_RETURN_UNSUPPORTED: i32 = 0xe000_02c7_u32 as i32;
const K_IO_RETURN_NOT_OPEN: i32 = 0xe000_02cd_u32 as i32;
const K_IO_RETURN_NOT_FOUND: i32 = 0xe000_02f0_u32 as i32;

fn le_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

fn le_u64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

fn io_err_to_ioret(err: &io::Error) -> i32 {
    match err.kind() {
        io::ErrorKind::InvalidInput => K_IO_RETURN_BAD_ARGUMENT,
        io::ErrorKind::NotFound => K_IO_RETURN_NOT_FOUND,
        io::ErrorKind::Unsupported => K_IO_RETURN_UNSUPPORTED,
        _ => K_IO_RETURN_ERROR,
    }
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

fn encode_shared_status(s: &SharedStatus) -> [u8; 64] {
    let mut b = [0u8; 64];
    b[0..4].copy_from_slice(&s.magic.to_le_bytes());
    b[4..8].copy_from_slice(&s.version.to_le_bytes());
    b[8..12].copy_from_slice(&s.seq.to_le_bytes());
    b[12..16].copy_from_slice(&s.flags.to_le_bytes());
    b[16..20].copy_from_slice(&s.submitted.to_le_bytes());
    b[20..24].copy_from_slice(&s.global_retired.to_le_bytes());
    b[24..28].copy_from_slice(&s.ring_retired[0].to_le_bytes());
    b[28..32].copy_from_slice(&s.ring_retired[1].to_le_bytes());
    b[32..36].copy_from_slice(&s.fault_epoch.to_le_bytes());
    b[36..40].copy_from_slice(&s.suspends.to_le_bytes());
    b[40..44].copy_from_slice(&s.recovery_epoch.to_le_bytes());
    for (i, v) in s.reserved.iter().enumerate() {
        b[44 + i * 4..48 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// Dispatch one `gpulink::Request` (+ optional `SCM_RIGHTS` fd) into a [`NativeAdrenoSession`].
#[allow(clippy::too_many_arguments)]
pub fn dispatch_request<B: KgslBackend>(
    session: &mut NativeAdrenoSession<B>,
    opened: &mut bool,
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
            if *opened {
                rp.result = K_IO_RETURN_BAD_ARGUMENT;
            } else {
                *opened = true;
                rp.client = client_id;
                rp.key = client_key;
            }
        }
        gpulink::METHOD => {
            if !*opened {
                rp.result = K_IO_RETURN_NOT_OPEN;
            } else {
                rp.result = dispatch_method(session, rq, struct_in, dmabuf_fd, &mut rp, struct_out);
            }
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
    rq: &gpulink::Request,
    struct_in: &[u8],
    dmabuf_fd: Option<&OwnedFd>,
    rp: &mut gpulink::Reply,
    struct_out: &mut Vec<u8>,
) -> i32 {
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
        METHOD_GET_STATUS => {
            let st = session.shared_status();
            struct_out.extend_from_slice(&encode_shared_status(&st));
            K_IO_RETURN_SUCCESS
        }
        METHOD_GET_TIMESTAMP => match session.timestamp() {
            Ok(ts) => {
                rp.scalars_out = 1;
                rp.out[0] = ts;
                K_IO_RETURN_SUCCESS
            }
            Err(e) => io_err_to_ioret(&e),
        },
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
                    rp.scalars_out = 1;
                    rp.out[0] = handle;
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
                    Ok((handle, gpuaddr)) => {
                        rp.scalars_out = 2;
                        rp.out[0] = handle;
                        rp.out[1] = gpuaddr;
                        K_IO_RETURN_SUCCESS
                    }
                    Err(e) => io_err_to_ioret(&e),
                }
            } else {
                match session.bo_import(req) {
                    Ok(handle) => {
                        rp.scalars_out = 1;
                        rp.out[0] = handle;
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
                    rp.scalars_out = 1;
                    rp.out[0] = iova;
                    K_IO_RETURN_SUCCESS
                }
                Err(e) => io_err_to_ioret(&e),
            }
        }
        METHOD_BO_FREE => {
            if rq.scalars_in < 1 {
                return K_IO_RETURN_BAD_ARGUMENT;
            }
            match session.bo_free(rq.input[0]) {
                Ok(()) => K_IO_RETURN_SUCCESS,
                Err(e) => io_err_to_ioret(&e),
            }
        }
        METHOD_CREATE_QUEUE => match session.create_queue() {
            Ok(q) => {
                rp.scalars_out = 1;
                rp.out[0] = q;
                K_IO_RETURN_SUCCESS
            }
            Err(e) => io_err_to_ioret(&e),
        },
        METHOD_CLOSE_QUEUE => {
            if rq.scalars_in < 1 {
                return K_IO_RETURN_BAD_ARGUMENT;
            }
            match session.close_queue(rq.input[0]) {
                Ok(()) => K_IO_RETURN_SUCCESS,
                Err(e) => io_err_to_ioret(&e),
            }
        }
        METHOD_SUBMIT => match session.submit_method_5(struct_in) {
            Ok(fence) => {
                rp.scalars_out = 1;
                rp.out[0] = fence;
                K_IO_RETURN_SUCCESS
            }
            Err(e) => io_err_to_ioret(&e),
        },
        METHOD_SUBMIT_MANIFEST_FLEX => match session.submit_method_21(struct_in) {
            Ok(fence) => {
                rp.scalars_out = 1;
                rp.out[0] = fence;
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
                Ok(done) => {
                    rp.scalars_out = 1;
                    rp.out[0] = u64::from(done);
                    K_IO_RETURN_SUCCESS
                }
                Err(e) => io_err_to_ioret(&e),
            }
        }
        _ => K_IO_RETURN_UNSUPPORTED,
    }
}

fn send_reply(fd: RawFd, rp: &gpulink::Reply, struct_out: &[u8]) -> bool {
    let header = rp.encode();
    let iov = [
        libc::iovec { iov_base: header.as_ptr() as *mut _, iov_len: header.len() },
        libc::iovec { iov_base: struct_out.as_ptr() as *mut _, iov_len: struct_out.len() },
    ];
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = iov.as_ptr() as *mut _;
    msg.msg_iovlen = if struct_out.is_empty() { 1 } else { 2 };
    // SAFETY: Valid connected SOCK_SEQPACKET fd and stack-backed iovec slices.
    let n = unsafe { libc::sendmsg(fd, &msg, libc::MSG_NOSIGNAL) };
    n == (gpulink::REPLY_SIZE + struct_out.len()) as isize
}

/// Serve one `SOCK_SEQPACKET` connection until EOF or malformed framing.
pub fn serve_connection<B: KgslBackend>(
    fd: RawFd,
    session: &mut NativeAdrenoSession<B>,
    client_id: u64,
    client_key: u64,
) {
    let mut opened = false;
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
        let rp = dispatch_request(
            session,
            &mut opened,
            client_id,
            client_key,
            &rq,
            struct_in,
            dmabuf_fd.as_ref(),
            &mut struct_out,
        );
        if !send_reply(fd, &rp, &struct_out) {
            break;
        }
    }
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
        let mut opened = false;
        let mut out = Vec::new();

        // METHOD before OPEN fails with NOT_OPEN.
        let q_req = gpulink::Request {
            magic: gpulink::MAGIC,
            op: gpulink::METHOD,
            selector: METHOD_QUERY,
            ..Default::default()
        };
        let rp = dispatch_request(&mut session, &mut opened, 1, 7, &q_req, &[], None, &mut out);
        assert_eq!(rp.result, K_IO_RETURN_NOT_OPEN);

        // OPEN succeeds.
        let open_req = gpulink::Request { magic: gpulink::MAGIC, op: gpulink::OPEN, ..Default::default() };
        let rp = dispatch_request(&mut session, &mut opened, 1, 7, &open_req, &[], None, &mut out);
        assert_eq!((rp.result, rp.client, rp.key), (K_IO_RETURN_SUCCESS, 1, 7));

        // QUERY returns 24-byte AbiParams.
        let rp = dispatch_request(&mut session, &mut opened, 1, 7, &q_req, &[], None, &mut out);
        assert_eq!(rp.result, K_IO_RETURN_SUCCESS);
        assert_eq!(out.len(), 24);
        assert_eq!(le_u32(&out, 0), ABI_VERSION);

        // BO_IMPORT with an SCM_RIGHTS fd returns (handle, gpuaddr).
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
            struct_in_size: 16,
            ..Default::default()
        };
        let rp = dispatch_request(&mut session, &mut opened, 1, 7, &imp_req, &import_in, Some(&r_fd), &mut out);
        assert_eq!((rp.result, rp.scalars_out, rp.out[1]), (K_IO_RETURN_SUCCESS, 2, 0x1_0002_0000));
        let handle = rp.out[0];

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
            struct_in_size: m21.len() as u32,
            ..Default::default()
        };
        let rp = dispatch_request(&mut session, &mut opened, 1, 7, &sub_req, &m21, None, &mut out);
        assert_eq!((rp.result, rp.scalars_out, rp.out[0]), (K_IO_RETURN_SUCCESS, 1, 1));
    }
}
