//! [B17] A backup restores and [B18] kill -9 never corrupts, run against the real `fiatlife`
//! binary with every FiatLife type. Slow: `cargo test --release --features drills --test drills`.
#![allow(non_snake_case)]

#[cfg(feature = "drills")]
mod common;

#[cfg(feature = "drills")]
mod process {
    pub use crate::common::*;
    pub use homebrew_server::testkit::TempDir;
    pub use std::collections::{BTreeMap, BTreeSet};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    pub const BIN: &str = env!("CARGO_BIN_EXE_fiatlife");

    pub fn cli(args: &[&str], stdin: Option<&str>) -> (bool, String) {
        let mut c = Command::new(BIN);
        c.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).env_remove("FIATLIFE_DATA");
        let mut child = c.spawn().expect("run fiatlife");
        if let Some(s) = stdin {
            use std::io::Write;
            child.stdin.take().unwrap().write_all(s.as_bytes()).unwrap();
        }
        drop(child.stdin.take());
        let out = child.wait_with_output().unwrap();
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }

    pub struct Http {
        pub port: u16,
    }

    impl Http {
        pub async fn req(&self, method: &str, path: &str, bearer: Option<&str>, body: Option<&Value>) -> Result<(u16, Value), String> {
            let b = body.map(|b| b.to_string()).unwrap_or_default();
            self.send(method, path, bearer, body.map(|_| ("application/json", b.as_bytes()))).await
        }

        pub async fn upload(&self, path: &str, bearer: &str, bytes: &[u8]) -> Result<(u16, Value), String> {
            self.send("POST", path, Some(bearer), Some(("application/octet-stream", bytes))).await
        }

        pub async fn import(&self, bearer: &str, zip: &[u8]) -> Result<(u16, Value), String> {
            self.send("POST", "/api/v1/households/home/import/export-zip?timezone=America/New_York", Some(bearer), Some(("application/zip", zip))).await
        }

        async fn send(&self, method: &str, path: &str, bearer: Option<&str>, body: Option<(&str, &[u8])>) -> Result<(u16, Value), String> {
            let mut s = tokio::time::timeout(Duration::from_secs(5), tokio::net::TcpStream::connect(("127.0.0.1", self.port))).await.map_err(|_| "timeout")?.map_err(|e| e.to_string())?;
            let len = body.map(|b| b.1.len()).unwrap_or(0);
            let mut head = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\nContent-Length: {len}\r\n", self.port);
            if let Some((ct, _)) = body {
                head.push_str(&format!("Content-Type: {ct}\r\nOrigin: http://127.0.0.1:{}\r\n", self.port));
            }
            if let Some(t) = bearer {
                head.push_str(&format!("Authorization: Bearer {t}\r\n"));
            }
            head.push_str("\r\n");
            s.write_all(head.as_bytes()).await.map_err(|e| e.to_string())?;
            if let Some((_, b)) = body {
                s.write_all(b).await.map_err(|e| e.to_string())?;
            }
            let mut out = vec![];
            tokio::time::timeout(Duration::from_secs(10), s.read_to_end(&mut out)).await.map_err(|_| "timeout")?.map_err(|e| e.to_string())?;
            let text = String::from_utf8_lossy(&out).to_string();
            let code: u16 = text.split_whitespace().nth(1).and_then(|c| c.parse().ok()).ok_or("no status")?;
            let (headers, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
            let body = if headers.to_ascii_lowercase().contains("transfer-encoding: chunked") { dechunk(body) } else { body.to_string() };
            Ok((code, serde_json::from_str(&body).unwrap_or(Value::Null)))
        }
    }

    fn dechunk(s: &str) -> String {
        let mut out = String::new();
        let mut rest = s;
        while let Some((len, after)) = rest.split_once("\r\n") {
            let n = usize::from_str_radix(len.trim(), 16).unwrap_or(0);
            if n == 0 || after.len() < n {
                break;
            }
            out.push_str(&after[..n]);
            rest = after[n..].trim_start_matches("\r\n");
        }
        out
    }

    /// A running server, killed when dropped (so a failing drill leaves no process behind).
    pub struct Proc(pub std::process::Child);

    impl Drop for Proc {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    pub async fn serve(data: &str) -> (Proc, Http) {
        for _ in 0..5 {
            let port = free_port();
            let child = Command::new(BIN)
                .args(["serve", "--data", data, "--listen", &format!("127.0.0.1:{port}"), "--public-url", &format!("http://127.0.0.1:{port}")])
                .env("RUST_LOG", "error")
                .env("FIATLIFE_BTC_PRICE", "off")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let h = Http { port };
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_secs(20) {
                if let Ok((200, _)) = h.req("GET", "/api/v1/health", None, None).await {
                    return (Proc(child), h);
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let mut child = child;
            let _ = child.kill();
            let _ = child.wait();
        }
        panic!("the server never came up");
    }

    /// SIGKILL, and wait for it to be gone.
    pub fn stop(c: Proc) {
        drop(c);
    }

    /// (data dir, an api key with read+draft+write, a session for what only a person may do).
    pub async fn bootstrapped() -> (TempDir, String, String) {
        let tmp = TempDir::new("drill");
        let d = tmp.path().to_str().unwrap().to_string();
        let (ok, out) = cli(&["bootstrap", "--data", &d, "--username", "olive", "--password-stdin", "--household", "home"], Some("a long password\n"));
        assert!(ok, "{out}");
        let (child, h) = serve(&d).await;
        let (code, v) = h.req("POST", "/api/v1/auth/login", None, Some(&json!({"username": "olive", "password": "a long password", "bearer": true}))).await.unwrap();
        assert_eq!(code, 200, "{v}");
        let sess = v["token"].as_str().unwrap().to_string();
        let (code, v) = h.req("POST", "/api/v1/auth/tokens", Some(&sess), Some(&json!({"kind": "api", "label": "drill", "scopes": ["read", "draft", "write"], "allowed_visibilities": ["private", "household"]}))).await.unwrap();
        assert_eq!(code, 201, "{v}");
        let tok = v["token"].as_str().unwrap().to_string();
        stop(child);
        (tmp, tok, sess)
    }

    /// Every live record of one type, by id.
    pub async fn all(h: &Http, tok: &str, plural: &str) -> BTreeMap<String, Value> {
        let mut out = BTreeMap::new();
        let mut cursor: Option<String> = None;
        let key = plural.replace('-', "_");
        loop {
            let mut p = format!("/api/v1/households/home/{plural}?limit=200&include_archived=true");
            if let Some(c) = &cursor {
                p.push_str(&format!("&cursor={c}"));
            }
            let (code, v) = h.req("GET", &p, Some(tok), None).await.unwrap();
            assert_eq!(code, 200, "{plural}: {v}");
            for n in v[&key].as_array().unwrap_or_else(|| panic!("{plural}: {v}")) {
                out.insert(n["id"].as_str().unwrap().to_string(), n.clone());
            }
            match v["next_cursor"].as_str() {
                Some(c) => cursor = Some(c.to_string()),
                None => return out,
            }
        }
    }

    /// Every type's listing.
    pub async fn everything(h: &Http, tok: &str) -> BTreeMap<String, BTreeMap<String, Value>> {
        let mut out = BTreeMap::new();
        for (_, pl) in TYPES {
            out.insert(pl.to_string(), all(h, tok, pl).await);
        }
        out
    }

    pub fn check(d: &str) {
        let (ok, out) = cli(&["check", "--data", d], None);
        assert!(ok, "check failed: {out}");
    }

    pub async fn post(h: &Http, tok: &str, plural: &str, body: Value) -> Result<(u16, Value), String> {
        h.req("POST", &format!("/api/v1/households/home/{plural}"), Some(tok), Some(&body)).await
    }
}

#[cfg(feature = "drills")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn TestDrillRestore() {
    use process::*;
    let (tmp, tok, sess) = bootstrapped().await;
    let d = tmp.path().to_str().unwrap().to_string();
    let (child, h) = serve(&d).await;
    // N households' worth of every type, with edits, links, files and deletions.
    const N: usize = 12;
    let mut made = 0;
    let mut first: std::collections::HashMap<&'static str, String> = Default::default();
    for i in 0..N {
        let mut ids: std::collections::HashMap<&'static str, String> = Default::default();
        for (t, pl) in TYPES {
            let mut body = body_for(t, &ids, i);
            if !CHILDREN.contains(t) {
                body["visibility"] = json!(if i % 3 == 0 && !ALWAYS_SHARED.contains(t) { "private" } else { "household" });
            }
            if i > 0 && ONE_EACH.contains(t) {
                ids.insert(t, first[t].clone());
                continue;
            }
            let (code, v) = post(&h, &tok, pl, body).await.unwrap();
            assert_eq!(code, 201, "{t}: {v}");
            ids.insert(t, v["id"].as_str().unwrap().to_string());
            if i == 0 {
                first.insert(t, ids[t].clone());
            }
            made += 1;
        }
        let (code, f) = h.upload("/api/v1/households/home/files", &tok, format!("receipt {i}").as_bytes()).await.unwrap();
        assert!(code == 201, "{f}");
        let (code, v) = h.req("PATCH", &format!("/api/v1/households/home/credit-accounts/{}", ids["credit_account"]), Some(&tok), Some(&json!({"expected_version": 1, "files": [{"role": "statement", "sha256": f["sha256"]}]}))).await.unwrap();
        assert_eq!(code, 200, "{v}");
        let (code, v) = h.req("POST", &format!("/api/v1/households/home/goals/{}/links", ids["goal"]), Some(&tok), Some(&json!({"ref": format!("fiatlife:bill:{}", ids["bill"]), "relation": "related"}))).await.unwrap();
        assert_eq!(code, 201, "{v}");
        if i % 4 == 1 {
            assert_eq!(h.req("DELETE", &format!("/api/v1/households/home/cash-holdings/{}", ids["cash_holding"]), Some(&tok), None).await.unwrap().0, 204);
        }
    }
    let before = everything(&h, &tok).await;
    let (code, page) = h.req("GET", "/api/v1/households/home/changes?limit=500", Some(&tok), None).await.unwrap();
    assert_eq!(code, 200);
    let old_cursor = page["next_cursor"].as_str().unwrap().to_string();
    stop(child);
    let (ok, out) = cli(&["backup", "--data", &d], None);
    assert!(ok, "{out}");
    let backup = out.lines().find(|l| l.ends_with(".db")).expect("backup path").trim().to_string();
    // More writes after the backup: creates, a cascade, a hard delete.
    let (child, h) = serve(&d).await;
    for i in 0..20 {
        let (code, _) = post(&h, &tok, "goals", json!({"name": format!("after-{i}")})).await.unwrap();
        assert_eq!(code, 201);
    }
    let some_bill = before["bills"].keys().next().unwrap().clone();
    assert_eq!(h.req("DELETE", &format!("/api/v1/households/home/bills/{some_bill}?hard=true"), Some(&sess), None).await.unwrap().0, 204);
    stop(child);
    let (ok, out) = cli(&["restore", "--data", &d, "--from", &backup], None);
    assert!(ok, "{out}");
    check(&d);
    let (child, h) = serve(&d).await;
    let after = everything(&h, &tok).await;
    for (pl, recs) in &before {
        assert_eq!(after[pl], *recs, "[B17] the restored {pl} differ from the backed-up ones");
    }
    let (code, v) = h.req("GET", &format!("/api/v1/households/home/changes?cursor={old_cursor}"), Some(&tok), None).await.unwrap();
    assert_eq!((code, v), (410, json!({"error": "resync"})), "[B17] an old cursor continued after a restore");
    // A fresh sync matches the listing.
    let mut synced: BTreeSet<String> = BTreeSet::new();
    let mut cursor: Option<String> = None;
    loop {
        let p = match &cursor { Some(c) => format!("/api/v1/households/home/changes?limit=500&cursor={c}"), None => "/api/v1/households/home/changes?limit=500".into() };
        let (code, page) = h.req("GET", &p, Some(&tok), None).await.unwrap();
        assert_eq!(code, 200);
        for c in page["changed"].as_array().unwrap() {
            if c["deleted"] == false {
                synced.insert(c["ref"].as_str().unwrap().to_string());
            }
        }
        cursor = page["next_cursor"].as_str().map(str::to_string);
        if !page["more"].as_bool().unwrap_or(false) {
            break;
        }
    }
    let listed: BTreeSet<String> = after.iter().flat_map(|(_, recs)| recs.values().map(|r| r["ref"].as_str().unwrap().to_string())).collect();
    assert_eq!(synced, listed, "[B17] a fresh sync differs from the listing");
    stop(child);
    assert!(made >= 12 * 9, "[B19] only {made} records before the backup");
}

/// [B18] SIGKILL under mixed writes, imports among them. After every kill the database is whole,
/// everything acknowledged is there, and an import is all there or not at all.
#[cfg(feature = "drills")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn TestDrillKillLoop() {
    use common::export::generated;
    use process::*;
    use std::sync::{Arc, Mutex};
    const KILLS: usize = 200;
    let (tmp, tok, sess) = bootstrapped().await;
    let d = tmp.path().to_str().unwrap().to_string();
    let open = || rusqlite::Connection::open(tmp.path().join("fiatlife.db")).unwrap();
    let mut acked: BTreeSet<String> = BTreeSet::new(); // "<table> <id>"
    let (mut whole, mut none, mut answered, mut writes) = (0, 0, 0, 0);
    for k in 0..KILLS {
        // This round's export: its own key, records and file. One budget and salary a person, so not those.
        let keys = nostr::Keys::generate();
        let (mut z, _) = generated(&keys, 12, 0, 2);
        z.recs.retain(|r| !["budget", "salary", "settings/bank", "biller"].contains(&r.ty.as_str()));
        let own = z.blob(format!("only in export {k}").as_bytes());
        z.live("fiatlife/bill/own", format!(r#"{{"id":"own","name":"Own {k}","amount":1,"attachmentHashes":["{own}"]}}"#));
        open().execute("INSERT INTO user_nostr_keys (pubkey, user_id, label, added_utc) SELECT ?1, id, 'drill', '2024-01-01T00:00:00Z' FROM users", [keys.public_key().to_hex()]).unwrap();
        let (child, h) = serve(&d).await;
        let h = Arc::new(h);
        let got: Arc<Mutex<Vec<String>>> = Default::default();
        let mut tasks = vec![];
        for who in 0..2 {
            let (h, tok, got) = (h.clone(), tok.clone(), got.clone());
            tasks.push(tokio::spawn(async move {
                for i in 0.. {
                    let Ok((201, b)) = post(&h, &tok, "bills", json!({"name": format!("k{k}-{who}-{i}"), "amount": "5", "subcategory": "OTHER"})).await else { return };
                    let id = b["id"].as_str().unwrap().to_string();
                    got.lock().unwrap().push(format!("bills {id}"));
                    let Ok((200, _)) = h.req("POST", &format!("/api/v1/households/home/bills/{id}/pay"), Some(&tok), Some(&json!({"paid_date": "2024-05-01", "amount": "5", "expected_version": b["version"]}))).await else { return };
                    got.lock().unwrap().push(format!("paid {id}"));
                    let Ok((201, f)) = h.upload("/api/v1/households/home/files", &tok, format!("file {k} {who} {i}").as_bytes()).await else { return };
                    got.lock().unwrap().push(format!("files {}", f["sha256"].as_str().unwrap()));
                    if i % 3 == 0 {
                        // A cascade: the bill, its payment and all.
                        let Ok((204, _)) = h.req("DELETE", &format!("/api/v1/households/home/bills/{id}"), Some(&tok), None).await else { return };
                        got.lock().unwrap().push(format!("gone {id}"));
                    }
                }
            }));
        }
        let importing = {
            let (h, sess, zip) = (h.clone(), sess.clone(), z.zip());
            tokio::spawn(async move { h.import(&sess, &zip).await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(15 + (k as u64 * 37) % 260)).await;
        stop(child);
        for t in tasks {
            let _ = t.await;
        }
        let said = importing.await.unwrap();
        writes += got.lock().unwrap().len();
        acked.extend(got.lock().unwrap().drain(..));
        // What is on disk now.
        let c = open();
        assert_eq!(c.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok", "[B18] kill {k}");
        assert!(!c.prepare("PRAGMA foreign_key_check").unwrap().exists([]).unwrap(), "[B18] kill {k}: a broken reference");
        for a in &acked {
            let (what, id) = a.split_once(' ').unwrap();
            let sql = match what {
                "bills" => "SELECT 1 FROM bills WHERE id = ?1",
                "paid" => "SELECT 1 FROM bill_payments p JOIN bills b ON b.id = p.bill_id WHERE b.id = ?1 AND b.is_paid = 1",
                "files" => "SELECT 1 FROM files WHERE sha256 = ?1",
                _ => "SELECT 1 FROM bills b JOIN bill_payments p ON p.bill_id = b.id WHERE b.id = ?1 AND b.deleted_utc IS NOT NULL AND p.deleted_utc IS NOT NULL",
            };
            assert!(c.prepare_cached(sql).unwrap().exists([id]).unwrap(), "[B18] kill {k} lost an acknowledged write: {a}");
        }
        let like = |sql: &str| c.query_row(sql, [format!("%{}%", keys.public_key().to_hex())], |r| r.get::<_, usize>(0)).unwrap();
        let items = like("SELECT count(*) FROM import_items WHERE address LIKE ?1");
        let rows: usize = z.recs.iter().map(|r| {
            let x = format!("nostr:{}", r.event.id.to_hex());
            ["bills", "credit_accounts", "btc_wallets", "cash_holdings", "goals"].iter().map(|t| c.query_row(&format!("SELECT count(*) FROM {t} WHERE external_id = ?1"), [&x], |r| r.get::<_, usize>(0)).unwrap()).sum::<usize>()
        }).sum();
        let runs = like("SELECT count(*) FROM import_runs WHERE export_pubkey LIKE ?1 AND status = 'ok'");
        let file = c.prepare("SELECT 1 FROM files WHERE sha256 = ?1").unwrap().exists([&own]).unwrap();
        let all = z.recs.len();
        assert!([(0, 0, 0, false), (all, all, 1, true)].contains(&(items, rows, runs, file)), "[B18] kill {k} left half an import: {items} items, {rows} rows of {all}, {runs} runs, file {file}");
        if let Ok((code, rep)) = said {
            assert!(code == 200 && items == all, "[B18] kill {k}: an acknowledged import is missing: {code} {rep}");
            answered += 1;
        }
        if items == all { whole += 1 } else { none += 1 }
        drop(c);
        // [F7] The next start clears what the import left.
        let (child, _) = serve(&d).await;
        assert!(std::fs::read_dir(tmp.path().join("staging")).unwrap().flatten().all(|f| !f.file_name().to_string_lossy().starts_with("import-")), "[F7] kill {k} left a journal");
        let blob = tmp.path().join("files").join(&own[..2]).join(&own[2..4]).join(&own);
        assert_eq!(blob.exists(), file, "[F7] kill {k}: the import's file and its row disagree");
        stop(child);
    }
    check(&d);
    println!("[B18] {KILLS} kills, {writes} acknowledged writes, imports: {whole} whole ({answered} answered), {none} not at all");
    assert!(writes > KILLS && whole >= 20 && none >= 20, "[B19] the kills missed the work: {writes} writes, {whole} whole, {none} none");
}
