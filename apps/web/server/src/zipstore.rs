//! Minimal in-memory ZIP writer (method STORE, no compression) for the data
//! export. Hand-rolled so the export adds no crates: the Docker build pins an
//! older Rust toolchain, and the format here is small enough to check by eye.
//!
//! Limits: at most 65 535 entries and 4 GiB in total (no ZIP64). Exceeding
//! either is an error, never a silently truncated archive.

use std::collections::HashSet;

use anyhow::anyhow;

/// CRC-32 (IEEE 802.3, reflected, polynomial 0xEDB88320), as ZIP requires.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Civil UTC date and time for a Unix time: (year, month, day, hour, minute, second).
/// Howard Hinnant's `civil_from_days`.
pub fn civil_utc(unix_secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = unix_secs.div_euclid(86_400);
    let secs = unix_secs.rem_euclid(86_400) as u32;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, secs / 3_600, (secs / 60) % 60, secs % 60)
}

const MAX_ENTRIES: usize = 0xFFFF;
const MAX_OFFSET: usize = 0xFFFF_FFFE;

pub struct ZipWriter {
    buf: Vec<u8>,
    central: Vec<u8>,
    names: HashSet<String>,
    dos_time: u16,
    dos_date: u16,
}

fn put16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && name
            .split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

impl ZipWriter {
    /// `unix_secs` stamps every entry's modification time (UTC).
    pub fn new(unix_secs: i64) -> Self {
        let (y, mo, d, h, mi, s) = civil_utc(unix_secs);
        // DOS dates start in 1980; clamp rather than wrap.
        let (dos_time, dos_date) = if y < 1980 {
            (0, (1 << 5) | 1)
        } else {
            (
                ((h << 11) | (mi << 5) | (s / 2)) as u16,
                ((((y - 1980).min(127)) as u32) << 9 | (mo << 5) | d) as u16,
            )
        };
        Self {
            buf: Vec::new(),
            central: Vec::new(),
            names: HashSet::new(),
            dos_time,
            dos_date,
        }
    }

    pub fn add(&mut self, name: &str, data: &[u8]) -> anyhow::Result<()> {
        if !safe_name(name) {
            return Err(anyhow!("unsafe zip entry name {name:?}"));
        }
        if self.names.contains(name) {
            return Err(anyhow!("duplicate zip entry {name:?}"));
        }
        if self.names.len() >= MAX_ENTRIES {
            return Err(anyhow!(
                "export has more than {MAX_ENTRIES} files; zip64 is not supported"
            ));
        }
        let name_bytes = name.as_bytes();
        let offset = self.buf.len();
        let end = offset + 30 + name_bytes.len() + data.len();
        if end > MAX_OFFSET || name_bytes.len() > 0xFFFF {
            return Err(anyhow!(
                "export is larger than 4 GiB; zip64 is not supported"
            ));
        }
        let crc = crc32(data);
        let size = data.len() as u32;
        // Bit 11: names are UTF-8.
        let flags: u16 = 1 << 11;

        let local = &mut self.buf;
        put32(local, 0x0403_4b50);
        put16(local, 20); // version needed: 2.0
        put16(local, flags);
        put16(local, 0); // method: STORE
        put16(local, self.dos_time);
        put16(local, self.dos_date);
        put32(local, crc);
        put32(local, size);
        put32(local, size);
        put16(local, name_bytes.len() as u16);
        put16(local, 0); // extra length
        local.extend_from_slice(name_bytes);
        local.extend_from_slice(data);

        let cd = &mut self.central;
        put32(cd, 0x0201_4b50);
        put16(cd, (3 << 8) | 20); // made by: Unix, 2.0
        put16(cd, 20);
        put16(cd, flags);
        put16(cd, 0);
        put16(cd, self.dos_time);
        put16(cd, self.dos_date);
        put32(cd, crc);
        put32(cd, size);
        put32(cd, size);
        put16(cd, name_bytes.len() as u16);
        put16(cd, 0); // extra
        put16(cd, 0); // comment
        put16(cd, 0); // disk number
        put16(cd, 0); // internal attributes
        put32(cd, 0o100600 << 16); // external: regular file, owner read/write
        put32(cd, offset as u32);
        cd.extend_from_slice(name_bytes);

        self.names.insert(name.to_string());
        Ok(())
    }

    pub fn finish(mut self) -> anyhow::Result<Vec<u8>> {
        let cd_offset = self.buf.len();
        let cd_size = self.central.len();
        if cd_offset + cd_size + 22 > MAX_OFFSET {
            return Err(anyhow!(
                "export is larger than 4 GiB; zip64 is not supported"
            ));
        }
        let count = self.names.len() as u16;
        self.buf.append(&mut self.central);
        let out = &mut self.buf;
        put32(out, 0x0605_4b50);
        put16(out, 0); // this disk
        put16(out, 0); // disk with central directory
        put16(out, count);
        put16(out, count);
        put32(out, cd_size as u32);
        put32(out, cd_offset as u32);
        put16(out, 0); // comment length
        Ok(self.buf)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn u16_at(b: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([b[at], b[at + 1]])
    }

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    /// Independent reader: walks the central directory from the end-of-central-
    /// directory record and checks each local header against it.
    /// Returns (name, data) in archive order.
    pub(crate) fn read_zip(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
        assert!(zip.len() >= 22, "too short for EOCD");
        let eocd = zip.len() - 22;
        assert_eq!(u32_at(zip, eocd), 0x0605_4b50, "EOCD signature");
        let count = u16_at(zip, eocd + 10) as usize;
        assert_eq!(
            count,
            u16_at(zip, eocd + 8) as usize,
            "entries on disk == total"
        );
        let cd_size = u32_at(zip, eocd + 12) as usize;
        let cd_off = u32_at(zip, eocd + 16) as usize;
        assert_eq!(cd_off + cd_size, eocd, "central directory ends at EOCD");

        let mut out = Vec::new();
        let mut p = cd_off;
        for _ in 0..count {
            assert_eq!(u32_at(zip, p), 0x0201_4b50, "central header signature");
            assert_eq!(u16_at(zip, p + 10), 0, "method STORE");
            let crc = u32_at(zip, p + 16);
            let csize = u32_at(zip, p + 20) as usize;
            let usize_ = u32_at(zip, p + 24) as usize;
            assert_eq!(csize, usize_, "stored: sizes equal");
            let name_len = u16_at(zip, p + 28) as usize;
            let extra_len = u16_at(zip, p + 30) as usize;
            let comment_len = u16_at(zip, p + 32) as usize;
            let local = u32_at(zip, p + 42) as usize;
            let name = String::from_utf8(zip[p + 46..p + 46 + name_len].to_vec()).unwrap();

            assert_eq!(u32_at(zip, local), 0x0403_4b50, "local header signature");
            assert_eq!(u32_at(zip, local + 14), crc, "local crc == central crc");
            assert_eq!(u32_at(zip, local + 18) as usize, csize);
            let lname_len = u16_at(zip, local + 26) as usize;
            let lextra_len = u16_at(zip, local + 28) as usize;
            assert_eq!(&zip[local + 30..local + 30 + lname_len], name.as_bytes());
            let data_at = local + 30 + lname_len + lextra_len;
            let data = zip[data_at..data_at + csize].to_vec();
            assert_eq!(crc32(&data), crc, "crc of {name}");
            out.push((name, data));
            p += 46 + name_len + extra_len + comment_len;
        }
        assert_eq!(p, eocd, "central directory fully consumed");
        out
    }

    #[test]
    fn crc32_matches_standard_check_values() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(
            crc32(b"The quick brown fox jumps over the lazy dog"),
            0x414F_A339
        );
    }

    #[test]
    fn writes_entries_an_independent_reader_can_read_back() {
        let mut zip = ZipWriter::new(1_766_000_000);
        let big: Vec<u8> = (0..70_000u32).map(|i| (i % 251) as u8).collect();
        zip.add("raw.jsonl", b"{\"a\":1}\n").unwrap();
        zip.add("files/abc", &big).unwrap();
        zip.add("empty.txt", b"").unwrap();
        let bytes = zip.finish().unwrap();

        let entries = read_zip(&bytes);
        let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["raw.jsonl", "files/abc", "empty.txt"]);
        assert_eq!(entries[0].1, b"{\"a\":1}\n");
        assert_eq!(entries[1].1, big);
        assert!(entries[2].1.is_empty());
    }

    #[test]
    fn rejects_duplicate_and_unsafe_names() {
        let mut zip = ZipWriter::new(0);
        zip.add("a", b"1").unwrap();
        assert!(zip.add("a", b"2").is_err(), "duplicate name");
        assert!(zip.add("", b"x").is_err(), "empty name");
        assert!(zip.add("/abs", b"x").is_err(), "absolute path");
        assert!(zip.add("../up", b"x").is_err(), "parent traversal");
        assert!(zip.add("files/../up", b"x").is_err(), "inner traversal");
    }

    #[test]
    fn stamps_dos_time_from_unix_seconds() {
        // 2026-12-20T14:30:10Z
        let mut zip = ZipWriter::new(1_797_777_010);
        zip.add("a", b"1").unwrap();
        let bytes = zip.finish().unwrap();
        let time = u16_at(&bytes, 10);
        let date = u16_at(&bytes, 12);
        assert_eq!(time, (14 << 11) | (30 << 5) | (10 / 2));
        assert_eq!(date, ((2026 - 1980) << 9) | (12 << 5) | 20);
    }
}
