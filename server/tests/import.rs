//! The importer over synthetic exports (SCHEMA §8): counts, round trips, running twice, deletions,
//! CypherLog subscriptions and ownership (INVARIANTS F1–F4, F8, B3).
#![allow(non_snake_case)]

mod common;
use common::export::{generated, ny, ExportZipBuilder, Expect, T0};
use common::rebuild::{differs, target, Rebuilder};
use common::*;

const NOT_DATA: &[&str] = &["import_runs", "auth_tokens"];

async fn ok(ts: &TestServer, who: &Person, zip: &[u8], q: &str) -> Value {
    let r = import(ts, who, zip, q).await;
    assert_eq!(r.code(), 200, "import: {}", r.json);
    r.json
}

fn outcome(rep: &Value, ty: &str, what: &str) -> u64 {
    rep["types"][ty]["outcomes"][what].as_u64().unwrap_or(0)
}

/// How many entries a needs-a-look list holds for this d tag.
fn listed(rep: &Value, list: &str, d: &str) -> usize {
    rep["needs_look"][list].as_array().unwrap_or_else(|| panic!("no list {list}: {rep}")).iter().filter(|e| e["d_tag"] == d).count()
}

fn check_counts(ts: &TestServer, z: &ExportZipBuilder, e: &Expect, rep: &Value) -> usize {
    let mut n = 0;
    for (ty, c) in z.parts().manifest["counts"]["by_type"].as_object().unwrap() {
        assert_eq!(&rep["types"][ty]["in_export"], c, "[F1] {ty} in_export");
        let sum: u64 = rep["types"][ty]["outcomes"].as_object().unwrap().values().map(|v| v.as_u64().unwrap()).sum();
        assert_eq!(json!(sum), c["records"], "[F1] {ty} outcomes don't add up: {}", rep["types"][ty]);
        n += sum as usize;
    }
    for (t, want) in &e.0 {
        assert_eq!(rep["rows"][*t], json!(want), "[F1] report rows for {t}");
        assert_eq!(ts.count(&format!("SELECT count(*) FROM {t}")), *want as i64, "[F1] rows in {t}");
        assert_eq!(rep["expected_in_app"][*t], json!(want), "[F1] what the app shows today for {t}");
    }
    n
}

async fn round_trip(ts: &TestServer, who: &Person, z: &ExportZipBuilder) -> usize {
    let rb = Rebuilder::new(ts, who);
    let ids: std::collections::HashMap<String, String> = ts.sql(|c| {
        c.prepare("SELECT event_id, target_id FROM import_items WHERE outcome = 'written' AND target_id IS NOT NULL").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap()
    });
    let mut n = 0;
    for r in z.recs.iter().filter(|r| r.status == "live" && target(&r.ty).is_some()) {
        let id = ids.get(&r.event.id.to_hex()).unwrap_or_else(|| panic!("[F3] {} became no row", r.d));
        let got = rb.payload(&r.ty, id).await;
        let want: Value = serde_json::from_str(r.data.as_ref().unwrap()).unwrap();
        if let Some(d) = differs(&got, &want, "") {
            panic!("[F3] {} does not round-trip: {d}", r.d);
        }
        n += 1;
    }
    n
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportCountsMatchManifest() {
    let w = world();
    let ts = &w.ts;
    let (mut z, e) = generated(&w.owner.keys, 6, 20, 8);
    z.tombstone("fiatlife/bill/gone");
    z.failed("fiatlife/goal/broken");
    z.live("fiatlife/futuretype/x", r#"{"z":1}"#);
    z.live("fiatlife/settings/app", r#"{"schemaVersion":3,"blossomUrl":"https://blossom.example","flags":{"hideCents":"true"},"updatedAt":1700000000000,"other":[1]}"#);
    z.older("fiatlife/bill/b-0");
    z.delete_by_kind5("fiatlife/goal/g-1");
    let rep = ok(ts, &w.owner, &z.zip(), "").await;
    let n = check_counts(ts, &z, &e, &rep);
    assert_eq!(n, z.recs.len(), "[B19] every record has an outcome");
    assert_eq!((outcome(&rep, "bill", "skipped_tombstone"), outcome(&rep, "goal", "refused_failed"), outcome(&rep, "futuretype", "refused_unknown_type")), (1, 1, 1));
    assert_eq!(listed(&rep, "live_but_deleted_by_kind5", "fiatlife/goal/g-1"), 1, "[Q6] imported as live, and listed");
    assert_eq!(listed(&rep, "refused", "fiatlife/goal/broken") + listed(&rep, "refused", "fiatlife/futuretype/x"), 2, "[F3] what was refused is named");
    assert_eq!(rep["deletions"], json!(1));
    // Preferences: the flags the app holds today; the Blossom address isn't kept, and says so.
    assert_eq!(listed(&rep, "blossom_url_dropped", "fiatlife/settings/app"), 1);
    let p = ts.get("/api/v1/households/home/preferences", b(&w.owner)).await.json;
    assert_eq!((p["preferences"]["flags"].clone(), p["preferences"]["schemaVersion"].clone()), (json!({"hideCents": "true"}), json!(3)));
    assert_eq!(p["preferences"]["org.fiatlife.import"]["other"], json!([1]), "[F3] unknown settings are kept");
    assert!(!p.to_string().contains("blossom.example"));
    // Every bill has a due date, and the database agrees with itself.
    assert_eq!(ts.count("SELECT count(*) FROM bills WHERE next_due_date IS NULL"), 0);
    let (lines, good) = homebrew_server::backup::check(&ts.state);
    assert!(good, "{lines:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportRoundTripsEveryPayload() {
    let w = world();
    let ts = &w.ts;
    let (mut z, _) = generated(&w.owner.keys, 5, 12, 6);
    let h = z.missing_blob("never fetched");
    let h2 = z.blob(b"kept once");
    // Everything awkward a payload can hold (SCHEMA §8.5).
    z.live("fiatlife/bill/odd", format!(
        r#"{{"name":"  Odd  ","amount":0.123456789012345678,"category":"CABLE_STREAMING","frequency":"SOMETIMES","dueDay":31,"initialPurchaseDateMillis":{},"cancelledAt":0,"isPaid":null,"linkedBillerId":"nobody","payFromBankAccountId":"","linkedCreditAccountId":"cc-1","visibility":"private","files":["x"],"version":9,"newField":{{"deep":[1.10,1e2,null]}},"paymentHistory":[{{"date":{},"amount":1.23E1,"method":"card"}},{{"amount":5}}],"attachmentHashes":["{}","{h2}","{h2}","not a hash"],"statementEntries":[{{"hash":"{h}","addedAt":1700000000001,"label":"May","extra":true}}],"creditCardDetails":{{"currentBalance":1200.0,"apr":19.99,"future":[1]}},"updatedAt":0}}"#,
        ny("2024-03-10") + 43_200_000, ny("2024-11-03") + 1, h.to_uppercase()
    ));
    z.live("fiatlife/bill/dst", format!(r#"{{"id":"dst","name":"DST","amount":-5.5,"renewalDateMillis":{},"rateValidUntilMillis":{}}}"#, ny("2024-03-10"), ny("2024-11-03")));
    z.live("fiatlife/bill/bare", "{}");
    z.live("fiatlife/settings/bank/lower", r#"{"id":"lower","name":"L","type":"savings","balance":-12.50,"simplefinAccountKey":"conn:1"}"#);
    z.live("fiatlife/settings/bank/typeless", r#"{"id":"typeless","name":"T","type":null,"balance":123456789012345.12345678}"#);
    z.live("fiatlife/biller/dup", r#"{"id":"dup","name":"COMPANY   0","normalizedName":"something else","isArchived":false,"updatedAt":5}"#);
    z.live("fiatlife/goal/red", r#"{"id":"red","name":"R","color":"red","category":"YACHT","targetAmount":12345678.123456785}"#);
    z.recs.retain(|r| r.d != "fiatlife/budget");
    z.live("fiatlife/budget", r#"{"id":"","periodMonth":"","categoryBudgets":[{"key":"DINING","kind":"VARIABLE","target":1.5,"manualSpent":2},{"key":"NOPE","kind":"BILL","target":1,"manualSpent":0},{"key":"UTILITIES","kind":"BILL","target":9,"manualSpent":4}],"updatedAt":1700000000000}"#);
    let rep = ok(ts, &w.owner, &z.zip(), "").await;
    let n = round_trip(ts, &w.owner, &z).await;
    assert_eq!(n, z.recs.iter().filter(|r| r.status == "live").count(), "[B19] every live record compared");
    // What was kept, rounded or replaced is listed, by name only.
    for (list, d) in [
        ("rounded_money", "fiatlife/bill/odd"), ("rounded_money", "fiatlife/goal/red"), ("unknown_enums", "fiatlife/bill/odd"), ("unknown_enums", "fiatlife/goal/red"),
        ("dangling_refs", "fiatlife/bill/odd"), ("non_midnight_dates", "fiatlife/bill/odd"), ("duplicate_company_names", "fiatlife/biller/dup"),
        ("duplicate_simplefin_keys", "fiatlife/settings/bank/typeless"), ("unnamed", "fiatlife/bill/bare"), ("budget_categories_dropped", "fiatlife/budget"),
    ] {
        let want = usize::from(list != "duplicate_simplefin_keys");
        assert!(listed(&rep, list, d) >= want, "{list} should name {d}: {}", rep["needs_look"][list]);
    }
    assert_eq!(listed(&rep, "non_midnight_dates", "fiatlife/bill/dst"), 0, "midnight on a day the clocks change is midnight");
    let one = |q: &str| -> String { ts.sql(|c| c.query_row(q, [], |r| r.get(0)).unwrap()) };
    assert_eq!(one("SELECT amount FROM bills WHERE name = '  Odd  '"), "0.12345679", "[T1] rounded half to even at 8 places");
    assert_eq!(one("SELECT target_amount FROM goals WHERE name = 'R'"), "12345678.12345678", "[T1] half goes to even");
    assert_eq!(one("SELECT renewal_date || ' ' || rate_valid_until FROM bills WHERE name = 'DST'"), "2024-03-10 2024-11-03");
    assert_eq!(one("SELECT initial_purchase_date || ' ' || subcategory || ' ' || frequency FROM bills WHERE name = '  Odd  '"), "2024-03-10 STREAMING MONTHLY");
    assert_eq!(one("SELECT normalized_name FROM companies WHERE name = 'COMPANY   0'"), "company 0 (2)");
    assert_eq!(one("SELECT account_type FROM bank_accounts WHERE name = 'L'"), "SAVINGS");
    assert_eq!(one("SELECT visibility FROM bills WHERE name = '  Odd  '"), "household", "a payload can't choose its own columns");
    // The doubled company can still be edited.
    let c = one("SELECT id FROM companies WHERE name = 'COMPANY   0'");
    let r = ts.patch(&url("home", "company", &c), b(&w.owner), &json!({"expected_version": 1, "is_archived": true})).await;
    assert_eq!((r.code(), r.json["normalized_name"].clone()), (200, json!("company 0 (2)")));
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportKeepsEveryFileReference() {
    let w = world();
    let ts = &w.ts;
    let (mut z, _) = generated(&w.owner.keys, 4, 6, 10);
    let gone = z.missing_blob("lost");
    let stray = z.blob(b"named by nothing current");
    let odd = z.blob(b"named by a field nobody knows");
    z.live("fiatlife/credit/f", format!(r#"{{"id":"f","name":"F","attachmentHashes":["{gone}"],"receiptHash":"{odd}"}}"#));
    let rep = ok(ts, &w.owner, &z.zip(), "").await;
    let stored = z.blobs.len() as i64 - 2;
    assert_eq!(stored, 10);
    assert_eq!(ts.count("SELECT count(*) FROM record_files WHERE status = 'stored'"), stored);
    assert_eq!(ts.count("SELECT count(*) FROM record_files WHERE status = 'missing'"), 1);
    assert_eq!((rep["files"]["in_zip"].clone(), rep["files"]["stored"].clone(), rep["files"]["missing"].clone()), (json!(12), json!(10), json!(1)));
    assert_eq!(listed(&rep, "unplaced_files", "fiatlife/credit/f"), 1, "a file under an unknown field is named, not lost quietly");
    assert!(!tree(ts, "files").keys().any(|p| p.ends_with(&stray)), "a blob nothing references isn't stored");
    // The bytes come back through the record; the missing one says so.
    let mut served = 0;
    for (rt, rid, fid, sha) in ts.sql(|c| c.prepare("SELECT record_type, record_id, id, sha256 FROM record_files WHERE status = 'stored'").unwrap().query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))).unwrap().collect::<Result<Vec<_>, _>>().unwrap()) {
        let r = ts.get(&format!("{}/files/{fid}", url("home", &rt, &rid)), b(&w.member)).await;
        assert_eq!((r.code(), r.body.to_vec()), (200, z.blobs[&sha].clone()));
        served += 1;
    }
    assert_eq!(served, 10);
    // Naming a file you never had doesn't get you someone else's bytes, now or after an edit.
    let theirs = b"the member's own scan".to_vec();
    let up = ts.send_bytes("POST", "/api/v1/households/home/files", b(&w.member), Some(&theirs), Some("application/octet-stream")).await;
    let sha = up.json["sha256"].as_str().unwrap().to_string();
    let mut z2 = ExportZipBuilder::new(&w.owner.keys);
    z2.live("fiatlife/bill/peek", format!(r#"{{"id":"peek","name":"Peek","amount":1,"attachmentHashes":["{sha}"]}}"#));
    ok(ts, &w.owner, &z2.zip(), "").await;
    let bid: String = ts.sql(|c| c.query_row("SELECT id FROM bills WHERE name = 'Peek'", [], |r| r.get(0)).unwrap());
    let u = url("home", "bill", &bid);
    let r = ts.patch(&u, b(&w.owner), &json!({"expected_version": 1, "files": [{"role": "attachment", "sha256": sha}]})).await;
    assert_eq!((r.code(), r.json["files"][0]["status"].clone()), (200, json!("missing")), "a hash alone doesn't open a file");
    // Uploading the same bytes does fill it in.
    ts.send_bytes("POST", "/api/v1/households/home/files", b(&w.owner), Some(&theirs), Some("application/octet-stream")).await;
    let r = ts.patch(&u, b(&w.owner), &json!({"expected_version": 2, "files": [{"role": "attachment", "sha256": sha}]})).await;
    assert_eq!((r.code(), r.json["files"][0]["status"].clone()), (200, json!("stored")));
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportTwiceCreatesNothing() {
    let w = world();
    let ts = &w.ts;
    let (mut z, _) = generated(&w.owner.keys, 5, 10, 4);
    z.tombstone("fiatlife/bill/gone");
    z.failed("fiatlife/goal/broken");
    z.sub(37004, "s1", &[["name", "Stream"], ["cost", "9.99"]], None, T0);
    z.sub(30078, "subscription:s1", &[["name", "Stream"], ["cost", "8.99"]], None, T0 - 9);
    z.sub_deleted("s2", None);
    z.live("fiatlife/settings/app", r#"{"schemaVersion":3,"flags":{"a":"b"}}"#);
    let mut sf = z.live("fiatlife/settings/simplefin", r#"{"accessUrl":"https://u:pw@bridge.example/simplefin","connectedAtMs":1700000000000}"#).clone();
    sf.secret_fields = vec!["/accessUrl".into()];
    *z.recs.last_mut().unwrap() = sf;
    let zip = z.zip();
    // A dry run answers the same report and writes only its own line.
    let (before, files) = (dump(ts, NOT_DATA), tree(ts, ""));
    let dry = ok(ts, &w.owner, &zip, "&dry_run=true").await;
    assert_eq!(dump(ts, NOT_DATA), before, "[F2] a dry run wrote something");
    assert_eq!(tree(ts, "files"), files.into_iter().filter(|(p, _)| p.contains("/files/")).collect(), "[F2] a dry run stored a file");
    assert_eq!(ts.count("SELECT count(*) FROM import_runs WHERE dry_run = 1 AND status = 'ok'"), 1);
    let first = ok(ts, &w.owner, &zip, "").await;
    for k in ["types", "rows", "expected_in_app", "files", "simplefin", "needs_look"] {
        assert_eq!(dry[k], first[k], "[F2] the dry run's {k} differs from the real run's");
    }
    // The same zip again changes no row, version, change number or file.
    let (before, files) = (dump(ts, NOT_DATA), tree(ts, ""));
    let again = ok(ts, &w.owner, &zip, "").await;
    assert_eq!(dump(ts, NOT_DATA), before, "[F2] the second run wrote something");
    assert_eq!(tree(ts, "files").len() + tree(ts, "staging").len(), files.keys().filter(|p| p.contains("/files/") || p.contains("/staging/")).count());
    for (ty, t) in again["types"].as_object().unwrap() {
        assert_eq!(t["outcomes"]["written"].as_u64().unwrap_or(0), 0, "[F2] {ty}");
        assert_eq!(outcome(&again, ty, "already_present"), outcome(&first, ty, "written"), "[F2] {ty}");
    }
    assert_eq!(again["rows"]["bills"], json!(0));
    // After edits, soft deletes and hard deletes in between: still nothing comes back.
    let ids: Vec<String> = ts.sql(|c| c.prepare("SELECT id FROM bills ORDER BY name LIMIT 3").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap());
    assert_eq!(ts.patch(&url("home", "bill", &ids[0]), b(&w.owner), &json!({"expected_version": 1, "name": "Mine now"})).await.code(), 200);
    assert_eq!(ts.delete(&url("home", "bill", &ids[1]), b(&w.owner)).await.code(), 204);
    assert_eq!(ts.delete(&format!("{}?hard=true", url("home", "bill", &ids[2])), b(&w.owner)).await.code(), 204);
    let before = dump(ts, NOT_DATA);
    ok(ts, &w.owner, &zip, "").await;
    assert_eq!(dump(ts, NOT_DATA), before, "[F2] a run after edits wrote something");
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportNewerExportChangesNothingExisting() {
    let w = world();
    let ts = &w.ts;
    let (mut z, _) = generated(&w.owner.keys, 3, 4, 0);
    z.failed("fiatlife/goal/later");
    z.sub(30078, "subscription:s9", &[["name", "Old kind"], ["cost", "4"]], None, T0 - 50);
    ok(ts, &w.owner, &z.zip(), "").await;
    let before = dump(ts, &[NOT_DATA, &["goals", "bills", "import_items", "server_meta", "bill_payments"]].concat());
    let old: Vec<String> = dump(ts, &[])["bills"].clone();
    z.revise("fiatlife/bill/b-0", "live", r#"{"id":"b-0","name":"Changed later","amount":1}"#);
    z.revise("fiatlife/bill/b-1", "tombstoned", r#"{"deleted":true}"#);
    z.revise("fiatlife/goal/later", "live", r#"{"id":"later","name":"Readable now"}"#);
    z.live("fiatlife/bill/new", r#"{"id":"new","name":"New","amount":3,"linkedBillerId":"co-1","payFromBankAccountId":"bank-2"}"#);
    z.sub(37004, "s9", &[["name", "New kind"], ["cost", "5"]], None, T0 + 5);
    let rep = ok(ts, &w.owner, &z.zip(), "").await;
    assert_eq!((outcome(&rep, "bill", "changed_since_import"), outcome(&rep, "bill", "written"), outcome(&rep, "bill", "already_present")), (2, 1, 1));
    assert_eq!(listed(&rep, "changed_since_import", "fiatlife/bill/b-0") + listed(&rep, "changed_since_import", "fiatlife/bill/b-1"), 2);
    assert_eq!(outcome(&rep, "goal", "written"), 1, "a record that couldn't be read before comes in once it can");
    assert_eq!(outcome(&rep, "cypherlog_subscription", "merged"), 1, "the same subscription under its new kind isn't a second bill");
    let after = dump(ts, &[NOT_DATA, &["goals", "bills", "import_items", "server_meta", "bill_payments"]].concat());
    assert_eq!(after, before);
    let now = &dump(ts, &[])["bills"];
    assert_eq!((now.len(), old.iter().all(|r| now.contains(r))), (old.len() + 1, true), "[F2] an existing bill changed");
    // A new record's references find the rows the first run made.
    let (co, bank): (Option<String>, Option<String>) = ts.sql(|c| c.query_row("SELECT company_id, pay_from_bank_account_id FROM bills WHERE name = 'New'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap());
    assert!(co.is_some() && bank.is_some(), "references to rows from an earlier run");
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportConcurrentRunsSerialize() {
    let w = world();
    let ts = &w.ts;
    let (z, e) = generated(&w.owner.keys, 4, 10, 3);
    let zip = z.zip();
    let (a, c) = tokio::join!(import(ts, &w.owner, &zip, ""), import(ts, &w.owner, &zip, ""));
    assert_eq!((a.code(), c.code()), (200, 200));
    let wrote = |r: &Resp| r.json["rows"]["bills"].as_u64().unwrap();
    assert_eq!(wrote(&a) + wrote(&c), e.0["bills"] as u64, "[F2] both runs wrote");
    for (t, n) in &e.0 {
        assert_eq!(ts.count(&format!("SELECT count(*) FROM {t}")), *n as i64, "[F2] {t}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportTombstonesNeverLive() {
    let w = world();
    let ts = &w.ts;
    let mut z = ExportZipBuilder::new(&w.owner.keys);
    let types = ["biller/x", "bill/x", "credit/x", "settings/bank/x", "btc/x", "cash/x", "goal/x", "budget", "salary", "settings/app", "settings/simplefin"];
    for t in types {
        z.tombstone(&format!("fiatlife/{t}"));
    }
    z.push_tombstoned_sub("s");
    // One the exporter called live although its payload says deleted.
    z.live("fiatlife/goal/mislabelled", r#"{"deleted":true}"#.to_string());
    let rep = ok(ts, &w.owner, &z.zip(), "").await;
    for (t, _) in TYPES {
        let tbl = fiatlife::app().record(t).unwrap().table;
        assert_eq!(ts.count(&format!("SELECT count(*) FROM {tbl}")), 0, "[F4] a tombstone became a {t}");
    }
    assert_eq!(ts.count("SELECT count(*) FROM import_items WHERE outcome = 'skipped_tombstone'"), types.len() as i64 + 2);
    assert_eq!(rep["simplefin"], json!("absent"));
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportCypherLogDeletedHonoured() {
    let w = world();
    let ts = &w.ts;
    let mut z = ExportZipBuilder::new(&w.owner.keys);
    let t: &[[&str; 2]] = &[["name", "Dead"], ["cost", "1"]];
    z.sub(37004, "by-suffix", t, None, T0);
    z.sub(37004, "by-payload", t, None, T0);
    z.sub(30078, "subscription:legacy", t, None, T0);
    z.sub(37004, "alive", &[["name", "Alive"], ["cost", "1"]], None, T0);
    z.sub_deleted("by-suffix", None);
    z.sub_deleted("something-else", Some("by-payload"));
    z.sub_deleted("subscription:legacy", None);
    let rep = ok(ts, &w.owner, &z.zip(), "").await;
    assert_eq!(outcome(&rep, "cypherlog_subscription", "skipped_deleted_by_cypherlog"), 2, "[F4]");
    assert_eq!(outcome(&rep, "subscription_legacy", "skipped_deleted_by_cypherlog"), 1, "[F4]");
    assert_eq!(ts.count("SELECT count(*) FROM bills WHERE name = 'Dead'"), 0, "[F4] a deleted subscription became a bill");
    assert_eq!((ts.count("SELECT count(*) FROM bills"), rep["expected_in_app"]["bills"].clone()), (1, json!(1)));
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportCypherLogDuplicatesMergeToOne() {
    let w = world();
    let ts = &w.ts;
    let mut z = ExportZipBuilder::new(&w.owner.keys);
    z.sub(30078, "subscription:a", &[["name", "A old"], ["cost", "1"], ["updated_at", "100"]], None, T0 - 9);
    z.sub(37004, "a", &[["name", "A new"], ["cost", "2"], ["updated_at", "200"]], None, T0);
    // The legacy copy wins when it is the newer one.
    z.sub(30078, "subscription:b", &[["name", "B newer"], ["cost", "1"], ["updated_at", "9999999999"]], None, T0);
    z.sub(37004, "b", &[["name", "B older"], ["cost", "2"]], None, T0);
    let rep = ok(ts, &w.owner, &z.zip(), "").await;
    let names: Vec<String> = ts.sql(|c| c.prepare("SELECT name FROM bills ORDER BY name").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap());
    assert_eq!(names, ["A new", "B newer"], "[F4]");
    assert_eq!((outcome(&rep, "subscription_legacy", "merged"), outcome(&rep, "cypherlog_subscription", "merged")), (1, 1));
    assert_eq!(ts.count("SELECT count(DISTINCT target_id) FROM import_items"), 2, "a merged record points at the bill it became part of");
}

#[tokio::test(flavor = "multi_thread")]
async fn subscriptions_read_as_the_apps_read_them() {
    let w = world();
    let ts = &w.ts;
    let mut z = ExportZipBuilder::new(&w.owner.keys);
    z.live("fiatlife/settings/bank/bk", r#"{"id":"bk","name":"Bank"}"#);
    let pay = format!("{}|12.50", ny("2024-05-02"));
    // Everything in tags, as FiatLife writes them today.
    z.sub(37004, "tags", &[
        ["Name", " Music "], ["cost", "12.99 USD"], ["billing_frequency", "quarterly"], ["subscription_type", "Pet Care"], ["renewal_date", "2024-02-15"],
        ["start_date", "02/29/2024"], ["interval_unit", "months"], ["interval_count", "3"], ["timezone", "America/Chicago"], ["company_name", "Acme"],
        ["fiatlife_payment", &pay], ["fiatlife_payment", "junk"], ["fiatlife_pay_from_bank_id", "bk"], ["fiatlife_is_recurring", "FALSE"],
        ["fiatlife_is_cancelled", "true"], ["fiatlife_cancelled_at", "1700000000000"], ["vendor_plan", "gold"], ["notes", "n"], ["updated_at", "1790000000"],
    ], None, T0);
    // JSON content wins over tags; a wrapped payload and other spellings are read too.
    z.sub(37004, "content", &[["name", "tag name"], ["due_day", "9"]], Some(r#"{"data":{"subscriptionName":"Content","price":"7.25","subscription_type":"software","notes":"c"}}"#), T0);
    // Older FiatLife builds: the bill's own JSON under subscription:.
    z.sub(30078, "subscription:json", &[], Some(r#"{"id":"json","name":"Json","amount":3.5,"frequency":"ANNUALLY","dueDay":4,"paymentHistory":[{"date":1714622400000,"amount":3.5}],"updatedAt":1700000000000}"#), T0);
    // The name only in the alt text; a zero cost; a day the month doesn't have.
    z.sub(37004, "alt", &[["alt", "Subscription: From alt"], ["cost", "0"], ["renewal_date", "2023-02-31"]], None, T0);
    // Nothing the app could show.
    z.sub(37004, "empty", &[["alt", "Encrypted subscription data"]], None, T0);
    z.sub(37004, "subscription:wrong-kind", &[["name", "x"]], None, T0);
    // Content that wouldn't decrypt, but tags the app shows today.
    z.sub(37004, "undecrypted", &[["name", "Tags only"], ["cost", "2"]], None, T0).status = "failed";
    z.sub(37004, "unreadable", &[], None, T0).status = "failed";
    let rep = ok(ts, &w.owner, &z.zip(), "").await;
    let get = |n: &str| -> Value {
        let n = n.to_string();
        ts.sql(|c| c.query_row(
            "SELECT json_object('amount', amount, 'sub', subcategory, 'freq', frequency, 'due', due_day, 'ren', renewal_date, 'ini', initial_purchase_date, 'unit', recurrence_unit, 'count', recurrence_interval_count,
             'tz', recurrence_timezone, 'rec', is_recurring, 'can', is_cancelled, 'canat', cancelled_utc, 'biller', biller_name, 'bank', pay_from_bank_account_id IS NOT NULL, 'origin', origin, 'notes', notes, 'upd', updated_utc,
             'pays', (SELECT json_group_array(json_array(paid_date, amount)) FROM bill_payments p WHERE p.bill_id = b.id)) FROM bills b WHERE name = ?1", [&n], |r| r.get::<_, String>(0)).map(|s| serde_json::from_str(&s).unwrap()).unwrap_or_else(|_| panic!("no bill {n}")))
    };
    assert_eq!(get("Music"), json!({"amount": "12.99", "sub": "PET_CARE", "freq": "QUARTERLY", "due": 15, "ren": "2024-02-15", "ini": "2024-02-29", "unit": "MONTH", "count": 3, "tz": "America/Chicago",
        "rec": 0, "can": 1, "canat": "2023-11-14T22:13:20.000Z", "biller": "Acme", "bank": 1, "origin": "cypherlog", "notes": "n", "upd": "2026-12-20T14:30:10.000Z", "pays": [["2024-05-02", "12.50"]]}));
    let c = get("Content");
    assert_eq!((c["amount"].clone(), c["sub"].clone(), c["due"].clone(), c["freq"].clone()), (json!("7.25"), json!("SOFTWARE"), json!(9), json!("MONTHLY")));
    let j = get("Json");
    assert_eq!((j["amount"].clone(), j["sub"].clone(), j["due"].clone(), j["origin"].clone(), j["pays"].clone()), (json!("3.50"), json!("OTHER_SUBSCRIPTION"), json!(4), json!("cypherlog"), json!([["2024-05-02", "3.50"]])));
    let a = get("From alt");
    assert_eq!((a["amount"].clone(), a["ren"].clone(), a["due"].clone()), (json!("0.00"), json!("2023-03-03"), json!(3)));
    get("Tags only");
    assert_eq!((outcome(&rep, "cypherlog_subscription", "skipped_not_shown"), outcome(&rep, "cypherlog_subscription", "refused_failed")), (2, 1));
    assert_eq!(listed(&rep, "read_from_tags_only", "undecrypted"), 1);
    assert_eq!((rep["expected_in_app"]["bills"].clone(), rep["rows"]["bills"].clone()), (json!(5), json!(5)), "[F1]");
    // Nothing is lost: the record keeps the subscription as it came, and its unmapped tags.
    let e: String = ts.sql(|c| c.query_row("SELECT extensions_json FROM bills WHERE name = 'Music'", [], |r| r.get(0)).unwrap());
    let e: Value = serde_json::from_str(&e).unwrap();
    let s = &e["org.cypherlog.subscription"];
    assert_eq!((s["kind"].clone(), s["d_tag"].clone(), s["preserved_tags"].clone()), (json!(37004), json!("tags"), json!({"vendor_plan": ["gold"]})), "[F3]");
    assert_eq!(s["tags"].as_array().unwrap().len(), 20, "[F3] every tag, d included");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_salary_with_older_copies_is_not_guessed_at() {
    let w = world();
    let ts = &w.ts;
    let mut z = ExportZipBuilder::new(&w.owner.keys);
    z.live("fiatlife/salary", r#"{"id":"s","name":"J","payRateHistory":[],"paycheckLog":[]}"#);
    z.older("fiatlife/salary");
    let rep = ok(ts, &w.owner, &z.zip(), "").await;
    assert_eq!((outcome(&rep, "salary", "refused_salary_fold_needed"), ts.count("SELECT count(*) FROM paycheck_settings")), (1, 0));
    // One version with nothing logged is just that. Entries whose ids repeat go by their place.
    let w = world();
    let mut z = ExportZipBuilder::new(&w.owner.keys);
    z.live("fiatlife/salary", format!(r#"{{"id":"s","name":"J","payRateHistory":[],"paycheckLog":[{{"id":"x","payDate":{0},"grossPay":1,"netPay":1}},{{"id":"x","payDate":{0},"grossPay":2,"netPay":2}}]}}"#, ny("2024-01-05")));
    let rep = ok(&w.ts, &w.owner, &z.zip(), "").await;
    assert_eq!((rep["rows"]["paychecks"].clone(), listed(&rep, "index_parts", "fiatlife/salary")), (json!(2), 1));
    assert_eq!(round_trip(&w.ts, &w.owner, &z).await, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportOwnershipAndProvenance() {
    let w = world();
    let ts = &w.ts;
    let (z, _) = generated(&w.owner.keys, 2, 3, 2);
    ok(ts, &w.owner, &z.zip(), "").await;
    let mut n = 0;
    // The old app had no statements.
    for (t, _) in TYPES.iter().filter(|(t, _)| *t != "bill_statement") {
        let tbl = fiatlife::app().record(t).unwrap().table;
        let all = ts.count(&format!("SELECT count(*) FROM {tbl}"));
        let good = ts.count(&format!("SELECT count(*) FROM {tbl} WHERE owner_user_id = '{0}' AND creator_user_id = '{0}' AND created_by = 'importer:nostr' AND updated_by = 'importer:nostr' AND visibility = 'household' AND version = 1 AND external_id LIKE 'nostr:%'", w.owner.id));
        assert!(all > 0 && all == good, "[F8] {t}: {good} of {all}");
        n += all;
    }
    assert!(n >= 12, "[B19]");
    let (c, u): (String, String) = ts.sql(|c| c.query_row("SELECT created_utc, updated_utc FROM goals LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap());
    assert_eq!((c.as_str(), u.as_str()), ("2023-07-22T04:26:40.000Z", "2023-11-14T22:13:20.000Z"), "the payload's own times");
    // The other member sees them, shared, and hears about them through the feed.
    let (items, _, _) = ts.feed_from(b(&w.member), "home", 500, None).await;
    assert!(items.len() as i64 >= n);
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportNeedsOwnerSession() {
    let w = world();
    let ts = &w.ts;
    let z = ExportZipBuilder::new(&w.owner.keys).zip();
    let u = "/api/v1/households/home/import/export-zip";
    let missing = ts.send_bytes("POST", "/api/v1/households/nowhere/import/export-zip", b(&w.owner), Some(&z), Some("application/zip")).await;
    assert_eq!(missing.code(), 404);
    for p in [&w.member, &w.reader, &w.stranger, &w.admin] {
        let r = ts.send_bytes("POST", u, b(p), Some(&z), Some("application/zip")).await;
        assert_eq!((r.code(), r.body), (404, missing.body.clone()), "[F8] {}", p.username);
    }
    for kind in ["api", "mcp", "peer_app"] {
        let (_, tok) = ts.mint(&w.owner, kind, &["read", "draft"], &["*"], &["private", "household"]);
        assert_eq!(ts.send_bytes("POST", u, Cred::Bearer(&tok), Some(&z), Some("application/zip")).await.code(), 401, "[F8] a {kind} token");
        assert_eq!(ts.get("/api/v1/households/home/import/runs", Cred::Bearer(&tok)).await.code(), 401);
    }
    assert_eq!(ts.send_bytes("POST", u, Cred::None, Some(&z), Some("application/zip")).await.code(), 401);
    // [B11] A signed-in browser needs a matching Origin.
    assert_eq!(ts.send_bytes("POST", u, Cred::CookieCrossSite(&w.owner.session), Some(&z), Some("application/zip")).await.code(), 403, "[B11]");
    assert_eq!(ts.send_bytes("POST", u, Cred::Cookie(&w.owner.session), Some(&z), Some("application/zip")).await.code(), 200);
    // Past runs are the person's own.
    let runs = ts.get("/api/v1/households/home/import/runs", b(&w.owner)).await.json;
    assert_eq!(runs["runs"].as_array().unwrap().len(), 1);
    let one = format!("/api/v1/households/home/import/runs/{}", id(&runs["runs"][0]));
    let r = ts.get(&one, b(&w.owner)).await;
    assert_eq!((r.code(), r.json["status"].clone(), r.json["report"]["run_id"].clone()), (200, json!("ok"), runs["runs"][0]["id"].clone()));
    assert_eq!(ts.get("/api/v1/households/home/import/runs", b(&w.member)).await.json["runs"], json!([]));
    let gone = ts.get(&format!("/api/v1/households/home/import/runs/{}", homebrew_server::util::new_id()), b(&w.member)).await;
    let hidden = ts.get(&one, b(&w.member)).await;
    assert_eq!((hidden.code(), hidden.body), (404, gone.body), "[B1]");
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvImportIDsPerPerson() {
    // [B3] Two people who hold the same key's export each get their own rows, and neither learns
    // that the other imported it.
    let w = world();
    let ts = &w.ts;
    let (mut z, e) = generated(&w.owner.keys, 2, 3, 0);
    // The household has one budget, whoever brings it (tests/budget.rs).
    z.recs.retain(|r| r.ty != "budget");
    ts.sql(|c| c.execute("UPDATE household_members SET role = 'owner' WHERE user_id = ?1", [&w.member.id]).unwrap());
    let a = ok(ts, &w.owner, &z.zip(), "").await;
    let mut z2 = generated(&w.member.keys, 2, 3, 0).0;
    z2.recs.retain(|r| r.ty != "budget");
    let c = ok(ts, &w.member, &z2.zip(), "").await;
    assert_eq!((a["types"].clone(), a["rows"].clone()), (c["types"].clone(), c["rows"].clone()), "[B3]");
    assert_eq!(ts.count("SELECT count(*) FROM bills"), 2 * e.0["bills"] as i64);
    // The key moves to the other person, who imports the very zip the first one did: their own rows,
    // and a report that says nothing of the first.
    ts.sql(|c| c.execute("UPDATE user_nostr_keys SET user_id = ?1 WHERE pubkey = ?2", [&w.member.id, &w.owner.keys.public_key().to_hex()]).unwrap());
    ts.sql(|c| c.execute("DELETE FROM paycheck_settings WHERE owner_user_id = ?1", [&w.member.id]).unwrap());
    let d = ok(ts, &w.member, &z.zip(), "").await;
    assert_eq!(d["rows"]["bills"], a["rows"]["bills"], "[B3] {d}");
    assert!(!d["types"].to_string().contains("already_present"), "[B3] the other person's import shows: {}", d["types"]);
    assert_eq!(ts.count("SELECT count(*) FROM bills"), 3 * e.0["bills"] as i64);
}

/// The zip the current app's own export code made (tests/golden), not this suite's builder.
#[tokio::test(flavor = "multi_thread")]
async fn the_real_exporters_zip_imports() {
    let zip = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/export.zip")).expect("tests/golden/export.zip");
    let w = world();
    let ts = &w.ts;
    let keys = nostr::Keys::parse(&homebrew_server::util::sha256_hex(b"fiatlife golden export: a synthetic key")).unwrap();
    ts.sql(|c| c.execute("INSERT INTO user_nostr_keys (pubkey, user_id, label, added_utc) VALUES (?1, ?2, 'golden', '2024-01-01T00:00:00Z')", [&keys.public_key().to_hex(), &w.owner.id]).unwrap());
    let rep = ok(ts, &w.owner, &zip, "").await;
    if std::env::var("FIATLIFE_WRITE_GOLDEN").is_ok() {
        std::fs::write(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/report.json"), serde_json::to_string_pretty(&rep).unwrap()).unwrap();
    }
    let want: Value = serde_json::from_str(include_str!("golden/expected.json")).unwrap();
    for k in ["types", "rows", "expected_in_app", "files", "simplefin", "needs_look"] {
        let strip = |v: &Value| -> Value {
            // Event ids change each time the fixture is made.
            fn go(v: &Value) -> Value {
                match v {
                    Value::Object(m) => m.iter().filter(|(k, _)| *k != "event_id").map(|(k, v)| (k.clone(), go(v))).collect(),
                    Value::Array(a) => a.iter().map(go).collect(),
                    v => v.clone(),
                }
            }
            go(v)
        };
        assert_eq!(strip(&rep[k]), want[k], "golden {k}");
    }
    // Round trip every live payload, read from the zip itself.
    let recs = zip_entry(&zip, "records.json");
    let doc: Value = serde_json::from_slice(&recs).unwrap();
    let rb = Rebuilder::new(ts, &w.owner);
    let ids: std::collections::HashMap<String, String> = ts.sql(|c| c.prepare("SELECT event_id, target_id FROM import_items WHERE target_id IS NOT NULL").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap());
    let (mut n, mut live) = (0, 0);
    for (ty, list) in doc["types"].as_object().unwrap() {
        for r in list.as_array().unwrap().iter().filter(|r| r["status"] == "live" && target(ty).is_some()) {
            live += 1;
            let got = rb.payload(ty, &ids[r["event_id"].as_str().unwrap()]).await;
            assert_eq!(differs(&got, &r["data"], ""), None, "[F3] golden {}", r["d_tag"]);
            n += 1;
        }
    }
    assert!(n == live && n >= 9, "[B19] {n} of {live} golden payloads compared");
}

/// `fiatlife import`: the same run, from a file on the server.
#[test]
fn the_import_command_runs_the_same_importer() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _in = rt.enter();
    let w = world();
    let (z, e) = generated(&w.owner.keys, 2, 3, 1);
    let tmp = homebrew_server::testkit::TempDir::new("zip");
    let (good, bad) = (tmp.path().join("export.zip"), tmp.path().join("bad.zip"));
    std::fs::write(&good, z.zip()).unwrap();
    std::fs::write(&bad, b"nope").unwrap();
    let (owner, member) = (w.owner.username.clone(), w.member.username.clone());
    let (_, _, dir) = w.ts.stop();
    let run = |user: &str, zip: &std::path::Path, more: &[&str]| {
        let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_fiatlife"));
        c.args(["import", "--household", "home", "--user", user, "--timezone", "America/New_York"]).args(more).arg("--zip").arg(zip).arg("--data").arg(dir.path());
        let out = c.output().unwrap();
        (out.status.success(), serde_json::from_slice::<Value>(&out.stdout).unwrap_or(Value::Null), String::from_utf8_lossy(&out.stderr).to_string())
    };
    let bills = || rusqlite::Connection::open(dir.path().join("fiatlife.db")).unwrap().query_row("SELECT count(*) FROM bills", [], |r| r.get::<_, usize>(0)).unwrap();
    let (ok, rep, err) = run(&owner, &good, &["--dry-run"]);
    assert!(ok && rep["dry_run"] == true && rep["rows"]["bills"] == json!(e.0["bills"]) && bills() == 0, "{rep} {err}");
    for (user, zip, say) in [(&owner, &bad, "invalid export file"), (&member, &good, "not found"), (&"nobody".to_string(), &good, "no such user")] {
        let (ok, _, err) = run(user, zip, &[]);
        assert!(!ok && err.contains(say), "{err}");
    }
    let (ok, rep, err) = run(&owner, &good, &[]);
    assert!(ok && rep["timezone"] == "America/New_York" && bills() == e.0["bills"], "{rep} {err}");
    assert_eq!(rep["needs_look"]["non_midnight_dates"], json!([]));
}

fn zip_entry(zip: &[u8], name: &str) -> Vec<u8> {
    let mut at = 0;
    while zip[at..at + 4] == *b"PK\x03\x04" {
        let u = |o: usize, n: usize| zip[at + o..at + o + n].iter().rev().fold(0usize, |a, b| a << 8 | *b as usize);
        let (len, nl, xl) = (u(18, 4), u(26, 2), u(28, 2));
        let start = at + 30 + nl + xl;
        if &zip[at + 30..at + 30 + nl] == name.as_bytes() {
            return zip[start..start + len].to_vec();
        }
        at = start + len;
    }
    panic!("no {name}")
}

/// [F1–F3] At least 2,000 records across every type, 1,000 paychecks in one salary, 50 blobs.
#[tokio::test(flavor = "multi_thread")]
async fn a_large_export_imports_whole() {
    let w = world();
    let ts = &w.ts;
    let (z, e) = generated(&w.owner.keys, 290, 1000, 50);
    assert!(z.recs.len() >= 2000 && z.blobs.len() == 50, "[B19] {} records", z.recs.len());
    let zip = z.zip();
    let rep = ok(ts, &w.owner, &zip, "").await;
    assert_eq!(check_counts(ts, &z, &e, &rep), z.recs.len());
    assert_eq!(rep["files"]["stored"], json!(50));
    assert_eq!(round_trip(ts, &w.owner, &z).await, z.recs.len(), "[B19]");
    let before = dump(ts, NOT_DATA);
    ok(ts, &w.owner, &zip, "").await;
    assert_eq!(dump(ts, NOT_DATA), before, "[F2]");
}

/// [B14] The importer works from the zip alone: every address in it points at a listener here, and
/// nothing ever connects, during the run or from the jobs after it.
#[tokio::test(flavor = "multi_thread")]
async fn TestInvImportMakesNoRequests() {
    let trap = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    trap.set_nonblocking(true).unwrap();
    let at = trap.local_addr().unwrap();
    // The listener does notice a caller.
    drop(std::net::TcpStream::connect(at).unwrap());
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(trap.accept().is_ok(), "[B19] the listener hears nothing");
    let w = world();
    w.ts.state.outbound.allow_host_for_test("127.0.0.1");
    let mut z = ExportZipBuilder::new(&w.owner.keys);
    z.live("fiatlife/settings/app", format!(r#"{{"schemaVersion":1,"blossomUrl":"http://{at}/blossom"}}"#));
    z.live("fiatlife/settings/simplefin", format!(r#"{{"accessUrl":"https://u:p@{at}/simplefin"}}"#));
    let gone = "ab".repeat(32);
    z.live("fiatlife/bill/b", format!(r#"{{"id":"b","name":"B","amount":1,"websiteUrl":"http://{at}/pay","notes":"http://{at}/note","attachmentHashes":["{gone}"]}}"#));
    z.live("fiatlife/biller/c", format!(r#"{{"id":"c","name":"C","website":"http://{at}/","logoUrl":"http://{at}/logo.png"}}"#));
    let rep = import(&w.ts, &w.owner, &z.zip(), "").await.json;
    assert_eq!((&rep["status"], &rep["simplefin"], &rep["files"]["missing"]), (&json!("ok"), &json!("stored"), &json!(1)), "{rep}");
    w.ts.run_jobs().await;
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(trap.accept().is_err(), "[B14] the import connected to an address in the export");
}

/// [B4] What an import kept beside the columns outlives edits, sharing, deleting and restoring.
#[tokio::test(flavor = "multi_thread")]
async fn imported_unknown_fields_survive_edits() {
    let w = world();
    let (ts, who) = (&w.ts, b(&w.owner));
    let mut z = ExportZipBuilder::new(&w.owner.keys);
    z.live("fiatlife/goal/g", r#"{"id":"g","name":"G","targetAmount":10,"futureField":{"deep":[1,2.50,null]},"version":7}"#.to_string());
    assert_eq!(import(ts, &w.owner, &z.zip(), "").await.json["status"], "ok");
    let kept = || ts.sql(|c| c.query_row("SELECT extensions_json FROM goals", [], |r| r.get::<_, String>(0)).unwrap());
    let before: Value = serde_json::from_str(&kept()).unwrap();
    assert!(before.to_string().contains("futureField") && before["org.fiatlife.import"]["unmapped"]["version"] == 7, "{before}");
    let id: String = ts.sql(|c| c.query_row("SELECT id FROM goals", [], |r| r.get(0)).unwrap());
    let u = url("home", "goal", &id);
    for change in [json!({"expected_version": 1, "name": "G2"}), json!({"expected_version": 2, "visibility": "private"})] {
        let r = ts.patch(&u, who, &change).await;
        assert_eq!(r.code(), 200, "{}", r.json);
    }
    assert_eq!(ts.delete(&u, who).await.code(), 204);
    assert_eq!(ts.post(&format!("{u}/restore"), who, &json!({})).await.code(), 200);
    assert_eq!(serde_json::from_str::<Value>(&kept()).unwrap(), before, "[B4]");
}
