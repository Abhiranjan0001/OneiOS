// SPDX-License-Identifier: GPL-3.0-or-later

//! Snapshot the guest's spawn arguments before changing process or descriptor state.

use super::*;

fn bytes(addr: u64, dst: &mut [u8]) -> Result<(), c_int> {
    if dst.is_empty() || trap::copy_in(dst.as_mut_ptr().cast(), addr, dst.len()) {
        Ok(())
    } else {
        Err(d::EFAULT_)
    }
}

pub(super) fn path(addr: u64) -> Result<CString, c_int> {
    let mut name = [0; crate::bsd_fs::K_DARWIN_PATH_MAX];
    let err = crate::bsd_fs::copy_in_path(addr, &mut name);
    if err != 0 {
        return Err(err);
    }
    Ok(cbuf(&name).to_owned())
}

pub(super) fn strings(arr: u64) -> Result<Vec<CString>, c_int> {
    const E2BIG: c_int = 7;
    let mut args = Vec::new();
    if arr == 0 {
        return Ok(args);
    }
    let mut remaining = 1024 * 1024; // kern.argmax
    let mut page = [0; 4096];
    let mut cached = None;
    let mut slot = arr;
    loop {
        let mut word = [0; 8];
        bytes(slot, &mut word)?;
        let mut ptr = u64::from_ne_bytes(word);
        if ptr == 0 {
            return Ok(args);
        }
        if args.len() == 65536 {
            return Err(E2BIG);
        }
        let mut buf = Vec::new();
        loop {
            if remaining == 0 {
                return Err(E2BIG);
            }
            let base = ptr & !4095;
            if cached != Some(base) {
                bytes(base, &mut page)?;
                cached = Some(base);
            }
            let start = (ptr - base) as usize;
            let piece = &page[start..4096.min(start + remaining)];
            if let Some(end) = piece.iter().position(|b| *b == 0) {
                remaining -= end + 1;
                buf.extend_from_slice(&piece[..end]);
                args.push(CString::new(buf).map_err(|_| d::EINVAL_)?);
                break;
            }
            buf.extend_from_slice(piece);
            remaining -= piece.len();
            ptr = ptr.checked_add(piece.len() as u64).ok_or(d::EFAULT_)?;
        }
        slot = slot.checked_add(8).ok_or(d::EFAULT_)?;
    }
}

fn actions(addr: u64, size: u64, file: bool) -> Result<Vec<u8>, c_int> {
    let stride = if file { 1040 } else { 24 };
    if (file && size == 0) || (!file && addr == 0) {
        return Ok(Vec::new());
    }
    if file && size < 8 {
        return Err(d::EINVAL_);
    }
    let mut hdr = [0; 8];
    bytes(addr, &mut hdr)?;
    let count = usize::try_from(i32::from_ne_bytes(hdr[4..].try_into().unwrap())).map_err(|_| d::EINVAL_)?;
    if file && (count > 256 || (count * stride) as u64 > size - 8) {
        return Err(d::EINVAL_);
    }
    let mut data = vec![0; count.min(4096) * stride];
    bytes(addr + 8, &mut data)?;
    if file {
        for action in data.chunks_exact(1040) {
            let offset = match i32::from_ne_bytes(action[..4].try_into().unwrap()) {
                0 => 14,
                5 => 8,
                _ => continue,
            };
            if !action[offset..].contains(&0) {
                return Err(d::ENAMETOOLONG_);
            }
        }
    }
    Ok(data)
}

#[derive(Default)]
pub(super) struct Args {
    pub files: Vec<u8>,
    pub ports: Vec<u8>,
    pub attr: [u8; 16],
    pub proc_type: u32,
    pub jetsam_flags: u16,
    pub priority: i32,
    pub persona: Option<[u32; 4]>,
    pub coal: [u64; 2],
    pub sandbox: bool,
    pub container: Option<CString>,
}

impl Args {
    pub(super) fn read(addr: u64) -> Result<Self, c_int> {
        let mut args = Self::default();
        if addr == 0 {
            return Ok(args);
        }
        let mut desc = [0u64; 12];
        if !trap::copy_in(desc.as_mut_ptr().cast(), addr, core::mem::size_of_val(&desc)) {
            return Err(d::EFAULT_);
        }
        if desc[0] != 0 {
            if desc[0] < 16 {
                return Err(d::EINVAL_);
            }
            let wanted = match desc[0] {
                16..=39 => 16,
                40..=71 => 40,
                _ => 72,
            };
            let mut buf = [0; 72];
            bytes(desc[1], &mut buf[..wanted])?;
            args.attr.copy_from_slice(&buf[..16]);
            args.proc_type = u32::from_ne_bytes(buf[36..40].try_into().unwrap()) & 0xf00;
            args.jetsam_flags = u16::from_ne_bytes(buf[64..66].try_into().unwrap());
            args.priority = i32::from_ne_bytes(buf[68..].try_into().unwrap());
        }
        args.files = actions(desc[3], desc[2], true)?;
        args.ports = actions(desc[5], desc[4], false)?;
        if desc[8] >= 48 && desc[9] != 0 {
            let mut coal = [0u64; 6];
            if !trap::copy_in(coal.as_mut_ptr().cast(), desc[9], 48) {
                return Err(d::EFAULT_);
            }
            args.coal = [coal[0], coal[3]];
        }
        if desc[10] >= 16 && desc[11] != 0 {
            let mut persona = [0u32; 4];
            if !trap::copy_in(persona.as_mut_ptr().cast(), desc[11], 16) {
                return Err(d::EFAULT_);
            }
            args.persona = Some(persona);
        }
        if desc[6] >= 8 && desc[7] != 0 && !identity::mac() {
            args.policies(desc[7], desc[6])?;
        }
        Ok(args)
    }
    fn policies(&mut self, addr: u64, size: u64) -> Result<(), c_int> {
        let mut hdr = [0; 8];
        bytes(addr, &mut hdr)?;
        let count = i32::from_ne_bytes(hdr[4..].try_into().unwrap()).max(0) as u64;
        for i in 0..count.min((size - 8) / 144) {
            let mut entry = [0; 144];
            bytes(addr + 8 + i * 144, &mut entry)?;
            if !entry.starts_with(b"Sandbox\0") {
                continue;
            }
            self.sandbox = true;
            let data = u64::from_ne_bytes(entry[128..136].try_into().unwrap());
            let len = u64::from_ne_bytes(entry[136..].try_into().unwrap());
            if data == 0 || len <= 0x50 {
                continue;
            }
            let mut header = [0; 16];
            bytes(data, &mut header)?;
            let n = u32::from_ne_bytes(header[12..].try_into().unwrap()) as usize;
            let mut name = [0; crate::bsd_fs::K_DARWIN_PATH_MAX];
            if n > 0 && n < name.len() && n as u64 <= len - 0x50 {
                bytes(data + 0x50, &mut name[..n])?;
            } else {
                let max = name.len().min((len - 0x50) as usize);
                let err = crate::bsd_fs::copy_in_path(data + 0x50, &mut name[..max]);
                if err == d::EFAULT_ {
                    return Err(err);
                }
                if name[0] != b'/' || !name.contains(&0) {
                    continue;
                }
            }
            self.container = Some(cbuf(&name).to_owned());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spawn_arguments_are_checked_before_use() {
        assert!(matches!(Args::read(u64::MAX), Err(d::EFAULT_)));
        assert_eq!(strings(u64::MAX), Err(d::EFAULT_));
        assert_eq!(path(0), Err(d::EFAULT_));
        let page = vm::test_guest_page();
        // SAFETY: test_guest_page maps a private writable guest page.
        unsafe {
            let p = page as *mut u64;
            *p = 8;
            assert!(matches!(Args::read(page), Err(d::EINVAL_)));
            *p = 16;
            assert!(matches!(Args::read(page), Err(d::EFAULT_)));
            *p.add(1) = page + 128;
            *((page + 192) as *mut u16) = 0x8001;
            assert_eq!(Args::read(page).unwrap().jetsam_flags, 0);
            *p = 72;
            assert_eq!(Args::read(page).unwrap().jetsam_flags, 0x8001);
            *p.add(1) = 0;
            *p = page + 4095;
            *((page + 4095) as *mut u8) = b'x';
            assert_eq!(strings(page).unwrap(), [c"x".to_owned()]);
            *p = 1 << 32;
            assert_eq!(actions(page, 8, true), Err(d::EINVAL_));
            assert_eq!(actions(page, 1048, true).unwrap().len(), 1040);
            ptr::write_bytes((page + 8 + 14) as *mut u8, 1, 1040 - 14);
            assert_eq!(actions(page, 1048, true), Err(d::ENAMETOOLONG_));
        }
    }
}
