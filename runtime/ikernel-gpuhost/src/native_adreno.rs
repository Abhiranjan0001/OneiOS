// SPDX-License-Identifier: GPL-3.0-or-later

//! NativeAdreno ABI v2 decoder and validator, from UniXNU/Adreno740
//! `0bd6c5e4528833401bd635224862c3f111587866` (`NativeAdrenoABI.h`).
//!
//! Covers the Method 5 (`Submit` / `SubmitScoped`) and Method 21 (`SubmitManifestFlex`)
//! submission records along with the ABI v2 control record sizes (`BoAlloc`, `BoMap`,
//! `BoImport`, `WaitFence`, `DeviceInfo`, `SharedStatus`). Decoding only validates wire
//! framing and local invariants; the host KGSL backend must still verify queue/fence
//! ownership, live BO ranges, and GPU access permissions before submission.

use std::io::{self, Read};

pub const ABI_VERSION: u32 = 2;

pub const METHOD_QUERY: u32 = 1;
pub const METHOD_BO_ALLOC: u32 = 2;
pub const METHOD_BO_MAP: u32 = 3;
pub const METHOD_BO_FREE: u32 = 4;
pub const METHOD_SUBMIT: u32 = 5;
pub const METHOD_WAIT_FENCE: u32 = 6;
pub const METHOD_GET_TIMESTAMP: u32 = 7;
pub const METHOD_GET_STATUS: u32 = 8;
pub const METHOD_SET_METADATA: u32 = 9;
pub const METHOD_GET_METADATA: u32 = 10;
pub const METHOD_CREATE_QUEUE: u32 = 11;
pub const METHOD_CLOSE_QUEUE: u32 = 12;
pub const METHOD_BO_CPU_MAP: u32 = 13;
pub const METHOD_BO_CPU_UNMAP: u32 = 14;
pub const METHOD_GET_DEVICE_INFO: u32 = 15;
pub const METHOD_BO_IMPORT: u32 = 16;
pub const METHOD_SET_PRIORITY: u32 = 17;
pub const METHOD_NOTE: u32 = 18;
pub const METHOD_SUBMIT_MANIFEST: u32 = 19;
pub const METHOD_GET_SURFACE_GEN: u32 = 20;
pub const METHOD_SUBMIT_MANIFEST_FLEX: u32 = 21;
/// Host-only (iKernel at a swap, never a client): the quarter-turn copy of a display framebuffer to the panel on
/// the frame's own KGSL context (panel_copy.rs). In: framebuffer handle, its last write fence, swap time (ns),
/// 24 bytes; out: the copy's fence, 8 bytes.
pub const METHOD_PANEL_COPY: u32 = 22;

pub const MAX_SUBMIT_BUFFERS: u32 = 128;
pub const MAX_SCOPED_BUFFERS: u32 = 160;
pub const MAX_MANIFEST_ACCESSES: u32 = 40;
pub const MAX_MANIFEST_LEGACY_ACCESSES: u32 = 60;
pub const MAX_FLEX_BUFFERS: u32 = 32;
pub const MAX_FLEX_ACCESSES: u32 = 160;
pub const MAX_FLEX_ENTRIES: u32 = 168;
pub const MAX_FLEX_WIRE_BYTES: usize = 4080;

pub const SUBMIT_HEADER_BYTES: usize = 32;
pub const FLEX_HEADER_BYTES: usize = 48;
pub const ENTRY_BYTES: usize = 24;
pub const SUBMIT_BYTES: usize = SUBMIT_HEADER_BYTES + MAX_SUBMIT_BUFFERS as usize * ENTRY_BYTES;
pub const SUBMIT_SCOPED_BYTES: usize = SUBMIT_HEADER_BYTES + MAX_SCOPED_BUFFERS as usize * ENTRY_BYTES;

pub const SCOPED_IMPORTS_FLAG: u32 = 0x8000_0000;
pub const SCOPED_IMPORT_MASK: u32 = 0x0000_ffff;
pub const SCOPED_IMPORT_READ: u64 = 1;
pub const SCOPED_IMPORT_SCANOUT_WRITE: u64 = 2;
pub const SCOPED_IMPORT_READ_WRITE: u64 = 3;

pub const MANIFEST_FLAG_HAS_MANIFEST: u32 = 1 << 0;
pub const MANIFEST_FLAG_COMPLETE: u32 = 1 << 1;
pub const MANIFEST_FLAG_HAS_CPU_TAGS: u32 = 1 << 2;
pub const MANIFEST_FLAG_KNOWN_MASK: u32 = 0x0000_ff07;

pub const ACCESS_FLAG_READ: u32 = 1 << 30;
pub const ACCESS_FLAG_WRITE: u32 = 1 << 31;
pub const ACCESS_PAGE_COUNT_MASK: u32 = 0x3fff_ffff;
pub const PAGE_BYTES: u64 = 4096;
/// `CP_INDIRECT_BUFFER` encodes a 20-bit dword count.
pub const MAX_IB_BYTES: u64 = 0x000f_ffff * 4;

pub const STATUS_PAGE_TYPE: u32 = 0x5354_4154; // 'STAT'
pub const STATUS_PAGE_MAGIC: u32 = 0x4144_5253; // 'ADRS'
pub const STATUS_PAGE_VERSION: u32 = 1;
pub const STATUS_IRQ_RETIRE: u32 = 1 << 0;
pub const STATUS_POISONED: u32 = 1 << 1;
pub const STATUS_PREEMPTION: u32 = 1 << 2;

pub const PARAMS_HOST_IMPORT: u32 = 1;
pub const PARAMS_OWNED_COHERENT: u32 = 2;
pub const PARAMS_MEMORY_PRESSURE: u32 = 4;
pub const PARAMS_SUBMIT_MANIFEST: u32 = 8;
pub const PARAMS_SUBMIT_MANIFEST_SEED: u32 = 16;
pub const PARAMS_STATUS_PAGE: u32 = 32;
pub const PARAMS_SUBMIT_MANIFEST_FLEX: u32 = 64;
pub const PARAMS_IMPORT_RW_COHERENT: u32 = 128;
pub const PARAMS_IMPORT_UNCACHED_PROBE: u32 = 256;

pub const MAP_FLAG_REQUIRE_UNCACHED: u32 = 1;
pub const DEVICE_CLIENT_IOVA: u32 = 1;
pub const DEVICE_CACHED_COHERENT: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AbiParams {
    pub abi_version: u32,
    pub input_bits: u32,
    pub output_bits: u32,
    pub flags: u32,
    pub max_bo_bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AbiBoAlloc {
    pub bytes: u64,
    pub align_log2: u32,
    pub contiguous: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AbiBoImport {
    pub address: u64,
    pub bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AbiBoMap {
    pub handle: u64,
    pub iova: u64,
    pub permissions: u32,
    pub writeback: u32,
    pub shareability: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AbiWaitFence {
    pub fence: u64,
    pub timeout_ns: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AbiDeviceInfo {
    pub chip_id: u32,
    pub gmem_bytes: u32,
    pub gmem_base: u64,
    pub uche_trap_base: u64,
    pub va_start: u64,
    pub va_size: u64,
    pub highest_bank_bit: u32,
    pub ubwc_swizzle: u32,
    pub macrotile_mode: u32,
    pub ubwc_version: u32,
    pub flags: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SharedStatus {
    pub magic: u32,
    pub version: u32,
    pub seq: u32,
    pub flags: u32,
    pub submitted: u32,
    pub global_retired: u32,
    pub ring_retired: [u32; 2],
    pub fault_epoch: u32,
    pub suspends: u32,
    pub recovery_epoch: u32,
    pub reserved: [u32; 5],
}

// Match every static_assert in UniXNU/Adreno740 NativeAdrenoABI.h.
const _: () = {
    assert!(core::mem::size_of::<AbiParams>() == 24);
    assert!(core::mem::size_of::<AbiBoAlloc>() == 16);
    assert!(core::mem::size_of::<AbiBoImport>() == 16);
    assert!(core::mem::size_of::<AbiBoMap>() == 32);
    assert!(core::mem::size_of::<AbiWaitFence>() == 16);
    assert!(core::mem::size_of::<AbiDeviceInfo>() == 64);
    assert!(core::mem::size_of::<SharedStatus>() == 64);
    assert!(FLEX_HEADER_BYTES + ENTRY_BYTES * MAX_FLEX_ENTRIES as usize == MAX_FLEX_WIRE_BYTES);
    assert!(MAX_FLEX_WIRE_BYTES + 8 <= 4096);
    assert!(SUBMIT_BYTES == 3104);
    assert!(SUBMIT_SCOPED_BYTES == 3872);
    assert!(SUBMIT_SCOPED_BYTES + 8 <= 4096);
};

#[derive(Debug, PartialEq, Eq)]
pub struct ManifestShape {
    pub buffers: u32,
    pub accesses: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ib {
    pub handle: u64,
    pub iova: u64,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScopedImport {
    pub handle: u64,
    pub iova: u64,
    pub mode: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    pub handle: u64,
    pub offset: u64,
    pub bytes: u64,
    pub read: bool,
    pub write: bool,
    pub cpu_tag: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Submit {
    pub queue: u64,
    pub wait_fence: u64,
    pub wait_timeout_ns: u64,
    pub buffers: Vec<Ib>,
    pub scoped_imports: bool,
    pub scoped: Vec<ScopedImport>,
    pub manifest_flags: u32,
    pub manifest_seq: u64,
    pub accesses: Vec<Access>,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn u32_le(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
}

fn u64_le(bytes: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap())
}

fn parse_ib(entry: &[u8]) -> io::Result<Ib> {
    let handle = u64_le(entry, 0);
    let iova = u64_le(entry, 8);
    let bytes = u64_le(entry, 16);
    if handle == 0 || bytes == 0 || bytes > MAX_IB_BYTES || bytes & 3 != 0 {
        return Err(invalid("invalid indirect buffer record"));
    }
    Ok(Ib { handle, iova, bytes })
}

fn parse_scoped(entry: &[u8]) -> io::Result<ScopedImport> {
    let handle = u64_le(entry, 0);
    let iova = u64_le(entry, 8);
    let mode = u64_le(entry, 16);
    if handle == 0 || !matches!(mode, SCOPED_IMPORT_READ | SCOPED_IMPORT_SCANOUT_WRITE | SCOPED_IMPORT_READ_WRITE) {
        return Err(invalid("invalid scoped host import record"));
    }
    Ok(ScopedImport { handle, iova, mode })
}

fn parse_access(entry: &[u8], has_cpu_tags: bool) -> io::Result<Access> {
    let handle = u64_le(entry, 0);
    let offset_pages = u32_le(entry, 8);
    let pages_and_flags = u32_le(entry, 12);
    let cpu_tag = u64_le(entry, 16);
    let page_count = pages_and_flags & ACCESS_PAGE_COUNT_MASK;
    let read = pages_and_flags & ACCESS_FLAG_READ != 0;
    let write = pages_and_flags & ACCESS_FLAG_WRITE != 0;
    if handle == 0 || page_count == 0 || (!read && !write) {
        return Err(invalid("invalid manifest access record"));
    }
    if !has_cpu_tags && cpu_tag != 0 {
        return Err(invalid("unexpected nonzero cpu_tag without HAS_CPU_TAGS"));
    }
    let offset = u64::from(offset_pages) * PAGE_BYTES;
    let bytes = u64::from(page_count) * PAGE_BYTES;
    Ok(Access { handle, offset, bytes, read, write, cpu_tag })
}

/// Decode a Method 21 (`NativeAdrenoAbiSubmitManifestFlex`) request body after the IOKit envelope.
pub fn decode_manifest_flex(input: impl Read) -> io::Result<Submit> {
    let mut body = Vec::new();
    input.take(MAX_FLEX_WIRE_BYTES as u64 + 1).read_to_end(&mut body)?;
    let header = body.get(..FLEX_HEADER_BYTES).ok_or_else(|| invalid("truncated manifest header"))?;
    let buffer_count = u32_le(header, 0);
    let access_count = u32_le(header, 4);
    let manifest_flags = u32_le(header, 8);
    let reserved = u32_le(header, 12);
    if !(1..=MAX_FLEX_BUFFERS).contains(&buffer_count)
        || access_count > MAX_FLEX_ACCESSES
        || buffer_count + access_count > MAX_FLEX_ENTRIES
        || manifest_flags & !MANIFEST_FLAG_KNOWN_MASK != 0
        || reserved != 0
    {
        return Err(invalid("invalid manifest counts, flags or reserved field"));
    }
    if body.len() != FLEX_HEADER_BYTES + (buffer_count + access_count) as usize * ENTRY_BYTES {
        return Err(invalid("manifest length does not match its counts"));
    }
    let queue = u64_le(header, 16);
    let wait_fence = u64_le(header, 24);
    let wait_timeout_ns = u64_le(header, 32);
    let manifest_seq = u64_le(header, 40);
    let has_cpu_tags = manifest_flags & MANIFEST_FLAG_HAS_CPU_TAGS != 0;

    let mut off = FLEX_HEADER_BYTES;
    let mut buffers = Vec::with_capacity(buffer_count as usize);
    for _ in 0..buffer_count {
        buffers.push(parse_ib(&body[off..off + ENTRY_BYTES])?);
        off += ENTRY_BYTES;
    }
    let mut accesses = Vec::with_capacity(access_count as usize);
    for _ in 0..access_count {
        accesses.push(parse_access(&body[off..off + ENTRY_BYTES], has_cpu_tags)?);
        off += ENTRY_BYTES;
    }
    Ok(Submit {
        queue,
        wait_fence,
        wait_timeout_ns,
        buffers,
        scoped_imports: false,
        scoped: Vec::new(),
        manifest_flags,
        manifest_seq,
        accesses,
    })
}

/// Decode a Method 5 (`NativeAdrenoAbiSubmit` or `NativeAdrenoAbiSubmitScoped`) request body.
pub fn decode_submit(input: impl Read) -> io::Result<Submit> {
    let mut body = Vec::new();
    input.take(SUBMIT_SCOPED_BYTES as u64 + 1).read_to_end(&mut body)?;
    if body.len() != SUBMIT_BYTES && body.len() != SUBMIT_SCOPED_BYTES {
        return Err(invalid("unexpected submit record size"));
    }
    let max_entries = ((body.len() - SUBMIT_HEADER_BYTES) / ENTRY_BYTES) as u32;
    let buffer_count = u32_le(&body, 0);
    let reserved = u32_le(&body, 4);
    let (scoped_imports, import_count) = if reserved == 0 {
        (false, 0)
    } else if reserved & SCOPED_IMPORTS_FLAG != 0 && reserved & !(SCOPED_IMPORTS_FLAG | SCOPED_IMPORT_MASK) == 0 {
        (true, reserved & SCOPED_IMPORT_MASK)
    } else {
        return Err(invalid("invalid submit reserved field"));
    };
    if buffer_count == 0 || buffer_count.saturating_add(import_count) > max_entries {
        return Err(invalid("submit counts exceed record capacity"));
    }
    let queue = u64_le(&body, 8);
    let wait_fence = u64_le(&body, 16);
    let wait_timeout_ns = u64_le(&body, 24);

    let mut off = SUBMIT_HEADER_BYTES;
    let mut buffers = Vec::with_capacity(buffer_count as usize);
    for _ in 0..buffer_count {
        buffers.push(parse_ib(&body[off..off + ENTRY_BYTES])?);
        off += ENTRY_BYTES;
    }
    let mut scoped = Vec::with_capacity(import_count as usize);
    for _ in 0..import_count {
        scoped.push(parse_scoped(&body[off..off + ENTRY_BYTES])?);
        off += ENTRY_BYTES;
    }
    Ok(Submit {
        queue,
        wait_fence,
        wait_timeout_ns,
        buffers,
        scoped_imports,
        scoped,
        manifest_flags: 0,
        manifest_seq: 0,
        accesses: Vec::new(),
    })
}

/// Check the wire format of a Method 21 request body, after the IOKit method envelope.
pub fn check_manifest_flex(input: impl Read) -> io::Result<ManifestShape> {
    let mut body = Vec::new();
    input.take(MAX_FLEX_WIRE_BYTES as u64 + 1).read_to_end(&mut body)?;
    let header = body.get(..FLEX_HEADER_BYTES).ok_or_else(|| invalid("truncated manifest header"))?;
    let buffers = u32_le(header, 0);
    let accesses = u32_le(header, 4);
    let flags = u32_le(header, 8);
    let reserved = u32_le(header, 12);
    if !(1..=MAX_FLEX_BUFFERS).contains(&buffers)
        || accesses > MAX_FLEX_ACCESSES
        || buffers + accesses > MAX_FLEX_ENTRIES
        || flags & !MANIFEST_FLAG_KNOWN_MASK != 0
        || reserved != 0
    {
        return Err(invalid("invalid manifest counts, flags or reserved field"));
    }
    if body.len() != FLEX_HEADER_BYTES + (buffers + accesses) as usize * ENTRY_BYTES {
        return Err(invalid("manifest length does not match its counts"));
    }
    Ok(ManifestShape { buffers, accesses })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flex_request(buffers: u32, accesses: u32, flags: u32, length: usize) -> Vec<u8> {
        let mut data = vec![0; length];
        data[0..4].copy_from_slice(&buffers.to_le_bytes());
        data[4..8].copy_from_slice(&accesses.to_le_bytes());
        data[8..12].copy_from_slice(&flags.to_le_bytes());
        data
    }

    fn write_ib(buf: &mut [u8], handle: u64, iova: u64, bytes: u64) {
        buf[0..8].copy_from_slice(&handle.to_le_bytes());
        buf[8..16].copy_from_slice(&iova.to_le_bytes());
        buf[16..24].copy_from_slice(&bytes.to_le_bytes());
    }

    fn write_access(buf: &mut [u8], handle: u64, offset_pages: u32, pages_and_flags: u32, cpu_tag: u64) {
        buf[0..8].copy_from_slice(&handle.to_le_bytes());
        buf[8..12].copy_from_slice(&offset_pages.to_le_bytes());
        buf[12..16].copy_from_slice(&pages_and_flags.to_le_bytes());
        buf[16..24].copy_from_slice(&cpu_tag.to_le_bytes());
    }

    #[test]
    fn accepts_the_largest_legal_request() {
        let data = flex_request(8, 160, 0, MAX_FLEX_WIRE_BYTES);
        assert_eq!(check_manifest_flex(&data[..]).unwrap(), ManifestShape { buffers: 8, accesses: 160 });
    }

    #[test]
    fn decodes_valid_manifest_flex_submit() {
        let mut data = flex_request(
            1,
            1,
            MANIFEST_FLAG_HAS_MANIFEST | MANIFEST_FLAG_COMPLETE | MANIFEST_FLAG_HAS_CPU_TAGS,
            FLEX_HEADER_BYTES + 2 * ENTRY_BYTES,
        );
        data[16..24].copy_from_slice(&7u64.to_le_bytes()); // queue
        data[24..32].copy_from_slice(&99u64.to_le_bytes()); // wait_fence
        data[32..40].copy_from_slice(&5000u64.to_le_bytes()); // wait_timeout_ns
        data[40..48].copy_from_slice(&42u64.to_le_bytes()); // manifest_seq
        write_ib(&mut data[48..72], 11, 0x10_0000, 64);
        write_access(&mut data[72..96], 22, 3, 2 | ACCESS_FLAG_READ | ACCESS_FLAG_WRITE, (1u64 << 63) | 5);

        let submit = decode_manifest_flex(&data[..]).unwrap();
        assert_eq!(submit.queue, 7);
        assert_eq!(submit.wait_fence, 99);
        assert_eq!(submit.wait_timeout_ns, 5000);
        assert_eq!(submit.manifest_seq, 42);
        assert_eq!(submit.buffers, vec![Ib { handle: 11, iova: 0x10_0000, bytes: 64 }]);
        assert_eq!(
            submit.accesses,
            vec![Access {
                handle: 22,
                offset: 3 * PAGE_BYTES,
                bytes: 2 * PAGE_BYTES,
                read: true,
                write: true,
                cpu_tag: (1u64 << 63) | 5,
            }]
        );
    }

    #[test]
    fn rejects_invalid_ib_and_access_records() {
        let mut bad_ib = flex_request(1, 0, MANIFEST_FLAG_HAS_MANIFEST, FLEX_HEADER_BYTES + ENTRY_BYTES);
        write_ib(&mut bad_ib[48..72], 1, 0x1000, 6); // unaligned byte count
        assert!(decode_manifest_flex(&bad_ib[..]).is_err());

        write_ib(&mut bad_ib[48..72], 1, 0x1000, MAX_IB_BYTES + 4);
        assert!(decode_manifest_flex(&bad_ib[..]).is_err());

        let mut bad_acc = flex_request(1, 1, MANIFEST_FLAG_HAS_MANIFEST, FLEX_HEADER_BYTES + 2 * ENTRY_BYTES);
        write_ib(&mut bad_acc[48..72], 1, 0x1000, 16);
        write_access(&mut bad_acc[72..96], 2, 0, ACCESS_FLAG_READ, 0); // zero pages
        assert!(decode_manifest_flex(&bad_acc[..]).is_err());

        write_access(&mut bad_acc[72..96], 2, 0, 1 | ACCESS_FLAG_READ, 99); // cpu_tag without flag
        assert!(decode_manifest_flex(&bad_acc[..]).is_err());
    }

    #[test]
    fn decodes_method_5_scoped_submit() {
        let mut data = vec![0u8; SUBMIT_SCOPED_BYTES];
        data[0..4].copy_from_slice(&1u32.to_le_bytes());
        data[4..8].copy_from_slice(&(SCOPED_IMPORTS_FLAG | 1).to_le_bytes());
        data[8..16].copy_from_slice(&3u64.to_le_bytes());
        write_ib(&mut data[32..56], 10, 0x20_0000, 128);
        write_ib(&mut data[56..80], 20, 0x30_0000, SCOPED_IMPORT_SCANOUT_WRITE);

        let submit = decode_submit(&data[..]).unwrap();
        assert!(submit.scoped_imports);
        assert_eq!(submit.queue, 3);
        assert_eq!(submit.buffers.len(), 1);
        assert_eq!(
            submit.scoped,
            vec![ScopedImport { handle: 20, iova: 0x30_0000, mode: SCOPED_IMPORT_SCANOUT_WRITE }]
        );

        // Reject unknown import mode.
        write_ib(&mut data[56..80], 20, 0x30_0000, 99);
        assert!(decode_submit(&data[..]).is_err());
    }

    #[test]
    fn rejects_truncation_excess_entries_and_reserved_fields() {
        for (buffers, accesses, length) in [(1, 0, 48), (1, 0, 73), (9, 160, 4104), (u32::MAX, 0, 48)] {
            assert!(check_manifest_flex(&flex_request(buffers, accesses, 0, length)[..]).is_err());
        }
        let mut data = flex_request(1, 0, 0, 72);
        data[12] = 1;
        assert!(check_manifest_flex(&data[..]).is_err());
        data[12] = 0;
        data[8] = 0x80;
        assert!(check_manifest_flex(&data[..]).is_err());
        assert!(check_manifest_flex(&data[..47]).is_err());
    }
}
