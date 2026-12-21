//! Reading an export zip (SCHEMA §8.1). Strict on purpose: the exporter writes one plain shape, so
//! anything else is refused whole, before the database is touched. The reasons are fixed words, for
//! the log and the command line.

use std::collections::{HashMap, HashSet};

use nostr::{Event, JsonUtil};
use serde_json::Value;

use super::json::{self, J};

pub struct Export {
    pub sha256: String,
    pub pubkey: String,
    pub exported_at: String,
    pub complete: bool,
    /// `counts.by_type` of the manifest, checked against the records.
    pub by_type: Value,
    pub deletions: usize,
    /// By type, then `d` tag.
    pub records: Vec<Rec>,
    /// File bytes by hash, each checked.
    pub files: HashMap<String, Vec<u8>>,
}

#[derive(Clone)]
pub struct Rec {
    pub ty: String,
    pub kind: u16,
    pub d: String,
    pub event_id: String,
    pub created_at: u64,
    pub status: Status,
    pub data: Option<J>,
    /// From the signed event.
    pub tags: Vec<Vec<String>>,
    pub deleted_by_kind5: bool,
    pub versions: u64,
    pub secret_fields: Vec<String>,
    pub redacted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Status {
    Live,
    Tombstoned,
    Failed,
}

type Refused = &'static str;

pub fn is_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The entries of a STORE-only zip whose parts fill it exactly, in order.
fn entries(zip: &[u8]) -> Result<Vec<(&str, &[u8])>, Refused> {
    const BAD: Refused = "layout";
    let le = |at: usize, n: usize| -> Result<usize, Refused> { Ok(zip.get(at..at + n).ok_or(BAD)?.iter().rev().fold(0, |a, b| a << 8 | *b as usize)) };
    let end = zip.len().checked_sub(22).ok_or(BAD)?;
    // No comment, one disk, so the end record is the last 22 bytes. All-ones values mean ZIP64.
    if le(end, 4)? != 0x0605_4b50 || le(end + 4, 4)? != 0 || le(end + 20, 2)? != 0 || le(end + 8, 2)? != le(end + 10, 2)? || le(end + 10, 2)? == 0xffff {
        return Err(BAD);
    }
    let (count, size, start) = (le(end + 10, 2)?, le(end + 12, 4)?, le(end + 16, 4)?);
    if start + size != end {
        return Err(BAD);
    }
    let (mut out, mut names, mut at, mut next) = (vec![], HashSet::new(), start, 0);
    for _ in 0..count {
        let (flags, method, crc, packed, len) = (le(at + 8, 2)?, le(at + 10, 2)?, le(at + 16, 4)?, le(at + 20, 4)?, le(at + 24, 4)?);
        let (nl, xl, cl, local) = (le(at + 28, 2)?, le(at + 30, 2)?, le(at + 32, 2)?, le(at + 42, 4)?);
        let name = zip.get(at + 46..at + 46 + nl).ok_or(BAD)?;
        // Bit 11 (UTF-8 names) is the only flag the exporter's entries may carry.
        if le(at, 4)? != 0x0201_4b50 || flags & !0x0800 != 0 || method != 0 || packed != len || xl != 0 || cl != 0 || local != next {
            return Err(BAD);
        }
        let same = le(local, 4)? == 0x0403_4b50
            && (le(local + 6, 2)?, le(local + 8, 2)?, le(local + 14, 4)?, le(local + 18, 4)?, le(local + 22, 4)?) == (flags, method, crc, packed, len)
            && (le(local + 26, 2)?, le(local + 28, 2)?) == (nl, 0)
            && zip.get(local + 30..local + 30 + nl) == Some(name);
        let data = zip.get(local + 30 + nl..local + 30 + nl + len).ok_or(BAD)?;
        if !same || crc32(data) as usize != crc {
            return Err(BAD);
        }
        let name = std::str::from_utf8(name).map_err(|_| "entry name")?;
        let known = matches!(name, "raw.jsonl" | "records.json" | "manifest.json") || name.strip_prefix("files/").is_some_and(is_hash);
        if !known || !names.insert(name) {
            return Err("entry name");
        }
        out.push((name, data));
        next = local + 30 + nl + len;
        at += 46 + nl;
    }
    if next != start || at != end {
        return Err(BAD);
    }
    Ok(out)
}

fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| std::array::from_fn(|i| (0..8).fold(i as u32, |c, _| if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 })));
    !data.iter().fold(!0u32, |c, b| t[((c ^ *b as u32) & 0xff) as usize] ^ (c >> 8))
}

/// EXPORT_FORMAT's type of an address.
pub fn type_of(kind: u16, d: &str) -> String {
    if kind == 37004 {
        return "cypherlog_subscription".into();
    }
    if d.starts_with("subscription:") {
        return "subscription_legacy".into();
    }
    let mut parts = d.strip_prefix("fiatlife/").unwrap_or(d).split('/');
    match (parts.next().unwrap_or(""), parts.next()) {
        ("settings", Some(s)) => format!("settings/{s}"),
        (t, _) => t.to_string(),
    }
}

fn record(ty: &str, r: &J, events: &HashMap<String, Event>, pubkey: &str) -> Result<Rec, Refused> {
    const BAD: Refused = "records";
    let text = |k: &str| r.get(k).and_then(J::str).ok_or(BAD);
    let list = |k: &str| r.get(k).and_then(J::arr).ok_or(BAD);
    let status = match text("status")? {
        "live" => Status::Live,
        "tombstoned" => Status::Tombstoned,
        "failed" => Status::Failed,
        _ => return Err(BAD),
    };
    let kind = r.get("kind").and_then(J::int).and_then(|k| u16::try_from(k).ok()).ok_or(BAD)?;
    let (d, event_id) = (text("d_tag")?.to_string(), text("event_id")?.to_string());
    let e = events.get(&event_id).ok_or("events")?;
    if e.pubkey.to_hex() != pubkey || e.kind.as_u16() != kind || e.tags.identifier().unwrap_or("") != d {
        return Err("events");
    }
    if type_of(kind, &d) != ty {
        return Err(BAD);
    }
    let data = r.get("data").filter(|d| **d != J::Null).cloned();
    // Belt and braces: a tombstone the exporter somehow called live stays dead (F4).
    let dead = data.as_ref().and_then(|d| d.get("deleted")) == Some(&J::Bool(true));
    Ok(Rec {
        ty: ty.into(),
        kind,
        d,
        event_id,
        created_at: e.created_at.as_secs(),
        status: if status == Status::Live && dead { Status::Tombstoned } else { status },
        data,
        tags: e.tags.iter().map(|t| t.as_slice().to_vec()).collect(),
        deleted_by_kind5: !list("deleted_by")?.is_empty(),
        versions: r.get("versions").and_then(J::int).and_then(|n| u64::try_from(n).ok()).filter(|n| *n > 0).ok_or(BAD)?,
        secret_fields: list("secret_fields")?.iter().filter_map(|s| s.str().map(str::to_string)).collect(),
        redacted: r.get("redacted") == Some(&J::Bool(true)),
    })
}

/// Read and check a whole export.
pub fn read(zip: &[u8]) -> Result<Export, Refused> {
    let mut parts: HashMap<&str, &[u8]> = entries(zip)?.into_iter().collect();
    let mut part = |n: &str| parts.remove(n).ok_or("missing part");
    let (raw, records, manifest) = (part("raw.jsonl")?, part("records.json")?, part("manifest.json")?);
    let doc = json::parse(records).ok_or("format")?;
    let manifest = json::parse(manifest).ok_or("format")?.value("", &mut Default::default());
    if doc.get("format").and_then(J::int) != Some(1) || manifest["format"] != 1 {
        return Err("format");
    }
    let pubkey = doc.get("pubkey").and_then(J::str).ok_or("format")?.to_string();
    if manifest["pubkey"] != pubkey.as_str() || !is_hash(&pubkey) {
        return Err("pubkey");
    }
    let exported_at = manifest["exported_at"].as_str().and_then(homebrew_server::clock::normalize_utc).ok_or("format")?;

    let mut events = HashMap::new();
    for line in std::str::from_utf8(raw).map_err(|_| "events")?.lines() {
        let e = Event::from_json(line).ok().filter(|e| e.verify().is_ok()).ok_or("events")?;
        events.insert(e.id.to_hex(), e);
    }

    let Some(J::Obj(types)) = doc.get("types") else { return Err("format") };
    let mut out = vec![];
    let mut seen = HashSet::new();
    let mut counted = serde_json::Map::new();
    for (ty, list) in types {
        let list = list.arr().ok_or("format")?;
        // [records, live, tombstoned, failed, deleted_by_kind5, versions], as the file says them.
        let mut n = [0u64; 6];
        for r in list {
            let said = r.get("status").and_then(J::str).and_then(|s| ["live", "tombstoned", "failed"].iter().position(|k| *k == s)).ok_or("records")?;
            n[0] += 1;
            n[1 + said] += 1;
            n[4] += r.get("deleted_by").and_then(J::arr).is_some_and(|a| !a.is_empty()) as u64;
            n[5] += r.get("versions").and_then(J::int).unwrap_or(0) as u64;
        }
        counted.insert(ty.clone(), serde_json::json!({"records": n[0], "live": n[1], "tombstoned": n[2], "failed": n[3], "deleted_by_kind5": n[4], "versions": n[5]}));
    }
    let by_type = manifest["counts"]["by_type"].clone();
    if by_type != Value::Object(counted) {
        return Err("counts");
    }
    for (ty, list) in types {
        for r in list.arr().unwrap_or(&[]) {
            let r = record(ty, r, &events, &pubkey)?;
            if !seen.insert((r.kind, r.d.clone())) {
                return Err("records");
            }
            out.push(r);
        }
    }
    out.sort_by(|a, b| (&a.ty, &a.d).cmp(&(&b.ty, &b.d)));

    let mut files = HashMap::new();
    for (name, bytes) in parts {
        let hash = name.trim_start_matches("files/");
        if homebrew_server::util::sha256_hex(bytes) != hash {
            return Err("file hash");
        }
        files.insert(hash.to_string(), bytes.to_vec());
    }
    Ok(Export {
        sha256: homebrew_server::util::sha256_hex(zip),
        pubkey,
        exported_at,
        complete: manifest["complete"] == true,
        by_type,
        deletions: doc.get("deletions").and_then(J::arr).map_or(0, <[J]>::len),
        records: out,
        files,
    })
}
