//! SimpleFIN and the bitcoin price (M4), against a pretend bridge: [F6] the address stays sealed,
//! [F13] limits and whose records, [F12] notices, [B8] step-up, [B13] job writes, [B14] outbound.
#![allow(non_snake_case)]

mod common;
use common::bridge::{token, Bridge, ACCESS};
use common::*;
use std::sync::Arc;

const SF: &str = "/api/v1/households/home/simplefin";
const FEED: &str = "https://bridge.example/simplefin/accounts";
const HOUR: u64 = 3600;
const T: i64 = 1_797_000_000;

struct Sf {
    w: World,
    net: Arc<Bridge>,
}

fn setup() -> Sf {
    let net = Bridge::new();
    net.claims();
    net.balances(&[]);
    Sf { w: world_with(fiatlife::app_with(net.clone(), Default::default())), net }
}

async fn connect(x: &Sf, who: &Person) -> Resp {
    x.w.ts.post(&format!("{SF}/connect"), b(who), &json!({"setup_token": token("https://bridge.example/claim/abc")})).await
}

async fn pass(ts: &TestServer) {
    homebrew_server::jobs::scheduler_once(&ts.state).await.unwrap();
    ts.run_jobs().await;
}

/// Ask for a sync, an hour after the last.
async fn sync(x: &Sf, who: &Person) -> Value {
    x.w.ts.advance(HOUR);
    let r = x.w.ts.post(&format!("{SF}/sync"), b(who), &json!({})).await;
    assert_eq!((r.code(), &r.json["queued"]), (202, &json!(true)), "{}", r.json);
    x.w.ts.run_jobs().await;
    x.w.ts.get(SF, b(who)).await.json
}

async fn get(x: &Sf, who: &Person, t: &str, i: &str) -> Value {
    x.w.ts.get(&url("home", t, i), b(who)).await.json
}

async fn linked(x: &Sf, who: &Person, t: &str, key: &str, more: Value) -> String {
    let mut v = body_for(t, &Default::default(), 1);
    v["simplefin_account_key"] = json!(key);
    v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    id(&x.w.ts.create(b(who), "home", plural(t), v).await)
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_sync_show_and_disconnect() {
    let x = setup();
    let (ts, o) = (&x.w.ts, &x.w.owner);
    assert_eq!(ts.get(SF, b(o)).await.json, json!({"connected": false, "accounts": []}));
    assert_eq!(ts.post(&format!("{SF}/sync"), b(o), &json!({})).await.code(), 404);
    x.net.balances(&[("chk", "100.23", Some("75.2"), T), ("visa", "-1234.5", None, T)]);
    let r = connect(&x, o).await;
    assert_eq!((r.code(), &r.json["connected"]), (201, &json!(true)), "{}", r.json);
    ts.run_jobs().await;
    let v = ts.get(SF, b(o)).await.json;
    assert_eq!((&v["last_result"], v["accounts"].as_array().unwrap().len()), (&json!("ok"), 2), "{v}");
    let a = &v["accounts"][0];
    assert_eq!((&a["account_key"], &a["institution"], &a["balance"], &a["available_balance"]), (&json!("C:chk"), &json!("My Bank"), &json!("100.23"), &json!("75.20")));
    // The claim was one empty POST; the fetch carried the name and password apart from the address.
    let asked = x.net.0.lock().unwrap().asked.clone();
    assert_eq!(asked[0], (true, "https://bridge.example/claim/abc".into(), None));
    assert_eq!(asked[1], (false, format!("{FEED}?version=2&balances-only=1"), Some(("demo".into(), "s3cr3t:pw".into()))));
    // Only this person sees it.
    for p in [&x.w.member, &x.w.reader] {
        assert_eq!(ts.get(SF, b(p)).await.json, json!({"connected": false, "accounts": []}));
        assert_eq!(ts.post(&format!("{SF}/sync"), b(p), &json!({})).await.code(), 404);
    }
    let (r, m) = (ts.get(SF, b(&x.w.stranger)).await, ts.get("/api/v1/households/none/simplefin", b(&x.w.stranger)).await);
    assert_eq!((r.code(), r.body), (404, m.body));
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvSimpleFinRefusesBadAnswers() {
    let x = setup();
    let (ts, o) = (&x.w.ts, &x.w.owner);
    for bad in ["", "hello", &token("http://bridge.example/claim/x"), &token("ftp://x"), &"A".repeat(9000)] {
        let r = ts.post(&format!("{SF}/connect"), b(o), &json!({"setup_token": bad})).await;
        assert_eq!((r.code(), &r.json["error"]), (400, &json!("validation error: setup_token")), "{bad:.40}");
    }
    let mut texts = std::collections::HashSet::new();
    for (code, body) in [(403, "used"), (500, ""), (200, "nope"), (200, "http://u:p@bridge.example/s"), (200, "https://bridge.example/s"), (0, "")] {
        x.net.answer("https://bridge.example/claim/", code, body);
        let r = connect(&x, o).await;
        assert_eq!(r.code(), 400, "{code} {body}");
        texts.insert(r.body.to_vec());
    }
    assert_eq!((texts.len(), ts.count("SELECT count(*) FROM credentials"), ts.count("SELECT count(*) FROM jobs")), (1, 0, 0), "[F6] one fixed answer, nothing kept");
    // An answer that can't be read, or holds only errors, fails and keeps the last account list.
    x.net.claims();
    x.net.balances(&[("chk", "5", None, T)]);
    connect(&x, o).await;
    ts.run_jobs().await;
    for (code, body) in [(200, "{"), (200, r#"{"accounts":[],"errlist":[{"code":"con.auth","msg":"Log in to SECRETBANK"}]}"#), (402, "{}"), (403, "{}"), (200, "{}")] {
        x.net.answer(FEED, code, body);
        let v = sync(&x, o).await;
        assert_eq!((&v["last_result"], v["accounts"].as_array().unwrap().len()), (&json!("failed"), 1), "{code} {body}");
        assert!(!v.to_string().contains("SECRETBANK"));
    }
    // Some errors beside some accounts is a sync.
    x.net.answer(FEED, 200, r#"{"errors":["one bank is down"],"accounts":[{"id":"solo","name":"A\u0007b","org":{"domain":"b.example"},"balance":7.5,"balance-date":"1797000000"},{"id":""},{"id":"odd","balance":"abc"}]}"#);
    let v = sync(&x, o).await;
    assert_eq!((&v["last_result"], &v["accounts"][0]["account_key"], &v["accounts"][1]["balance"]), (&json!("ok"), &json!("odd"), &json!("7.50")), "{v}");
    assert_eq!((&v["accounts"][1]["name"], &v["accounts"][1]["institution"], &v["accounts"][0]["balance"]), (&json!("Ab"), &json!("b.example"), &Value::Null));
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvSimpleFinRateLimit() {
    // The home zone's day here is New York's, which is not UTC's.
    let net = Bridge::new();
    net.claims();
    net.balances(&[]);
    let ts = TestServer::with_config(fiatlife::app_with(net.clone(), Default::default()), |c| c.timezone = "America/New_York".into());
    let o = ts.person("olive", false);
    ts.household("home", &o);
    ts.post(&format!("{SF}/connect"), b(&o), &json!({"setup_token": token("https://bridge.example/claim/abc")})).await;
    ts.run_jobs().await;
    assert_eq!(net.asked(FEED), 1);
    // By hand, by schedule or by a stray job: never twice in an hour, and it says when it may.
    for _ in 0..5 {
        ts.advance(HOUR / 6 - 1);
        let r = ts.post(&format!("{SF}/sync"), b(&o), &json!({})).await;
        assert_eq!((&r.json["queued"], r.json["next_sync_after_utc"].is_string()), (&json!(false), true));
        let hid = ts.sql(|c| c.query_row("SELECT id FROM households", [], |r| r.get::<_, String>(0)).unwrap());
        ts.enqueue("simplefin_sync", json!({"household_id": hid, "user_id": o.id}));
        pass(&ts).await;
    }
    assert_eq!(net.asked(FEED), 1, "[F13] asked again within the hour");
    // Failures count too.
    net.answer(FEED, 500, "");
    ts.advance(HOUR);
    let mut days: std::collections::BTreeMap<String, usize> = Default::default();
    // A person who presses the button all day, for three days, one of them 25 hours long.
    ts.sql(|c| c.execute("UPDATE simplefin_connections SET fetches_today = 0, fetch_day = NULL", []).unwrap());
    for _ in 0..(75 * 4) {
        let before = net.asked(FEED);
        let today = ts.state.today();
        ts.post(&format!("{SF}/sync"), b(&o), &json!({})).await;
        ts.run_jobs().await;
        *days.entry(today).or_default() += net.asked(FEED) - before;
        ts.advance(HOUR / 4);
    }
    assert!(days.values().all(|n| *n <= 24) && days.values().filter(|n| **n >= 23).count() >= 2, "[F13][B19] {days:?}");
    // The daily count alone also stops it.
    ts.sql(|c| c.execute("UPDATE simplefin_connections SET fetches_today = 24, fetch_day = ?1, last_attempt_utc = NULL, last_fetched_utc = NULL", [ts.state.today()]).unwrap());
    let before = net.asked(FEED);
    ts.post(&format!("{SF}/sync"), b(&o), &json!({})).await;
    ts.run_jobs().await;
    assert_eq!(net.asked(FEED), before, "[F13] a 25th fetch in a day");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_schedule_syncs_every_six_hours() {
    let x = setup();
    connect(&x, &x.w.owner).await;
    for _ in 0..(48 * 4) {
        pass(&x.w.ts).await;
        x.w.ts.advance(HOUR / 4);
    }
    assert_eq!(x.net.asked(FEED), 8, "48 hours, every 6");
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvSimpleFinTouchesOnlyLinkedOwnRecords() {
    let x = setup();
    let (ts, o, m) = (&x.w.ts, &x.w.owner, &x.w.member);
    let shared = json!({"visibility": "household"});
    let mine = linked(&x, o, "bank_account", "C:chk", json!({"visibility": "private"})).await;
    let card = linked(&x, o, "credit_account", "C:visa", shared.clone()).await;
    let theirs = linked(&x, m, "bank_account", "C:chk", shared.clone()).await;
    let unlinked = id(&ts.create(b(o), "home", "bank-accounts", body_for("bank_account", &Default::default(), 2)).await);
    let other_key = linked(&x, o, "bank_account", "C:gone", json!({})).await;
    let deleted = linked(&x, o, "bank_account", "C:old", json!({})).await;
    ts.delete(&url("home", "bank_account", &deleted), b(o)).await;
    let old = (get(&x, m, "bank_account", &theirs).await, get(&x, o, "bank_account", &unlinked).await, get(&x, o, "bank_account", &other_key).await);
    x.net.balances(&[("chk", "100.23", Some("75"), T), ("visa", "-1234.5", None, T), ("old", "1", None, T)]);
    connect(&x, o).await;
    ts.run_jobs().await;
    let a = get(&x, o, "bank_account", &mine).await;
    assert_eq!((&a["balance"], &a["available_balance"], &a["updated_by"], &a["version"]), (&json!("100.23"), &json!("75.00"), &json!("job:simplefin_sync"), &json!(2)), "[F13] {a}");
    let c = get(&x, o, "credit_account", &card).await;
    assert_eq!((&c["current_balance"], &c["simplefin_balance"]), (&json!("1234.50"), &json!("1234.50")), "[F13] {c}");
    assert_eq!((get(&x, m, "bank_account", &theirs).await, get(&x, o, "bank_account", &unlinked).await, get(&x, o, "bank_account", &other_key).await), old, "[F13] a sync touched a record that isn't its own");
    assert_eq!(ts.sql(|c| c.query_row("SELECT balance FROM bank_accounts WHERE id = ?1", [&deleted], |r| r.get::<_, String>(0)).unwrap()), "1500.25");
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvSimpleFinBalanceRules() {
    let x = setup();
    let o = &x.w.owner;
    let bank = linked(&x, o, "bank_account", "C:chk", json!({"balance_as_of_utc": "2020-01-01T00:00:00Z"})).await;
    let card = linked(&x, o, "credit_account", "C:visa", json!({})).await;
    x.net.balances(&[("chk", "10", None, T), ("visa", "-500", None, T)]);
    connect(&x, o).await;
    x.w.ts.run_jobs().await;
    let v = |r: &Value| r["version"].as_i64().unwrap();
    let (b1, c1) = (get(&x, o, "bank_account", &bank).await, get(&x, o, "credit_account", &card).await);
    assert_eq!((&b1["balance"], &c1["current_balance"]), (&json!("10.00"), &json!("500.00")));
    // The same again writes nothing.
    sync(&x, o).await;
    assert_eq!((get(&x, o, "bank_account", &bank).await, get(&x, o, "credit_account", &card).await), (b1.clone(), c1.clone()), "[F13]");
    // A payment typed in by hand stands while the bank still says 500, even on a newer day.
    let r = x.w.ts.patch(&url("home", "credit_account", &card), b(o), &json!({"expected_version": v(&c1), "current_balance": "300"})).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    x.net.balances(&[("chk", "11", None, T + 60), ("visa", "500.00", None, T + 60)]);
    sync(&x, o).await;
    assert_eq!(get(&x, o, "credit_account", &card).await["current_balance"], "300", "[F13] a manual balance was replaced");
    assert_eq!(get(&x, o, "bank_account", &bank).await["balance"], "11.00");
    // Then the bank catches up.
    x.net.balances(&[("chk", "12", None, T + 30), ("visa", "-300.004", None, T + 120)]);
    sync(&x, o).await;
    assert_eq!(get(&x, o, "credit_account", &card).await["simplefin_balance"], "300.00");
    assert_eq!(get(&x, o, "bank_account", &bank).await["balance"], "11.00", "[F13] an older balance replaced a newer one");
    x.net.balances(&[("chk", "junk", None, T + 200), ("visa", "-1", None, T)]);
    sync(&x, o).await;
    assert_eq!((get(&x, o, "bank_account", &bank).await["balance"].clone(), get(&x, o, "credit_account", &card).await["current_balance"].clone()), (json!("11.00"), json!("300.00")), "[F13]");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn TestInvJobWritesUseExpectedVersion() {
    // [B13] What a person changes while the bank is being asked survives, and an edit made on what
    // they saw before the sync is refused, not merged over it.
    let x = setup();
    let (ts, o) = (&x.w.ts, &x.w.owner);
    let (a, gone) = (linked(&x, o, "bank_account", "C:chk", json!({})).await, linked(&x, o, "bank_account", "C:sav", json!({})).await);
    x.net.balances(&[("chk", "10", None, T), ("sav", "20", None, T)]);
    connect(&x, o).await;
    let db = ts.dir.path().join("fiatlife.db");
    let (i, g) = (a.clone(), gone.clone());
    x.net.0.lock().unwrap().during = Some(Box::new(move || {
        let c = rusqlite::Connection::open(db).unwrap();
        c.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
        c.execute("UPDATE bank_accounts SET name = 'Renamed meanwhile', version = version + 1 WHERE id = ?1", [i]).unwrap();
        c.execute("UPDATE bank_accounts SET simplefin_account_key = NULL, version = version + 1 WHERE id = ?1", [g]).unwrap();
    }));
    ts.run_jobs().await;
    let r = get(&x, o, "bank_account", &a).await;
    assert_eq!((&r["name"], &r["balance"], &r["version"]), (&json!("Renamed meanwhile"), &json!("10.00"), &json!(3)), "[B13]");
    assert_eq!(get(&x, o, "bank_account", &gone).await["balance"], "1500.25", "[B13] a link removed during the fetch");
    let r = ts.patch(&url("home", "bank_account", &a), b(o), &json!({"expected_version": 2, "balance": "1"})).await;
    assert_eq!(r.code(), 409, "[B13]");
}

/// A connection replaced or removed while its bank is being asked: the late answer is dropped.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_answer_is_dropped() {
    for meanwhile in [
        "DELETE FROM credentials",
        "INSERT INTO credentials (id, owner_user_id, household_id, kind, label, secret_encrypted, created_utc) SELECT 'new', owner_user_id, household_id, kind, label, secret_encrypted, created_utc FROM credentials;
         UPDATE simplefin_connections SET credential_id = 'new'",
    ] {
        late_answer(meanwhile).await;
    }
}

async fn late_answer(meanwhile: &'static str) {
    let x = setup();
    let ts = &x.w.ts;
    let a = linked(&x, &x.w.owner, "bank_account", "C:chk", json!({})).await;
    x.net.balances(&[("chk", "10", None, T)]);
    connect(&x, &x.w.owner).await;
    let db = ts.dir.path().join("fiatlife.db");
    x.net.0.lock().unwrap().during = Some(Box::new(move || {
        let c = rusqlite::Connection::open(db).unwrap();
        c.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
        c.execute("PRAGMA foreign_keys = ON", []).ok();
        c.execute_batch(meanwhile).unwrap();
    }));
    ts.run_jobs().await;
    assert_eq!(get(&x, &x.w.owner, "bank_account", &a).await["balance"], "1500.25");
    assert_eq!(ts.count("SELECT count(*) FROM simplefin_connections WHERE last_result IS NOT NULL"), 0);
    assert_eq!((ts.count("SELECT count(*) FROM simplefin_accounts"), ts.count("SELECT count(*) FROM jobs WHERE status = 'failed'")), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvSimpleFinDisconnectNeedsStepUp() {
    let x = setup();
    let (ts, o) = (&x.w.ts, &x.w.owner);
    let a = linked(&x, o, "bank_account", "C:chk", json!({})).await;
    x.net.balances(&[("chk", "10", None, T)]);
    connect(&x, o).await;
    ts.run_jobs().await;
    let kept = || (ts.count("SELECT count(*) FROM credentials"), ts.count("SELECT count(*) FROM simplefin_connections"), ts.count("SELECT count(*) FROM simplefin_accounts"));
    for body in [json!({}), json!({"current_password": "wrong"})] {
        assert_eq!(ts.send("DELETE", SF, b(o), Some(&body)).await.code(), 403, "[B8]");
    }
    assert_eq!(kept(), (1, 1, 1), "[B8] removed without a step-up");
    let auth = ts.nip98(&o.keys, "DELETE", &format!("{}{SF}", homebrew_server::testkit::PUBLIC_URL), Some(b"{}"));
    let r = ts.send_with("DELETE", SF, &[("authorization", auth.as_str()), ("content-type", "application/json")], Some(b"{}")).await;
    assert_eq!(r.code(), 204, "[B8] {}", r.json);
    assert_eq!(kept(), (0, 0, 0));
    assert_eq!(get(&x, o, "bank_account", &a).await["balance"], "10.00", "a linked account keeps its last balance");
    // Work still queued for it does nothing.
    let hid = x.w.home.clone();
    ts.advance(HOUR);
    ts.enqueue("simplefin_sync", json!({"household_id": hid, "user_id": o.id}));
    ts.run_jobs().await;
    assert_eq!(x.net.asked(FEED), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvSimpleFinCredentialBoundToRow() {
    let x = setup();
    let (ts, o, m) = (&x.w.ts, &x.w.owner, &x.w.member);
    connect(&x, o).await;
    connect(&x, m).await;
    // One person's sealed address copied over the other's opens for nobody.
    ts.sql(|c| c.execute("UPDATE credentials SET secret_encrypted = (SELECT secret_encrypted FROM credentials WHERE owner_user_id = ?1) WHERE owner_user_id = ?2", [&o.id, &m.id]).unwrap());
    ts.run_jobs().await;
    assert_eq!(x.net.asked(FEED), 1, "[F6] a copied secret was used");
    assert_eq!(ts.get(SF, b(m)).await.json["last_result"], "needs_reentry");
    for _ in 0..30 {
        pass(ts).await;
        ts.advance(HOUR);
    }
    let r = ts.post(&format!("{SF}/sync"), b(m), &json!({})).await;
    assert_eq!((r.code(), &r.json["queued"]), (202, &json!(false)));
    // Connecting again mends it, and leaves one address, not two.
    connect(&x, m).await;
    ts.run_jobs().await;
    assert_eq!(ts.get(SF, b(m)).await.json["last_result"], "ok");
    assert_eq!(ts.count("SELECT count(*) FROM credentials"), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvSimpleFinUrlStaysSealed() {
    let x = setup();
    let (ts, o) = (&x.w.ts, &x.w.owner);
    let mut out = vec![("connect".to_string(), connect(&x, o).await.body.to_vec())];
    ts.run_jobs().await;
    x.net.answer(FEED, 500, ACCESS);
    for _ in 0..4 {
        out.push(("state".into(), sync(&x, o).await.to_string().into_bytes()));
    }
    for p in ["simplefin", "changes", "bank-accounts", "preferences"] {
        out.push((p.into(), ts.get(&format!("/api/v1/households/home/{p}"), b(o)).await.body.to_vec()));
    }
    homebrew_server::backup::backup_manual(&ts.state).unwrap();
    let dir = homebrew_server::testkit::TempDir::new("export");
    homebrew_server::backup::export(&ts.state, &o.username, &dir.path().join("out")).await.unwrap();
    fn all(d: &std::path::Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            if e.path().is_dir() { all(&e.path(), out) } else { out.push((e.path().display().to_string(), std::fs::read(e.path()).unwrap())) }
        }
    }
    all(ts.dir.path(), &mut out);
    all(dir.path(), &mut out);
    out.push(("tables".into(), format!("{:?}", dump(ts, &[])).into_bytes()));
    assert!(out.len() > 14, "[B19]");
    for (what, bytes) in &out {
        // The claim address is a secret too.
        assert!(!bytes.windows(6).any(|w| w == b"s3cr3t") && !bytes.windows(10).any(|w| w == b"/claim/abc"), "[F6] a secret is in {what}");
    }
}

fn channel(ts: &TestServer, p: &Person) {
    let (now, cid) = (ts.state.now(), homebrew_server::util::new_id());
    let blob = ts.state.secrets.seal(&homebrew_server::secrets::channel_ad(&cid, &p.id, "email"), json!({"address": format!("{}@mail.example", p.username)}).to_string().as_bytes()).unwrap();
    ts.sql(|c| c.execute("INSERT INTO notification_channels (id, user_id, kind, label, config_encrypted, events_json, created_utc, verified_utc) VALUES (?1, ?2, 'email', 'm', ?3, '[\"simplefin_failed\"]', ?4, ?4)", rusqlite::params![cid, p.id, blob, now]).unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvSimpleFinFailureNoticeOnce() {
    let x = setup();
    let (ts, o) = (&x.w.ts, &x.w.owner);
    for p in [o, &x.w.member, &x.w.reader] {
        channel(ts, p);
    }
    let mails = || ts.mail.lock().unwrap().len();
    x.net.balances(&[("SECRETACCT", "5", None, T)]);
    connect(&x, o).await;
    ts.run_jobs().await;
    x.net.answer(FEED, 500, "SECRETERROR");
    for want in [0, 0, 1, 1, 1] {
        sync(&x, o).await;
        assert_eq!(mails(), want, "[F12] after the third failure in a row, once");
    }
    // A good sync starts the count again.
    x.net.balances(&[]);
    sync(&x, o).await;
    x.net.answer(FEED, 500, "");
    for want in [1, 1, 2] {
        sync(&x, o).await;
        assert_eq!(mails(), want, "[F12]");
    }
    // An address that no longer opens: at once, once.
    ts.sql(|c| c.execute("UPDATE credentials SET secret_encrypted = x'00'", []).unwrap());
    ts.advance(HOUR);
    for _ in 0..10 {
        pass(ts).await;
        ts.advance(HOUR);
    }
    for m in ts.mail.lock().unwrap().iter() {
        assert_eq!(m.to, "olive@mail.example");
        assert!(m.body.contains(fiatlife::simplefin::FAILED_MESSAGE) && !m.body.contains("SECRET") && !m.subject.contains("SECRET"), "[F12] {}", m.body);
    }
    // Two after three failures each time; the last streak was already told, so the lost key adds none.
    assert_eq!(mails(), 2);
    // From a clean start, a lost key is told the first time.
    let y = setup();
    channel(&y.w.ts, &y.w.member);
    connect(&y, &y.w.member).await;
    y.w.ts.sql(|c| c.execute("UPDATE credentials SET secret_encrypted = x'00'", []).unwrap());
    for _ in 0..10 {
        pass(&y.w.ts).await;
        y.w.ts.advance(HOUR);
    }
    assert_eq!(y.w.ts.mail.lock().unwrap().len(), 1);
}

/// The connection an export brought works like one made here, the old app's last fetch included.
#[tokio::test(flavor = "multi_thread")]
async fn an_imported_connection_syncs() {
    let x = setup();
    let (ts, o) = (&x.w.ts, &x.w.owner);
    let mut z = export::ExportZipBuilder::new(&o.keys);
    let last = ts.state.clock.unix() * 1000 - 1000;
    z.live("fiatlife/settings/simplefin", format!(r#"{{"accessUrl":"{ACCESS}","connectedAtMs":1700000000000,"lastFetchedAtMs":{last}}}"#));
    z.live("fiatlife/settings/bank/b", r#"{"id":"b","name":"Checking","type":"CHECKING","balance":1,"simplefinAccountKey":"C:chk"}"#.to_string());
    let rep = import(ts, o, &z.zip(), "").await.json;
    assert_eq!(rep["simplefin"], "stored", "{rep}");
    x.net.balances(&[("chk", "42", None, T)]);
    pass(ts).await;
    assert_eq!(x.net.asked(FEED), 0, "[F13] the old app asked a second ago");
    let r = ts.post(&format!("{SF}/sync"), b(o), &json!({})).await;
    assert_eq!(r.json["queued"], false);
    ts.enqueue("simplefin_sync", json!({"household_id": x.w.home, "user_id": o.id}));
    ts.run_jobs().await;
    assert_eq!(x.net.asked(FEED), 0, "[F13] a stray job inside the old app's hour");
    ts.advance(2 * HOUR);
    pass(ts).await;
    assert_eq!(x.net.asked(FEED), 0, "the schedule counts six hours from the old app's fetch");
    ts.advance(4 * HOUR);
    pass(ts).await;
    assert_eq!(x.net.asked(FEED), 1);
    assert_eq!(ts.sql(|c| c.query_row("SELECT balance FROM bank_accounts", [], |r| r.get::<_, String>(0)).unwrap()), "42.00");
}

#[tokio::test(flavor = "multi_thread")]
async fn bitcoin_prices_in_order() {
    use fiatlife::btc::Prices;
    let start = |p: Prices| {
        let net = Bridge::new();
        (world_with(fiatlife::app_with(net.clone(), p)), net)
    };
    let own = || Prices { own_mempool: Some("http://mempool.startos:8080/".into()), off: false };
    let (w, net) = start(own());
    let ts = &w.ts;
    pass(ts).await;
    assert_eq!(net.0.lock().unwrap().asked.len(), 0, "nobody here has a wallet");
    ts.create(b(&w.owner), "home", "btc-wallets", json!({"name": "Cold", "sats": 50_000_000, "visibility": "household"})).await;
    assert_eq!(ts.get("/api/v1/btc/price", b(&w.owner)).await.code(), 404);
    let price = || async { ts.get("/api/v1/btc/price", b(&w.owner)).await.json };
    net.answer("https://api.coinbase.com/", 200, r#"{"data":{"amount":"86493.515","base":"BTC"}}"#);
    pass(ts).await;
    let p = price().await;
    assert_eq!((&p["usd"], &p["source"]), (&json!("86493.515"), &json!("Coinbase")), "{p}");
    let mut started = vec![(ts.state.today(), "86493.515")];
    let order: Vec<String> = net.0.lock().unwrap().asked.iter().map(|a| a.1.clone()).collect();
    assert_eq!(order, ["http://mempool.startos:8080/api/v1/prices", "https://mempool.space/api/v1/prices", "https://api.coinbase.com/v2/prices/BTC-USD/spot"]);
    // Once an hour, however often the scheduler looks.
    for _ in 0..5 {
        pass(ts).await;
    }
    assert_eq!(net.0.lock().unwrap().asked.len(), 3);
    net.answer("https://mempool.space/", 200, r#"{"time":1,"USD":90000,"EUR":1}"#);
    ts.advance(HOUR);
    pass(ts).await;
    assert_eq!(price().await["source"], "mempool.space");
    started.push((ts.state.today(), "90000.00"));
    net.answer("http://mempool.startos:8080/", 200, r#"{"USD":100000}"#);
    ts.advance(HOUR);
    pass(ts).await;
    let nw = ts.get("/api/v1/households/home/net-worth", b(&w.owner)).await.json;
    assert_eq!((&nw["btc_price"]["source"], &nw["bitcoin_usd"]), (&json!("your mempool"), &json!("50000.00")), "{nw}");
    // Each day keeps its last price, for net worth over time, whatever time of day this runs at.
    let days: std::collections::BTreeMap<String, &str> = started.into_iter().chain([(ts.state.today(), "100000.00")]).collect();
    let kept = ts.sql(|c| c.prepare("SELECT day, usd FROM btc_price_days ORDER BY day").unwrap().query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).unwrap().collect::<Result<Vec<_>, _>>().unwrap());
    assert_eq!(kept, days.into_iter().map(|(d, u)| (d, u.to_string())).collect::<Vec<_>>());
    // Nonsense is passed over, and when nobody answers the last price stays, with its time.
    let was = price().await;
    for bad in [r#"{"USD":0}"#, r#"{"USD":-5}"#, r#"{"USD":"x"}"#, "{", "[]"] {
        for at in ["http://mempool.startos:8080/", "https://mempool.space/", "https://api.coinbase.com/"] {
            net.answer(at, 200, bad);
        }
        ts.advance(HOUR);
        pass(ts).await;
        assert_eq!(price().await, was, "{bad}");
    }
    let (w, net) = start(Prices { off: true, ..own() });
    w.ts.create(b(&w.owner), "home", "btc-wallets", json!({"name": "Cold", "sats": 1})).await;
    pass(&w.ts).await;
    assert_eq!(net.0.lock().unwrap().asked.len(), 0, "turned off");
}

/// [B14] The real network side: a local address is refused, however it is written, unless it is the
/// admin's own service and on the allowlist.
#[tokio::test(flavor = "multi_thread")]
async fn TestInvOutboundOnlyWhereAllowed() {
    let trap = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    trap.set_nonblocking(true).unwrap();
    let port = trap.local_addr().unwrap().port();
    let w = world_with(fiatlife::app_with(Arc::new(fiatlife::net::Real), Default::default()));
    let (ts, o) = (&w.ts, &w.owner);
    for host in ["127.0.0.1", "localhost", "[::ffff:127.0.0.1]", "2130706433", "0x7f.1", "0.0.0.0"] {
        let r = ts.post(&format!("{SF}/connect"), b(o), &json!({"setup_token": token(&format!("https://{host}:{port}/claim/x"))})).await;
        assert_eq!((r.code(), &r.json["error"]), (400, &json!("couldn't connect to SimpleFIN")), "{host}");
        assert!(trap.accept().is_err(), "[B14] connected to {host}");
    }
    // The own mempool: refused until the admin lists it.
    use fiatlife::net::{Ask, Net, Real};
    let ask = || Real.ask(&ts.state, Ask { post: false, url: format!("http://127.0.0.1:{port}/api/v1/prices").parse().unwrap(), auth: None, local: true, timeout: std::time::Duration::from_secs(5) });
    assert!(ask().await.is_none() && trap.accept().is_err(), "[B14] a local service not on the allowlist");
    ts.state.outbound.allow_host_for_test("127.0.0.1");
    let got = tokio::spawn(ask());
    for _ in 0..100 {
        if let Ok((mut s, _)) = trap.accept() {
            use std::io::{Read, Write};
            s.set_nonblocking(false).unwrap();
            let n = s.read(&mut [0; 4096]).unwrap();
            assert!(n > 0);
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 13\r\nConnection: close\r\n\r\n{\"USD\":86602}").unwrap();
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(got.await.unwrap(), Some((200, b"{\"USD\":86602}".to_vec())), "[B19] an allowed one is reached");
    // Allowing it for the admin's service doesn't open it to an address a person pastes.
    let r = ts.post(&format!("{SF}/connect"), b(o), &json!({"setup_token": token(&format!("https://127.0.0.1:{port}/claim/x"))})).await;
    assert!(r.code() == 400 && trap.accept().is_err(), "[B14]");
}

/// [B5] A connect or a sync whose database step fails part way leaves what was there.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_write_changes_nothing() {
    let x = setup();
    let (ts, o) = (&x.w.ts, &x.w.owner);
    let bank = linked(&x, o, "bank_account", "C:chk", json!({})).await;
    x.net.balances(&[("chk", "10", None, T)]);
    connect(&x, o).await;
    ts.run_jobs().await;
    let snap = || dump(ts, &["jobs", "auth_tokens", "credentials"]);
    let ids = || ts.sql(|c| c.query_row("SELECT group_concat(id) FROM credentials", [], |r| r.get::<_, String>(0)).unwrap());
    let (before, cred) = (snap(), ids());
    let trigger = |what: &str| ts.sql(|c| c.execute_batch(&format!("CREATE TEMP TRIGGER boom BEFORE {what} BEGIN SELECT RAISE(ABORT, 'injected'); END;")).unwrap());
    let clear = || ts.sql(|c| c.execute_batch("DROP TRIGGER boom").unwrap());
    let mut n = 0;
    for at in ["DELETE ON simplefin_accounts", "DELETE ON simplefin_connections", "DELETE ON credentials", "INSERT ON credentials", "INSERT ON simplefin_connections", "INSERT ON jobs"] {
        trigger(at);
        let r = connect(&x, o).await;
        clear();
        assert_eq!((r.code(), &r.json["error"]), (500, &json!("internal error")), "[B5] {at}");
        assert_eq!((snap(), ids()), (before.clone(), cred.clone()), "[B5] a connect that failed at {at} left something");
        n += 1;
    }
    assert_eq!(n, 6, "[B19]");
    x.net.balances(&[("chk", "11", None, T + 5)]);
    ts.advance(HOUR);
    trigger("INSERT ON simplefin_accounts");
    ts.post(&format!("{SF}/sync"), b(o), &json!({})).await;
    ts.run_jobs().await;
    clear();
    let now = snap();
    for t in ["simplefin_accounts", "bank_accounts", "server_meta"] {
        assert_eq!(now[t], before[t], "[B5] half a sync was saved in {t}");
    }
    assert_eq!(get(&x, o, "bank_account", &bank).await["balance"], "10.00");
}
