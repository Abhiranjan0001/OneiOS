// SPDX-License-Identifier: GPL-3.0-or-later

//! NativeAdreno ABI v2 Method 21 framing, from UniXNU/Adreno740
//! 0bd6c5e4528833401bd635224862c3f111587866 (NativeAdrenoABI.h).
//! Validating framing does not authorize a buffer handle, GPU address or fence.

use std::io::{self, Read};

const HEADER_BYTES: usize = 48;
const ENTRY_BYTES: usize = 24;
const MAX_BUFFERS: u32 = 32;
const MAX_ACCESSES: u32 = 160;
const MAX_ENTRIES: u32 = 168;
const MAX_BYTES: usize = HEADER_BYTES + MAX_ENTRIES as usize * ENTRY_BYTES;
const KNOWN_FLAGS: u32 = 0x0000_ff07;

#[derive(Debug, PartialEq, Eq)]
pub struct ManifestShape {
    pub buffers: u32,
    pub accesses: u32,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Check the wire format of the request body, after the IOKit method envelope.
pub fn check_manifest_flex(input: impl Read) -> io::Result<ManifestShape> {
    let mut body = Vec::new();
    input.take(MAX_BYTES as u64 + 1).read_to_end(&mut body)?;
    let header = body.get(..HEADER_BYTES).ok_or_else(|| invalid("truncated manifest header"))?;
    let buffers = u32::from_le_bytes(header[0..4].try_into().unwrap());
    let accesses = u32::from_le_bytes(header[4..8].try_into().unwrap());
    let flags = u32::from_le_bytes(header[8..12].try_into().unwrap());
    let reserved = u32::from_le_bytes(header[12..16].try_into().unwrap());
    if !(1..=MAX_BUFFERS).contains(&buffers)
        || accesses > MAX_ACCESSES
        || buffers + accesses > MAX_ENTRIES
        || flags & !KNOWN_FLAGS != 0
        || reserved != 0
    {
        return Err(invalid("invalid manifest counts, flags or reserved field"));
    }
    if body.len() != HEADER_BYTES + (buffers + accesses) as usize * ENTRY_BYTES {
        return Err(invalid("manifest length does not match its counts"));
    }
    Ok(ManifestShape { buffers, accesses })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(buffers: u32, accesses: u32, length: usize) -> Vec<u8> {
        let mut data = vec![0; length];
        data[0..4].copy_from_slice(&buffers.to_le_bytes());
        data[4..8].copy_from_slice(&accesses.to_le_bytes());
        data
    }

    #[test]
    fn accepts_the_largest_legal_request() {
        let data = request(8, 160, 4080);
        assert_eq!(check_manifest_flex(&data[..]).unwrap(), ManifestShape { buffers: 8, accesses: 160 });
    }

    #[test]
    fn rejects_truncation_excess_entries_and_reserved_fields() {
        for (buffers, accesses, length) in [(1, 0, 48), (1, 0, 73), (9, 160, 4104), (u32::MAX, 0, 48)] {
            assert!(check_manifest_flex(&request(buffers, accesses, length)[..]).is_err());
        }
        let mut data = request(1, 0, 72);
        data[12] = 1;
        assert!(check_manifest_flex(&data[..]).is_err());
        data[12] = 0;
        data[8] = 0x80;
        assert!(check_manifest_flex(&data[..]).is_err());
        assert!(check_manifest_flex(&data[..47]).is_err());
    }
}
