//! [F10] `check` finds any drift, [F12] notices carry no record content and go once, [B13] the
//! daily scan commits only while holding its lease.
#![allow(non_snake_case)]

mod common;
use common::*;
use fiatlife::rules::shift_days;

const DAY: u64 = 86_400;

async fn scan(ts: &TestServer) {
    homebrew_server::jobs::scheduler_once(&ts.state).await.unwrap();
    ts.run_jobs().await;
}

fn check_lines(ts: &TestServer) -> (Vec<String>, bool) {
    homebrew_server::backup::check(&ts.state)
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvCheckFindsNoDrift() {
    let w = world();
    let ts = &w.ts;
    let made = make_all(ts, b(&w.owner), "home", "household", 1).await;
    assert!(check_lines(ts).1, "[F10] {:?}", check_lines(ts).0);
    let i = of(&made, "bill");
    for bad in ["'2099-01-01'", "NULL"] {
        ts.sql(|c| c.execute(&format!("UPDATE bills SET next_due_date = {bad} WHERE id = ?1"), [&i]).unwrap());
        let (lines, ok) = check_lines(ts);
        assert!(!ok && lines.iter().any(|l| l.contains(&i)), "[F10] check missed {bad}: {lines:?}");
    }
    // The daily scan repairs it.
    scan(ts).await;
    assert!(check_lines(ts).1, "[F10] {:?}", check_lines(ts).0);
    // A private joint record is reported too (F15).
    let g = of(&made, "goal");
    ts.sql(|c| c.execute("UPDATE goals SET joint = 1, visibility = 'private' WHERE id = ?1", [&g]).unwrap());
    let (lines, ok) = check_lines(ts);
    assert!(!ok && lines.iter().any(|l| l.contains(&g)), "[F15] {lines:?}");
}

fn add_channel(ts: &TestServer, p: &Person, addr: &str) {
    let now = ts.state.now();
    let cfg = json!({"address": addr});
    let id = homebrew_server::util::new_id();
    let blob = ts.state.secrets.seal(&homebrew_server::secrets::channel_ad(&id, &p.id, "email"), cfg.to_string().as_bytes()).unwrap();
    ts.sql(|c| {
        c.execute(
            "INSERT INTO notification_channels (id, user_id, kind, label, config_encrypted, events_json, created_utc, verified_utc) VALUES (?1, ?2, 'email', 'mail', ?3, ?4, ?5, ?5)",
            rusqlite::params![id, p.id, blob, json!(["bill_due"]).to_string(), now],
        )
        .unwrap()
    });
}

fn mails(ts: &TestServer) -> Vec<(String, String, String)> {
    ts.mail.lock().unwrap().iter().map(|m| (m.to.clone(), m.subject.clone(), m.body.clone())).collect()
}

/// Dates move at midnight, and the scan runs a little after. In between, `check` must not call a
/// healthy database broken; a wrong date is still found.
#[tokio::test(flavor = "multi_thread")]
async fn check_before_the_days_scan_is_quiet() {
    let w = world();
    let ts = &w.ts;
    let made = make_all(ts, b(&w.owner), "home", "household", 1).await;
    let (i, mut moved) = (of(&made, "bill"), 0);
    let stored = || ts.sql(|c| c.query_row("SELECT next_due_date FROM bills WHERE id = ?1", [&i], |r| r.get::<_, String>(0)).unwrap());
    scan(ts).await;
    // Unpaid, the bill keeps its first due date until the next one comes: under two months.
    for d in 0..65 {
        ts.advance(DAY);
        assert!(check_lines(ts).1, "[F10] day {d}, before the scan: {:?}", check_lines(ts).0);
        let was = stored();
        scan(ts).await;
        assert!(check_lines(ts).1, "[F10] day {d}, after the scan: {:?}", check_lines(ts).0);
        moved += (was != stored()) as i32;
    }
    assert!(moved >= 1, "[B19] no due date ever moved");
    ts.advance(DAY);
    ts.sql(|c| c.execute("UPDATE bills SET next_due_date = '2099-01-01' WHERE id = ?1", [&i]).unwrap());
    assert!(!check_lines(ts).1);
}

/// Bills due in 3 and 10 days, one overdue, one cancelled, all naming what must never leave.
async fn notice_world(w: &World) -> Vec<String> {
    let ts = &w.ts;
    for (p, a) in [(&w.owner, "olive@mail.example"), (&w.member, "max@mail.example"), (&w.reader, "rita@mail.example"), (&w.stranger, "sam@mail.example")] {
        add_channel(ts, p, a);
    }
    let co = ts.create(b(&w.owner), "home", "companies", json!({"name": "SECRETCO", "visibility": "household"})).await;
    let mut out = vec![id(&co)];
    for (days, cancelled) in [(3, false), (10, false), (-4, false), (5, true)] {
        let due = shift_days(&ts.state.today(), days).unwrap();
        let r = ts.create(b(&w.owner), "home", "bills", json!({"name": "SECRETBILL", "amount": "123.45", "subcategory": "OTHER", "is_recurring": false, "renewal_date": due, "is_cancelled": cancelled, "company_id": id(&co), "notes": "SECRETNOTE", "covered_by": "SECRETSON"})).await;
        out.extend([id(&r), due]);
    }
    out
}

async fn choose(ts: &TestServer, p: &Person, days: Value) {
    let r = ts.send("PUT", "/api/v1/households/home/preferences", b(p), Some(&json!({"preferences": {"bill_reminder_days": days}, "expected_version": 0}))).await;
    assert_eq!(r.code(), 200, "{}", r.json);
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvNotificationsCarryNoContent() {
    let w = world();
    let ts = &w.ts;
    let mut secrets = notice_world(&w).await;
    choose(ts, &w.member, json!([7, 1, 0])).await;
    for _ in 0..14 {
        scan(ts).await;
        ts.advance(DAY);
    }
    let sent = mails(ts);
    // Olive and Rita: 3 days before each of the two bills. Max: 7, 1 and 0 days before; the bill
    // already 3 days off has passed 7 when the first scan runs, so that is its first notice.
    let count = |a: &str| sent.iter().filter(|m| m.0 == a).count();
    assert_eq!((count("olive@mail.example"), count("max@mail.example"), count("rita@mail.example"), count("sam@mail.example")), (2, 6, 2, 0), "[F12]");
    secrets.extend(["SECRET".into(), "123.45".into()]);
    for (to, subject, body) in &sent {
        for s in &secrets {
            assert!(!subject.contains(s.as_str()) && !body.contains(s.as_str()), "[F12] a notice to {to} carries {s:?}: {subject} / {body}");
        }
        assert!(body.contains(fiatlife::jobs::BILL_DUE_MESSAGE), "[F12] not the fixed text: {body}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn TestInvDueNoticesSentOnce() {
    let w = world();
    let ts = &w.ts;
    notice_world(&w).await;
    choose(ts, &w.member, json!([])).await;
    let hid = w.home.clone();
    for day in 0..45 {
        for _ in 0..3 {
            scan(ts).await;
        }
        ts.enqueue("bill_due_scan", json!({"household_id": hid, "date": format!("extra-{day}")}));
        ts.run_jobs().await;
        ts.advance(DAY);
    }
    let sent = mails(ts);
    let count = |a: &str| sent.iter().filter(|m| m.0 == a).count();
    assert_eq!((count("olive@mail.example"), count("max@mail.example"), count("rita@mail.example")), (2, 0, 2), "[F12] once per bill and date, and none for someone who chose no days");
    assert_eq!(ts.count("SELECT count(*) FROM due_notices"), 4);
}

/// A server that was off sends one notice for a bill, not one for each day it missed.
#[tokio::test(flavor = "multi_thread")]
async fn a_late_scan_sends_one_notice_a_bill() {
    let w = world();
    let ts = &w.ts;
    notice_world(&w).await;
    choose(ts, &w.member, json!([7, 5, 3])).await;
    scan(ts).await;
    assert_eq!(mails(ts).iter().filter(|m| m.0 == "max@mail.example").count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn TestInvJobsFencedCommit() {
    use homebrew_server::jobs::handler;
    use std::sync::Arc;
    use tokio::sync::Notify;
    let started = Arc::new(Notify::new());
    let go = Arc::new(Notify::new());
    let mut app = app();
    let real = fiatlife::jobs::bill_due_scan_handler();
    let (s2, g2) = (started.clone(), go.clone());
    // The real bill_due_scan, held back until the test lets it go.
    app.jobs = vec![(
        "bill_due_scan",
        handler(move |ctx| {
            let (started, go, real) = (s2.clone(), g2.clone(), real.clone());
            async move {
                started.notify_one();
                go.notified().await;
                real(ctx).await
            }
        }),
    )];
    let w = Arc::new(world_with(app));
    notice_world(&w).await;
    let ts = &w.ts;
    let hid = ts.sql(|c| c.query_row("SELECT id FROM households WHERE slug = 'home'", [], |r| r.get::<_, String>(0)).unwrap());
    ts.enqueue("bill_due_scan", json!({"household_id": hid, "date": "x"}));
    let bg = {
        let w = w.clone();
        tokio::spawn(async move { w.ts.run_jobs().await })
    };
    started.notified().await;
    // The lease runs out and another worker takes the job.
    ts.advance(homebrew_server::jobs::LEASE_SECS as u64 + 1);
    let lease = homebrew_server::clock::fmt_utc(ts.state.clock.now() + time::Duration::seconds(120));
    ts.sql(|c| c.execute("UPDATE jobs SET leased_by = 'worker-b', attempts = attempts + 1, lease_expires_utc = ?1 WHERE kind = 'bill_due_scan'", [&lease]).unwrap());
    let snap = || (ts.count("SELECT count(*) FROM due_notices"), ts.count("SELECT count(*) FROM jobs WHERE kind = 'notify'"), ts.count("SELECT coalesce(sum(change_seq), 0) FROM bills"));
    let before = snap();
    go.notify_one();
    bg.await.unwrap();
    assert_eq!(before, snap(), "[B13] a bill_due_scan that lost its lease still wrote");
    assert_eq!(before.0, 0);
    // Control: holding the lease, the same scan writes its notices.
    let w2 = world();
    notice_world(&w2).await;
    let hid = w2.ts.sql(|c| c.query_row("SELECT id FROM households WHERE slug = 'home'", [], |r| r.get::<_, String>(0)).unwrap());
    w2.ts.enqueue("bill_due_scan", json!({"household_id": hid, "date": "x"}));
    w2.ts.run_jobs().await;
    assert!(w2.ts.count("SELECT count(*) FROM due_notices") >= 3, "[B19] the control scan wrote nothing");
}

/// [B5] A scan that fails part way writes nothing: its due dates, notices and "scanned" mark come
/// together on the next try.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_scan_changes_nothing() {
    let w = world();
    let ts = &w.ts;
    notice_world(&w).await;
    ts.sql(|c| c.execute("UPDATE bills SET next_due_date = '2099-01-01'", []).unwrap());
    let snap = || dump(ts, &["jobs"]);
    let before = snap();
    ts.sql(|c| c.execute_batch("CREATE TEMP TRIGGER boom BEFORE INSERT ON due_notices BEGIN SELECT RAISE(ABORT, 'injected'); END;").unwrap());
    ts.enqueue("bill_due_scan", json!({"household_id": w.home, "date": "x"}));
    ts.run_jobs().await;
    ts.sql(|c| c.execute_batch("DROP TRIGGER boom").unwrap());
    assert_eq!(snap(), before, "[B5] half a scan was saved");
    ts.advance(60);
    ts.run_jobs().await;
    assert!(ts.count("SELECT count(*) FROM due_notices") > 0 && check_lines(ts).1, "[B19]");
}
