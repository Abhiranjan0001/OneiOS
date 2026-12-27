// SPDX-License-Identifier: MIT
//! The HIDL wire format of `android.hardware.camera.device@3.2` on /dev/hwbinder: the structs that
//! `configureStreams`, `processCaptureRequest`, `ICameraDeviceCallback` and the result queue's descriptor carry, with
//! their nested vectors and native handles (file descriptors), written and read without libhidl.
//!
//! Layouts are those of hardware/interfaces/camera/device/3.2/types.hal (android11-release), natural alignment:
//!
//! ```text
//! Stream              40  id i32@0, type u32@4, width u32@8, height u32@12, format i32@16, usage u64@24, dataSpace i32@32, rotation u32@36
//! StreamConfiguration 24  streams vec@0, operationMode u32@16
//! HalStream           32  id i32@0, overrideFormat i32@4, producerUsage u64@8, consumerUsage u64@16, maxBuffers u32@24
//! StreamBuffer        72  streamId i32@0, bufferId u64@8, buffer handle@16, status u32@32, acquireFence handle@40, releaseFence handle@56
//! CaptureRequest     120  frameNumber u32@0, fmqSettingsSize u64@8, settings vec@16, inputBuffer StreamBuffer@32, outputBuffers vec@104
//! CaptureResult      128  frameNumber u32@0, fmqResultSize u64@8, result vec@16, outputBuffers vec@32, inputBuffer@48, partialResult u32@120
//! NotifyMsg           24  type u32@0, union@8 (error: frame u32, stream i32, code u32; shutter: frame u32, timestamp u64@8)
//! BufferCache         16  streamId i32@0, bufferId u64@8
//! hidl_vec / hidl_string 16  pointer u64@0, size u32@8, owns u8@12;   hidl_handle 16  pointer u64@0, owns u8@8
//! ```
//!
//! Wire rules (libhwbinder's Parcel, system/libhwbinder/Parcel.cpp): a struct argument is a top-level buffer object;
//! every vector, string and handle inside it is written after it, depth first in field order, as a buffer object that
//! names its parent buffer and the offset of the pointer field. A null or empty buffer is written (40 bytes in the data
//! stream) but is not listed among the parcel's objects. A handle is a u64 size in the data stream (0 for none), then the
//! `native_handle_t` as an embedded buffer, then a binder_fd_array_object (type FDA) whose parent is that buffer and
//! whose offset is 12 (`native_handle_t::data`).
//!
//! The wire is written to and read from [`onebridges::hal::binder`]'s transaction types; nothing here opens a device.

use onebridges::hal::binder::Outgoing;
use std::ffi::CStr;
use std::os::fd::{FromRawFd, OwnedFd};

pub const TYPE_BINDER: u32 = 0x7362_2a85;
pub const TYPE_HANDLE: u32 = 0x7368_2a85;
pub const TYPE_PTR: u32 = 0x7074_2a85;
/// B_PACK_CHARS('f', 'd', 'a', B_TYPE_LARGE)
pub const TYPE_FDA: u32 = 0x6664_6185;
pub const BUFFER_HAS_PARENT: u32 = 1;
const BUFFER_OBJECT: usize = 40;
const FDA_OBJECT: usize = 32;
const FLAT_OBJECT: usize = 24;
/// `offsetof(native_handle_t, data)`
const HANDLE_DATA: usize = 12;
const MAX_OBJECTS: usize = 4096;

pub const STREAM: usize = 40;
pub const HAL_STREAM: usize = 32;
pub const STREAM_BUFFER: usize = 72;
pub const CAPTURE_REQUEST: usize = 120;
pub const CAPTURE_RESULT: usize = 128;
pub const NOTIFY_MSG: usize = 24;
pub const BUFFER_CACHE: usize = 16;

/// A native handle: descriptors and plain ints (`native_handle_t` without the header).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NativeHandle {
    pub fds: Vec<i32>,
    pub ints: Vec<i32>,
}

/// A buffer's bytes and what hangs off them. Children are written in the order given: field order.
#[derive(Default)]
pub struct Node {
    pub bytes: Vec<u8>,
    pub kids: Vec<Kid>,
}

pub enum Kid {
    /// The vector, string or pointer whose field starts at `at` in the parent's bytes.
    Child { at: usize, node: Node },
    /// The `hidl_handle` whose field starts at `at`; None is a null handle.
    Handle { at: usize, handle: Option<NativeHandle> },
}

impl Node {
    pub fn zeroed(len: usize) -> Node {
        Node { bytes: vec![0; len], kids: Vec::new() }
    }
    pub fn put_u32(&mut self, at: usize, v: u32) {
        self.bytes[at..at + 4].copy_from_slice(&v.to_ne_bytes());
    }
    pub fn put_i32(&mut self, at: usize, v: i32) {
        self.bytes[at..at + 4].copy_from_slice(&v.to_ne_bytes());
    }
    pub fn put_u64(&mut self, at: usize, v: u64) {
        self.bytes[at..at + 8].copy_from_slice(&v.to_ne_bytes());
    }
    /// The size half of a vec field at `at` (the pointer is the kernel's).
    pub fn set_vec_len(&mut self, at: usize, count: usize) {
        self.put_u32(at + 8, count as u32);
    }
    /// A `hidl_vec<uint8_t>` at `at` holding `bytes`.
    pub fn vec_bytes(&mut self, at: usize, bytes: &[u8]) {
        self.set_vec_len(at, bytes.len());
        self.kids.push(Kid::Child { at, node: Node { bytes: bytes.to_vec(), kids: Vec::new() } });
    }
    /// A `hidl_vec<T>` at `at` of the given elements (a node holding `count * size` bytes).
    pub fn vec_of(&mut self, at: usize, count: usize, elements: Node) {
        self.set_vec_len(at, count);
        self.kids.push(Kid::Child { at, node: elements });
    }
    pub fn handle(&mut self, at: usize, handle: Option<NativeHandle>) {
        self.kids.push(Kid::Handle { at, handle });
    }
}

/// An outgoing parcel. Every buffer it points at is owned here, so it can be sent after the builders are gone.
#[derive(Default)]
pub struct Wire {
    data: Vec<u8>,
    offsets: Vec<u64>,
    buffers_size: u64,
    owned: Vec<Box<[u8]>>,
    overflow: bool,
}

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

impl Wire {
    pub fn new() -> Wire {
        Wire::default()
    }

    fn reserve(&mut self, n: usize) -> usize {
        let at = self.data.len();
        self.data.resize(at + align4(n), 0);
        at
    }

    /// writeInterfaceToken
    pub fn token(&mut self, interface: &CStr) {
        let n = interface.to_bytes_with_nul();
        let at = self.reserve(n.len());
        self.data[at..at + n.len()].copy_from_slice(n);
    }

    pub fn put_i32(&mut self, v: i32) {
        let at = self.reserve(4);
        self.data[at..at + 4].copy_from_slice(&v.to_ne_bytes());
    }

    pub fn put_u64(&mut self, v: u64) {
        let at = self.reserve(8);
        self.data[at..at + 8].copy_from_slice(&v.to_ne_bytes());
    }

    fn put_object(&mut self, object: &[u8], registered: bool) -> u64 {
        let at = self.reserve(object.len());
        self.data[at..at + object.len()].copy_from_slice(object);
        if !registered {
            return u64::MAX;
        }
        if self.offsets.len() >= MAX_OBJECTS {
            self.overflow = true;
            return u64::MAX;
        }
        self.offsets.push(at as u64);
        (self.offsets.len() - 1) as u64
    }

    /// A strong binder object of ours (a callback): `pointer` and `cookie` come back as the transaction's target.
    pub fn put_binder(&mut self, pointer: u64, cookie: u64) {
        let mut o = [0u8; FLAT_OBJECT];
        o[0..4].copy_from_slice(&TYPE_BINDER.to_ne_bytes());
        o[4..8].copy_from_slice(&0x17fu32.to_ne_bytes()); // priority 0x7f, accepts fds
        o[8..16].copy_from_slice(&pointer.to_ne_bytes());
        o[16..24].copy_from_slice(&cookie.to_ne_bytes());
        self.put_object(&o, true);
    }

    /// A top-level struct (`writeBuffer`) and everything inside it.
    pub fn root(&mut self, node: Node) {
        self.emit(node, None);
    }

    /// Writes `node` as a buffer object (and its children after it); its index among the objects, or MAX if it is null.
    fn emit(&mut self, node: Node, parent: Option<(u64, usize)>) -> u64 {
        let Node { bytes, kids } = node;
        let length = bytes.len();
        let owned: Box<[u8]> = bytes.into_boxed_slice();
        let pointer = if length == 0 { 0 } else { owned.as_ptr() as u64 };
        let object = |pointer: u64, length: usize, parent: Option<(u64, usize)>| {
            let mut o = [0u8; BUFFER_OBJECT];
            o[0..4].copy_from_slice(&TYPE_PTR.to_ne_bytes());
            o[4..8].copy_from_slice(&(if parent.is_some() { BUFFER_HAS_PARENT } else { 0 }).to_ne_bytes());
            o[8..16].copy_from_slice(&pointer.to_ne_bytes());
            o[16..24].copy_from_slice(&(length as u64).to_ne_bytes());
            if let Some((index, offset)) = parent {
                o[24..32].copy_from_slice(&index.to_ne_bytes());
                o[32..40].copy_from_slice(&(offset as u64).to_ne_bytes());
            }
            o
        };
        let index = self.put_object(&object(pointer, length, parent), pointer != 0);
        self.buffers_size += (length as u64 + 7) & !7;
        self.owned.push(owned);
        for kid in kids {
            match kid {
                Kid::Child { at, node } => {
                    self.emit(node, Some((index, at)));
                }
                Kid::Handle { at, handle } => self.emit_handle(index, at, handle),
            }
        }
        index
    }

    /// writeEmbeddedNativeHandle: the size, then (when there is a handle) its struct and its descriptor array.
    fn emit_handle(&mut self, parent: u64, at: usize, handle: Option<NativeHandle>) {
        let Some(h) = handle else {
            self.put_u64(0);
            return;
        };
        let (nf, ni) = (h.fds.len(), h.ints.len());
        let size = HANDLE_DATA + 4 * (nf + ni);
        self.put_u64(size as u64);
        let mut bytes = vec![0u8; size];
        bytes[0..4].copy_from_slice(&12i32.to_ne_bytes()); // version = sizeof(native_handle_t)
        bytes[4..8].copy_from_slice(&(nf as i32).to_ne_bytes());
        bytes[8..12].copy_from_slice(&(ni as i32).to_ne_bytes());
        for (i, v) in h.fds.iter().chain(h.ints.iter()).enumerate() {
            bytes[HANDLE_DATA + 4 * i..HANDLE_DATA + 4 * i + 4].copy_from_slice(&v.to_ne_bytes());
        }
        let index = self.emit(Node { bytes, kids: Vec::new() }, Some((parent, at)));
        if nf > 0 {
            let mut f = [0u8; FDA_OBJECT];
            f[0..4].copy_from_slice(&TYPE_FDA.to_ne_bytes());
            f[8..16].copy_from_slice(&(nf as u64).to_ne_bytes());
            f[16..24].copy_from_slice(&index.to_ne_bytes());
            f[24..32].copy_from_slice(&(HANDLE_DATA as u64).to_ne_bytes());
            self.put_object(&f, true);
        }
    }
}

impl Outgoing for Wire {
    fn data(&self) -> &[u8] {
        &self.data
    }
    fn offsets(&self) -> &[u64] {
        &self.offsets
    }
    fn buffers_size(&self) -> Option<u64> {
        Some(self.buffers_size)
    }
    fn overflow(&self) -> bool {
        self.overflow
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Reading

fn rd_u32(b: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes(b[at..at + 4].try_into().expect("4 bytes"))
}
fn rd_i32(b: &[u8], at: usize) -> i32 {
    rd_u32(b, at) as i32
}
fn rd_u64(b: &[u8], at: usize) -> u64 {
    u64::from_ne_bytes(b[at..at + 8].try_into().expect("8 bytes"))
}

/// What a read buffer is: its bytes and its index among the parcel's objects (None for a null one).
#[derive(Clone, Copy)]
pub struct Got<'a> {
    pub bytes: &'a [u8],
    pub index: Option<u64>,
}

/// A parcel as the driver delivers it (or as [`Wire`] wrote it): the data stream and the object offsets.
pub struct Cursor<'a> {
    data: &'a [u8],
    offsets: &'a [u8],
    pos: usize,
    next: usize,
    bad: bool,
}

impl<'a> Cursor<'a> {
    /// # Safety
    /// Every buffer object's pointer in `data` must be readable for its length for 'a (true of a delivered
    /// transaction until its buffer is freed, and of [`Wire`]'s own parcels while it lives).
    pub unsafe fn new(data: &'a [u8], offsets: &'a [u8]) -> Cursor<'a> {
        Cursor { data, offsets, pos: 0, next: 0, bad: false }
    }
    pub fn is_bad(&self) -> bool {
        self.bad
    }
    fn fail<T>(&mut self) -> Option<T> {
        self.bad = true;
        None
    }

    pub fn i32(&mut self) -> Option<i32> {
        if self.bad || self.pos + 4 > self.data.len() {
            return self.fail();
        }
        let v = rd_i32(self.data, self.pos);
        self.pos += 4;
        Some(v)
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.i32().map(|v| v as u32)
    }

    pub fn u64(&mut self) -> Option<u64> {
        if self.bad || self.pos + 8 > self.data.len() {
            return self.fail();
        }
        let v = rd_u64(self.data, self.pos);
        self.pos += 8;
        Some(v)
    }

    /// The interface token.
    pub fn token(&mut self) -> Option<&'a CStr> {
        if self.bad || self.pos >= self.data.len() {
            return self.fail();
        }
        match CStr::from_bytes_until_nul(&self.data[self.pos..]) {
            Ok(text) => {
                self.pos += align4(text.to_bytes().len() + 1);
                Some(text)
            }
            Err(_) => self.fail(),
        }
    }

    /// The object at the read position, which must be the next one the parcel lists (or, for `optional` and a null
    /// pointer, none).
    fn object(&mut self, size: usize, kind: u32, optional: bool) -> Option<&'a [u8]> {
        if self.bad || self.pos + size > self.data.len() {
            return self.fail();
        }
        let here = &self.data[self.pos..self.pos + size];
        if rd_u32(here, 0) != kind {
            return self.fail();
        }
        let listed =
            self.offsets.get(self.next * 8..self.next * 8 + 8).map(|b| u64::from_ne_bytes(b.try_into().unwrap()));
        let null_buffer = kind == TYPE_PTR && rd_u64(here, 8) == 0;
        if optional && null_buffer {
            self.pos += size;
            return Some(here);
        }
        if listed != Some(self.pos as u64) {
            return self.fail();
        }
        self.next += 1;
        self.pos += size;
        Some(here)
    }

    /// The next buffer object: `length` bytes (0 allowed: a null buffer), and when `parent` is given, that parent.
    pub fn buffer(&mut self, length: usize, parent: Option<(u64, usize)>) -> Option<Got<'a>> {
        let o = self.object(BUFFER_OBJECT, TYPE_PTR, length == 0)?;
        let (flags, pointer, len) = (rd_u32(o, 4), rd_u64(o, 8), rd_u64(o, 16));
        if len != length as u64 {
            return self.fail();
        }
        match parent {
            Some((index, offset)) => {
                if flags & BUFFER_HAS_PARENT == 0 || rd_u64(o, 24) != index || rd_u64(o, 32) != offset as u64 {
                    return self.fail();
                }
            }
            None => {
                if flags & BUFFER_HAS_PARENT != 0 {
                    return self.fail();
                }
            }
        }
        if pointer == 0 {
            return Some(Got { bytes: &[], index: None });
        }
        let index = (self.next - 1) as u64;
        // SAFETY: Cursor::new's contract: a buffer object's pointer is readable for its length.
        let bytes = unsafe { std::slice::from_raw_parts(pointer as *const u8, length) };
        Some(Got { bytes, index: Some(index) })
    }

    /// The vector field at `at` in `parent`'s bytes: its elements (a buffer of `count * size` bytes), with the
    /// elements' own index.
    pub fn vec(&mut self, parent: &Got<'a>, at: usize, size: usize, max: usize) -> Option<Got<'a>> {
        let Some(index) = parent.index else { return self.fail() };
        if at + 16 > parent.bytes.len() {
            return self.fail();
        }
        let count = rd_u32(parent.bytes, at + 8) as usize;
        if count > max {
            return self.fail();
        }
        self.buffer(count * size, Some((index, at)))
    }

    /// The `hidl_handle` field at `at` in `parent`'s bytes. The descriptors it carried are ours now.
    pub fn handle(&mut self, parent: &Got<'a>, at: usize) -> Option<Option<(Vec<OwnedFd>, Vec<i32>)>> {
        let Some(parent_index) = parent.index else { return self.fail() };
        let size = self.u64()? as usize;
        if size == 0 {
            return Some(None);
        }
        if !(HANDLE_DATA..=HANDLE_DATA + 4 * 64).contains(&size) || !size.is_multiple_of(4) {
            return self.fail();
        }
        let h = self.buffer(size, Some((parent_index, at)))?;
        let Some(handle_index) = h.index else { return self.fail() };
        let (num_fds, num_ints) = (rd_i32(h.bytes, 4), rd_i32(h.bytes, 8));
        if num_fds < 0 || num_ints < 0 || HANDLE_DATA + 4 * (num_fds as usize + num_ints as usize) != size {
            return self.fail();
        }
        let mut fds = Vec::new();
        if num_fds > 0 {
            let f = self.object(FDA_OBJECT, TYPE_FDA, false)?;
            if rd_u64(f, 8) != num_fds as u64 || rd_u64(f, 16) != handle_index || rd_u64(f, 24) != HANDLE_DATA as u64 {
                return self.fail();
            }
            for i in 0..num_fds as usize {
                let fd = rd_i32(h.bytes, HANDLE_DATA + 4 * i);
                if fd >= 0 {
                    // SAFETY: the driver installed this descriptor in our process for this transaction.
                    fds.push(unsafe { OwnedFd::from_raw_fd(fd) });
                }
            }
        }
        let ints = (0..num_ints as usize).map(|i| rd_i32(h.bytes, HANDLE_DATA + 4 * (num_fds as usize + i))).collect();
        Some(Some((fds, ints)))
    }

    /// A strong binder: the handle we hold, or None for null or ours.
    pub fn binder_handle(&mut self) -> Option<u32> {
        let o = self.object(FLAT_OBJECT, TYPE_HANDLE, false)?;
        Some(rd_u64(o, 8) as u32)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The camera structs

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamConfig {
    pub id: i32,
    pub width: u32,
    pub height: u32,
    pub format: i32,
    pub usage: u64,
    pub data_space: i32,
    pub rotation: u32,
}

/// The arguments of `configureStreams(StreamConfiguration)` after the interface token. All streams are OUTPUT.
pub fn configure_streams(w: &mut Wire, streams: &[StreamConfig], operation_mode: u32) {
    let mut elems = Node::zeroed(streams.len() * STREAM);
    for (i, s) in streams.iter().enumerate() {
        let at = i * STREAM;
        elems.put_i32(at, s.id);
        elems.put_u32(at + 4, 0); // OUTPUT
        elems.put_u32(at + 8, s.width);
        elems.put_u32(at + 12, s.height);
        elems.put_i32(at + 16, s.format);
        elems.put_u64(at + 24, s.usage);
        elems.put_i32(at + 32, s.data_space);
        elems.put_u32(at + 36, s.rotation);
    }
    let mut root = Node::zeroed(24);
    root.vec_of(0, streams.len(), elems);
    root.put_u32(16, operation_mode);
    w.root(root);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HalStreamOut {
    pub id: i32,
    pub override_format: i32,
    pub producer_usage: u64,
    pub consumer_usage: u64,
    pub max_buffers: u32,
}

/// `HalStreamConfiguration` as the reply of `configureStreams` carries it (after the two status words).
pub fn read_hal_streams(c: &mut Cursor<'_>) -> Option<Vec<HalStreamOut>> {
    let root = c.buffer(16, None)?;
    let elems = c.vec(&root, 0, HAL_STREAM, 16)?;
    let n = elems.bytes.len() / HAL_STREAM;
    Some(
        (0..n)
            .map(|i| {
                let b = &elems.bytes[i * HAL_STREAM..(i + 1) * HAL_STREAM];
                HalStreamOut {
                    id: rd_i32(b, 0),
                    override_format: rd_i32(b, 4),
                    producer_usage: rd_u64(b, 8),
                    consumer_usage: rd_u64(b, 16),
                    max_buffers: rd_u32(b, 24),
                }
            })
            .collect(),
    )
}

/// A `hidl_vec<uint8_t>` returned by a method (camera metadata).
pub fn read_bytes(c: &mut Cursor<'_>) -> Option<Vec<u8>> {
    let root = c.buffer(16, None)?;
    let elems = c.vec(&root, 0, 1, 4 << 20)?;
    Some(elems.bytes.to_vec())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputBuffer {
    pub stream: i32,
    pub id: u64,
    /// Only the first time a buffer goes to the HAL: later requests name it by id.
    pub handle: Option<NativeHandle>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub frame: u32,
    pub settings: Vec<u8>,
    pub outputs: Vec<OutputBuffer>,
}

fn put_stream_buffer(node: &mut Node, at: usize, stream: i32, id: u64, handle: Option<NativeHandle>) {
    node.put_i32(at, stream);
    node.put_u64(at + 8, id);
    node.handle(at + 16, handle);
    // status OK (0); no acquire or release fence
    node.handle(at + 40, None);
    node.handle(at + 56, None);
}

/// The arguments of `processCaptureRequest(vec<CaptureRequest>, vec<BufferCache>)` after the token. The
/// settings go in the request itself (`fmqSettingsSize` 0): no request queue is needed.
pub fn process_capture_requests(w: &mut Wire, requests: &[Request], caches_to_remove: &[(i32, u64)]) {
    let mut elems = Node::zeroed(requests.len() * CAPTURE_REQUEST);
    for (i, r) in requests.iter().enumerate() {
        let at = i * CAPTURE_REQUEST;
        elems.put_u32(at, r.frame);
        elems.vec_bytes(at + 16, &r.settings);
        put_stream_buffer(&mut elems, at + 32, -1, 0, None); // no input buffer
        let mut outs = Node::zeroed(r.outputs.len() * STREAM_BUFFER);
        for (j, o) in r.outputs.iter().enumerate() {
            put_stream_buffer(&mut outs, j * STREAM_BUFFER, o.stream, o.id, o.handle.clone());
        }
        elems.vec_of(at + 104, r.outputs.len(), outs);
    }
    let mut first = Node::zeroed(16);
    first.vec_of(0, requests.len(), elems);
    w.root(first);
    let mut caches = Node::zeroed(caches_to_remove.len() * BUFFER_CACHE);
    for (i, (stream, id)) in caches_to_remove.iter().enumerate() {
        caches.put_i32(i * BUFFER_CACHE, *stream);
        caches.put_u64(i * BUFFER_CACHE + 8, *id);
    }
    let mut second = Node::zeroed(16);
    second.vec_of(0, caches_to_remove.len(), caches);
    w.root(second);
}

/// A buffer the HAL gave back.
#[derive(Debug)]
pub struct ReturnedBuffer {
    pub stream: i32,
    pub id: u64,
    pub ok: bool,
    /// Descriptors the HAL attached (a release fence): ours to close, which dropping does.
    pub extra_fds: Vec<OwnedFd>,
}

#[derive(Debug)]
pub struct ResultOut {
    pub frame: u32,
    pub fmq_size: u64,
    /// The metadata sent inline (empty when it went through the result queue).
    pub meta: Vec<u8>,
    pub buffers: Vec<ReturnedBuffer>,
    pub partial: u32,
}

fn read_stream_buffer<'a>(c: &mut Cursor<'a>, holder: &Got<'a>, at: usize) -> Option<ReturnedBuffer> {
    let b = &holder.bytes[at..at + STREAM_BUFFER];
    let (stream, id, status) = (rd_i32(b, 0), rd_u64(b, 8), rd_u32(b, 32));
    let mut extra = Vec::new();
    for field in [16, 40, 56] {
        if let Some((fds, _)) = c.handle(holder, at + field)? {
            extra.extend(fds);
        }
    }
    Some(ReturnedBuffer { stream, id, ok: status == 0, extra_fds: extra })
}

/// The arguments of `ICameraDeviceCallback::processCaptureResult(vec<CaptureResult>)` after the token.
pub fn read_results(c: &mut Cursor<'_>) -> Option<Vec<ResultOut>> {
    let root = c.buffer(16, None)?;
    let elems = c.vec(&root, 0, CAPTURE_RESULT, 64)?;
    let n = elems.bytes.len() / CAPTURE_RESULT;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let at = i * CAPTURE_RESULT;
        let b = &elems.bytes[at..at + CAPTURE_RESULT];
        let (frame, fmq_size, partial) = (rd_u32(b, 0), rd_u64(b, 8), rd_u32(b, 120));
        let meta = c.vec(&elems, at + 16, 1, 4 << 20)?.bytes.to_vec();
        let outs = c.vec(&elems, at + 32, STREAM_BUFFER, 16)?;
        let mut buffers = Vec::new();
        for j in 0..outs.bytes.len() / STREAM_BUFFER {
            buffers.push(read_stream_buffer(c, &outs, j * STREAM_BUFFER)?);
        }
        // the input buffer: no stream (-1) and null handles when there is none
        let _ = read_stream_buffer(c, &elems, at + 48)?;
        out.push(ResultOut { frame, fmq_size, meta, buffers, partial });
    }
    Some(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notify {
    Error { frame: u32, stream: i32, code: u32 },
    Shutter { frame: u32, timestamp: u64 },
}

/// `ICameraDeviceCallback::notify(vec<NotifyMsg>)` after the token.
pub fn read_notify(c: &mut Cursor<'_>) -> Option<Vec<Notify>> {
    let root = c.buffer(16, None)?;
    let elems = c.vec(&root, 0, NOTIFY_MSG, 256)?;
    let mut out = Vec::new();
    for i in 0..elems.bytes.len() / NOTIFY_MSG {
        let b = &elems.bytes[i * NOTIFY_MSG..(i + 1) * NOTIFY_MSG];
        match rd_u32(b, 0) {
            1 => out.push(Notify::Error { frame: rd_u32(b, 8), stream: rd_i32(b, 12), code: rd_u32(b, 16) }),
            2 => out.push(Notify::Shutter { frame: rd_u32(b, 8), timestamp: rd_u64(b, 16) }),
            _ => {}
        }
    }
    Some(out)
}

/// One grantor of a `MQDescriptorSync`: `{u32 flags, u32 fdIndex, u32 offset, u64 extent}`, 24 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grantor {
    pub fd_index: u32,
    pub offset: u32,
    pub extent: u64,
}

pub const GRANTOR: usize = 24;

/// `fmq_sync<uint8_t>` as `getCaptureResultMetadataQueue` returns it: grantors, the handle's descriptors, the quantum
/// and the flags. `{ hidl_vec<GrantorDescriptor> grantors @0, native_handle_t* handle @16, u32 quantum @24, u32 flags @28 }`.
pub fn read_queue_descriptor(c: &mut Cursor<'_>) -> Option<(Vec<Grantor>, Vec<OwnedFd>, u32, u32)> {
    let root = c.buffer(32, None)?;
    let grants = c.vec(&root, 0, GRANTOR, 8)?;
    let mut out = Vec::new();
    for i in 0..grants.bytes.len() / GRANTOR {
        let b = &grants.bytes[i * GRANTOR..(i + 1) * GRANTOR];
        out.push(Grantor { fd_index: rd_u32(b, 4), offset: rd_u32(b, 8), extent: rd_u64(b, 16) });
    }
    let (fds, _) = c.handle(&root, 16)??;
    Some((out, fds, rd_u32(root.bytes, 24), rd_u32(root.bytes, 28)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::{AsRawFd, IntoRawFd};

    fn parse<T>(w: &Wire, f: impl FnOnce(&mut Cursor<'_>) -> Option<T>) -> Option<T> {
        let offsets: Vec<u8> = w.offsets().iter().flat_map(|o| o.to_ne_bytes()).collect();
        // SAFETY: the wire owns every buffer its objects point at and outlives the cursor.
        let mut c = unsafe { Cursor::new(w.data(), &offsets) };
        let v = f(&mut c);
        if c.is_bad() {
            None
        } else {
            v
        }
    }

    fn devnull() -> i32 {
        std::fs::File::open("/dev/null").unwrap().into_raw_fd()
    }

    #[test]
    fn struct_sizes_match_the_hal_files() {
        assert_eq!(STREAM, 40);
        assert_eq!(HAL_STREAM, 32);
        assert_eq!(STREAM_BUFFER, 72);
        assert_eq!(CAPTURE_REQUEST, 120);
        assert_eq!(CAPTURE_RESULT, 128);
        assert_eq!(NOTIFY_MSG, 24);
        assert_eq!(TYPE_PTR, u32::from_be_bytes(*b"pt*\x85"));
        assert_eq!(TYPE_FDA, u32::from_be_bytes(*b"fda\x85"));
    }

    #[test]
    fn configure_streams_is_one_root_and_one_child() {
        let mut w = Wire::new();
        w.token(c"android.hardware.camera.device@3.2::ICameraDeviceSession");
        let s =
            StreamConfig { id: 1, width: 1280, height: 720, format: 0x23, usage: 0x20000, data_space: 0, rotation: 0 };
        configure_streams(&mut w, &[s], 0);
        assert_eq!(w.offsets().len(), 2);
        // the elements: 40 bytes at the child's pointer
        let offsets: Vec<u8> = w.offsets().iter().flat_map(|o| o.to_ne_bytes()).collect();
        // SAFETY: the wire owns its buffers.
        let mut c = unsafe { Cursor::new(w.data(), &offsets) };
        c.token().unwrap();
        let root = c.buffer(24, None).unwrap();
        assert_eq!(rd_u32(root.bytes, 8), 1); // one stream
        assert_eq!(rd_u32(root.bytes, 16), 0); // NORMAL_MODE
        let elems = c.vec(&root, 0, STREAM, 4).expect("the stream array");
        assert_eq!(elems.bytes.len(), STREAM);
        assert_eq!(
            (rd_i32(elems.bytes, 0), rd_u32(elems.bytes, 8), rd_u32(elems.bytes, 12), rd_i32(elems.bytes, 16)),
            (1, 1280, 720, 0x23)
        );
        assert_eq!(rd_u64(elems.bytes, 24), 0x20000);
    }

    #[test]
    fn a_request_with_a_handle_round_trips_with_its_descriptor() {
        let fd = devnull();
        let mut w = Wire::new();
        let r = Request {
            frame: 7,
            settings: vec![1, 2, 3, 4, 5],
            outputs: vec![
                OutputBuffer { stream: 1, id: 3, handle: Some(NativeHandle { fds: vec![fd], ints: vec![9, 10] }) },
                OutputBuffer { stream: 1, id: 4, handle: None },
            ],
        };
        process_capture_requests(&mut w, &[r], &[(1, 2)]);
        // objects: root, elems, settings, outputs, handle struct, fda   + second root, caches
        assert_eq!(w.offsets().len(), 8);
        let fda_at = w.offsets()[5] as usize;
        assert_eq!(rd_u32(&w.data()[fda_at..], 0), TYPE_FDA);
        assert_eq!(rd_u64(&w.data()[fda_at..], 8), 1);
        assert_eq!(rd_u64(&w.data()[fda_at..], 24), 12);
        // the handle struct is {12, 1, 2, fd, 9, 10}
        let h_at = w.offsets()[4] as usize;
        let hp = rd_u64(&w.data()[h_at..], 8) as *const u8;
        // SAFETY: the wire owns it.
        let hb = unsafe { std::slice::from_raw_parts(hp, 24) };
        assert_eq!((rd_i32(hb, 0), rd_i32(hb, 4), rd_i32(hb, 8), rd_i32(hb, 12), rd_i32(hb, 16)), (12, 1, 2, fd, 9));
        // the null handles are 0 sizes in the data stream, no objects: 1 + 2 per output... counted by the total above
        // SAFETY: closing the descriptor this test made.
        unsafe { libc::close(fd) };
    }

    /// The result callback as a HAL writes it (same builders), read back.
    #[test]
    fn results_read_back_with_buffers_and_inline_metadata() {
        let fd = devnull();
        let mut w = Wire::new();
        let mut elems = Node::zeroed(CAPTURE_RESULT);
        elems.put_u32(0, 42);
        elems.put_u64(8, 0);
        elems.vec_bytes(16, &[9, 8, 7]);
        let mut outs = Node::zeroed(STREAM_BUFFER);
        put_stream_buffer(&mut outs, 0, 1, 5, None);
        outs.put_u32(32, 0);
        // a release fence descriptor on the returned buffer
        outs.kids.pop();
        outs.handle(56, Some(NativeHandle { fds: vec![fd], ints: vec![] }));
        elems.vec_of(32, 1, outs);
        put_stream_buffer(&mut elems, 48, -1, 0, None);
        elems.put_u32(120, 1);
        let mut root = Node::zeroed(16);
        root.vec_of(0, 1, elems);
        w.root(root);
        let got = parse(&w, read_results).expect("a result");
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].frame, got[0].partial), (42, 1));
        assert_eq!(got[0].meta, vec![9, 8, 7]);
        assert_eq!(got[0].buffers.len(), 1);
        assert_eq!((got[0].buffers[0].stream, got[0].buffers[0].id, got[0].buffers[0].ok), (1, 5, true));
        assert_eq!(got[0].buffers[0].extra_fds.len(), 1);
        assert_eq!(got[0].buffers[0].extra_fds[0].as_raw_fd(), fd);
    }

    #[test]
    fn a_result_with_an_empty_buffer_list_and_no_metadata_reads() {
        let mut w = Wire::new();
        let mut elems = Node::zeroed(CAPTURE_RESULT);
        elems.put_u32(0, 1);
        elems.set_vec_len(16, 0);
        elems.kids.push(Kid::Child { at: 16, node: Node::default() });
        elems.set_vec_len(32, 0);
        elems.kids.push(Kid::Child { at: 32, node: Node::default() });
        put_stream_buffer(&mut elems, 48, -1, 0, None);
        let mut root = Node::zeroed(16);
        root.vec_of(0, 1, elems);
        w.root(root);
        let got = parse(&w, read_results).expect("a result");
        assert_eq!((got[0].frame, got[0].meta.len(), got[0].buffers.len()), (1, 0, 0));
    }

    #[test]
    fn notify_messages_decode() {
        let mut w = Wire::new();
        let mut elems = Node::zeroed(2 * NOTIFY_MSG);
        elems.put_u32(0, 2);
        elems.put_u32(8, 11);
        elems.put_u64(16, 123_456_789);
        elems.put_u32(NOTIFY_MSG, 1);
        elems.put_u32(NOTIFY_MSG + 8, 12);
        elems.put_i32(NOTIFY_MSG + 12, 1);
        elems.put_u32(NOTIFY_MSG + 16, 4);
        let mut root = Node::zeroed(16);
        root.vec_of(0, 2, elems);
        w.root(root);
        let got = parse(&w, read_notify).unwrap();
        assert_eq!(
            got,
            vec![
                Notify::Shutter { frame: 11, timestamp: 123_456_789 },
                Notify::Error { frame: 12, stream: 1, code: 4 }
            ]
        );
    }

    #[test]
    fn hal_streams_and_metadata_replies_decode() {
        let mut w = Wire::new();
        let mut elems = Node::zeroed(HAL_STREAM);
        elems.put_i32(0, 1);
        elems.put_i32(4, 0x23);
        elems.put_u64(8, 0x10000);
        elems.put_u64(16, 0);
        elems.put_u32(24, 4);
        let mut root = Node::zeroed(16);
        root.vec_of(0, 1, elems);
        w.root(root);
        let got = parse(&w, read_hal_streams).unwrap();
        assert_eq!(
            got,
            vec![HalStreamOut {
                id: 1,
                override_format: 0x23,
                producer_usage: 0x10000,
                consumer_usage: 0,
                max_buffers: 4
            }]
        );

        let mut w = Wire::new();
        let mut root = Node::zeroed(16);
        root.vec_bytes(0, &[1, 2, 3]);
        w.root(root);
        assert_eq!(parse(&w, read_bytes).unwrap(), vec![1, 2, 3]);
    }

    #[test]
    fn a_torn_parcel_is_refused_and_never_panics() {
        let mut w = Wire::new();
        let mut elems = Node::zeroed(CAPTURE_RESULT);
        elems.set_vec_len(16, 0);
        elems.kids.push(Kid::Child { at: 16, node: Node::default() });
        let mut root = Node::zeroed(16);
        root.vec_of(0, 1, elems);
        w.root(root);
        // the second vector, the buffers and the input buffer are missing
        assert!(parse(&w, read_results).is_none());
        assert!(parse(&Wire::new(), read_results).is_none());
        assert!(parse(&Wire::new(), read_notify).is_none());
    }

    #[test]
    fn a_queue_descriptor_decodes() {
        let fd = devnull();
        let mut w = Wire::new();
        let mut grants = Node::zeroed(3 * GRANTOR);
        for (i, (offset, extent)) in [(0u32, 8u64), (8, 8), (16, 2400)].iter().enumerate() {
            grants.put_u32(i * GRANTOR + 4, 0);
            grants.put_u32(i * GRANTOR + 8, *offset);
            grants.put_u64(i * GRANTOR + 16, *extent);
        }
        let mut root = Node::zeroed(32);
        root.vec_of(0, 3, grants);
        root.handle(16, Some(NativeHandle { fds: vec![fd], ints: vec![] }));
        root.put_u32(24, 1);
        root.put_u32(28, 1);
        w.root(root);
        let (g, fds, quantum, flags) = parse(&w, read_queue_descriptor).unwrap();
        assert_eq!(g.len(), 3);
        assert_eq!(g[2], Grantor { fd_index: 0, offset: 16, extent: 2400 });
        assert_eq!((fds.len(), quantum, flags), (1, 1, 1));
    }

    #[test]
    fn wire_tokens_and_binders_pad_to_four() {
        let mut w = Wire::new();
        w.token(c"abc");
        assert_eq!(w.data().len(), 4);
        w.token(c"abcd");
        assert_eq!(w.data().len(), 12);
        w.put_binder(0x1000, 0x1000);
        assert_eq!(w.offsets(), &[12]);
        assert_eq!(rd_u32(&w.data()[12..], 0), TYPE_BINDER);
    }
}
