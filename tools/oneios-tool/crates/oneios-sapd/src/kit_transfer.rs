//! The phone's edges of `oneios-tool sapd kit-fetch`: the network and the zstd decoder, over what the tool
//! already has. `kit.rs` holds the command and needs a [`KitIo`]; this module is the implementation the phone's
//! `oneios-tool` uses:
//!
//! - the network is `oneios_image::transfer` (ureq, the short try per address, the tries after a drop, byte
//!   ranges): the path `remotezip`, `image fetch` and `serve`'s downloads take;
//! - the zstd stream is read with `ruzstd`, a pure Rust decoder: the phone has no `zstd` program to shell out to
//!   (the host paths still use the program, `kit::zstd_program`).
//!
//! `oneios-tool` dispatches `sapd kit-fetch` to [`main`].

use std::io::Read;
use std::path::Path;

use anyhow::{anyhow, Context, Result};

use crate::kit::{main_with, KitIo, KitSource};

/// The phone's [`KitIo`].
pub struct TransferIo;

struct TransferSource(oneios_image::transfer::Source);

impl KitSource for TransferSource {
    fn size(&self) -> u64 {
        self.0.size
    }

    fn read(&self, start: u64, end: u64) -> Result<Vec<u8>> {
        self.0.read(start, end).map_err(|e| anyhow!("{e}"))
    }
}

impl KitIo for TransferIo {
    fn open(&self, url: &str) -> Result<Box<dyn KitSource>> {
        let source = oneios_image::transfer::Source::open(url).map_err(|e| anyhow!("{e}"))?;
        Ok(Box::new(TransferSource(source)))
    }

    fn download(&self, url: &str, dest: &Path) -> Result<()> {
        // `transfer::download` writes `OUT.part` and leaves it to the caller to name it.
        let out = dest.to_string_lossy().into_owned();
        let part = format!("{out}.part");
        oneios_image::transfer::download(url, &out, 1, oneios_image::transfer::CHUNK, None, &|_| Ok(()), &|_| {})
            .map_err(|e| anyhow!("{e}"))?;
        std::fs::rename(&part, dest).with_context(|| format!("{part} -> {}", dest.display()))
    }

    fn zstd(&self, path: &Path) -> Result<Box<dyn Read>> {
        let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
        let decoder = ruzstd::decoding::StreamingDecoder::new(std::io::BufReader::new(file))
            .map_err(|e| anyhow!("{}: not a zstd stream ({e})", path.display()))?;
        Ok(Box::new(decoder))
    }
}

/// `oneios-tool sapd kit-fetch ARGS...`; returns the exit status (0 placed or nothing to do, 1 `@@KIT error:`,
/// 3 a wrong command line).
pub fn main(args: &[String]) -> i32 {
    main_with(&TransferIo, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("oneios-kit-transfer-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The kit's archive as the release lane packs it (`zstd -19`) is read without a `zstd` program: this is the
    /// phone's path, and the phone is not known to have one.
    #[test]
    fn a_kit_archive_packed_at_level_19_is_read_without_the_program() {
        let dir = temp("zstd");
        let plain = dir.join("kit.tar");
        let packed = dir.join("kit.tar.zst");
        let body: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&plain, &body).unwrap();
        let status =
            std::process::Command::new("zstd").args(["-q", "-19", "-f", "-o"]).arg(&packed).arg(&plain).status();
        match status {
            Ok(s) if s.success() => {
                let mut got = Vec::new();
                TransferIo.zstd(&packed).unwrap().read_to_end(&mut got).unwrap();
                assert_eq!(got, body);
            }
            _ => eprintln!("skipped: no zstd program to pack with"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_is_not_a_zstd_stream_is_refused_by_name() {
        let dir = temp("plain");
        let path = dir.join("kit.tar.zst");
        std::fs::write(&path, b"this is not a zstd frame").unwrap();
        let err = TransferIo.zstd(&path).err().expect("a plain file is not a zstd stream");
        assert!(err.to_string().contains("kit.tar.zst"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
