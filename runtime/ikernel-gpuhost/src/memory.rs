// SPDX-License-Identifier: GPL-3.0-or-later

//! The same physical headroom test for large region grants and Android PSI notifications.
use std::io::{self, Read, Seek};

pub fn return_reserve() -> u64 {
    std::env::var("ONEIOS_RETURN_RESERVE_BYTES").ok().and_then(|s| s.parse().ok()).unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub available: u64,
    total: u64,
}

impl Memory {
    pub fn parse(info: &str) -> Option<Self> {
        let bytes = |key| {
            let mut entries = info.lines().filter_map(|line| line.strip_prefix(key));
            let mut fields = entries.next()?.split_whitespace();
            let n = fields.next()?.parse::<u64>().ok()?.checked_mul(1024)?;
            (entries.next().is_none() && fields.next()? == "kB" && fields.next().is_none()).then_some(n)
        };
        let total = bytes("MemTotal:")?;
        let available = bytes("MemAvailable:")?;
        (total != 0 && available <= total).then_some(Self { available, total })
    }

    // No heap allocation on the PSI worker, or on the GPU client's allocation path.
    pub fn read(info: &mut (impl Read + Seek)) -> io::Result<Option<Self>> {
        info.rewind()?;
        let mut buf = [0; 4096];
        let mut used = 0;
        while used < buf.len() {
            match info.read(&mut buf[used..]) {
                Ok(0) => break,
                Ok(n) => used += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        // Ignore a partial line at the end. Both fields precede all large tables in meminfo.
        let Some(end) = buf[..used].iter().rposition(|&b| b == b'\n') else { return Ok(None) };
        Ok(std::str::from_utf8(&buf[..end]).ok().and_then(Self::parse))
    }

    pub fn low(self, reserve: u64) -> bool {
        self.available <= reserve || u128::from(self.available) * 100 < u128::from(self.total) * 12
    }

    pub fn admits(self, additional: u64, reserve: u64) -> bool {
        self.available.checked_sub(additional).is_some_and(|available| !Self { available, ..self }.low(reserve))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuse_missing_inconsistent_or_overflowed_evidence() {
        for bad in [
            "MemTotal: 2 kB\nMemFree: 1 kB",
            "MemTotal: 2 kB\nMemAvailable: 1 kB\nMemAvailable: 1 kB",
            "MemTotal: 2 kB\nMemAvailable: 3 kB",
            "MemTotal: 18446744073709551615 kB\nMemAvailable: 2 kB",
        ] {
            assert_eq!(Memory::parse(bad), None);
        }
    }

    #[test]
    fn keep_both_return_and_pressure_headroom() {
        let sample = Memory { available: 3000 << 20, total: 11084 << 20 };
        assert!(sample.admits(573734912, 2048 << 20));
        assert!(!sample.admits(952 << 20, 2048 << 20));
        assert!(!sample.admits(1800 << 20, 512 << 20));
        assert!(!sample.admits(u64::MAX, 0));
    }
}
