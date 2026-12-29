//! [B5] Validate before writing: every write path writes all of it or nothing, including when the
//! database fails after any one of its row writes (INVARIANTS B5).
#![allow(non_snake_case)]

mod common;
use common::*;
use std::collections::HashMap;

/// Tables a request's own transaction never writes: sign-in bookkeeping, done outside it.
const NOT_SNAPSHOT: &[&str] = &["auth_challenges", "auth_tokens", "device_pairings", "trusted_devices", "email_sends", "schema_migrations", "_inject"];

fn tables(ts: &TestServer) -> Vec<String> {
    ts.sql(|c| {
        c.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    })
    .into_iter()
    .filter(|t| !NOT_SNAPSHOT.contains(&t.as_str()))
    .collect()
}

fn snapshot(ts: &TestServer, tables: &[String]) -> String {
    ts.sql(|c| {
        let mut out = vec![];
        for t in tables {
            let mut st = c.prepare(&format!("SELECT * FROM {t} ORDER BY rowid")).unwrap();
            let cols = st.column_count();
            let rows: Vec<String> = st
                .query_map([], |r| Ok((0..cols).map(|k| format!("{:?}", r.get_ref(k).unwrap())).collect::<Vec<_>>().join("|")))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            out.push(format!("{t}:\n{}", rows.join("\n")));
        }
        out.join("\n--\n")
    })
}

/// A trigger on every insert, update and delete of every snapshot table. While armed, each row
/// write counts `n` down, and the write that takes it to zero aborts the statement.
fn install_injection(ts: &TestServer, tables: &[String]) {
    ts.sql(|c| {
        c.execute_batch("CREATE TABLE _inject (armed INTEGER NOT NULL, n INTEGER NOT NULL); INSERT INTO _inject VALUES (0, 0);").unwrap();
        for t in tables {
            for op in ["INSERT", "UPDATE", "DELETE"] {
                c.execute_batch(&format!(
                    "CREATE TRIGGER inj_{t}_{op} AFTER {op} ON {t} WHEN (SELECT armed FROM _inject) = 1 BEGIN
                       UPDATE _inject SET n = n - 1;
                       SELECT RAISE(ABORT, 'injected failure') WHERE (SELECT n FROM _inject) <= 0;
                     END;"
                ))
                .unwrap();
            }
        }
    });
}

fn arm(ts: &TestServer, n: i64) {
    ts.sql(|c| c.execute("UPDATE _inject SET armed = 1, n = ?1", [n]).unwrap());
}

/// Disarm; returns how many row writes were counted while armed.
fn disarm(ts: &TestServer, from: i64) -> i64 {
    ts.sql(|c| {
        let n: i64 = c.query_row("SELECT n FROM _inject", [], |r| r.get(0)).unwrap();
        c.execute("UPDATE _inject SET armed = 0, n = 0", []).unwrap();
        from - n
    })
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Create(&'static str),
    Edit(&'static str),
    SoftDelete(&'static str),
    Restore(&'static str),
    HardDelete(&'static str),
    Approve(&'static str),
    LinkAdd(&'static str),
    LinkRemove(&'static str),
    Pay,
    Share,
    Upload,
}

struct Req {
    m: &'static str,
    path: String,
    body: Option<Value>,
    bytes: Option<Vec<u8>>,
}

fn edit_fields(t: &str) -> Value {
    match t {
        "bill" => json!({"due_day": 3, "name": "Electric (edited)"}),
        "bill_payment" => json!({"paid_date": "2024-07-01"}),
        "bill_statement" => json!({"note": "read again"}),
        "monthly_budget" => json!({"period_month": "2024-07"}),
        _ => json!({"extra_kept": "edited"}),
    }
}

async fn upload(ts: &TestServer, who: &Person, n: usize) -> String {
    let bytes = format!("receipt {n} {}", homebrew_server::util::new_id()).into_bytes();
    let r = ts.send_bytes("POST", "/api/v1/households/home/files", b(who), Some(&bytes), Some("application/octet-stream")).await;
    assert!(r.code() == 201 || r.code() == 200, "upload: {}", String::from_utf8_lossy(&r.body));
    r.json["sha256"].as_str().unwrap().to_string()
}

/// Make the state an operation needs and return its request. Runs disarmed.
async fn prepare(ts: &TestServer, w: &World, op: Op, n: usize) -> Req {
    clear_one_each(ts);
    let made = make_all(ts, b(&w.owner), "home", "household", n).await;
    let parents: HashMap<&'static str, String> = made.iter().cloned().collect();
    let one = |t: &str| format!("/api/v1/households/home/{}/{}", plural(t), parents[t]);
    let version = |t: &str| {
        let tbl = fiatlife::app().record(t).unwrap().table;
        ts.count(&format!("SELECT version FROM {tbl} WHERE id = '{}'", parents[t]))
    };
    let sha = upload(ts, &w.owner, n).await;
    let files = |t: &str| match fiatlife::files::roles(t) {
        [] => json!([]),
        roles => json!([{"role": roles[0], "sha256": sha, "name": "file.pdf"}]),
    };
    // Room for a second one-per-person record.
    if let Op::Create(t) | Op::Approve(t) = op {
        if ONE_EACH.contains(&t) {
            clear_one_each(ts);
        }
    }
    match op {
        Op::Create(t) => {
            let mut body = body_for(t, &parents, n + 1000);
            body["files"] = files(t);
            body["extra_kept"] = json!("unknown field");
            if !CHILDREN.contains(&t) {
                body["visibility"] = json!("household");
                body["links"] = json!([{"ref": format!("fiatlife:goal:{}", parents["goal"])}]);
            }
            Req { m: "POST", path: format!("/api/v1/households/home/{}", plural(t)), body: Some(body), bytes: None }
        }
        Op::Edit(t) => {
            let mut body = edit_fields(t);
            body["expected_version"] = json!(version(t));
            body["files"] = files(t);
            if !CHILDREN.contains(&t) {
                let other = if t == "goal" { "btc_wallet" } else { "goal" };
                body["links"] = json!([{"ref": format!("fiatlife:{other}:{}", parents[other])}]);
            }
            Req { m: "PATCH", path: one(t), body: Some(body), bytes: None }
        }
        Op::SoftDelete(t) => Req { m: "DELETE", path: one(t), body: None, bytes: None },
        Op::Restore(t) => {
            let r = ts.delete(&one(t), b(&w.owner)).await;
            assert_eq!(r.code(), 204, "prepare restore {t}");
            Req { m: "POST", path: format!("{}/restore", one(t)), body: Some(json!({})), bytes: None }
        }
        Op::HardDelete(t) => Req { m: "DELETE", path: format!("{}?hard=true", one(t)), body: None, bytes: None },
        Op::Approve(t) => {
            let r = ts.post("/api/v1/households/home/drafts", b(&w.owner), &json!({"record_type": t, "content": body_for(t, &parents, n + 2000)})).await;
            assert_eq!(r.code(), 201, "prepare draft {t}: {}", String::from_utf8_lossy(&r.body));
            Req { m: "POST", path: format!("/api/v1/households/home/drafts/{}/done", id(&r.json)), body: Some(json!({})), bytes: None }
        }
        Op::LinkAdd(t) => {
            let (other, rel) = link_target(t);
            Req { m: "POST", path: format!("{}/links", one(t)), body: Some(json!({"ref": format!("fiatlife:{other}:{}", parents[other]), "relation": rel})), bytes: None }
        }
        Op::LinkRemove(t) => {
            let (other, rel) = link_target(t);
            let r = ts.post(&format!("{}/links", one(t)), b(&w.owner), &json!({"ref": format!("fiatlife:{other}:{}", parents[other]), "relation": rel})).await;
            assert!(r.code() < 300, "prepare link {t}: {}", String::from_utf8_lossy(&r.body));
            Req { m: "DELETE", path: format!("{}/links?ref=fiatlife:{other}:{}&relation={rel}", one(t), parents[other]), body: None, bytes: None }
        }
        Op::Pay => Req {
            m: "POST",
            path: format!("{}/pay", one("bill")),
            body: Some(json!({"paid_date": "2024-05-02", "amount": "120.50", "expected_version": version("bill")})),
            bytes: None,
        },
        Op::Share => Req {
            m: "POST",
            path: "/api/v1/households/home/share".into(),
            body: Some(json!({"visibility": "private", "ids": [parents["goal"], parents["cash_holding"], parents["paycheck_settings"]]})),
            bytes: None,
        },
        Op::Upload => Req {
            m: "POST",
            path: "/api/v1/households/home/files".into(),
            body: None,
            bytes: Some(format!("new file {n} {}", homebrew_server::util::new_id()).into_bytes()),
        },
    }
}

async fn send(ts: &TestServer, w: &World, r: &Req) -> Resp {
    match &r.bytes {
        Some(bytes) => ts.send_bytes(r.m, &r.path, b(&w.owner), Some(bytes), Some("application/octet-stream")).await,
        None => ts.send(r.m, &r.path, b(&w.owner), r.body.as_ref()).await,
    }
}

/// What a type's link points at in the test.
fn link_target(t: &str) -> (&'static str, &'static str) {
    (if t == "goal" { "btc_wallet" } else { "goal" }, "related")
}

fn ops() -> Vec<Op> {
    let mut v = vec![];
    for (t, _) in TYPES {
        v.extend([Op::Create(t), Op::Edit(t), Op::SoftDelete(t), Op::Restore(t), Op::HardDelete(t), Op::Approve(t), Op::LinkAdd(t), Op::LinkRemove(t)]);
    }
    v.extend([Op::Pay, Op::Share, Op::Upload]);
    v
}

/// Write routes that touch no FiatLife record, each with the crate suite that guards it.
const NOT_RECORD_WRITES: &[(&str, &str)] = &[
    ("/api/v1/households/{slug}/drafts", "a draft is not a record until approved; crate drafts suite"),
    ("/api/v1/households/{slug}/drafts/{id}", "same"),
    ("/api/v1/households/{slug}/import/export-zip", "an import fails at each of its writes in turn in TestImportFailureLeavesNothing (import_safety)"),
    ("/api/v1/households/{slug}/simplefin", "no record; removed in one transaction"),
    ("/api/v1/households/{slug}/simplefin/connect", "no record; a_failed_write_changes_nothing (integrations) fails it at each of its writes"),
    ("/api/v1/households/{slug}/simplefin/sync", "only queues a job; the same test fails the job"),
];

/// Every write route that can change a FiatLife record is one of the paths above.
#[tokio::test]
async fn TestInvFailureInjectionCoversEveryWritePath() {
    let w = world();
    let mut covered = 0;
    let mut missing = vec![];
    let all = ops();
    for e in &w.ts.routes {
        if e.method == "GET" || !e.path.starts_with("/api/v1/households/{slug}/") {
            continue;
        }
        let rest = &e.path["/api/v1/households/{slug}/".len()..];
        let parts: Vec<&str> = rest.split('/').collect();
        let t = TYPES.iter().find(|(_, pl)| *pl == parts[0]).map(|(t, _)| *t);
        let hit = match (e.method.as_str(), t, &parts[1..]) {
            ("POST", Some(t), []) => all.iter().any(|o| matches!(o, Op::Create(x) if *x == t)),
            ("PATCH", Some(t), ["{id}"]) => all.iter().any(|o| matches!(o, Op::Edit(x) if *x == t)),
            ("DELETE", Some(t), ["{id}"]) => all.iter().any(|o| matches!(o, Op::SoftDelete(x) if *x == t)) && all.iter().any(|o| matches!(o, Op::HardDelete(x) if *x == t)),
            ("POST", Some(t), ["{id}", "restore"]) => all.iter().any(|o| matches!(o, Op::Restore(x) if *x == t)),
            ("POST", Some(t), ["{id}", "links"]) => all.iter().any(|o| matches!(o, Op::LinkAdd(x) if *x == t)),
            ("DELETE", Some(t), ["{id}", "links"]) => all.iter().any(|o| matches!(o, Op::LinkRemove(x) if *x == t)),
            ("POST", None, ["{id}", "done"]) if parts[0] == "drafts" => TYPES.iter().all(|(t, _)| all.iter().any(|o| matches!(o, Op::Approve(x) if x == t))),
            ("POST", Some("bill"), ["{id}", "pay"]) => all.iter().any(|o| matches!(o, Op::Pay)),
            // Failed at each of its writes in a_failed_link_or_reading_changes_nothing (nomoxcel).
            ("PUT", Some("btc_wallet"), ["{id}", "nomoxcel"]) => true,
            ("POST", None, []) if parts[0] == "share" => all.iter().any(|o| matches!(o, Op::Share)),
            ("POST", None, []) if parts[0] == "files" => all.iter().any(|o| matches!(o, Op::Upload)),
            _ => false,
        };
        if hit {
            covered += 1;
        } else if t.is_some() || !NOT_RECORD_WRITES.iter().any(|(p, _)| *p == e.path) && ["drafts", "files", "share", "import", "simplefin"].contains(&parts[0]) {
            missing.push(format!("{} {}", e.method, e.path));
        }
    }
    assert!(missing.is_empty(), "[B5] write routes the failure injection doesn't drive: {missing:?}");
    assert!(covered >= 12 * 6 + 4, "[B19] only {covered} write routes are driven");
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvFailedWriteLeavesNothing() {
    let w = world();
    let ts = &w.ts;
    let tabs = tables(ts);
    install_injection(ts, &tabs);
    let mut injected = 0;
    let mut n = 0;
    for op in ops() {
        // Probe: how many row writes does this path make?
        n += 1;
        let req = prepare(ts, &w, op, n).await;
        arm(ts, i64::MAX / 2);
        let ok = send(ts, &w, &req).await;
        let k_max = disarm(ts, i64::MAX / 2);
        assert!(ok.code() < 300, "[B5] {op:?} failed without injection: {} {}", ok.code(), String::from_utf8_lossy(&ok.body));
        assert!(k_max >= 1, "[B19] {op:?} made no row writes");
        // Fail after each one in turn.
        for k in 1..=k_max {
            n += 1;
            let req = prepare(ts, &w, op, n).await;
            let before = snapshot(ts, &tabs);
            arm(ts, k);
            let r = send(ts, &w, &req).await;
            disarm(ts, k);
            assert!(r.code() >= 400, "[B5] {op:?} succeeded ({}) although row write {k} of {k_max} failed", r.code());
            let text = String::from_utf8_lossy(&r.body);
            assert!(!text.contains("injected") && !text.contains("SQL"), "[B5] {op:?} leaked the database error: {text}");
            assert_eq!(snapshot(ts, &tabs), before, "[B5] {op:?}: failing row write {k} of {k_max} left a partial write");
            injected += 1;
        }
    }
    // Floor (B19): every path, every write.
    assert!(injected >= 12 * 6 * 3, "[B19] only {injected} failures were injected");
    println!("[B5] {injected} failures injected over {} write paths", ops().len());
}
