//! Synthetic FiatLife exports (INVARIANTS "Test data"): zips in the exporter's format 1, built from
//! a description and signed with a throwaway key. Nothing here comes from real data, and nothing
//! here uses the importer's code: what a zip should turn into is counted as it is built.
#![allow(dead_code)]

use homebrew_server::util::sha256_hex;
use nostr::{Event, EventBuilder, JsonUtil, Keys, Kind, Tag, Timestamp};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const T0: u64 = 1_797_777_010; // 2026-12-20T14:30:10Z

/// One record of the export, as its latest event.
#[derive(Clone)]
pub struct Rec {
    pub ty: String,
    pub d: String,
    pub kind: u16,
    pub event: Event,
    /// Older versions of the same address, in `raw.jsonl` only.
    pub older: Vec<Event>,
    pub status: &'static str,
    /// The payload as spelled.
    pub data: Option<String>,
    pub deleted_by: Vec<String>,
    pub secret_fields: Vec<String>,
    pub redacted: bool,
}

pub struct ExportZipBuilder {
    pub keys: Keys,
    pub recs: Vec<Rec>,
    pub deletions: Vec<Event>,
    pub blobs: BTreeMap<String, Vec<u8>>,
    pub missing: Vec<String>,
}

/// The zip's parts, open to breaking before they are packed.
pub struct Parts {
    pub raw: String,
    pub records: String,
    pub manifest: Value,
    /// (name, bytes), in archive order.
    pub files: Vec<(String, Vec<u8>)>,
}

pub fn type_of(kind: u16, d: &str) -> String {
    if kind == 37004 {
        return "cypherlog_subscription".into();
    }
    if d.starts_with("subscription:") {
        return "subscription_legacy".into();
    }
    let s: Vec<&str> = d.trim_start_matches("fiatlife/").split('/').collect();
    if s[0] == "settings" && s.len() > 1 { format!("settings/{}", s[1]) } else { s[0].into() }
}

pub fn sign(keys: &Keys, kind: u16, d: &str, tags: &[[&str; 2]], content: &str, at: u64) -> Event {
    let mut b = EventBuilder::new(Kind::Custom(kind), content);
    if kind != 5 {
        b = b.tag(Tag::parse(["d", d]).unwrap());
    }
    for t in tags {
        b = b.tag(Tag::parse(*t).unwrap());
    }
    b.custom_created_at(Timestamp::from(at)).sign_with_keys(keys).unwrap()
}

impl ExportZipBuilder {
    pub fn new(keys: &Keys) -> Self {
        ExportZipBuilder { keys: keys.clone(), recs: vec![], deletions: vec![], blobs: BTreeMap::new(), missing: vec![] }
    }

    fn push(&mut self, kind: u16, d: &str, tags: &[[&str; 2]], status: &'static str, data: Option<String>, at: u64) -> &mut Rec {
        let event = sign(&self.keys, kind, d, tags, "synthetic ciphertext", at);
        self.recs.push(Rec {
            ty: type_of(kind, d),
            d: d.into(),
            kind,
            event,
            older: vec![],
            status,
            data,
            deleted_by: vec![],
            secret_fields: vec![],
            redacted: false,
        });
        self.recs.last_mut().unwrap()
    }

    /// A live FiatLife record; `data` is embedded exactly as written.
    pub fn live(&mut self, d: &str, data: impl Into<String>) -> &mut Rec {
        self.push(30078, d, &[], "live", Some(data.into()), T0 - 1000)
    }
    pub fn at(&mut self, d: &str, data: impl Into<String>, at: u64) -> &mut Rec {
        self.push(30078, d, &[], "live", Some(data.into()), at)
    }
    pub fn tombstone(&mut self, d: &str) -> &mut Rec {
        self.push(30078, d, &[], "tombstoned", Some(r#"{"deleted":true}"#.into()), T0 - 900)
    }
    pub fn failed(&mut self, d: &str) -> &mut Rec {
        self.push(30078, d, &[], "failed", None, T0 - 800)
    }
    /// A CypherLog subscription of either kind.
    pub fn sub(&mut self, kind: u16, d: &str, tags: &[[&str; 2]], data: Option<&str>, at: u64) -> &mut Rec {
        self.push(kind, d, tags, "live", data.map(str::to_string), at)
    }
    /// The marker FiatLife writes when a CypherLog subscription is deleted.
    pub fn sub_deleted(&mut self, suffix: &str, payload_d: Option<&str>) -> &mut Rec {
        let data = json!({"deleted": true, "dTag": payload_d, "updatedAt": 1}).to_string();
        self.push(30078, &format!("fiatlife/cypherlog_deleted/{suffix}"), &[], "tombstoned", Some(data), T0 - 700)
    }
    pub fn push_tombstoned_sub(&mut self, d: &str) {
        self.push(37004, d, &[], "tombstoned", Some(r#"{"deleted":true}"#.into()), T0);
    }
    pub fn blob(&mut self, bytes: &[u8]) -> String {
        let h = sha256_hex(bytes);
        self.blobs.insert(h.clone(), bytes.to_vec());
        h
    }
    /// A reference whose bytes the exporter couldn't fetch.
    pub fn missing_blob(&mut self, seed: &str) -> String {
        let h = sha256_hex(seed.as_bytes());
        self.missing.push(h.clone());
        h
    }
    /// The record is covered by a NIP-09 deletion.
    pub fn delete_by_kind5(&mut self, d: &str) {
        let pk = self.keys.public_key().to_hex();
        let target = format!("30078:{pk}:{d}");
        let ev = sign(&self.keys, 5, "", &[["a", &target]], "", T0);
        let id = ev.id.to_hex();
        self.deletions.push(ev);
        self.recs.iter_mut().find(|r| r.d == d).unwrap().deleted_by.push(id);
    }
    /// An older version of `d` that also went into `raw.jsonl`.
    pub fn older(&mut self, d: &str) {
        let e = sign(&self.keys, 30078, d, &[], "older ciphertext", T0 - 5000);
        self.recs.iter_mut().find(|r| r.d == d).unwrap().older.push(e);
    }
    /// The next version of `d`, as a later export would hold it.
    pub fn revise(&mut self, d: &str, status: &'static str, data: &str) {
        let keys = self.keys.clone();
        let r = self.recs.iter_mut().find(|r| r.d == d).unwrap();
        r.event = sign(&keys, r.kind, d, &[], "newer ciphertext", T0 + 60);
        r.status = status;
        r.data = Some(data.into());
    }

    pub fn event_id(&self, d: &str) -> String {
        self.recs.iter().find(|r| r.d == d).unwrap_or_else(|| panic!("no {d}")).event.id.to_hex()
    }

    pub fn live_count(&self, ty: &str) -> usize {
        self.recs.iter().filter(|r| r.ty == ty && r.status == "live").count()
    }

    pub fn parts(&self) -> Parts {
        let pk = self.keys.public_key().to_hex();
        let mut events: Vec<&Event> = self.recs.iter().flat_map(|r| r.older.iter().chain([&r.event])).chain(&self.deletions).collect();
        events.sort_by_key(|e| (e.kind.as_u16(), e.tags.identifier().unwrap_or("").to_string(), e.created_at, e.id));
        let raw: String = events.iter().map(|e| e.as_json() + "\n").collect();
        let mut types: BTreeMap<&str, Vec<&Rec>> = BTreeMap::new();
        for r in &self.recs {
            types.entry(&r.ty).or_default().push(r);
        }
        let mut by_type = serde_json::Map::new();
        let mut texts = vec![];
        for (ty, list) in &mut types {
            list.sort_by(|a, b| a.d.cmp(&b.d));
            let n = |s: &str| list.iter().filter(|r| r.status == s).count();
            by_type.insert((*ty).into(), json!({"records": list.len(), "live": n("live"), "tombstoned": n("tombstoned"), "failed": n("failed"),
                "deleted_by_kind5": list.iter().filter(|r| !r.deleted_by.is_empty()).count(), "versions": list.iter().map(|r| 1 + r.older.len()).sum::<usize>()}));
            let recs: Vec<String> = list.iter().map(|r| record_text(r)).collect();
            texts.push(format!("{}:[{}]", json!(ty), recs.join(",")));
        }
        let secrets = self.recs.iter().any(|r| !r.secret_fields.is_empty() && !r.redacted);
        let dels: Vec<Value> = self.deletions.iter().map(|e| json!({"event_id": e.id.to_hex(), "created_at": e.created_at.as_secs(), "targets": {"a": [], "e": []}})).collect();
        let records = format!(
            r#"{{"format":1,"exported_at":"2026-12-20T14:30:10Z","pubkey":"{pk}","secrets_included":{secrets},"types":{{{}}},"deletions":{},"failures":[]}}"#,
            texts.join(","),
            Value::Array(dels)
        );
        let failed = self.recs.iter().filter(|r| r.status == "failed").count();
        let manifest = json!({
            "format": 1, "exported_at": "2026-12-20T14:30:10Z",
            "app": {"name": "fiatlife", "server_version": "0.1.0", "package_version": "0.4.0:19"},
            "pubkey": pk, "npub": "npub1synthetic", "complete": failed == 0 && self.missing.is_empty(), "problems": [], "relays": [],
            "counts": {"by_type": by_type, "records": self.recs.len(), "raw_events": events.len(), "deletion_events": self.deletions.len(), "failures": failed},
            "failures": [],
            "blobs": {"blossom_url": null, "referenced": self.blobs.len() + self.missing.len(), "exported": self.blobs.len(),
                "missing": self.missing.iter().map(|m| json!({"sha256": m, "reason": "synthetic", "referenced_by": []})).collect::<Vec<_>>()},
            "secrets": {"included": secrets, "records": []}, "raw_whitespace_normalized": []
        });
        Parts { raw, records, manifest, files: self.blobs.iter().map(|(h, b)| (format!("files/{h}"), b.clone())).collect() }
    }

    pub fn zip(&self) -> Vec<u8> {
        self.parts().zip()
    }
}

fn record_text(r: &Rec) -> String {
    let tags: Vec<&[String]> = r.event.tags.iter().map(|t| t.as_slice()).collect();
    let err = if r.status == "failed" { json!({"stage": "decrypt", "reason": "synthetic"}) } else { Value::Null };
    format!(
        r#"{{"d_tag":{},"kind":{},"event_id":"{}","created_at":{},"status":"{}","data":{},"plaintext":null,"error":{err},"tags":{},"versions":{},"deleted_by":{},"secret_fields":{},"redacted":{}}}"#,
        json!(r.d),
        r.kind,
        r.event.id.to_hex(),
        r.event.created_at.as_secs(),
        r.status,
        r.data.as_deref().unwrap_or("null"),
        json!(tags),
        1 + r.older.len(),
        json!(r.deleted_by),
        json!(r.secret_fields),
        r.redacted
    )
}

impl Parts {
    pub fn entries(&self) -> Vec<(String, Vec<u8>)> {
        let mut v = vec![("raw.jsonl".to_string(), self.raw.clone().into_bytes()), ("records.json".into(), self.records.clone().into_bytes())];
        v.extend(self.files.iter().cloned());
        v.push(("manifest.json".into(), serde_json::to_vec_pretty(&self.manifest).unwrap()));
        v
    }
    pub fn zip(&self) -> Vec<u8> {
        pack(&self.entries())
    }
}

pub fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 }))
}

/// A STORE zip, as the exporter packs one; names are not checked, so bad ones can be made.
pub fn pack(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut cd) = (vec![], vec![]);
    for (name, data) in entries {
        let (crc, len, at) = (crc32(data).to_le_bytes(), (data.len() as u32).to_le_bytes(), (out.len() as u32).to_le_bytes());
        let mut common = vec![20, 0, 0, 8, 0, 0, 0, 0, 0x21, 0]; // version, UTF-8 names, STORE, time, date
        common.extend(crc);
        common.extend(len);
        common.extend(len);
        common.extend((name.len() as u16).to_le_bytes());
        common.extend([0, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&common);
        out.extend(name.as_bytes());
        out.extend(data);
        cd.extend(b"PK\x01\x02\x14\x03");
        cd.extend(&common);
        cd.extend([0u8; 6]);
        cd.extend((0o100600u32 << 16).to_le_bytes());
        cd.extend(at);
        cd.extend(name.as_bytes());
    }
    let n = (entries.len() as u16).to_le_bytes();
    let (size, at) = ((cd.len() as u32).to_le_bytes(), (out.len() as u32).to_le_bytes());
    out.extend(cd);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(n);
    out.extend(n);
    out.extend(size);
    out.extend(at);
    out.extend([0, 0]);
    out
}

/// New York midnight, in ms, for a few dates (EST -5, EDT -4).
pub fn ny(date: &str) -> i64 {
    let tz = jiff::tz::TimeZone::get("America/New_York").unwrap();
    date.parse::<jiff::civil::Date>().unwrap().to_zoned(tz).unwrap().timestamp().as_millisecond()
}

/// What an export should turn into, counted as it was made.
#[derive(Default, Debug, Clone)]
pub struct Expect(pub BTreeMap<&'static str, usize>);
impl Expect {
    pub fn add(&mut self, table: &'static str, n: usize) {
        *self.0.entry(table).or_default() += n;
    }
}

/// A household's worth of every type, `n` records of each (one budget, one salary with `checks`
/// paychecks), with every reference, `files` blobs, and the awkward spellings both apps write.
pub fn generated(keys: &Keys, n: usize, checks: usize, files: usize) -> (ExportZipBuilder, Expect) {
    let mut z = ExportZipBuilder::new(keys);
    let mut e = Expect::default();
    let day = |i: usize| ny("2024-01-01") + (i as i64 % 28) * 86_400_000;
    let hash: Vec<String> = (0..files).map(|i| z.blob(format!("%PDF-synthetic {i}").as_bytes())).collect();
    let mut left = hash.iter();
    for i in 0..n {
        let subs = ["ELECTRIC", "MORTGAGE_RENT", "STREAMING", "PHONE", "OTHER"];
        let freq = ["MONTHLY", "WEEKLY", "QUARTERLY", "ANNUALLY", "BIWEEKLY"];
        // The web app writes whole records; Android spells doubles "12.0".
        z.live(&format!("fiatlife/biller/co-{i}"), format!(r#"{{"id":"co-{i}","name":"Company {i}","normalizedName":"company {i}","linkedBillId":"b-{i}","isArchived":{},"updatedAt":{}}}"#, i % 7 == 0, 1_700_000_000_000u64 + i as u64));
        e.add("companies", 1);
        let pays: Vec<String> = (0..i % 4).map(|k| format!(r#"{{"date":{},"amount":{}.{k}0}}"#, day(i) + k as i64 * 31 * 86_400_000, 40 + i)).collect();
        e.add("bill_payments", pays.len());
        let (mut att, mut st) = (vec![], vec![]);
        if let Some(h) = left.next() {
            att.push(json!(h));
        }
        if let Some(h) = left.next() {
            st.push(json!({"hash": h, "addedAt": 1_700_000_000_123u64, "label": format!("Statement {i}")}));
        }
        z.live(&format!("fiatlife/bill/b-{i}"), format!(
            r#"{{"id":"b-{i}","name":"Bill {i}","amount":{}.0,"subcategory":"{}","frequency":"{}","dueDay":{},"autoPay":{},"renewalDateMillis":null,"initialPurchaseDateMillis":{},"recurrenceUnit":null,"recurrenceIntervalCount":1,"recurrenceTimezone":null,"isRecurring":true,"rateValidUntilMillis":null,"isCancelled":false,"cancelledAt":null,"statusHistory":[{{"date":{},"type":"CREATED","note":"made"}}],"accountName":"","notes":"line one\nline two","attachmentHashes":{},"statementEntries":{},"paymentHistory":[{}],"isPaid":false,"lastPaidDate":null,"createdAt":1690000000000,"updatedAt":1700000000000,"creditCardDetails":null,"linkedCreditAccountId":{},"linkedBillerId":"co-{i}","billerName":"Company {i}","payFromBankAccountId":"bank-{i}","payFromCreditAccountId":null}}"#,
            20 + i, subs[i % 5], freq[i % 5], 1 + i % 31, i % 2 == 0, day(i), day(i), json!(att), json!(st), pays.join(","),
            if i % 3 == 0 { json!(format!("cc-{i}")) } else { Value::Null }));
        e.add("bills", 1);
        z.live(&format!("fiatlife/settings/bank/bank-{i}"), format!(r#"{{"id":"bank-{i}","name":"Bank {i}","type":"SAVINGS","balance":{}.25,"availableBalance":1E3,"balanceAsOf":1700000000456,"simplefinAccountKey":"conn:{i}","updatedAt":1700000000000}}"#, 1000 + i));
        e.add("bank_accounts", 1);
        z.live(&format!("fiatlife/credit/cc-{i}"), format!(r#"{{"id":"cc-{i}","name":"Card {i}","type":"CREDIT_CARD","institution":"Acme","accountNumberLast4":"4242","apr":21.99,"standardApr":null,"promotionalApr":0.0,"promotionalAprEndDate":{},"promotionAppliesTo":"BOTH","deferredInterest":true,"currentBalance":{}.5,"statementBalanceAsOfMillis":1700000000000,"statementAmountDue":35,"dueDay":12,"linkedBillId":"b-{i}","annualFeeLinkedBillId":null,"notes":"","createdAt":1690000000000,"updatedAt":1700000000000,"statementEntries":[],"attachmentHashes":[],"creditLimit":5000,"minimumPaymentType":"FIXED","minimumPaymentValue":35,"originalPrincipal":0,"termMonths":null,"monthlyPaymentAmount":null,"startDate":null,"endDate":null,"annualFeeAmount":95,"annualFeeRenewalDateMillis":{},"annualFeeFrequency":"ANNUALLY","linkedPropertyTaxBillId":"b-{i}","propertyTaxEscrowed":false}}"#, day(i), 100 + i, day(i + 3)));
        e.add("credit_accounts", 1);
        z.live(&format!("fiatlife/btc/w-{i}"), format!(r#"{{"id":"w-{i}","name":"Wallet {i}","sats":{},"notes":"cold","retirement":{},"createdAt":1690000000000,"updatedAt":1700000000000}}"#, 100_000 * (i + 1), i % 2 == 1));
        e.add("btc_wallets", 1);
        z.live(&format!("fiatlife/cash/c-{i}"), format!(r#"{{"id":"c-{i}","name":"Safe {i}","amount":{},"notes":"","createdAt":1690000000000,"updatedAt":1700000000000}}"#, 20 * i));
        e.add("cash_holdings", 1);
        z.live(&format!("fiatlife/goal/g-{i}"), format!(r##"{{"id":"g-{i}","name":"Goal {i}","category":"VACATION","targetAmount":1.0E4,"currentAmount":{},"monthlyContribution":50.5,"targetDate":{},"notes":"","color":"#4CAF50","createdAt":1690000000000,"updatedAt":1700000000000}}"##, i, day(i)));
        e.add("goals", 1);
    }
    z.live("fiatlife/budget", r#"{"id":"","periodMonth":"2026-12","categoryBudgets":[{"key":"UTILITIES","kind":"bill","target":300,"manualSpent":0},{"key":"DINING","kind":"variable","target":200.0,"manualSpent":45.1}],"updatedAt":1700000000000}"#);
    e.add("monthly_budgets", 1);
    let line = |l: &str, a: &str| format!(r#"{{"id":"l","label":"{l}","amount":{a}}}"#);
    let log: Vec<String> = (0..checks)
        .map(|i| {
            let stub = left.next().map(|h| format!(r#","attachmentHash":"{h}","attachmentLabel":"stub.pdf""#)).unwrap_or_default();
            format!(
                r#"{{"id":"p-{i}","payDate":{},"grossPay":3400.0,"netPay":2510.33,"totalTaxes":700.1,"earnings":[{}],"taxes":[{}],"preTaxDeductions":[],"postTaxDeductions":[],"employerContributions":[],"notes":"stub"{stub}}}"#,
                ny("2001-01-05") + i as i64 * 7 * 86_400_000, line("Regular", "3400.00"), line("FITW", "700.10")
            )
        })
        .collect();
    z.live("fiatlife/salary", format!(
        r#"{{"id":"sal","name":"Job","payType":"HOURLY","hourlyRate":42.50,"annualSalary":0,"standardHoursPerPeriod":80.0,"overtimeHours":0,"overtimeMultiplier":1.5,"payFrequency":"BIWEEKLY","filingStatus":"SINGLE","state":"NY","county":"","allowances":0,"preTaxDeductions":[{{"id":"d","name":"401k","amount":5.0,"type":"PRE_TAX","category":"TRADITIONAL_401K","isPercentage":true,"isEnabled":true}}],"postTaxDeductions":[],"directDeposits":[],"taxOverrides":{{}},"firstPaydayOfYearMillis":{},"payRateHistory":[{{"id":"r1","effectiveDate":{},"hourlyRate":40.0,"note":"start"}},{{"id":"r2","effectiveDate":{},"payType":"HOURLY","hourlyRate":42.5}}],"paycheckLog":[{}],"updatedAt":1700000000000}}"#,
        ny("2026-01-02"), ny("2025-07-01"), ny("2024-01-01"), log.join(",")
    ));
    e.add("paycheck_settings", 1);
    e.add("pay_changes", 2);
    e.add("paychecks", checks);
    (z, e)
}
