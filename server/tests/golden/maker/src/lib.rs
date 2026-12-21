//! Runs the current app's export code over a fake relay holding made-up events, and saves the zip.
#![cfg(test)]
#![allow(dead_code, unused_imports)]

#[path = "../../../../../apps/web/server/src/config.rs"]
mod config;
#[path = "../../../../../apps/web/server/src/export.rs"]
mod export;
#[path = "../../../../../apps/web/server/src/export_relay.rs"]
mod export_relay;
#[path = "../../../../../apps/web/server/src/nostr_support.rs"]
mod nostr_support;
#[path = "../../../../../apps/web/server/src/relay_raw.rs"]
mod relay_raw;
#[path = "../../../../../apps/web/server/src/salary_merge.rs"]
mod salary_merge;
#[path = "../../../../../apps/web/server/src/zipstore.rs"]
mod zipstore;

use export_relay::tests::{FakeRelay, Stored};
use nostr::{EventBuilder, Keys, Kind, Tag, Timestamp};
use sha2::{Digest, Sha256};

const T0: u64 = 1_797_777_010; // 2026-12-20T14:30:10Z

struct Maker {
    keys: Keys,
    stored: Vec<Stored>,
}

impl Maker {
    fn event(&mut self, kind: u16, d: &str, tags: &[(&str, &str)], content: &str, at: u64) {
        let mut b = EventBuilder::new(Kind::Custom(kind), content);
        if kind != 5 {
            b = b.tag(Tag::parse(["d", d]).unwrap());
        }
        for (k, v) in tags {
            b = b.tag(Tag::parse([*k, *v]).unwrap());
        }
        let e = b.custom_created_at(Timestamp::from(at)).sign_with_keys(&self.keys).unwrap();
        self.stored.push(Stored::from_event(&e));
    }
    fn data(&mut self, d: &str, json: &str) {
        let c = nostr_support::encrypt_to_self(&self.keys, json).unwrap();
        // One second apart: the exporter pages by time, and can't page past a full page in one second.
        let at = T0 - 2000 + self.stored.len() as u64;
        self.event(30078, d, &[], &c, at);
    }
}

fn sha(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

#[tokio::test]
#[ignore = "writes tests/golden/export.zip"]
async fn make_golden_zip() {
    let keys = Keys::parse(&sha(b"fiatlife golden export: a synthetic key")).unwrap();
    let mut m = Maker { keys: keys.clone(), stored: vec![] };
    let blobs = [b"%PDF-1.4 synthetic receipt".to_vec(), b"%PDF-1.4 synthetic statement".to_vec(), b"%PDF-1.4 synthetic pay stub".to_vec()];
    let (receipt, statement, stub, lost) = (sha(&blobs[0]), sha(&blobs[1]), sha(&blobs[2]), sha(b"a file nobody has any more"));
    // Dates are New York midnights: 2026-01-01, 2026-02-01, 2026-06-15 (summer time), 2026-11-16.
    m.data("fiatlife/biller/co-power", r#"{"id":"co-power","name":"Example Power","normalizedName":"example power","linkedBillId":"b-power","isArchived":false,"updatedAt":1797000000000}"#);
    m.data("fiatlife/biller/co-power-2", r#"{"id":"co-power-2","name":"example  power","normalizedName":"example power","linkedBillId":null,"isArchived":true,"updatedAt":1797000000000}"#);
    m.data("fiatlife/bill/b-power", &format!(r#"{{"id":"b-power","name":"Electric","amount":118.20,"subcategory":"ELECTRIC","category":null,"frequency":"MONTHLY","dueDay":14,"autoPay":true,"renewalDateMillis":null,"accountName":"","notes":"Paper bill","attachmentHashes":["{receipt}","{lost}"],"statementEntries":[{{"hash":"{statement}","addedAt":1797000000123,"label":"November"}}],"paymentHistory":[{{"date":1767243600000,"amount":121.07}},{{"date":1769922000000,"amount":118.2}}],"isPaid":false,"lastPaidDate":1769922000000,"createdAt":1767243600000,"updatedAt":1797000000000,"linkedBillerId":"co-power","billerName":"Example Power","payFromBankAccountId":"bank-main","linkedCreditAccountId":null}}"#));
    m.data("fiatlife/bill/b-card", r#"{"id":"b-card","name":"Card payment","amount":35.0,"subcategory":"CREDIT_CARD","frequency":"MONTHLY","dueDay":31,"linkedCreditAccountId":"cc-1","payFromBankAccountId":"bank-old","creditCardDetails":{"currentBalance":812.4,"apr":21.99},"updatedAt":1797000000000}"#);
    m.data("fiatlife/credit/cc-1", r#"{"id":"cc-1","name":"Everyday card","type":"CREDIT_CARD","institution":"Example Bank","accountNumberLast4":"4242","apr":21.99,"currentBalance":812.4,"dueDay":31,"creditLimit":5000.0,"minimumPaymentType":"FIXED","minimumPaymentValue":35.0,"linkedBillId":"b-card","createdAt":1767243600000,"updatedAt":1797000000000}"#);
    m.data("fiatlife/settings/bank/bank-main", r#"{"id":"bank-main","name":"Checking","type":"CHECKING","balance":2410.55,"availableBalance":2300.0,"balanceAsOf":1797000000000,"simplefinAccountKey":"demo:1","updatedAt":1797000000000}"#);
    m.data("fiatlife/btc/w-1", r#"{"id":"w-1","name":"Cold storage","sats":2500000,"notes":"","retirement":false,"createdAt":1767243600000,"updatedAt":1797000000000}"#);
    m.data("fiatlife/cash/c-1", r#"{"id":"c-1","name":"Safe","amount":400.0,"notes":"","createdAt":1767243600000,"updatedAt":1797000000000}"#);
    m.data("fiatlife/goal/g-1", r##"{"id":"g-1","name":"Trip","category":"VACATION","targetAmount":3000.0,"currentAmount":333.333333333333,"monthlyContribution":250.0,"targetDate":1781496000000,"notes":"","color":"#4CAF50","createdAt":1767243600000,"updatedAt":1797000000000}"##);
    m.data("fiatlife/goal/g-2", r##"{"id":"g-2","name":"Rainy day","category":"EMERGENCY_FUND","targetAmount":1000,"currentAmount":50,"targetDate":1781539200000,"updatedAt":1797000000000}"##);
    m.data("fiatlife/budget", r#"{"id":"","periodMonth":"2026-12","categoryBudgets":[{"key":"UTILITIES","kind":"bill","target":300,"manualSpent":0},{"key":"DINING","kind":"variable","target":200,"manualSpent":45.1}],"updatedAt":1797000000000}"#);
    m.data("fiatlife/salary", &format!(r#"{{"id":"sal","name":"Example job","payType":"HOURLY","hourlyRate":42.5,"payFrequency":"BIWEEKLY","filingStatus":"SINGLE","state":"NY","preTaxDeductions":[{{"id":"d1","name":"401k","amount":5.0,"isPercentage":true}}],"payRateHistory":[{{"id":"r1","effectiveDate":1767243600000,"hourlyRate":42.5,"note":"New year"}}],"paycheckLog":[{{"id":"p1","payDate":1769922000000,"grossPay":3400.0,"netPay":2510.33,"totalTaxes":700.1,"earnings":[{{"id":"e","label":"Regular","amount":3400.0}}],"taxes":[],"attachmentHash":"{stub}","attachmentLabel":"stub.pdf"}},{{"id":"p2","payDate":1763269200000,"grossPay":3400.0,"netPay":2510.33,"autoGenerated":true}}],"updatedAt":1797000000000}}"#));
    m.data("fiatlife/settings/app", r#"{"schemaVersion":3,"blossomUrl":"https://blossom.example","flags":{"hideCents":"true"},"updatedAt":1797000000000}"#);
    m.data("fiatlife/settings/simplefin", r#"{"accessUrl":"https://demo:synthetic-password@bridge.example/simplefin","connectedAtMs":1797000000000,"lastFetchedAtMs":1797000000500}"#);
    m.data("fiatlife/bill/b-deleted", r#"{"deleted":true}"#);
    m.data("fiatlife/goal/g-kind5", r#"{"id":"g-kind5","name":"Covered by a deletion","updatedAt":1797000000000}"#);
    m.data("fiatlife/futuretype/x", r#"{"id":"x"}"#);
    m.event(30078, "fiatlife/bill/b-broken", &[], "not a ciphertext", T0 - 900);
    // CypherLog subscriptions: tags only, encrypted JSON, both kinds of one id, and a deleted one.
    m.event(37004, "sub-music", &[("name", "Music Box"), ("cost", "10.99 USD"), ("billing_frequency", "monthly"), ("subscription_type", "Music"), ("renewal_date", "2026-12-28"), ("fiatlife_payment", "1767243600000|10.99"), ("vendor_plan", "family"), ("alt", "Subscription: Music Box")], "", T0 - 800);
    m.event(30078, "subscription:sub-music", &[("name", "Music Box (old)"), ("cost", "9.99")], "", T0 - 5000);
    let news = nostr_support::encrypt_to_self(&keys, r#"{"name":"News Daily","cost":"4.00","billingFrequency":"monthly","subscriptionType":"News"}"#).unwrap();
    m.event(37004, "sub-news", &[("alt", "Encrypted subscription data")], &news, T0 - 700);
    m.event(37004, "sub-gone", &[("name", "Cancelled long ago"), ("cost", "1")], "", T0 - 700);
    m.data("fiatlife/cypherlog_deleted/sub-gone", r#"{"deleted":true,"dTag":"sub-gone","updatedAt":1797000000000}"#);
    let target = format!("30078:{}:fiatlife/goal/g-kind5", keys.public_key());
    m.event(5, "", &[("a", &target)], "", T0 - 10);

    let (url, _) = FakeRelay { events: m.stored, cap: 7, require_auth: true, ..Default::default() }.spawn().await;
    let bundle = export::run_export(
        &keys,
        &[url.clone()],
        |_| relay_raw::RelayConnectOptions { insecure_tls: false },
        export::ExportOptions { include_secrets: true },
        export::ExportMeta { exported_at_unix: T0 as i64, server_version: "0.1.0".into(), package_version: Some("0.4.0:19".into()), npub: "npub1synthetic".into() },
        |_, want| {
            let found = blobs.iter().find(|b| sha(b) == want).cloned();
            async move { found.ok_or_else(|| "the server answered 404".to_string()) }
        },
    )
    .await
    .unwrap();
    std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/../export.zip"), &bundle.zip).unwrap();
}
