//! "Export everything": one zip with every FiatLife event on every configured
//! relay, the decrypted latest version of each record, every Blossom blob the
//! records reference, and a manifest saying what is and is not in it.
//!
//! The format is specified in `docs/EXPORT_FORMAT.md`; FiatLife's rebuilt
//! server imports it, so change it only together with that document and
//! `FORMAT_VERSION`.
//!
//! Privacy: the zip (and `records.json` in it, which is plaintext financial
//! data) is built in memory and only ever returned to the browser. Nothing
//! here writes to disk or logs record contents; log lines carry counts only.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::Future;

use anyhow::anyhow;
use nostr::Keys;
use serde::Serialize;
use serde_json::value::RawValue;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::export_relay::{fetch_relay, FetchTuning, RawEvent, RejectedEvent, RelayFetchResult};
use crate::nostr_support::decrypt_from_self;
use crate::relay_raw::RelayConnectOptions;
use crate::zipstore::{civil_utc, ZipWriter};

pub const FORMAT_VERSION: u32 = 1;
pub const KIND_APP_DATA: u16 = 30078;
pub const KIND_CYPHERLOG_SUBSCRIPTION: u16 = 37004;
pub const KIND_DELETION: u16 = 5;
/// Kinds read from every relay, in this order.
pub const EXPORT_KINDS: [u16; 3] = [KIND_APP_DATA, KIND_CYPHERLOG_SUBSCRIPTION, KIND_DELETION];

const FIATLIFE_PREFIX: &str = "fiatlife/";
const LEGACY_SUBSCRIPTION_PREFIX: &str = "subscription:";
const SIMPLEFIN_D_TAG: &str = "fiatlife/settings/simplefin";
const APP_SETTINGS_D_TAG: &str = "fiatlife/settings/app";
const REDACTED: &str = "[REDACTED]";

#[derive(Debug, Clone, Copy, Default)]
pub struct ExportOptions {
    /// Put secret values (the SimpleFIN access URL) in `records.json` in the
    /// clear. When false they are replaced by `"[REDACTED]"`.
    pub include_secrets: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RelaySummary {
    pub url: String,
    pub resolved_url: String,
    pub complete: bool,
    pub errors: Vec<String>,
    /// Unique events the relay returned, per kind (before scoping).
    pub events_received: BTreeMap<String, usize>,
    /// Of those, how many are FiatLife events written to `raw.jsonl`.
    pub events_exported: usize,
    /// Signed by the user but outside FiatLife (other apps' kind 30078, kind-5
    /// deletions of other apps' events). Not exported.
    pub events_out_of_scope: usize,
    pub rejected: Vec<RejectedEvent>,
}

pub struct Collected {
    pub pubkey: String,
    /// In scope, unique by event id, sorted by (kind, d tag, created_at, id).
    pub events: Vec<RawEvent>,
    pub relays: Vec<RelaySummary>,
}

fn d_tag_of(event: &nostr::Event) -> String {
    event.tags.identifier().unwrap_or("").to_string()
}

/// Kind-30078 addresses FiatLife owns (and legacy CypherLog subscriptions it wrote).
fn app_data_in_scope(d_tag: &str) -> bool {
    d_tag.starts_with(FIATLIFE_PREFIX) || d_tag.starts_with(LEGACY_SUBSCRIPTION_PREFIX)
}

fn tag_values(event: &nostr::Event, name: &str) -> Vec<String> {
    event
        .tags
        .iter()
        .filter_map(|t| {
            let parts = t.as_slice();
            (parts.first().map(String::as_str) == Some(name))
                .then(|| parts.get(1).cloned())
                .flatten()
        })
        .collect()
}

/// `kind:pubkey:d` of an `a` tag, when it names one of the user's exported addresses.
fn a_target_in_scope(a: &str, pubkey: &str) -> bool {
    let mut parts = a.splitn(3, ':');
    let (Some(kind), Some(pk), Some(d)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    if !pk.eq_ignore_ascii_case(pubkey) {
        return false;
    }
    match kind.parse::<u16>() {
        Ok(KIND_APP_DATA) => app_data_in_scope(d),
        Ok(KIND_CYPHERLOG_SUBSCRIPTION) => true,
        _ => false,
    }
}

/// Merge relay results: verify scope, dedupe by event id across relays
/// (first copy received wins), keep every version.
pub fn collect(pubkey_hex: &str, results: Vec<RelayFetchResult>) -> Collected {
    // Everything any relay returned, first copy of each id.
    let mut seen = HashSet::new();
    let mut union: Vec<RawEvent> = Vec::new();
    for result in &results {
        for ev in &result.events {
            if seen.insert(ev.event.id) {
                union.push(ev.clone());
            }
        }
    }
    let data_ids: HashSet<String> = union
        .iter()
        .filter(|ev| match ev.event.kind.as_u16() {
            KIND_APP_DATA => app_data_in_scope(&d_tag_of(&ev.event)),
            KIND_CYPHERLOG_SUBSCRIPTION => true,
            _ => false,
        })
        .map(|ev| ev.event.id.to_hex())
        .collect();
    let in_scope = |ev: &RawEvent| -> bool {
        match ev.event.kind.as_u16() {
            KIND_APP_DATA | KIND_CYPHERLOG_SUBSCRIPTION => data_ids.contains(&ev.event.id.to_hex()),
            KIND_DELETION => {
                tag_values(&ev.event, "a")
                    .iter()
                    .any(|a| a_target_in_scope(a, pubkey_hex))
                    || tag_values(&ev.event, "e")
                        .iter()
                        .any(|e| data_ids.contains(e))
            }
            _ => false,
        }
    };

    let relays = results
        .iter()
        .map(|r| {
            let exported = r.events.iter().filter(|ev| in_scope(ev)).count();
            RelaySummary {
                url: r.url.clone(),
                resolved_url: r.resolved_url.clone(),
                complete: r.complete,
                errors: r.errors.clone(),
                events_received: r
                    .per_kind
                    .iter()
                    .map(|(k, n)| (k.to_string(), *n))
                    .collect(),
                events_exported: exported,
                events_out_of_scope: r.events.len() - exported,
                rejected: r.rejected.clone(),
            }
        })
        .collect();

    let mut events: Vec<RawEvent> = union.into_iter().filter(|ev| in_scope(ev)).collect();
    events.sort_by(|a, b| {
        (
            a.event.kind.as_u16(),
            d_tag_of(&a.event),
            a.event.created_at,
            a.event.id.to_hex(),
        )
            .cmp(&(
                b.event.kind.as_u16(),
                d_tag_of(&b.event),
                b.event.created_at,
                b.event.id.to_hex(),
            ))
    });
    Collected {
        pubkey: pubkey_hex.to_string(),
        events,
        relays,
    }
}

/// `raw.jsonl`: one received event per line, byte-for-byte. A literal CR or LF
/// can only be whitespace between JSON tokens (strings escape them), so the
/// rare relay that sends one gets it turned into a space; those event ids are
/// listed by [`raw_whitespace_normalized`].
pub fn raw_jsonl(collected: &Collected) -> Vec<u8> {
    let mut out = Vec::new();
    for ev in &collected.events {
        out.extend(
            ev.raw
                .bytes()
                .map(|b| if b == b'\n' || b == b'\r' { b' ' } else { b }),
        );
        out.push(b'\n');
    }
    out
}

pub fn raw_whitespace_normalized(collected: &Collected) -> Vec<String> {
    collected
        .events
        .iter()
        .filter(|ev| ev.raw.contains(['\n', '\r']))
        .map(|ev| ev.event.id.to_hex())
        .collect()
}

/// Record type from kind and d tag, e.g. `bill`, `settings/bank`.
pub fn record_type(kind: u16, d_tag: &str) -> String {
    if kind == KIND_CYPHERLOG_SUBSCRIPTION {
        return "cypherlog_subscription".into();
    }
    if d_tag.starts_with(LEGACY_SUBSCRIPTION_PREFIX) {
        return "subscription_legacy".into();
    }
    let rest = d_tag.strip_prefix(FIATLIFE_PREFIX).unwrap_or(d_tag);
    let mut segs = rest.split('/');
    let first = segs.next().unwrap_or("");
    if first == "settings" {
        if let Some(second) = segs.next() {
            return format!("settings/{second}");
        }
    }
    first.to_string()
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct TypeCounts {
    pub records: usize,
    pub live: usize,
    pub tombstoned: usize,
    pub failed: usize,
    /// Records whose latest version a kind-5 deletion covers (any status).
    pub deleted_by_kind5: usize,
    /// Event versions of this type in `raw.jsonl`.
    pub versions: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Failure {
    pub event_id: String,
    pub kind: u16,
    pub d_tag: String,
    pub created_at: u64,
    /// True when this is the version shown in `records.json`.
    pub latest: bool,
    /// `decrypt`, `parse` or `empty`.
    pub stage: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SecretRecord {
    pub d_tag: String,
    pub event_id: String,
    /// JSON pointers into the record's `data`.
    pub fields: Vec<String>,
    pub included: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct BlobRef {
    pub d_tag: String,
    pub event_id: String,
    pub latest: bool,
    /// JSON pointer of the reference inside the decrypted payload.
    pub path: String,
}

pub struct Assembled {
    pub records_json: Vec<u8>,
    pub counts: BTreeMap<String, TypeCounts>,
    pub failures: Vec<Failure>,
    pub secrets: Vec<SecretRecord>,
    /// sha256 (lowercase hex) -> where it is referenced.
    pub blob_refs: BTreeMap<String, Vec<BlobRef>>,
    pub blossom_url: Option<String>,
    pub deletion_events: usize,
}

/// One event version, decoded.
enum Decoded {
    /// Parsed JSON (exact text and value), or `None` for tag-only content.
    Ok(Option<(String, Value)>),
    Failed {
        stage: &'static str,
        reason: String,
        plaintext: Option<String>,
    },
}

fn is_cypherlog(kind: u16, d_tag: &str) -> bool {
    kind == KIND_CYPHERLOG_SUBSCRIPTION || d_tag.starts_with(LEGACY_SUBSCRIPTION_PREFIX)
}

fn decode(keys: &Keys, kind: u16, d_tag: &str, content: &str) -> Decoded {
    let trimmed = content.trim();
    let cypherlog = is_cypherlog(kind, d_tag);
    if trimmed.is_empty() {
        if cypherlog {
            // CypherLog subscriptions may be published tag-only.
            return Decoded::Ok(None);
        }
        return Decoded::Failed {
            stage: "empty",
            reason: "event content is empty".into(),
            plaintext: None,
        };
    }
    let plaintext = if cypherlog && (trimmed.starts_with('{') || trimmed.starts_with('[')) {
        trimmed.to_string()
    } else {
        match decrypt_from_self(keys, trimmed) {
            Ok(p) => p,
            Err(e) => {
                return Decoded::Failed {
                    stage: "decrypt",
                    reason: e.to_string(),
                    plaintext: None,
                }
            }
        }
    };
    match serde_json::from_str::<Value>(&plaintext) {
        Ok(value) => Decoded::Ok(Some((plaintext, value))),
        Err(e) => Decoded::Failed {
            stage: "parse",
            reason: format!("not valid JSON: {e}"),
            plaintext: Some(plaintext),
        },
    }
}

fn is_tombstone(value: &Value) -> bool {
    value.get("deleted") == Some(&Value::Bool(true))
}

fn pointer_escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_hash_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.contains("hash") || k.contains("sha256")
}

/// Every 64-hex string held under a key naming a hash (`hash`,
/// `attachmentHash`, `attachmentHashes`, `…sha256…`), at any depth.
fn blob_hashes(value: &Value, path: &str, under_hash_key: bool, out: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                blob_hashes(
                    v,
                    &format!("{path}/{}", pointer_escape(k)),
                    is_hash_key(k),
                    out,
                );
            }
        }
        Value::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                blob_hashes(v, &format!("{path}/{i}"), under_hash_key, out);
            }
        }
        Value::String(s) if under_hash_key && is_sha256_hex(s) => {
            out.push((s.to_ascii_lowercase(), path.to_string()));
        }
        _ => {}
    }
}

/// `scheme://user:password@host…`
fn is_url_with_password(s: &str) -> bool {
    let Some((_, rest)) = s.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    match authority.rsplit_once('@') {
        Some((userinfo, _)) => userinfo.contains(':'),
        None => false,
    }
}

fn secret_pointers(d_tag: &str, value: &Value) -> Vec<String> {
    fn walk(value: &Value, path: &str, out: &mut BTreeSet<String>) {
        match value {
            Value::Object(map) => {
                for (k, v) in map {
                    walk(v, &format!("{path}/{}", pointer_escape(k)), out);
                }
            }
            Value::Array(items) => {
                for (i, v) in items.iter().enumerate() {
                    walk(v, &format!("{path}/{i}"), out);
                }
            }
            Value::String(s) if is_url_with_password(s) => {
                out.insert(path.to_string());
            }
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    if d_tag == SIMPLEFIN_D_TAG {
        // The SimpleFIN access URL is a bank-data credential however it is written.
        if value.get("accessUrl").is_some_and(|v| !v.is_null()) {
            out.insert("/accessUrl".to_string());
        }
    }
    walk(value, "", &mut out);
    out.into_iter().collect()
}

fn blossom_url_from(value: &Value) -> Option<String> {
    let raw = value
        .get("blossomUrl")
        .or_else(|| value.get("blossom_url"))
        .and_then(Value::as_str)?
        .trim()
        .trim_end_matches('/')
        .to_string();
    (!raw.is_empty()).then_some(raw)
}

#[derive(Serialize)]
struct ErrorOut {
    stage: &'static str,
    reason: String,
}

#[derive(Serialize)]
struct RecordOut {
    d_tag: String,
    kind: u16,
    event_id: String,
    created_at: u64,
    /// `live`, `tombstoned` or `failed`.
    status: &'static str,
    /// The decrypted payload, embedded verbatim (re-serialized only when redacted).
    data: Option<Box<RawValue>>,
    /// Decrypted text that is not valid JSON; otherwise null.
    plaintext: Option<String>,
    error: Option<ErrorOut>,
    tags: Vec<Vec<String>>,
    versions: usize,
    deleted_by: Vec<String>,
    secret_fields: Vec<String>,
    redacted: bool,
}

#[derive(Serialize)]
struct DeletionTargets {
    a: Vec<String>,
    e: Vec<String>,
}

#[derive(Serialize)]
struct DeletionOut {
    event_id: String,
    created_at: u64,
    targets: DeletionTargets,
}

#[derive(Serialize)]
struct RecordsDoc<'a> {
    format: u32,
    exported_at: &'a str,
    pubkey: &'a str,
    secrets_included: bool,
    types: BTreeMap<String, Vec<RecordOut>>,
    deletions: Vec<DeletionOut>,
    failures: &'a [Failure],
}

/// Decrypt and group: the latest version per address, every failure listed.
pub fn assemble(
    keys: &Keys,
    collected: &Collected,
    opts: ExportOptions,
    exported_at: &str,
) -> anyhow::Result<Assembled> {
    let mut by_address: BTreeMap<(u16, String), Vec<&nostr::Event>> = BTreeMap::new();
    let mut deletions = Vec::new();
    for ev in &collected.events {
        let kind = ev.event.kind.as_u16();
        if kind == KIND_DELETION {
            deletions.push(&ev.event);
        } else {
            by_address
                .entry((kind, d_tag_of(&ev.event)))
                .or_default()
                .push(&ev.event);
        }
    }

    let deletion_out: Vec<DeletionOut> = deletions
        .iter()
        .map(|d| DeletionOut {
            event_id: d.id.to_hex(),
            created_at: d.created_at.as_secs(),
            targets: DeletionTargets {
                a: tag_values(d, "a"),
                e: tag_values(d, "e"),
            },
        })
        .collect();

    let mut types: BTreeMap<String, Vec<RecordOut>> = BTreeMap::new();
    let mut counts: BTreeMap<String, TypeCounts> = BTreeMap::new();
    let mut failures = Vec::new();
    let mut secrets = Vec::new();
    let mut blob_refs: BTreeMap<String, Vec<BlobRef>> = BTreeMap::new();
    let mut blossom_url = None;

    for ((kind, d_tag), mut versions) in by_address {
        // Newest first; equal timestamps: lowest id wins (NIP-01).
        versions.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.id.to_hex().cmp(&b.id.to_hex()))
        });
        let latest = versions[0];
        let ty = record_type(kind, &d_tag);
        let count = counts.entry(ty.clone()).or_default();
        count.records += 1;
        count.versions += versions.len();

        let mut latest_decoded = None;
        for (i, ev) in versions.iter().enumerate() {
            let decoded = decode(keys, kind, &d_tag, &ev.content);
            let is_latest = i == 0;
            match &decoded {
                Decoded::Ok(Some((_, value))) => {
                    let mut found = Vec::new();
                    blob_hashes(value, "", false, &mut found);
                    for (sha, path) in found {
                        blob_refs.entry(sha).or_default().push(BlobRef {
                            d_tag: d_tag.clone(),
                            event_id: ev.id.to_hex(),
                            latest: is_latest,
                            path,
                        });
                    }
                }
                Decoded::Ok(None) => {}
                Decoded::Failed { stage, reason, .. } => failures.push(Failure {
                    event_id: ev.id.to_hex(),
                    kind,
                    d_tag: d_tag.clone(),
                    created_at: ev.created_at.as_secs(),
                    latest: is_latest,
                    stage: stage.to_string(),
                    reason: reason.clone(),
                }),
            }
            if is_latest {
                latest_decoded = Some(decoded);
            }
        }

        let a_address = format!("{kind}:{}:{d_tag}", collected.pubkey);
        let latest_id = latest.id.to_hex();
        let mut deleted_by: Vec<String> = deletions
            .iter()
            .filter(|del| {
                let by_a = del.created_at >= latest.created_at
                    && tag_values(del, "a")
                        .iter()
                        .any(|a| a.eq_ignore_ascii_case(&a_address));
                let by_e = tag_values(del, "e").iter().any(|e| *e == latest_id);
                by_a || by_e
            })
            .map(|del| del.id.to_hex())
            .collect();
        deleted_by.sort();
        if !deleted_by.is_empty() {
            count.deleted_by_kind5 += 1;
        }

        let mut record = RecordOut {
            d_tag: d_tag.clone(),
            kind,
            event_id: latest_id.clone(),
            created_at: latest.created_at.as_secs(),
            status: "live",
            data: None,
            plaintext: None,
            error: None,
            tags: latest.tags.iter().map(|t| t.as_slice().to_vec()).collect(),
            versions: versions.len(),
            deleted_by,
            secret_fields: Vec::new(),
            redacted: false,
        };
        match latest_decoded.expect("every address has a latest version") {
            Decoded::Ok(None) => count.live += 1,
            Decoded::Ok(Some((text, value))) => {
                if is_tombstone(&value) {
                    record.status = "tombstoned";
                    count.tombstoned += 1;
                } else {
                    count.live += 1;
                }
                if d_tag == APP_SETTINGS_D_TAG {
                    blossom_url = blossom_url_from(&value);
                }
                let secret_fields = secret_pointers(&d_tag, &value);
                let data_text = if !secret_fields.is_empty() && !opts.include_secrets {
                    let mut redacted = value;
                    for ptr in &secret_fields {
                        if let Some(slot) = redacted.pointer_mut(ptr) {
                            *slot = Value::String(REDACTED.into());
                        }
                    }
                    record.redacted = true;
                    serde_json::to_string(&redacted)?
                } else {
                    text
                };
                if !secret_fields.is_empty() {
                    secrets.push(SecretRecord {
                        d_tag: d_tag.clone(),
                        event_id: latest_id.clone(),
                        fields: secret_fields.clone(),
                        included: opts.include_secrets,
                    });
                }
                record.secret_fields = secret_fields;
                record.data = Some(
                    RawValue::from_string(data_text)
                        .map_err(|e| anyhow!("re-embed payload of {d_tag}: {e}"))?,
                );
            }
            Decoded::Failed {
                stage,
                reason,
                plaintext,
            } => {
                record.status = "failed";
                count.failed += 1;
                record.error = Some(ErrorOut { stage, reason });
                record.plaintext = plaintext;
            }
        }
        types.entry(ty).or_default().push(record);
    }

    for refs in blob_refs.values_mut() {
        refs.sort();
        refs.dedup();
    }

    let doc = RecordsDoc {
        format: FORMAT_VERSION,
        exported_at,
        pubkey: &collected.pubkey,
        secrets_included: opts.include_secrets,
        types,
        deletions: deletion_out,
        failures: &failures,
    };
    let records_json = serde_json::to_vec_pretty(&doc)?;

    Ok(Assembled {
        records_json,
        counts,
        failures,
        secrets,
        blob_refs,
        blossom_url,
        deletion_events: deletions.len(),
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct MissingBlob {
    pub sha256: String,
    pub reason: String,
    pub referenced_by: Vec<BlobRef>,
}

#[derive(Debug, Default)]
pub struct BlobResults {
    pub files: BTreeMap<String, Vec<u8>>,
    pub missing: Vec<MissingBlob>,
}

pub fn verify_blob(sha256_hex: &str, bytes: &[u8]) -> Result<(), String> {
    let actual = hex::encode(Sha256::digest(bytes));
    if actual.eq_ignore_ascii_case(sha256_hex) {
        Ok(())
    } else {
        Err(format!("hash mismatch: content hashes to {actual}"))
    }
}

/// Fetch every referenced blob, one at a time, checking each hash.
pub async fn fetch_blobs<F, Fut>(refs: &BTreeMap<String, Vec<BlobRef>>, fetch: F) -> BlobResults
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = Result<Vec<u8>, String>>,
{
    let mut results = BlobResults::default();
    for (sha, referenced_by) in refs {
        let outcome = fetch(sha.clone())
            .await
            .and_then(|bytes| verify_blob(sha, &bytes).map(|()| bytes));
        match outcome {
            Ok(bytes) => {
                results.files.insert(sha.clone(), bytes);
            }
            Err(reason) => results.missing.push(MissingBlob {
                sha256: sha.clone(),
                reason,
                referenced_by: referenced_by.clone(),
            }),
        }
    }
    results
}

pub struct ExportMeta {
    pub exported_at_unix: i64,
    pub server_version: String,
    pub package_version: Option<String>,
    pub npub: String,
}

/// Counts-only digest of the manifest for the UI (no record contents).
#[derive(Debug, Clone, Serialize)]
pub struct ExportSummary {
    pub complete: bool,
    pub counts: BTreeMap<String, TypeCounts>,
    pub relays: Vec<RelaySummaryBrief>,
    pub failures: usize,
    pub missing_blobs: usize,
    pub files: usize,
    pub raw_events: usize,
    pub secrets_included: bool,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RelaySummaryBrief {
    pub url: String,
    pub complete: bool,
    pub errors: Vec<String>,
}

pub struct ExportBundle {
    pub zip: Vec<u8>,
    /// The manifest as written into the zip. Only the tests read it back.
    #[cfg_attr(not(test), allow(dead_code))]
    pub manifest: Value,
    pub summary: ExportSummary,
    pub file_name: String,
}

fn problems(collected: &Collected, assembled: &Assembled, blobs: &BlobResults) -> Vec<String> {
    let mut out = Vec::new();
    for relay in &collected.relays {
        if !relay.complete && relay.errors.is_empty() {
            out.push(format!("relay {}: read incomplete", relay.url));
        }
        for err in &relay.errors {
            out.push(format!("relay {}: {err}", relay.url));
        }
    }
    let latest_failed = assembled.failures.iter().filter(|f| f.latest).count();
    if latest_failed > 0 {
        out.push(format!(
            "{latest_failed} record(s) could not be decrypted or parsed; their raw events are in raw.jsonl"
        ));
    }
    if !blobs.missing.is_empty() {
        out.push(format!(
            "{} referenced file(s) could not be fetched or failed the hash check",
            blobs.missing.len()
        ));
    }
    out
}

pub fn bundle(
    meta: &ExportMeta,
    collected: &Collected,
    assembled: &Assembled,
    blobs: &BlobResults,
    opts: ExportOptions,
) -> anyhow::Result<ExportBundle> {
    let raw = raw_jsonl(collected);
    let raw_events = collected.events.len();
    let problems = problems(collected, assembled, blobs);
    let complete = problems.is_empty();
    let exported_at = rfc3339_utc(meta.exported_at_unix);
    let records_total: usize = assembled.counts.values().map(|c| c.records).sum();

    let manifest = serde_json::json!({
        "format": FORMAT_VERSION,
        "exported_at": exported_at,
        "app": {
            "name": "fiatlife",
            "server_version": meta.server_version,
            "package_version": meta.package_version,
        },
        "pubkey": collected.pubkey,
        "npub": meta.npub,
        "complete": complete,
        "problems": problems,
        "relays": collected.relays,
        "counts": {
            "by_type": assembled.counts,
            "records": records_total,
            "raw_events": raw_events,
            "deletion_events": assembled.deletion_events,
            "failures": assembled.failures.len(),
        },
        "failures": assembled.failures,
        "blobs": {
            "blossom_url": assembled.blossom_url,
            "referenced": assembled.blob_refs.len(),
            "exported": blobs.files.len(),
            "missing": blobs.missing,
        },
        "secrets": {
            "included": opts.include_secrets,
            "records": assembled.secrets,
        },
        "raw_whitespace_normalized": raw_whitespace_normalized(collected),
    });

    let mut zip = ZipWriter::new(meta.exported_at_unix);
    zip.add("raw.jsonl", &raw)?;
    zip.add("records.json", &assembled.records_json)?;
    for (sha, bytes) in &blobs.files {
        zip.add(&format!("files/{sha}"), bytes)?;
    }
    zip.add("manifest.json", &serde_json::to_vec_pretty(&manifest)?)?;
    let zip = zip.finish()?;

    let (y, mo, d, h, mi, s) = civil_utc(meta.exported_at_unix);
    let file_name = format!("fiatlife-export-{y:04}{mo:02}{d:02}T{h:02}{mi:02}{s:02}Z.zip");

    let summary = ExportSummary {
        complete,
        counts: assembled.counts.clone(),
        relays: collected
            .relays
            .iter()
            .map(|r| RelaySummaryBrief {
                url: r.url.clone(),
                complete: r.complete,
                errors: r.errors.clone(),
            })
            .collect(),
        failures: assembled.failures.len(),
        missing_blobs: blobs.missing.len(),
        files: blobs.files.len(),
        raw_events,
        secrets_included: opts.include_secrets,
        problems: manifest["problems"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|p| p.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
    };

    Ok(ExportBundle {
        zip,
        manifest,
        summary,
        file_name,
    })
}

/// Read every relay, decrypt, fetch blobs and zip it all. `fetch_blob` gets
/// the Blossom base URL and a sha256. Fails only when no relay could be read
/// at all; anything less is recorded in the manifest.
pub async fn run_export<F, Fut>(
    keys: &Keys,
    relay_urls: &[String],
    relay_opts: impl Fn(&str) -> RelayConnectOptions,
    opts: ExportOptions,
    meta: ExportMeta,
    fetch_blob: F,
) -> anyhow::Result<ExportBundle>
where
    F: Fn(String, String) -> Fut,
    Fut: Future<Output = Result<Vec<u8>, String>>,
{
    if relay_urls.is_empty() {
        return Err(anyhow!("no relay is configured"));
    }
    let mut results = Vec::new();
    for url in relay_urls {
        let tuning = FetchTuning::for_export(relay_opts(url).insecure_tls);
        results.push(fetch_relay(keys, url, &EXPORT_KINDS, tuning).await);
    }
    if results.iter().all(|r| r.events.is_empty() && !r.complete) {
        let reasons: Vec<String> = results
            .iter()
            .map(|r| format!("{}: {}", r.url, r.errors.join("; ")))
            .collect();
        return Err(anyhow!("no relay could be read: {}", reasons.join(" | ")));
    }
    let collected = collect(&keys.public_key().to_hex(), results);
    let exported_at = rfc3339_utc(meta.exported_at_unix);
    let assembled = assemble(keys, &collected, opts, &exported_at)?;
    let blobs = match assembled.blossom_url.clone() {
        Some(base) => fetch_blobs(&assembled.blob_refs, |sha| fetch_blob(base.clone(), sha)).await,
        None => {
            fetch_blobs(&assembled.blob_refs, |_| async {
                Err("no Blossom server is set in fiatlife/settings/app".to_string())
            })
            .await
        }
    };
    let bundle = bundle(&meta, &collected, &assembled, &blobs, opts)?;
    let by_type: HashMap<&str, usize> = bundle
        .summary
        .counts
        .iter()
        .map(|(k, v)| (k.as_str(), v.records))
        .collect();
    tracing::info!(
        complete = bundle.summary.complete,
        raw_events = bundle.summary.raw_events,
        failures = bundle.summary.failures,
        files = bundle.summary.files,
        missing_blobs = bundle.summary.missing_blobs,
        zip_bytes = bundle.zip.len(),
        ?by_type,
        "export built"
    );
    Ok(bundle)
}

/// `YYYY-MM-DDTHH:MM:SSZ` for a Unix time.
pub fn rfc3339_utc(unix_secs: i64) -> String {
    let (y, mo, d, h, mi, s) = civil_utc(unix_secs);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export_relay::fetch_relay;
    use crate::export_relay::tests::{app_event, fast_tuning, odd_json, FakeRelay, Stored};
    use crate::nostr_support::encrypt_to_self;
    use crate::zipstore::tests::read_zip;
    use nostr::{Event, EventBuilder, JsonUtil, Kind, Tag, Timestamp};
    use serde_json::Value;
    use sha2::{Digest, Sha256};

    const T0: i64 = 1_797_777_010; // 2026-12-20T14:30:10Z

    fn enc(keys: &Keys, d: &str, plaintext: &str, at: u64) -> Event {
        app_event(keys, d, &encrypt_to_self(keys, plaintext).unwrap(), at)
    }

    fn raw(ev: &Event) -> RawEvent {
        RawEvent {
            raw: ev.as_json(),
            event: ev.clone(),
        }
    }

    fn relay(url: &str, events: &[Event]) -> RelayFetchResult {
        let mut per_kind = BTreeMap::new();
        for e in events {
            *per_kind.entry(e.kind.as_u16()).or_insert(0) += 1;
        }
        RelayFetchResult {
            url: url.into(),
            resolved_url: url.into(),
            events: events.iter().map(raw).collect(),
            per_kind,
            complete: true,
            errors: vec![],
            rejected: vec![],
        }
    }

    fn deletion(keys: &Keys, tags: &[(&str, String)], at: u64) -> Event {
        let mut b = EventBuilder::new(Kind::Custom(5), "");
        for (k, v) in tags {
            b = b.tag(Tag::parse([*k, v.as_str()]).unwrap());
        }
        b.custom_created_at(Timestamp::from(at))
            .sign_with_keys(keys)
            .unwrap()
    }

    fn a_tag(keys: &Keys, d: &str) -> String {
        format!("30078:{}:{d}", keys.public_key())
    }

    fn opts() -> ExportOptions {
        ExportOptions::default()
    }

    fn records(a: &Assembled) -> Value {
        serde_json::from_slice(&a.records_json).unwrap()
    }

    fn find<'a>(doc: &'a Value, ty: &str, d: &str) -> &'a Value {
        doc["types"][ty]
            .as_array()
            .unwrap_or_else(|| panic!("no type {ty}"))
            .iter()
            .find(|r| r["d_tag"] == d)
            .unwrap_or_else(|| panic!("no record {d}"))
    }

    fn sha(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    fn meta() -> ExportMeta {
        ExportMeta {
            exported_at_unix: T0,
            server_version: "0.1.0".into(),
            package_version: Some("0.4.0:19".into()),
            npub: "npub1test".into(),
        }
    }

    #[test]
    fn rfc3339_formats_utc() {
        assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339_utc(T0), "2026-12-20T14:30:10Z");
        assert_eq!(rfc3339_utc(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn record_types_cover_every_known_prefix_and_unknown_ones() {
        let cases = [
            (30078, "fiatlife/bill/1", "bill"),
            (30078, "fiatlife/biller/1", "biller"),
            (30078, "fiatlife/btc/1", "btc"),
            (30078, "fiatlife/budget", "budget"),
            (30078, "fiatlife/cash/1", "cash"),
            (30078, "fiatlife/credit/1", "credit"),
            (30078, "fiatlife/cypherlog_deleted/1", "cypherlog_deleted"),
            (30078, "fiatlife/goal/1", "goal"),
            (30078, "fiatlife/salary", "salary"),
            (30078, "fiatlife/settings/app", "settings/app"),
            (30078, "fiatlife/settings/bank/1", "settings/bank"),
            (30078, "fiatlife/settings/simplefin", "settings/simplefin"),
            (30078, "fiatlife/somethingnew/x/y", "somethingnew"),
            (30078, "subscription:abc", "subscription_legacy"),
            (37004, "0195-uuid", "cypherlog_subscription"),
        ];
        for (kind, d, want) in cases {
            assert_eq!(record_type(kind, d), want, "{d}");
        }
    }

    #[test]
    fn groups_by_type_and_keeps_latest_version_per_d_tag() {
        let keys = Keys::generate();
        let bill_v1 = enc(
            &keys,
            "fiatlife/bill/a",
            r#"{"id":"a","name":"Rent v1"}"#,
            100,
        );
        let bill_v2 = enc(
            &keys,
            "fiatlife/bill/a",
            r#"{"id":"a","name":"Rent v2"}"#,
            200,
        );
        let goal = enc(&keys, "fiatlife/goal/g", r#"{"id":"g"}"#, 150);
        let bank = enc(&keys, "fiatlife/settings/bank/b", r#"{"id":"b"}"#, 150);
        let novel = enc(&keys, "fiatlife/futuretype/z", r#"{"z":1}"#, 150);
        // Relay 1 still has v1; relay 2 has v2 and a copy of the goal.
        let collected = collect(
            &keys.public_key().to_hex(),
            vec![
                relay("wss://one", &[bill_v1.clone(), goal.clone(), bank.clone()]),
                relay("wss://two", &[bill_v2.clone(), goal.clone(), novel.clone()]),
            ],
        );
        assert_eq!(
            collected.events.len(),
            5,
            "goal deduped across relays, both bill versions kept"
        );

        let a = assemble(&keys, &collected, opts(), "t").unwrap();
        let doc = records(&a);
        let bill = find(&doc, "bill", "fiatlife/bill/a");
        assert_eq!(bill["event_id"], bill_v2.id.to_hex());
        assert_eq!(bill["data"]["name"], "Rent v2");
        assert_eq!(bill["versions"], 2);
        assert_eq!(bill["status"], "live");
        find(&doc, "goal", "fiatlife/goal/g");
        find(&doc, "settings/bank", "fiatlife/settings/bank/b");
        find(&doc, "futuretype", "fiatlife/futuretype/z");
        assert_eq!(a.counts["bill"].versions, 2);
        assert_eq!(a.counts["bill"].records, 1);
    }

    #[test]
    fn equal_timestamps_resolve_to_lowest_event_id() {
        let keys = Keys::generate();
        let x = enc(&keys, "fiatlife/goal/g", r#"{"v":"x"}"#, 100);
        let y = enc(&keys, "fiatlife/goal/g", r#"{"v":"y"}"#, 100);
        let lowest = if x.id.to_hex() < y.id.to_hex() {
            &x
        } else {
            &y
        };
        for order in [vec![x.clone(), y.clone()], vec![y.clone(), x.clone()]] {
            let collected = collect(&keys.public_key().to_hex(), vec![relay("wss://r", &order)]);
            let a = assemble(&keys, &collected, opts(), "t").unwrap();
            assert_eq!(
                find(&records(&a), "goal", "fiatlife/goal/g")["event_id"],
                lowest.id.to_hex()
            );
        }
    }

    #[test]
    fn raw_jsonl_holds_every_version_byte_for_byte_and_only_fiatlife() {
        let keys = Keys::generate();
        let v1 = enc(&keys, "fiatlife/bill/a", "{}", 100);
        let v2 = enc(&keys, "fiatlife/bill/a", "{}", 200);
        let other_app = enc(&keys, "io.nomoxcel.utxo.wallets", "{}", 100);
        let sub_legacy = app_event(&keys, "subscription:s1", "", 100);
        let cl = EventBuilder::new(Kind::Custom(37004), "")
            .tag(Tag::identifier("0195-uuid"))
            .tag(Tag::parse(["name", "Netflix"]).unwrap())
            .sign_with_keys(&keys)
            .unwrap();
        let del_ours = deletion(&keys, &[("a", a_tag(&keys, "fiatlife/bill/a"))], 300);
        let del_e = deletion(&keys, &[("e", v1.id.to_hex())], 300);
        let del_other = deletion(
            &keys,
            &[("a", a_tag(&keys, "io.nomoxcel.utxo.wallets"))],
            300,
        );

        let mut r = relay(
            "wss://r",
            &[
                v1.clone(),
                v2.clone(),
                other_app,
                sub_legacy.clone(),
                cl.clone(),
                del_ours.clone(),
                del_e.clone(),
                del_other,
            ],
        );
        r.events[0].raw = odd_json(&v1);
        let collected = collect(&keys.public_key().to_hex(), vec![r]);

        let text = String::from_utf8(raw_jsonl(&collected)).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 6, "{text}");
        assert!(
            lines.contains(&odd_json(&v1).as_str()),
            "kept exactly as received"
        );
        for ev in [&v2, &sub_legacy, &cl, &del_ours, &del_e] {
            assert!(lines.contains(&ev.as_json().as_str()));
        }
        assert!(text.ends_with('\n'));
        assert_eq!(collected.relays[0].events_exported, 6);
        assert_eq!(collected.relays[0].events_out_of_scope, 2);
    }

    #[test]
    fn tombstones_are_flagged_not_dropped() {
        let keys = Keys::generate();
        let live = enc(&keys, "fiatlife/bill/a", r#"{"id":"a"}"#, 100);
        let tomb = enc(&keys, "fiatlife/bill/a", r#"{"deleted":true}"#, 200);
        let not_tomb = enc(&keys, "fiatlife/goal/g", r#"{"deleted":false}"#, 200);
        let collected = collect(
            &keys.public_key().to_hex(),
            vec![relay("wss://r", &[live, tomb.clone(), not_tomb])],
        );
        let a = assemble(&keys, &collected, opts(), "t").unwrap();
        let doc = records(&a);
        let bill = find(&doc, "bill", "fiatlife/bill/a");
        assert_eq!(bill["status"], "tombstoned");
        assert_eq!(bill["event_id"], tomb.id.to_hex());
        assert_eq!(bill["data"]["deleted"], true);
        assert_eq!(find(&doc, "goal", "fiatlife/goal/g")["status"], "live");
        assert_eq!(a.counts["bill"].tombstoned, 1);
        assert_eq!(a.counts["bill"].live, 0);
    }

    #[test]
    fn kind5_deletions_are_kept_and_linked_to_what_they_cover() {
        let keys = Keys::generate();
        let old = enc(&keys, "fiatlife/bill/a", r#"{"v":1}"#, 100);
        let old_id = old.id.to_hex();
        let latest = enc(&keys, "fiatlife/bill/a", r#"{"v":2}"#, 200);
        let goal = enc(&keys, "fiatlife/goal/g", r#"{"v":1}"#, 100);
        // Covers the bill's latest version (a tag, later timestamp).
        let del_a = deletion(&keys, &[("a", a_tag(&keys, "fiatlife/bill/a"))], 250);
        // Targets only the old version by id: does not cover the latest.
        let del_e = deletion(&keys, &[("e", old.id.to_hex())], 260);
        // Older than the goal's version: per NIP-09 it does not cover it.
        let del_early = deletion(&keys, &[("a", a_tag(&keys, "fiatlife/goal/g"))], 50);
        // A deletion whose target no longer exists on the relay.
        let del_orphan = deletion(&keys, &[("a", a_tag(&keys, "fiatlife/bill/gone"))], 300);

        let collected = collect(
            &keys.public_key().to_hex(),
            vec![relay(
                "wss://r",
                &[
                    old,
                    latest,
                    goal,
                    del_a.clone(),
                    del_e.clone(),
                    del_early.clone(),
                    del_orphan.clone(),
                ],
            )],
        );
        let a = assemble(&keys, &collected, opts(), "t").unwrap();
        let doc = records(&a);
        let bill = find(&doc, "bill", "fiatlife/bill/a");
        assert_eq!(bill["deleted_by"], serde_json::json!([del_a.id.to_hex()]));
        assert_eq!(bill["status"], "live", "status follows the content");
        assert_eq!(
            find(&doc, "goal", "fiatlife/goal/g")["deleted_by"],
            serde_json::json!([])
        );
        assert_eq!(a.counts["bill"].deleted_by_kind5, 1);
        assert_eq!(a.counts["goal"].deleted_by_kind5, 0);

        let dels = doc["deletions"].as_array().unwrap();
        assert_eq!(dels.len(), 4);
        assert_eq!(a.deletion_events, 4);
        let orphan = dels
            .iter()
            .find(|d| d["event_id"] == del_orphan.id.to_hex())
            .unwrap();
        assert_eq!(
            orphan["targets"]["a"],
            serde_json::json!([a_tag(&keys, "fiatlife/bill/gone")])
        );
        let by_e = dels
            .iter()
            .find(|d| d["event_id"] == del_e.id.to_hex())
            .unwrap();
        assert_eq!(by_e["targets"]["e"], serde_json::json!([old_id]));
        assert_eq!(by_e["created_at"], 260);
    }

    #[test]
    fn kind5_e_tag_on_the_latest_version_covers_it_whatever_its_time() {
        let keys = Keys::generate();
        let latest = enc(&keys, "fiatlife/goal/g", r#"{"v":1}"#, 500);
        let del = deletion(&keys, &[("e", latest.id.to_hex())], 10);
        let collected = collect(
            &keys.public_key().to_hex(),
            vec![relay("wss://r", &[latest, del.clone()])],
        );
        let a = assemble(&keys, &collected, opts(), "t").unwrap();
        assert_eq!(
            find(&records(&a), "goal", "fiatlife/goal/g")["deleted_by"],
            serde_json::json!([del.id.to_hex()])
        );
        assert_eq!(a.counts["goal"].deleted_by_kind5, 1);
    }

    #[test]
    fn unknown_fields_survive_byte_for_byte_at_every_depth() {
        let keys = Keys::generate();
        let plaintext = r#"{"zeta":1,"id":"a","futureField":{"deeper":{"x":[1,{"y":null}],"big":123456789012345678901234567890,"pi":3.14159265358979323846}},"amount":0.1,"note":"café \"q\""}"#;
        let ev = enc(&keys, "fiatlife/bill/a", plaintext, 100);
        let collected = collect(&keys.public_key().to_hex(), vec![relay("wss://r", &[ev])]);
        let a = assemble(&keys, &collected, opts(), "t").unwrap();
        let text = String::from_utf8(a.records_json.clone()).unwrap();
        assert!(
            text.contains(plaintext),
            "payload embedded verbatim:\n{text}"
        );
        let doc = records(&a);
        assert_eq!(
            find(&doc, "bill", "fiatlife/bill/a")["data"]["futureField"]["deeper"]["x"][1]["y"],
            Value::Null
        );
    }

    #[test]
    fn decrypt_parse_and_empty_failures_are_listed_never_skipped() {
        let keys = Keys::generate();
        let other = Keys::generate();
        let undecryptable = app_event(&keys, "fiatlife/bill/a", "not-nip44-at-all", 100);
        let wrong_key = app_event(
            &keys,
            "fiatlife/bill/b",
            &encrypt_to_self(&other, "{}").unwrap(),
            100,
        );
        let bad_json = enc(&keys, "fiatlife/goal/g", "{not json", 100);
        let empty = app_event(&keys, "fiatlife/salary", "", 100);
        // An old version that fails, under a latest version that is fine.
        let old_bad = app_event(&keys, "fiatlife/credit/c", "garbage", 50);
        let new_ok = enc(&keys, "fiatlife/credit/c", r#"{"id":"c"}"#, 60);
        let collected = collect(
            &keys.public_key().to_hex(),
            vec![relay(
                "wss://r",
                &[
                    undecryptable.clone(),
                    wrong_key.clone(),
                    bad_json.clone(),
                    empty.clone(),
                    old_bad.clone(),
                    new_ok,
                ],
            )],
        );
        let a = assemble(&keys, &collected, opts(), "t").unwrap();
        let doc = records(&a);

        for (ty, d, ev, stage) in [
            ("bill", "fiatlife/bill/a", &undecryptable, "decrypt"),
            ("bill", "fiatlife/bill/b", &wrong_key, "decrypt"),
            ("goal", "fiatlife/goal/g", &bad_json, "parse"),
            ("salary", "fiatlife/salary", &empty, "empty"),
        ] {
            let r = find(&doc, ty, d);
            assert_eq!(r["status"], "failed", "{d}");
            assert_eq!(r["error"]["stage"], stage, "{d}");
            assert!(!r["error"]["reason"].as_str().unwrap().is_empty());
            assert_eq!(r["data"], Value::Null);
            assert!(
                a.failures
                    .iter()
                    .any(|f| f.event_id == ev.id.to_hex() && f.latest && f.stage == stage),
                "{d} in failures"
            );
        }
        assert_eq!(
            find(&doc, "goal", "fiatlife/goal/g")["plaintext"],
            "{not json",
            "parse failures keep the text"
        );
        assert_eq!(find(&doc, "credit", "fiatlife/credit/c")["status"], "live");
        assert!(
            a.failures
                .iter()
                .any(|f| f.event_id == old_bad.id.to_hex() && !f.latest),
            "old versions too"
        );
        assert_eq!(a.failures.len(), 5);
        assert_eq!(doc["failures"].as_array().unwrap().len(), 5);
        assert_eq!(a.counts["bill"].failed, 2);
    }

    #[test]
    fn cypherlog_subscriptions_keep_tags_and_plain_or_empty_content() {
        let keys = Keys::generate();
        let cl = EventBuilder::new(Kind::Custom(37004), "")
            .tag(Tag::identifier("0195-uuid"))
            .tag(Tag::parse(["amount", "15.49"]).unwrap())
            .sign_with_keys(&keys)
            .unwrap();
        let legacy = app_event(&keys, "subscription:s1", r#"{"name":"Plain JSON"}"#, 100);
        let collected = collect(
            &keys.public_key().to_hex(),
            vec![relay("wss://r", &[cl, legacy])],
        );
        let a = assemble(&keys, &collected, opts(), "t").unwrap();
        let doc = records(&a);
        let sub = find(&doc, "cypherlog_subscription", "0195-uuid");
        assert_eq!(sub["status"], "live");
        assert_eq!(sub["data"], Value::Null);
        assert!(sub["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t[0] == "amount" && t[1] == "15.49"));
        assert_eq!(
            find(&doc, "subscription_legacy", "subscription:s1")["data"]["name"],
            "Plain JSON"
        );
        assert!(a.failures.is_empty(), "{:?}", a.failures);
    }

    #[test]
    fn finds_blob_references_at_any_depth_in_any_version() {
        let keys = Keys::generate();
        let h = |c: char| c.to_string().repeat(64);
        let old = enc(
            &keys,
            "fiatlife/bill/a",
            &format!(r#"{{"attachmentHashes":["{}"]}}"#, h('1')),
            100,
        );
        let bill = enc(
            &keys,
            "fiatlife/bill/a",
            &format!(
                r#"{{"attachmentHashes":["{}","not-a-hash",""],"statementEntries":[{{"hash":"{}","label":"Jan"}}]}}"#,
                h('A'),
                h('b')
            ),
            200,
        );
        let salary = enc(
            &keys,
            "fiatlife/salary",
            &format!(
                r#"{{"paycheckLog":[{{"attachmentHash":"{}"}},{{"attachmentHash":null}}],"name":"{}"}}"#,
                h('c'),
                h('d')
            ),
            100,
        );
        let settings = enc(
            &keys,
            "fiatlife/settings/app",
            r#"{"blossomUrl":"https://blossom.example/ "}"#,
            100,
        );
        let collected = collect(
            &keys.public_key().to_hex(),
            vec![relay("wss://r", &[old, bill.clone(), salary, settings])],
        );
        let a = assemble(&keys, &collected, opts(), "t").unwrap();

        let shas: Vec<&str> = a.blob_refs.keys().map(String::as_str).collect();
        assert_eq!(
            shas,
            [
                h('1').as_str(),
                h('a').as_str(),
                h('b').as_str(),
                h('c').as_str()
            ],
            "lowercased; `name` is not a hash field"
        );
        let a_ref = &a.blob_refs[&h('a')][0];
        assert_eq!(a_ref.event_id, bill.id.to_hex());
        assert!(a_ref.latest);
        assert_eq!(a_ref.path, "/attachmentHashes/0");
        assert_eq!(a.blob_refs[&h('b')][0].path, "/statementEntries/0/hash");
        assert!(!a.blob_refs[&h('1')][0].latest);
        assert_eq!(a.blossom_url.as_deref(), Some("https://blossom.example"));
    }

    #[test]
    fn verify_blob_checks_the_hash() {
        assert!(verify_blob(&sha(b"hello"), b"hello").is_ok());
        let err = verify_blob(&sha(b"hello"), b"hellO").unwrap_err();
        assert!(err.contains("mismatch"), "{err}");
    }

    #[tokio::test]
    async fn fetch_blobs_keeps_good_blobs_and_lists_bad_ones() {
        let good = b"statement pdf".to_vec();
        let tampered_sha = sha(b"original");
        let refs: BTreeMap<String, Vec<BlobRef>> =
            [sha(&good), tampered_sha.clone(), "e".repeat(64)]
                .into_iter()
                .map(|s| {
                    (
                        s,
                        vec![BlobRef {
                            d_tag: "fiatlife/bill/a".into(),
                            event_id: "x".into(),
                            latest: true,
                            path: "/h".into(),
                        }],
                    )
                })
                .collect();
        let good_sha = sha(&good);
        let results = fetch_blobs(&refs, |s: String| {
            let good = good.clone();
            let good_sha = good_sha.clone();
            let tampered_sha = tampered_sha.clone();
            async move {
                if s == good_sha {
                    Ok(good)
                } else if s == tampered_sha {
                    Ok(b"altered".to_vec())
                } else {
                    Err("HTTP 404".to_string())
                }
            }
        })
        .await;
        assert_eq!(results.files.keys().collect::<Vec<_>>(), [&sha(&good)]);
        assert_eq!(results.missing.len(), 2);
        let bad = results
            .missing
            .iter()
            .find(|m| m.sha256 == tampered_sha)
            .unwrap();
        assert!(bad.reason.contains("mismatch"));
        assert_eq!(bad.referenced_by.len(), 1);
        assert!(results.missing.iter().any(|m| m.reason.contains("404")));
    }

    fn sample(keys: &Keys) -> Vec<Event> {
        let blob = sha(b"pdf");
        vec![
            enc(
                keys,
                "fiatlife/bill/a",
                &format!(r#"{{"attachmentHashes":["{blob}"]}}"#),
                100,
            ),
            enc(keys, "fiatlife/bill/b", r#"{"deleted":true}"#, 100),
            app_event(keys, "fiatlife/bill/c", "garbage", 100),
            enc(keys, "fiatlife/goal/g", "{}", 100),
            enc(
                keys,
                "fiatlife/settings/app",
                r#"{"blossomUrl":"https://b.example"}"#,
                100,
            ),
            deletion(keys, &[("a", a_tag(keys, "fiatlife/bill/b"))], 150),
        ]
    }

    #[test]
    fn manifest_counts_match_records() {
        let keys = Keys::generate();
        let collected = collect(
            &keys.public_key().to_hex(),
            vec![relay("wss://r", &sample(&keys))],
        );
        let a = assemble(&keys, &collected, opts(), "t").unwrap();
        let mut blobs = BlobResults::default();
        blobs.files.insert(sha(b"pdf"), b"pdf".to_vec());
        let b = bundle(&meta(), &collected, &a, &blobs, opts()).unwrap();
        let m = &b.manifest;
        let doc = records(&a);

        assert_eq!(m["format"], 1);
        assert_eq!(m["exported_at"], "2026-12-20T14:30:10Z");
        assert_eq!(m["pubkey"], keys.public_key().to_hex());
        assert_eq!(m["app"]["package_version"], "0.4.0:19");

        let mut total = 0;
        for (ty, list) in doc["types"].as_object().unwrap() {
            let list = list.as_array().unwrap();
            let c = &m["counts"]["by_type"][ty];
            let n = |s: &str| list.iter().filter(|r| r["status"] == s).count();
            assert_eq!(c["records"], list.len(), "{ty}");
            assert_eq!(c["live"], n("live"), "{ty}");
            assert_eq!(c["tombstoned"], n("tombstoned"), "{ty}");
            assert_eq!(c["failed"], n("failed"), "{ty}");
            assert_eq!(
                c["deleted_by_kind5"],
                list.iter()
                    .filter(|r| !r["deleted_by"].as_array().unwrap().is_empty())
                    .count()
            );
            total += list.len();
        }
        assert!(total >= 4, "coverage guard: counted {total} records");
        assert_eq!(m["counts"]["by_type"]["bill"]["live"], 1);
        assert_eq!(m["counts"]["by_type"]["bill"]["tombstoned"], 1);
        assert_eq!(m["counts"]["by_type"]["bill"]["failed"], 1);
        assert_eq!(m["counts"]["records"], total);
        assert_eq!(
            m["counts"]["raw_events"],
            raw_jsonl(&collected)
                .iter()
                .filter(|&&c| c == b'\n')
                .count()
        );
        assert_eq!(m["counts"]["deletion_events"], 1);
        assert_eq!(m["failures"].as_array().unwrap().len(), 1);
        assert_eq!(m["blobs"]["referenced"], 1);
        assert_eq!(m["blobs"]["exported"], 1);
        assert_eq!(m["blobs"]["missing"], serde_json::json!([]));
        assert_eq!(
            m["complete"], false,
            "a failed record makes the export incomplete"
        );
        assert_eq!(b.summary.counts, a.counts);
    }

    #[test]
    fn partial_relay_failure_is_reported_not_hidden() {
        let keys = Keys::generate();
        let ok = relay("wss://good", &sample(&keys)[..1]);
        let mut down = relay("wss://down", &[]);
        down.complete = false;
        down.errors = vec!["connect: connection refused".into()];
        let collected = collect(&keys.public_key().to_hex(), vec![ok, down]);
        let a = assemble(&keys, &collected, opts(), "t").unwrap();
        let mut blobs = BlobResults::default();
        blobs.files.insert(sha(b"pdf"), b"pdf".to_vec());
        let b = bundle(&meta(), &collected, &a, &blobs, opts()).unwrap();

        let relays = b.manifest["relays"].as_array().unwrap();
        assert_eq!(relays.len(), 2);
        assert_eq!(relays[0]["complete"], true);
        assert_eq!(relays[1]["url"], "wss://down");
        assert_eq!(relays[1]["complete"], false);
        assert_eq!(relays[1]["errors"][0], "connect: connection refused");
        assert_eq!(b.manifest["complete"], false);
        assert!(!b.summary.complete);
        assert!(
            b.summary.problems.iter().any(|p| p.contains("wss://down")),
            "{:?}",
            b.summary.problems
        );
    }

    #[test]
    fn a_clean_export_is_complete() {
        let keys = Keys::generate();
        let events = vec![enc(&keys, "fiatlife/goal/g", "{}", 100)];
        let collected = collect(&keys.public_key().to_hex(), vec![relay("wss://r", &events)]);
        let a = assemble(&keys, &collected, opts(), "t").unwrap();
        let b = bundle(&meta(), &collected, &a, &BlobResults::default(), opts()).unwrap();
        assert_eq!(b.manifest["complete"], true);
        assert!(b.summary.problems.is_empty(), "{:?}", b.summary.problems);
    }

    #[test]
    fn missing_blobs_make_the_export_incomplete() {
        let keys = Keys::generate();
        let collected = collect(
            &keys.public_key().to_hex(),
            vec![relay("wss://r", &sample(&keys)[..1])],
        );
        let a = assemble(&keys, &collected, opts(), "t").unwrap();
        let blobs = BlobResults {
            files: BTreeMap::new(),
            missing: vec![MissingBlob {
                sha256: sha(b"pdf"),
                reason: "HTTP 404".into(),
                referenced_by: vec![],
            }],
        };
        let b = bundle(&meta(), &collected, &a, &blobs, opts()).unwrap();
        assert_eq!(b.manifest["blobs"]["missing"][0]["sha256"], sha(b"pdf"));
        assert_eq!(b.manifest["complete"], false);
        assert_eq!(b.summary.missing_blobs, 1);
    }

    fn simplefin(keys: &Keys) -> Event {
        enc(
            keys,
            "fiatlife/settings/simplefin",
            r#"{"accessUrl":"https://user:s3cret@bridge.simplefin.org/simplefin","connectedAtMs":1,"updatedAt":2}"#,
            100,
        )
    }

    #[test]
    fn secrets_are_redacted_by_default_and_always_listed() {
        let keys = Keys::generate();
        let other_secret = enc(
            &keys,
            "fiatlife/settings/bank/b",
            r#"{"nested":{"feed":"https://me:pw@example.com/x"},"plain":"https://example.com/@me"}"#,
            100,
        );
        let collected = collect(
            &keys.public_key().to_hex(),
            vec![relay("wss://r", &[simplefin(&keys), other_secret])],
        );
        let a = assemble(&keys, &collected, opts(), "t").unwrap();
        let text = String::from_utf8(a.records_json.clone()).unwrap();
        assert!(!text.contains("s3cret"), "{text}");
        assert!(!text.contains("me:pw"), "{text}");
        let doc = records(&a);
        let sf = find(&doc, "settings/simplefin", "fiatlife/settings/simplefin");
        assert_eq!(sf["data"]["accessUrl"], "[REDACTED]");
        assert_eq!(sf["data"]["connectedAtMs"], 1, "other fields kept");
        assert_eq!(sf["redacted"], true);
        assert_eq!(sf["secret_fields"], serde_json::json!(["/accessUrl"]));
        let bank = find(&doc, "settings/bank", "fiatlife/settings/bank/b");
        assert_eq!(bank["secret_fields"], serde_json::json!(["/nested/feed"]));
        assert_eq!(bank["data"]["plain"], "https://example.com/@me");
        assert_eq!(a.secrets.len(), 2);
        assert!(a.secrets.iter().all(|s| !s.included));
    }

    #[test]
    fn secrets_are_included_when_asked() {
        let keys = Keys::generate();
        let collected = collect(
            &keys.public_key().to_hex(),
            vec![relay("wss://r", &[simplefin(&keys)])],
        );
        let a = assemble(
            &keys,
            &collected,
            ExportOptions {
                include_secrets: true,
            },
            "t",
        )
        .unwrap();
        let doc = records(&a);
        let sf = find(&doc, "settings/simplefin", "fiatlife/settings/simplefin");
        assert_eq!(
            sf["data"]["accessUrl"],
            "https://user:s3cret@bridge.simplefin.org/simplefin"
        );
        assert_eq!(sf["redacted"], false);
        assert_eq!(sf["secret_fields"], serde_json::json!(["/accessUrl"]));
        assert_eq!(a.secrets.len(), 1);
        assert!(a.secrets[0].included);
        let b = bundle(
            &meta(),
            &collected,
            &a,
            &BlobResults::default(),
            ExportOptions {
                include_secrets: true,
            },
        )
        .unwrap();
        assert_eq!(b.manifest["secrets"]["included"], true);
        assert_eq!(
            b.manifest["secrets"]["records"][0]["d_tag"],
            "fiatlife/settings/simplefin"
        );
        assert!(
            !b.manifest.to_string().contains("s3cret"),
            "the manifest never holds secret values"
        );
    }

    #[test]
    fn the_manifest_never_holds_record_contents() {
        let keys = Keys::generate();
        let ev = enc(
            &keys,
            "fiatlife/bill/a",
            r#"{"name":"VERY-PRIVATE-NAME","amount":1234.56}"#,
            100,
        );
        let bad = enc(&keys, "fiatlife/goal/g", "{PRIVATE-BROKEN", 100);
        let collected = collect(
            &keys.public_key().to_hex(),
            vec![relay("wss://r", &[ev, bad])],
        );
        let a = assemble(&keys, &collected, opts(), "t").unwrap();
        let b = bundle(&meta(), &collected, &a, &BlobResults::default(), opts()).unwrap();
        let m = b.manifest.to_string();
        assert!(!m.contains("PRIVATE"), "{m}");
        assert!(!serde_json::to_string(&b.summary)
            .unwrap()
            .contains("PRIVATE"));
    }

    #[tokio::test]
    async fn end_to_end_from_fake_relays_to_zip() {
        let keys = Keys::generate();
        let events = sample(&keys);
        let mut stored: Vec<Stored> = events.iter().map(Stored::from_event).collect();
        stored[0] = Stored::with_raw(&events[0], odd_json(&events[0]));
        let (url, _) = FakeRelay {
            events: stored,
            ..Default::default()
        }
        .spawn()
        .await;
        let down = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let a = l.local_addr().unwrap();
            drop(l);
            format!("ws://{a}")
        };

        let mut results = Vec::new();
        for u in [&url, &down] {
            results.push(fetch_relay(&keys, u, &EXPORT_KINDS, fast_tuning()).await);
        }
        let collected = collect(&keys.public_key().to_hex(), results);
        let a = assemble(&keys, &collected, opts(), &rfc3339_utc(T0)).unwrap();
        let blobs = fetch_blobs(&a.blob_refs, |s: String| async move {
            if s == sha(b"pdf") {
                Ok(b"pdf".to_vec())
            } else {
                Err("nope".into())
            }
        })
        .await;
        let b = bundle(&meta(), &collected, &a, &blobs, opts()).unwrap();

        let entries = read_zip(&b.zip);
        let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "raw.jsonl",
                "records.json",
                &format!("files/{}", sha(b"pdf")),
                "manifest.json"
            ]
        );
        let raw_text = String::from_utf8(entries[0].1.clone()).unwrap();
        assert!(raw_text.contains(&odd_json(&events[0])));
        assert_eq!(raw_text.lines().count(), events.len());
        assert_eq!(entries[1].1, a.records_json);
        assert_eq!(entries[2].1, b"pdf");
        let manifest: Value = serde_json::from_slice(&entries[3].1).unwrap();
        assert_eq!(manifest, b.manifest);
        assert_eq!(manifest["relays"][1]["complete"], false);
        assert!(
            b.file_name.starts_with("fiatlife-export-20261220T143010Z"),
            "{}",
            b.file_name
        );
    }
}
