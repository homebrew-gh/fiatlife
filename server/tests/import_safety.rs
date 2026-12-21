//! The importer when things go wrong: bad zips, values no rule accepts, failures part way, crashes,
//! and secrets (INVARIANTS F5–F7, B5, B14).
#![allow(non_snake_case)]

mod common;
use common::export::{generated, pack, sign, ExportZipBuilder, Parts, T0};
use common::*;
use fiatlife::import::zip;

const SECRET: &str = "https://demo:s3cr3t-p4ss@bridge.example/simplefin";

fn small(w: &World) -> ExportZipBuilder {
    let mut z = ExportZipBuilder::new(&w.owner.keys);
    let h = z.blob(b"a receipt");
    z.live("fiatlife/bill/b", format!(r#"{{"id":"b","name":"PRIVATE-NAME","amount":12.5,"attachmentHashes":["{h}"]}}"#));
    z.live("fiatlife/goal/g", r#"{"id":"g","name":"G"}"#);
    z
}

fn edit(z: &ExportZipBuilder, f: impl FnOnce(&mut Parts)) -> Vec<u8> {
    let mut p = z.parts();
    f(&mut p);
    p.zip()
}

fn named(z: &ExportZipBuilder, name: &str) -> Vec<u8> {
    let mut e = z.parts().entries();
    e.push((name.into(), b"x".to_vec()));
    pack(&e)
}

/// Patch bytes in the first central directory entry (and optionally its local header).
fn patch(mut zip: Vec<u8>, central: Option<(usize, Vec<u8>)>, local: Option<(usize, Vec<u8>)>) -> Vec<u8> {
    if let Some((at, v)) = central {
        let cd = zip.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        zip[cd + at..cd + at + v.len()].copy_from_slice(&v);
    }
    if let Some((at, v)) = local {
        zip[at..at + v.len()].copy_from_slice(&v);
    }
    zip
}

/// Every way SCHEMA §8.1 refuses a zip: (what, the reason logged, the zip).
fn bad_zips(w: &World) -> Vec<(&'static str, &'static str, Vec<u8>)> {
    let z = small(w);
    let good = z.zip();
    let mut v = vec![("not a zip", "layout", b"hello".to_vec())];
    v.push(("empty", "layout", vec![]));
    v.push(("cut short", "layout", good[..good.len() - 30].to_vec()));
    let mut comment = good.clone();
    let n = comment.len();
    comment[n - 2] = 9;
    v.push(("a comment length with no comment", "layout", comment));
    v.push(("bytes after the end", "layout", [good.clone(), b"more".to_vec()].concat()));
    v.push(("bytes before the start", "layout", [b"more".to_vec(), good.clone()].concat()));
    for (what, name) in [("path escape", "../evil"), ("absolute path", "/etc/evil"), ("backslash", "files\\evil"), ("unknown entry", "notes.txt"), ("a folder", "files/"), ("a short hash", "files/abc"), ("a path under files", "files/../raw.jsonl")] {
        v.push((what, "entry name", named(&z, name)));
    }
    v.push(("an upper-case hash", "entry name", named(&z, &format!("files/{}", "AB".repeat(32)))));
    v.push(("an entry twice", "entry name", named(&z, "records.json")));
    for gone in ["raw.jsonl", "records.json", "manifest.json"] {
        let e: Vec<_> = z.parts().entries().into_iter().filter(|(n, _)| n != gone).collect();
        v.push(("a missing part", "missing part", pack(&e)));
    }
    v.push(("compressed", "layout", patch(good.clone(), Some((10, vec![8, 0])), Some((8, vec![8, 0])))));
    v.push(("encrypted", "layout", patch(good.clone(), Some((8, vec![1, 8])), Some((6, vec![1, 8])))));
    v.push(("ZIP64 sizes", "layout", patch(good.clone(), Some((20, vec![0xff; 8])), None)));
    v.push(("a bomb: larger inside than stored", "layout", patch(good.clone(), Some((24, vec![0, 0, 0, 0x10])), Some((22, vec![0, 0, 0, 0x10])))));
    v.push(("headers that disagree", "layout", patch(good.clone(), None, Some((30, b"RAW".to_vec())))));
    v.push(("a wrong checksum", "layout", patch(good.clone(), Some((16, vec![1, 2, 3, 4])), Some((14, vec![1, 2, 3, 4])))));
    v.push(("a hidden entry", "layout", {
        let mut h = good.clone();
        let cd = h.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        h.splice(cd..cd, b"hidden".to_vec());
        let end = h.len() - 6;
        let at = u32::from_le_bytes(h[end..end + 4].try_into().unwrap()) + 6;
        h[end..end + 4].copy_from_slice(&at.to_le_bytes());
        h
    }));
    v.push(("records.json format 2", "format", edit(&z, |p| p.records = p.records.replacen("\"format\":1", "\"format\":2", 1))));
    v.push(("manifest format 2", "format", edit(&z, |p| p.manifest["format"] = json!(2))));
    v.push(("records.json isn't JSON", "format", edit(&z, |p| p.records.truncate(100))));
    v.push(("too deep", "format", edit(&z, |p| p.records = "[".repeat(100_000))));
    v.push(("a count that disagrees", "counts", edit(&z, |p| p.manifest["counts"]["by_type"]["bill"]["live"] = json!(2))));
    v.push(("a type the manifest lacks", "counts", edit(&z, |p| { p.manifest["counts"]["by_type"].as_object_mut().unwrap().remove("goal"); })));
    v.push(("a type records.json lacks", "counts", edit(&z, |p| p.manifest["counts"]["by_type"]["cash"] = json!({"records": 1, "live": 1, "tombstoned": 0, "failed": 0, "deleted_by_kind5": 0, "versions": 1}))));
    v.push(("a record under the wrong type", "records", edit(&z, |p| { p.records = p.records.replacen("\"goal\":[", "\"cash\":[", 1); let g = p.manifest["counts"]["by_type"].as_object_mut().unwrap().remove("goal").unwrap(); p.manifest["counts"]["by_type"]["cash"] = g; })));
    v.push(("an unknown status", "records", edit(&z, |p| p.records = p.records.replacen("\"status\":\"live\"", "\"status\":\"alive\"", 1))));
    v.push(("pubkeys that differ", "pubkey", edit(&z, |p| p.manifest["pubkey"] = json!("ab".repeat(32)))));
    let id = z.event_id("fiatlife/bill/b");
    v.push(("an event raw.jsonl lacks", "events", edit(&z, |p| p.records = p.records.replacen(&id, &"0".repeat(64), 1))));
    v.push(("a raw line that isn't an event", "events", edit(&z, |p| p.raw.push_str("{}\n"))));
    v.push(("an edited event", "events", edit(&z, |p| p.raw = p.raw.replacen("synthetic ciphertext", "synthetic ciphertexT", 2))));
    v.push(("a bad signature", "events", edit(&z, |p| {
        let at = p.raw.find("\"sig\":\"").unwrap() + 7;
        let c = if &p.raw[at..at + 1] == "0" { "1" } else { "0" };
        p.raw.replace_range(at..at + 1, c);
    })));
    // A real event by another key, and records that misdescribe their event.
    let other = sign(&w.member.keys, 30078, "fiatlife/bill/b", &[], "x", T0 - 1000);
    v.push(("someone else's event", "events", edit(&z, |p| { p.raw = p.raw.lines().filter(|l| !l.contains(&id)).map(|l| format!("{l}\n")).collect::<String>() + &nostr::JsonUtil::as_json(&other) + "\n"; p.records = p.records.replacen(&id, &other.id.to_hex(), 1); })));
    v.push(("a d tag that disagrees", "events", edit(&z, |p| p.records = p.records.replacen("\"d_tag\":\"fiatlife/bill/b\"", "\"d_tag\":\"fiatlife/bill/c\"", 1))));
    v.push(("a kind that disagrees", "events", {
        let mut s = ExportZipBuilder::new(&w.owner.keys);
        s.sub(37004, "abc", &[["name", "x"]], None, T0);
        let mut p = s.parts();
        p.raw = p.raw.replace("37004", "37005");
        let e = sign(&w.owner.keys, 37005, "abc", &[["name", "x"]], "synthetic ciphertext", T0);
        p.records = p.records.replacen(&s.event_id("abc"), &e.id.to_hex(), 1);
        p.raw = nostr::JsonUtil::as_json(&e) + "\n";
        p.zip()
    }));
    v.push(("one address twice", "records", {
        let mut s = small(w);
        s.at("fiatlife/bill/b", r#"{"id":"b"}"#, T0 - 500);
        s.zip()
    }));
    v.push(("a file that doesn't match its name", "file hash", edit(&z, |p| p.files[0].1 = b"another receipt".to_vec())));
    v
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportRefusesBadZips() {
    let w = world();
    let ts = &w.ts;
    let cases = bad_zips(&w);
    assert!(cases.len() >= 40, "[B19] only {} cases", cases.len());
    let before = (dump(ts, &["auth_tokens"]), tree(ts, "files"), tree(ts, "staging"));
    let mut said = std::collections::BTreeSet::new();
    for (what, reason, bytes) in &cases {
        assert_eq!(zip::read(bytes).err(), Some(*reason), "[F5] {what}");
        for q in ["", "&dry_run=true"] {
            let r = import(ts, &w.owner, bytes, q).await;
            assert_eq!(r.code(), 400, "[F5] {what}: {}", r.json);
            said.insert(r.body.to_vec());
        }
    }
    assert_eq!(said.len(), 1, "[F5] a refusal says which check failed, or echoes the zip");
    assert_eq!((dump(ts, &["auth_tokens"]), tree(ts, "files"), tree(ts, "staging")), before, "[F5] a refused zip left something behind");
    // The zip they were all broken from is fine.
    assert_eq!(zip::read(&small(&w).zip()).err(), None);
    assert_eq!(import(ts, &w.owner, &small(&w).zip(), "").await.code(), 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportRefusesOthersExport() {
    let w = world();
    let theirs = generated(&w.member.keys, 1, 1, 0).0.zip();
    let r = import(&w.ts, &w.owner, &theirs, "").await;
    // Said apart from a broken zip: Sam's own export looked broken when the account had another key.
    assert_eq!((r.code(), r.json["error"].clone()), (400, json!("this export belongs to a different Nostr key")), "[F5] another person's export");
    let garbage = import(&w.ts, &w.owner, b"nope", "").await;
    assert_eq!((garbage.code(), garbage.json["error"].clone()), (400, json!("invalid export file")));
    assert_eq!(w.ts.count("SELECT count(*) FROM bills"), 0);
    // A bad time zone is a plain mistake in the request.
    let r = w.ts.send_bytes("POST", "/api/v1/households/home/import/export-zip?timezone=Mars/Base", b(&w.owner), Some(&small(&w).zip()), Some("application/zip")).await;
    assert_eq!((r.code(), r.json["error"].clone()), (400, json!("validation error: timezone")));
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportValidatesEverythingFirst() {
    let w = world();
    let ts = &w.ts;
    let (mut z, _) = generated(&w.owner.keys, 2, 2, 1);
    z.live("fiatlife/bill/bad1", r#"{"id":"bad1","name":"PRIVATE-NAME","amount":"PRIVATE-AMOUNT","dueDay":77}"#);
    z.live("fiatlife/btc/bad2", r#"{"id":"bad2","name":"N","sats":-5}"#);
    z.live("fiatlife/cash/bad3", format!(r#"{{"id":"bad3","name":"{}"}}"#, "x".repeat(300)));
    z.live("fiatlife/cash/bad4", r#"{"id":"bad4","name":"N","amount":1234567890123456}"#);
    z.live("fiatlife/goal/bad5", r#"[1]"#);
    let before = (dump(ts, &["auth_tokens", "import_runs"]), tree(ts, "files"), tree(ts, "staging"));
    let r = import(ts, &w.owner, &z.zip(), "").await;
    assert_eq!((r.code(), r.json["status"].clone()), (200, json!("refused")));
    let named: Vec<(String, String)> = r.json["needs_look"]["problems"].as_array().unwrap().iter().map(|p| (p["d_tag"].as_str().unwrap().into(), p["field"].as_str().unwrap().into())).collect();
    let want = [("bill/bad1", "amount"), ("bill/bad1", "dueDay"), ("btc/bad2", "sats"), ("cash/bad3", "name"), ("cash/bad4", "amount"), ("goal/bad5", "data")];
    assert_eq!(named, want.map(|(d, f)| (format!("fiatlife/{d}"), f.to_string())), "[F5] every one of them is named");
    assert!(!r.json.to_string().contains("PRIVATE"), "[F7] the report holds content");
    assert!(r.json["rows"].as_object().unwrap().values().all(|n| n == 0));
    assert_eq!((dump(ts, &["auth_tokens", "import_runs"]), tree(ts, "files"), tree(ts, "staging")), before, "[F5]");
    assert_eq!(ts.count("SELECT count(*) FROM import_runs WHERE status = 'refused'"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_budget_is_named_not_overwritten() {
    let w = world();
    let ts = &w.ts;
    let r = ts.post("/api/v1/households/home/monthly-budgets", b(&w.owner), &json!({"period_month": "2024-01", "visibility": "household"})).await;
    assert_eq!(r.code(), 201);
    let (z, _) = generated(&w.owner.keys, 1, 1, 0);
    let r = import(ts, &w.owner, &z.zip(), "").await.json;
    assert_eq!((r["status"].clone(), r["needs_look"]["problems"][0]["field"].clone()), (json!("refused"), json!("already_exists")));
    // One bank link per account, too: the hand-made account keeps its own.
    let w = world();
    let ts = &w.ts;
    ts.post("/api/v1/households/home/bank-accounts", b(&w.owner), &json!({"name": "Mine", "simplefin_account_key": "conn:0"})).await;
    let r = import(ts, &w.owner, &generated(&w.owner.keys, 1, 1, 0).0.zip(), "").await.json;
    assert_eq!((r["status"].clone(), r["needs_look"]["duplicate_simplefin_keys"][0]["d_tag"].clone()), (json!("ok"), json!("fiatlife/settings/bank/bank-0")));
}

/// [B5] A database failure at any row write leaves nothing: no row, no file, no journal.
#[tokio::test(flavor = "multi_thread")]
async fn TestImportFailureLeavesNothing() {
    let w = world();
    let ts = &w.ts;
    let (mut z, _) = generated(&w.owner.keys, 1, 2, 4);
    z.live("fiatlife/settings/app", r#"{"flags":{"a":"b"}}"#);
    z.live("fiatlife/settings/simplefin", format!(r#"{{"accessUrl":"{SECRET}"}}"#)).secret_fields = vec!["/accessUrl".into()];
    let bytes = z.zip();
    ts.sql(|c| {
        c.execute_batch("CREATE TABLE _inject (armed INTEGER NOT NULL, n INTEGER NOT NULL); INSERT INTO _inject VALUES (0, 0);").unwrap();
        let names: Vec<String> = c.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT IN ('_inject', 'auth_tokens', 'schema_migrations', 'import_runs')").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        for t in names {
            for op in ["INSERT", "UPDATE", "DELETE"] {
                c.execute_batch(&format!("CREATE TRIGGER inj_{t}_{op} AFTER {op} ON {t} WHEN (SELECT armed FROM _inject) = 1 BEGIN UPDATE _inject SET n = n - 1; SELECT RAISE(ABORT, 'injected failure') WHERE (SELECT n FROM _inject) = 0; END;")).unwrap();
            }
        }
    });
    let arm = |n: i64| ts.sql(|c| c.execute("UPDATE _inject SET armed = 1, n = ?1", [n]).unwrap());
    // A dry run makes (nearly) every write, so it counts them.
    let skip = ["auth_tokens", "import_runs", "_inject"];
    let before = (dump(ts, &skip), tree(ts, "files"), tree(ts, "staging"));
    let mut k = 0;
    loop {
        k += 1;
        arm(k);
        let r = import(ts, &w.owner, &bytes, "").await;
        ts.sql(|c| c.execute("UPDATE _inject SET armed = 0", []).unwrap());
        if r.code() == 200 {
            break;
        }
        assert_eq!(r.json, json!({"error": "internal error"}), "[B5] write {k}");
        assert_eq!((dump(ts, &skip), tree(ts, "files"), tree(ts, "staging")), before, "[B5] failing write {k} left something");
    }
    assert!(k > 40, "[B19] only {k} writes failed in turn");
    assert_eq!(ts.count("SELECT count(*) FROM import_runs WHERE status = 'failed'"), k - 1);
    println!("[B5] {} failures injected into an import", k - 1);
}

/// [F7] Nothing of the zip is ever written to disk by itself, and the files a crash leaves behind
/// are gone before the server answers again.
#[tokio::test(flavor = "multi_thread")]
async fn TestImportStagingCleanedEveryWay() {
    let w = world();
    let (z, _) = generated(&w.owner.keys, 1, 1, 2);
    let empty = |ts: &TestServer| assert!(tree(ts, "staging").is_empty(), "[F7] {:?}", tree(ts, "staging"));
    import(&w.ts, &w.owner, &z.zip(), "&dry_run=true").await;
    empty(&w.ts);
    import(&w.ts, &w.owner, &z.zip(), "").await;
    empty(&w.ts);
    import(&w.ts, &w.owner, b"nope", "").await;
    empty(&w.ts);
    // Killed mid-run: the journal is there, one file it names was committed and one never was.
    let kept: String = w.ts.sql(|c| c.query_row("SELECT sha256 FROM files LIMIT 1", [], |r| r.get(0)).unwrap());
    let lost = homebrew_server::util::sha256_hex(b"lost");
    let root = w.ts.dir.path().to_path_buf();
    let at = |h: &str| root.join("files").join(&h[..2]).join(&h[2..4]).join(h);
    std::fs::create_dir_all(at(&lost).parent().unwrap()).unwrap();
    std::fs::write(at(&lost), b"lost").unwrap();
    std::fs::write(root.join("staging/import-1234"), format!("{kept}\n{lost}\n../../../etc/passwd\n")).unwrap();
    let ts = w.ts.restart(app()).map_err(|e| e.0).unwrap();
    empty(&ts);
    assert!(at(&kept).exists() && !at(&lost).exists(), "[F7] a crashed run's own files go, the household's stay");
}

fn haystack(ts: &TestServer) -> Vec<(String, Vec<u8>)> {
    fn walk(p: &std::path::Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(p).unwrap().flatten() {
            if e.path().is_dir() { walk(&e.path(), out) } else { out.push((e.path().display().to_string(), std::fs::read(e.path()).unwrap())) }
        }
    }
    let mut v = vec![];
    walk(ts.dir.path(), &mut v);
    v
}

/// The importer half of [F6]; syncs join in M4.
#[tokio::test(flavor = "multi_thread")]
async fn TestInvSimpleFinUrlNeverLeaves() {
    let w = world();
    let ts = &w.ts;
    let mut z = small(&w);
    z.live("fiatlife/settings/simplefin", format!(r#"{{"accessUrl":"{SECRET}","connectedAtMs":1700000000000,"lastFetchedAtMs":1700000000500}}"#)).secret_fields = vec!["/accessUrl".into()];
    // The same kind of thing in places the exporter lists, and in ones it doesn't.
    z.live("fiatlife/bill/n", r#"{"id":"n","name":"N","amount":1,"notes":"log in at https://me:s3cr3t-note@pay.example/x then pay","future":{"deep":["ftp://a:s3cr3t-deep@h/"]}}"#).secret_fields = vec!["/future/deep/0".into()];
    z.sub(37004, "s", &[["name", "S"], ["portal", "https://me:s3cr3t-tag@s.example/"]], Some(r#"{"name":"S","cost":"1","link":"https://me:s3cr3t-json@s.example/"}"#), T0);
    let rep = import(ts, &w.owner, &z.zip(), "").await.json;
    assert_eq!((rep["status"].clone(), rep["simplefin"].clone(), rep["secrets_stored"].clone()), (json!("ok"), json!("stored"), json!(5)));
    // Every way out: records, cards, the feed, search, runs, an export, a backup, the files on disk.
    let mut out = vec![("report".to_string(), rep.to_string().into_bytes())];
    for p in ["bills", "changes", "search?q=log", "import/runs", "preferences", "net-worth", "bills/due?within_days=366"] {
        out.push((p.into(), ts.get(&format!("/api/v1/households/home/{p}"), b(&w.owner)).await.body.to_vec()));
    }
    out.push(("run".into(), ts.get(&format!("/api/v1/households/home/import/runs/{}", rep["run_id"].as_str().unwrap()), b(&w.owner)).await.body.to_vec()));
    let dir = homebrew_server::testkit::TempDir::new("export");
    homebrew_server::backup::export(&ts.state, &w.owner.username, &dir.path().join("out")).await.unwrap();
    for e in std::fs::read_dir(dir.path().join("out")).unwrap().flatten().filter(|e| e.path().is_file()) {
        out.push((e.path().display().to_string(), std::fs::read(e.path()).unwrap()));
    }
    homebrew_server::backup::backup_manual(&ts.state).unwrap();
    out.extend(haystack(ts));
    assert!(out.len() > 14, "[B19]");
    for (what, bytes) in &out {
        assert!(!bytes.windows(6).any(|w| w == b"s3cr3t"), "[F6] a secret is in {what}");
    }
    let bills = String::from_utf8_lossy(&out[1].1).to_string();
    assert!(bills.contains("log in at [STORED AS SECRET] then pay") && bills.contains(r#"{"deep":["[STORED AS SECRET]"]}"#), "{bills}");
    // It opens only as its own row, for its own person, household and kind.
    let (cid, connected, fetched): (String, String, String) = ts.sql(|c| c.query_row("SELECT credential_id, connected_utc, last_fetched_utc FROM simplefin_connections WHERE user_id = ?1", [&w.owner.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap());
    assert_eq!((connected.as_str(), fetched.as_str()), ("2023-11-14T22:13:20.000Z", "2023-11-14T22:13:20.500Z"));
    let st = ts.state.clone();
    let hid: String = ts.sql(|c| c.query_row("SELECT id FROM households WHERE slug = 'home'", [], |r| r.get(0)).unwrap());
    let (o, m) = (w.owner.id.clone(), w.member.id.clone());
    ts.sql(|c| {
        let tx = c.unchecked_transaction().unwrap();
        let open = |u: &str, k: &str| homebrew_server::secrets::open_user_credential(&tx, &st, &cid, u, &hid, k).ok().flatten().map(|s| s.to_string());
        assert_eq!(open(&o, "simplefin_access_url").as_deref(), Some(SECRET), "[F6]");
        assert_eq!((open(&m, "simplefin_access_url"), open(&o, "import_secret")), (None, None), "[F6]");
    });
    assert_eq!(ts.count("SELECT count(*) FROM jobs"), 0, "no sync is queued by an import");
}

#[tokio::test(flavor = "multi_thread")]
async fn TestImportRedactedSecretMakesNoCredential() {
    let w = world();
    let mut z = small(&w);
    let r = z.live("fiatlife/settings/simplefin", r#"{"accessUrl":"[REDACTED]","connectedAtMs":1700000000000}"#);
    r.secret_fields = vec!["/accessUrl".into()];
    r.redacted = true;
    let rep = import(&w.ts, &w.owner, &z.zip(), "").await.json;
    assert_eq!(rep["simplefin"], json!("redacted_in_export"));
    assert_eq!(w.ts.count("SELECT (SELECT count(*) FROM credentials) + (SELECT count(*) FROM simplefin_connections)"), 0, "[F6]");
    // The same record exported again with its secret in it: now there is something to keep.
    let r = z.recs.last_mut().unwrap();
    (r.data, r.redacted) = (Some(format!(r#"{{"accessUrl":"{SECRET}"}}"#)), false);
    let rep = import(&w.ts, &w.owner, &z.zip(), "").await.json;
    assert_eq!((rep["simplefin"].clone(), rep["rows"]["bills"].clone()), (json!("stored"), json!(0)));
    // Not a SimpleFIN address at all: kept sealed, no connection made from it.
    let mut z = ExportZipBuilder::new(&w.owner.keys);
    z.live("fiatlife/settings/simplefin", r#"{"accessUrl":"http://u:p@10.0.0.1/x"}"#).secret_fields = vec!["/accessUrl".into()];
    let other = world();
    let mut mine = ExportZipBuilder::new(&other.owner.keys);
    std::mem::swap(&mut mine.recs, &mut z.recs);
    let e = sign(&other.owner.keys, 30078, "fiatlife/settings/simplefin", &[], "x", T0);
    mine.recs[0].event = e;
    let rep = import(&other.ts, &other.owner, &mine.zip(), "").await.json;
    assert_eq!((rep["simplefin"].clone(), other.ts.count("SELECT count(*) FROM simplefin_connections")), (json!("not_usable"), 0));
}

/// [F7] The report and the bookkeeping hold counts, ids and d tags, nothing from inside a record.
#[tokio::test(flavor = "multi_thread")]
async fn TestImportReportHoldsNoContent() {
    let w = world();
    let mut z = small(&w);
    z.live("fiatlife/bill/x", r#"{"id":"x","name":"PRIVATE-NAME","amount":0.1234567890123,"frequency":"PRIVATE-ENUM","linkedBillerId":"PRIVATE-REF","notes":"PRIVATE-NOTE","renewalDateMillis":1700000000001}"#);
    z.live("fiatlife/biller/x", r#"{"id":"x","name":"PRIVATE-NAME","normalizedName":"PRIVATE-NORM"}"#);
    let rep = import(&w.ts, &w.owner, &z.zip(), "").await.json;
    let text = format!("{rep}{:?}{:?}", dump(&w.ts, &[])["import_runs"], dump(&w.ts, &[])["import_items"]);
    assert!(rep["needs_look"]["unknown_enums"].as_array().unwrap().len() == 1 && text.contains("fiatlife/bill/x"));
    assert!(!text.contains("PRIVATE"), "[F7] {text}");
}

/// [F11] T1 over every number spelling the clients have written.
#[test]
fn TestImportMoneySpellings() {
    use fiatlife::import::json::Dec;
    for (spelled, want, exact) in [
        ("12", "12.00", true), ("12.5", "12.50", true), ("12.0", "12.00", true), ("0", "0.00", true), ("-0.0", "0.00", true), ("-5.25", "-5.25", true),
        ("0.30000000000000004", "0.30", false), ("1e-7", "0.0000001", true), ("1E3", "1000.00", true), ("1.5e2", "150.00", true), ("100e-2", "1.00", true),
        ("0.000000005", "0.00", false), ("0.000000015", "0.00000002", false), ("0.000000025", "0.00000002", false), ("0.0000000250001", "0.00000003", false),
        ("-0.000000015", "-0.00000002", false), ("999999999999999.99999999", "999999999999999.99999999", true), ("1.10", "1.10", true), ("1e-400", "0.00", false), ("0e999999999999", "0.00", true),
    ] {
        assert_eq!(Dec::parse(spelled).and_then(|d| d.money()), Some((want.to_string(), exact)), "[F11] {spelled}");
    }
    for no in ["1000000000000000", "1e15", "999999999999999.999999999", "1e999999999", "-1e16"] {
        assert_eq!(Dec::parse(no).and_then(|d| d.money()), None, "[F11] {no} doesn't fit");
    }
}
