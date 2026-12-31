//! Paychecks an agent fills in from a paystub (SCHEMA §2.21): checked, then a person logs them.
#![allow(non_snake_case)]

mod common;
use common::*;

const P: &str = "/api/v1/households/home";
const PDF: &[u8] = b"%PDF-1.4 a made-up paystub";

fn stub() -> Value {
    json!({
        "household": "home", "pay_date": "2026-05-01", "gross_pay": "2400.00", "net_pay": "1650.45",
        "earnings": [{"label": "Regular", "amount": "2000.00", "hours": 80}, {"label": "Overtime", "amount": 400, "hours": 8}],
        "taxes": [{"label": "Federal income tax", "amount": "250.10"}, {"label": "Social Security", "amount": "148.80"}, {"label": "Medicare", "amount": "34.80"}],
        "pre_tax_deductions": [{"label": "401(k)", "amount": "240.00"}, {"label": "Health insurance", "amount": 60.85}],
        "post_tax_deductions": [{"label": "Roth 401(k)", "amount": "15"}],
        "employer_contributions": [{"label": "401(k) match", "amount": "120"}],
        "notes": "Period April 12 to 25", "message": "The dental line was hard to read",
    })
}
fn with(k: &str, v: Value) -> Value {
    let mut s = stub();
    s[k] = v;
    s
}
/// The JSON after the tool's notice line.
fn answer(t: &str) -> Value {
    serde_json::from_str(t.split_once('\n').unwrap().1).unwrap()
}
async fn attach(ts: &homebrew_server::testkit::TestServer, who: Cred<'_>, draft: &str, bytes: &[u8]) -> homebrew_server::testkit::Resp {
    ts.send_bytes("POST", &format!("{P}/paycheck-drafts/{draft}/paystub?name=May%201.pdf"), who, Some(bytes), Some("application/pdf")).await
}

#[tokio::test]
async fn an_agent_fills_in_every_field_and_a_person_logs_it() {
    let w = world();
    let ts = &w.ts;
    let (_, key) = ts.mint(&w.owner, "mcp", &["read", "draft"], &["*"], &["private", "household"]);
    let (err, t) = mcp(ts, &key, "submit_paycheck", stub()).await;
    assert!(err && t.contains("no pay setup"), "{t}");
    let settings = id(&ts.create(b(&w.owner), "home", "paycheck-settings", json!({"name": "Job", "visibility": "private"})).await);

    let (err, t) = mcp(ts, &key, "submit_paycheck", stub()).await;
    assert!(!err, "{t}");
    let a = answer(&t);
    assert_eq!((&a["already_logged"], &a["already_waiting"]), (&json!([]), &json!([])));
    let draft = a["draft_id"].as_str().unwrap().to_string();
    assert_eq!(attach(ts, Cred::Bearer(&key), &draft, PDF).await.code(), 200);
    assert_eq!(ts.count("SELECT count(*) FROM paychecks"), 0, "nothing is logged until a person does it");

    // A correction keeps the paystub. Another for the same day says one is waiting.
    let (err, t) = mcp(ts, &key, "submit_paycheck", with("draft_id", json!(draft))).await;
    assert!(!err, "{t}");
    assert_eq!(answer(&t)["draft_id"], json!(draft));
    let (_, t) = mcp(ts, &key, "submit_paycheck", stub()).await;
    assert_eq!(answer(&t)["already_waiting"], json!([draft]));

    // Days later the upload has lapsed, but the draft still holds its paystub.
    ts.advance(5 * 86_400);
    ts.sql(|c| c.execute("DELETE FROM file_uploads", []).unwrap());
    let list = ts.get(&format!("{P}/drafts?drafted_by=agent"), b(&w.owner)).await.json["drafts"].clone();
    let d = list.as_array().unwrap().iter().find(|d| d["id"] == json!(draft)).unwrap().clone();
    assert_eq!(d["note"], "The dental line was hard to read");
    let r = ts.get(&format!("{P}/paycheck-drafts/{draft}/paystub"), b(&w.owner)).await;
    assert_eq!((r.code(), &r.body[..]), (200, PDF));
    let r = ts.post(&format!("{P}/drafts/{draft}/done"), b(&w.owner), &json!({})).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    let p = ts.get(&url("home", "paycheck", &id(&r.json)), b(&w.owner)).await.json;
    for (k, v) in [
        ("paycheck_settings_id", json!(settings)), ("pay_date", json!("2026-05-01")), ("total_taxes", json!("433.70")), ("total_pre_tax_deductions", json!("300.85")),
        ("total_post_tax_deductions", json!("15.00")), ("overtime_hours", json!(8.0)), ("notes", json!("Period April 12 to 25")), ("visibility", json!("private")),
    ] {
        assert_eq!(p[k], v, "{k}");
    }
    assert_eq!((p["gross_pay"].clone(), p["net_pay"].clone()), (json!("2400.00"), json!("1650.45")));
    for (k, n) in [("earnings", 2), ("taxes", 3), ("pre_tax_deductions", 2), ("post_tax_deductions", 1), ("employer_contributions", 1)] {
        assert_eq!(p[k].as_array().unwrap().len(), n, "{k}");
        assert!(p[k][0]["id"].is_string() && p[k][0]["amount"].is_number(), "{k}: {}", p[k]);
    }
    assert_eq!((p["files"][0]["status"].clone(), p["files"][0]["name"].clone()), (json!("stored"), json!("May 1.pdf")));
    let f = ts.get(&format!("{}/files/{}", url("home", "paycheck", p["id"].as_str().unwrap()), p["files"][0]["id"].as_str().unwrap()), b(&w.owner)).await;
    assert_eq!(&f.body[..], PDF);
    // Now that day is logged.
    let (_, t) = mcp(ts, &key, "submit_paycheck", stub()).await;
    assert_eq!(answer(&t)["already_logged"][0]["net_pay"], "1650.45");
}

#[tokio::test]
async fn a_bonus_check_is_told_from_a_paycheck() {
    let w = world();
    let ts = &w.ts;
    let (_, key) = ts.mint(&w.owner, "mcp", &["read", "draft"], &["*"], &["private", "household"]);
    ts.create(b(&w.owner), "home", "paycheck-settings", json!({"name": "Job"})).await;
    let check = |label: &str, bonus: Value| {
        json!({"household": "home", "pay_date": "2026-12-18", "gross_pay": "5000", "net_pay": "3900", "earnings": [{"label": label, "amount": "5000"}],
               "taxes": [{"label": "Federal income tax", "amount": "1100"}], "bonus": bonus})
    };
    // Marked, or named by its only line. A plain paycheck is neither.
    for (label, mark, is) in [("Award", json!(true), true), ("Annual Bonus", Value::Null, true), ("Regular", json!(false), false)] {
        let (err, t) = mcp(ts, &key, "submit_paycheck", check(label, mark)).await;
        assert!(!err, "{t}");
        let r = ts.post(&format!("{P}/drafts/{}/done", answer(&t)["draft_id"].as_str().unwrap()), b(&w.owner), &json!({})).await;
        assert_eq!((r.code(), &r.json["bonus"]), (200, &json!(is)), "{label}: {}", r.json);
    }
    let (_, t) = mcp(ts, &key, "submit_paycheck", check("Regular", Value::Null)).await;
    let mut logged: Vec<bool> = answer(&t)["already_logged"].as_array().unwrap().iter().map(|l| l["bonus"].as_bool().unwrap()).collect();
    logged.sort();
    assert_eq!(logged, [false, true, true]);
    let (err, t) = mcp(ts, &key, "submit_paycheck", check("Regular", json!("yes"))).await;
    assert!(err && t.contains("bonus"), "{t}");
}

#[tokio::test]
async fn figures_that_dont_add_up_are_refused() {
    let w = world();
    let ts = &w.ts;
    let (_, key) = ts.mint(&w.owner, "mcp", &["read", "draft"], &["*"], &["private", "household"]);
    ts.create(b(&w.owner), "home", "paycheck-settings", json!({"name": "Job"})).await;
    for (k, v, says) in [
        ("net_pay", json!("1650.46"), "comes to 1650.45"),
        ("gross_pay", json!("2400.01"), "come to 2400.00"),
        ("earnings", json!([]), "earnings"),
        ("pay_date", json!("2026-02-30"), "pay_date"),
        ("taxes", json!([{"label": "Federal income tax", "amount": "250.105"}]), "taxes[0].amount"),
        ("taxes", json!([{"label": " ", "amount": "1"}]), "taxes[0].label"),
        ("taxes", json!([{"label": "x", "amount": "1", "hours": 1}]), "taxes[0].hours"),
        ("earnings", json!([{"label": "Regular", "amount": "2400", "hours": -1}]), "earnings[0].hours"),
        ("ytd_gross", json!("1"), "ytd_gross"),
    ] {
        let (err, t) = mcp(ts, &key, "submit_paycheck", with(k, v)).await;
        assert!(err && t.contains(says), "{k}: {t}");
    }
    assert_eq!(ts.count("SELECT count(*) FROM drafts"), 0);
}

#[tokio::test]
async fn TestInvPaystubsStayWithTheirDraft() {
    let w = world();
    let ts = &w.ts;
    let (_, key) = ts.mint(&w.owner, "mcp", &["read", "draft"], &["*"], &["private", "household"]);
    let (_, other) = ts.mint(&w.owner, "mcp", &["read", "draft"], &["*"], &["private", "household"]);
    let settings = id(&ts.create(b(&w.owner), "home", "paycheck-settings", json!({"name": "Job", "visibility": "household"})).await);
    let theirs = id(&ts.create(b(&w.member), "home", "paycheck-settings", json!({"name": "Theirs", "visibility": "household"})).await);
    let (_, t) = mcp(ts, &key, "submit_paycheck", stub()).await;
    let draft = answer(&t)["draft_id"].as_str().unwrap().to_string();
    assert_eq!(attach(ts, Cred::Bearer(&key), &draft, b"#!/bin/sh").await.code(), 400, "only a paystub's kinds of file");
    assert_eq!(attach(ts, Cred::Bearer(&key), &draft, PDF).await.code(), 200);

    // Another key and another person see nothing, exactly as if the draft weren't there.
    let path = |i: &str| format!("{P}/paycheck-drafts/{i}/paystub");
    let missing = "01900000-0000-7000-8000-000000000000";
    for who in [Cred::Bearer(&other), b(&w.member)] {
        let (hidden, none) = (ts.get(&path(&draft), who).await, ts.get(&path(missing), who).await);
        assert_eq!((hidden.code(), &hidden.body), (404, &none.body));
        let (hidden, none) = (attach(ts, who, &draft, PDF).await, attach(ts, who, missing, PDF).await);
        assert_eq!((hidden.code(), &hidden.body), (404, &none.body));
    }
    // A key can't log it, put its file on a record, or upload any other.
    assert_eq!(ts.post(&format!("{P}/drafts/{draft}/done"), Cred::Bearer(&key), &json!({})).await.code(), 403);
    assert_eq!(ts.send_bytes("POST", &format!("{P}/files"), Cred::Bearer(&key), Some(PDF), Some("application/pdf")).await.code(), 403);
    // Knowing its hash opens it to nobody else.
    let sha = homebrew_server::util::sha256_hex(PDF);
    let check = |s: &str| json!({"paycheck_settings_id": s, "pay_date": "2026-05-01", "gross_pay": "1", "net_pay": "1", "files": [{"role": "paystub", "sha256": sha}]});
    assert_eq!(ts.post(&format!("{P}/paychecks"), b(&w.member), &check(&theirs)).await.code(), 400);
    // Discarding the draft lets the file go.
    assert_eq!(ts.delete(&format!("{P}/drafts/{draft}"), b(&w.owner)).await.code(), 204);
    assert_eq!(ts.count("SELECT count(*) FROM draft_paystubs"), 0);
    assert_eq!(ts.post(&format!("{P}/paychecks"), b(&w.owner), &check(&settings)).await.code(), 400);
}

#[tokio::test]
async fn deposits_on_the_paystub_come_to_the_net() {
    let w = world();
    let ts = &w.ts;
    let (_, key) = ts.mint(&w.owner, "mcp", &["read", "draft"], &["*"], &["private", "household"]);
    ts.create(b(&w.owner), "home", "paycheck-settings", json!({"name": "Job"})).await;
    let split = |river: &str| with("deposits", json!([{"label": "River", "amount": river}, {"label": "Checking", "amount": "1150.45"}]));
    let (err, t) = mcp(ts, &key, "submit_paycheck", split("400")).await;
    assert!(err && t.contains("the deposits come to 1550.45"), "{t}");
    let (err, t) = mcp(ts, &key, "submit_paycheck", split("500")).await;
    assert!(!err, "{t}");
    let r = ts.post(&format!("{P}/drafts/{}/done", answer(&t)["draft_id"].as_str().unwrap()), b(&w.owner), &json!({})).await;
    let d = &r.json["deposits"];
    assert_eq!((r.code(), &d[0]["accountName"], &d[0]["amount"], d.as_array().unwrap().len()), (200, &json!("River"), &json!(500.0), 2), "{}", r.json);
    // Without them it is logged as not recorded.
    let (_, t) = mcp(ts, &key, "submit_paycheck", stub()).await;
    let r = ts.post(&format!("{P}/drafts/{}/done", answer(&t)["draft_id"].as_str().unwrap()), b(&w.owner), &json!({})).await;
    assert_eq!((r.code(), &r.json["deposits"]), (200, &json!([])));
}
