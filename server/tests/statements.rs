//! A bill's statements (SCHEMA §2.22): an agent drafts one, a person adds it, and the bill follows it.
#![allow(non_snake_case)]

mod common;
use common::bridge::{token, Bridge};
use common::*;
use fiatlife::rules::shift_days;

const P: &str = "/api/v1/households/home";
const PDF: &[u8] = b"%PDF-1.4 a made-up electric bill";

fn answer(t: &str) -> Value {
    serde_json::from_str(t.split_once('\n').unwrap().1).unwrap()
}
fn day(ts: &TestServer, n: i64) -> String {
    shift_days(&ts.state.today(), n).unwrap()
}
fn key(w: &World) -> String {
    w.ts.mint(&w.owner, "mcp", &["read", "draft"], &["*"], &["private", "household"]).1
}
fn days(ts: &TestServer, n: u64) {
    ts.advance(n * 86_400);
    // Still signed in, a month on.
    let now = ts.state.now();
    ts.sql(|c| c.execute("UPDATE auth_tokens SET expires_utc = '2999-01-01T00:00:00Z', last_used_utc = ?1", [&now]).unwrap());
}
/// An electric bill usually due `due` days from now.
async fn electric(w: &World, due: i64) -> String {
    let d: i64 = day(&w.ts, due)[8..].parse().unwrap();
    id(&w.ts.create(b(&w.owner), "home", "bills", json!({"name": "Electric", "biller_name": "Duke Energy", "amount": "120", "subcategory": "ELECTRIC", "due_day": d})).await)
}
async fn get(w: &World, bill: &str) -> Value {
    w.ts.get(&url("home", "bill", bill), b(&w.owner)).await.json
}
async fn state(w: &World, bill: &str) -> (String, String, bool) {
    let v = get(w, bill).await;
    (v["amount"].as_str().unwrap().into(), v["next_due_date"].as_str().unwrap().into(), v["is_paid"].as_bool().unwrap())
}
async fn add(w: &World, bill: &str, due: &str, amount: &str) -> Resp {
    w.ts.post(&format!("{P}/bill-statements"), b(&w.owner), &json!({"bill_id": bill, "due_date": due, "amount": amount})).await
}
async fn pay(w: &World, bill: &str, date: &str, amount: &str) {
    let version = get(w, bill).await["version"].clone();
    let r = w.ts.post(&format!("{P}/bills/{bill}/pay"), b(&w.owner), &json!({"paid_date": date, "amount": amount, "expected_version": version})).await;
    assert_eq!(r.code(), 200, "{}", r.json);
}

#[tokio::test]
async fn an_agent_enters_a_bill_and_a_person_adds_it() {
    let w = world();
    let ts = &w.ts;
    let key = key(&w);
    let bill = electric(&w, 12).await;
    let due = day(ts, 14);
    let send = json!({"household": "home", "bill_id": bill, "amount": 142.18, "due_date": due, "period_start": day(ts, -40), "period_end": day(ts, -10), "message": "The period was faint"});
    let (err, t) = mcp(ts, &key, "submit_bill_statement", send.clone()).await;
    assert!(!err, "{t}");
    let a = answer(&t);
    assert_eq!((&a["already_added"], &a["already_waiting"]), (&json!([]), &json!([])));
    let draft = a["draft_id"].as_str().unwrap().to_string();
    let r = ts.send_bytes("POST", a["attach_statement"]["path"].as_str().unwrap(), Cred::Bearer(&key), Some(PDF), Some("application/pdf")).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!(state(&w, &bill).await.0, "120", "nothing changes until a person adds it");

    // A correction keeps the file, and a second one hears that the first is waiting.
    let mut fixed = send.clone();
    fixed["draft_id"] = json!(draft);
    fixed["amount"] = json!("142.81");
    assert!(!mcp(ts, &key, "submit_bill_statement", fixed).await.0);
    assert_eq!(answer(&mcp(ts, &key, "submit_bill_statement", send.clone()).await.1)["already_waiting"], json!([draft]));

    assert_eq!(ts.post(&format!("{P}/drafts/{draft}/done"), Cred::Bearer(&key), &json!({})).await.code(), 403, "a key can't add it");
    let r = ts.post(&format!("{P}/drafts/{draft}/done"), b(&w.owner), &json!({})).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!((&r.json["amount"], &r.json["due_date"], &r.json["files"][0]["name"]), (&json!("142.81"), &json!(due), &json!("statement.pdf")));
    let file = ts.get(&format!("{}/files/{}", url("home", "bill_statement", &id(&r.json)), id(&r.json["files"][0])), b(&w.owner)).await;
    assert_eq!(&file.body[..], PDF);
    assert_eq!(state(&w, &bill).await, ("142.81".into(), due.clone(), false), "the bill is for that amount on that day");
    let l = ts.get(&format!("{P}/bills/due"), b(&w.owner)).await.json;
    assert_eq!((&l["due"][0]["amount"], &l["due"][0]["next_due_date"]), (&json!("142.81"), &json!(due)));
    assert_eq!(answer(&mcp(ts, &key, "submit_bill_statement", send).await.1)["already_added"][0]["amount"], "142.81");
    assert_eq!(add(&w, &bill, &due, "1").await.code(), 400, "one statement for each date");
}

#[tokio::test]
async fn a_bill_the_agent_cant_find_waits_for_the_person() {
    let w = world();
    let ts = &w.ts;
    let key = key(&w);
    let send = |more: Value| {
        let mut v = json!({"household": "home", "amount": "60", "due_date": "2026-05-20"});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        v
    };
    let card = id(&ts.create(b(&w.owner), "home", "credit-accounts", json!({"name": "Visa", "visibility": "household"})).await);
    let of_card = id(&ts.create(b(&w.owner), "home", "bills", json!({"name": "Visa", "amount": "1", "subcategory": "CREDIT_CARD", "credit_account_id": card})).await);
    let gone = id(&ts.create(b(&w.owner), "home", "bills", json!({"name": "Old gas", "amount": "1", "subcategory": "GAS_HEATING", "is_cancelled": true})).await);
    for (more, says) in [
        (json!({}), "biller"),
        (json!({"bill_id": "01900000-0000-7000-8000-000000000000"}), "bill_id"),
        (json!({"bill_id": of_card}), "bill_id"),
        (json!({"bill_id": gone}), "cancelled"),
        (json!({"biller": "City", "kind": "PLUMBING"}), "kind"),
        (json!({"biller": "City", "amount": "0"}), "amount"),
        (json!({"biller": "City", "amount": "1.005"}), "amount"),
        (json!({"biller": "City", "due_date": "2026-02-30"}), "due_date"),
        (json!({"biller": "City", "period_start": "2026-04-02", "period_end": "2026-04-01"}), "period_end"),
        (json!({"biller": "City", "usage": "900 kWh"}), "usage"),
    ] {
        let (err, t) = mcp(ts, &key, "submit_bill_statement", send(more.clone())).await;
        assert!(err && t.contains(says), "{more}: {t}");
    }
    let (err, t) = mcp(ts, &key, "submit_bill_statement", send(json!({"biller": "City Water", "kind": "WATER_SEWER"}))).await;
    assert!(!err, "{t}");
    let draft = answer(&t)["draft_id"].as_str().unwrap().to_string();
    let list = ts.get(&format!("{P}/drafts"), b(&w.owner)).await.json["drafts"].clone();
    assert_eq!((&list[0]["content"]["biller"], &list[0]["content"]["kind"]), (&json!("City Water"), &json!("WATER_SEWER")));
    assert_eq!(ts.post(&format!("{P}/drafts/{draft}/done"), b(&w.owner), &json!({})).await.code(), 400, "it needs a bill first");
}

#[tokio::test]
async fn the_bill_follows_its_newest_statement_until_it_is_paid() {
    let w = world();
    let ts = &w.ts;
    let bill = electric(&w, 12).await;
    let (first, late) = (day(ts, 21), day(ts, 51));
    assert_eq!(add(&w, &bill, &first, "142.81").await.code(), 201);

    // Paid the day it arrives, by hand: the next date shows, about a month on.
    pay(&w, &bill, &day(ts, 0), "142.81").await;
    let (_, next, paid) = state(&w, &bill).await;
    assert!(paid && next > day(ts, 45), "{next}");
    // It stays that way when the week that counts as paid is over.
    days(ts, 20);
    assert_eq!(state(&w, &bill).await.1, next);

    // The next statement moves it a little, and the one before stays as history.
    assert_eq!(add(&w, &bill, &late, "98.10").await.code(), 201);
    assert_eq!(state(&w, &bill).await, ("98.10".into(), late.clone(), false));
    assert_eq!(add(&w, &bill, &shift_days(&first, -30).unwrap(), "77").await.code(), 201);
    assert_eq!(state(&w, &bill).await, ("98.10".into(), late.clone(), false), "an old one changes nothing");

    // Left unpaid, it stays due on its own date.
    days(ts, 40);
    ts.run_jobs().await;
    assert_eq!(state(&w, &bill).await.1, late);

    // Correcting the newest corrects the bill.
    let l = ts.get(&format!("{P}/bill-statements?bill_id={bill}"), b(&w.owner)).await.json["bill_statements"].clone();
    assert_eq!(l.as_array().unwrap().len(), 3);
    let fixed = shift_days(&late, 2).unwrap();
    let r = ts.patch(&url("home", "bill_statement", &id(&l[0])), b(&w.owner), &json!({"due_date": fixed, "amount": "89.10", "expected_version": l[0]["version"]})).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!(state(&w, &bill).await, ("89.10".into(), fixed, false));
    assert_eq!(ts.sql(|c| fiatlife::check::due_dates(&ts.state, c).unwrap()), Vec::<String>::new());
}

#[tokio::test]
async fn a_statement_entered_after_it_was_paid_is_paid() {
    let w = world();
    let bill = electric(&w, 12).await;
    pay(&w, &bill, &day(&w.ts, 0), "131.07").await;
    assert_eq!(add(&w, &bill, &day(&w.ts, 14), "131.07").await.code(), 201);
    let (amount, next, paid) = state(&w, &bill).await;
    assert!(paid && amount == "131.07" && next > day(&w.ts, 40), "{amount} {next}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_charge_for_a_statement_marks_it_paid() {
    let net = Bridge::new();
    net.claims();
    let w = world_with(fiatlife::app_with(net.clone(), Default::default()));
    let ts = &w.ts;
    let o = &w.owner;
    ts.create(b(o), "home", "bank-accounts", json!({"name": "Checking", "simplefin_account_key": "C:chk", "visibility": "household"})).await;
    let charge = |i: &str, amount: &str| {
        let now = ts.state.clock.now().unix_timestamp();
        vec![("chk", now - now % 86_400, vec![json!({"id": i, "posted": now - now % 86_400, "amount": amount, "description": "DUKE-ENERGY WEB PYMT"})])]
    };
    let bill = electric(&w, 2).await;
    let first = day(ts, 0);
    assert_eq!(add(&w, &bill, &first, "142.81").await.code(), 201);
    net.transactions(&charge("1", "-142.81"));
    assert_eq!(ts.post(&format!("{P}/simplefin/connect"), b(o), &json!({"setup_token": token("https://bridge.example/claim/abc")})).await.code(), 201);
    ts.run_jobs().await;
    let find = || async { ts.get(&format!("{P}/transactions"), b(o)).await.json["transactions"][0].clone() };
    let t = find().await;
    assert_eq!((&t["suggested_bill"]["id"], &t["suggested_bill"]["amount"]), (&json!(bill), &json!("142.81")), "asked once: {t}");
    assert_eq!(ts.post(&format!("{P}/transactions/{}/bill", id(&t)), b(o), &json!({"bill_id": bill})).await.code(), 200);
    assert!(state(&w, &bill).await.2);

    // A winter bill, twice as much. The month after's statement is in before the charge is.
    days(ts, 20);
    let (second, third) = (day(ts, 11), day(ts, 42));
    assert_eq!(add(&w, &bill, &second, "301.44").await.code(), 201);
    assert_eq!(add(&w, &bill, &third, "88.20").await.code(), 201);
    days(ts, 12);
    net.transactions(&charge("2", "-301.44"));
    assert_eq!(ts.post(&format!("{P}/simplefin/sync"), b(o), &json!({})).await.json["queued"], true);
    ts.run_jobs().await;
    let t = find().await;
    assert_eq!((&t["amount"], &t["bill_id"], &t["bill_auto"], &t["old_price"]), (&json!("-301.44"), &json!(bill), &json!(true), &Value::Null), "{t}");
    let (amount, next, _) = state(&w, &bill).await;
    assert_eq!((amount.as_str(), next.as_str()), ("88.20", third.as_str()), "the newest is still to pay");

    // That one is paid three weeks early, which its exact amount says; then the person says the charge was something else: it is due again.
    days(ts, 8);
    net.transactions(&charge("3", "-88.20"));
    ts.post(&format!("{P}/simplefin/sync"), b(o), &json!({})).await;
    ts.run_jobs().await;
    let t = find().await;
    assert_eq!((&t["bill_id"], state(&w, &bill).await.1 > third), (&json!(bill), true), "{t}");
    assert_eq!(ts.post(&format!("{P}/transactions/{}/bill", id(&t)), b(o), &json!({"bill_id": null})).await.code(), 200);
    assert_eq!(state(&w, &bill).await, ("88.20".into(), third, false));
}

#[tokio::test]
async fn TestInvStatementsStayWithTheirDraft() {
    let w = world();
    let ts = &w.ts;
    let (mine, other) = (key(&w), key(&w));
    let bill = electric(&w, 12).await;
    let (_, t) = mcp(ts, &mine, "submit_bill_statement", json!({"household": "home", "bill_id": bill, "amount": "5", "due_date": day(ts, 12)})).await;
    let draft = answer(&t)["draft_id"].as_str().unwrap().to_string();
    let path = |i: &str| format!("{P}/statement-drafts/{i}/file");
    let put = |who, i: String| async move { ts.send_bytes("POST", &format!("{P}/statement-drafts/{i}/file"), who, Some(PDF), Some("application/pdf")).await };
    assert_eq!(put(Cred::Bearer(&mine), draft.clone()).await.code(), 200);
    let missing = "01900000-0000-7000-8000-000000000000";
    for who in [Cred::Bearer(&other), b(&w.member)] {
        let (hidden, none) = (ts.get(&path(&draft), who).await, ts.get(&path(missing), who).await);
        assert_eq!((hidden.code(), &hidden.body), (404, &none.body));
        let (hidden, none) = (put(who, draft.clone()).await, put(who, missing.into()).await);
        assert_eq!((hidden.code(), &hidden.body), (404, &none.body));
    }
    // A paycheck's route doesn't reach it, and knowing its hash opens it to nobody else.
    assert_eq!(ts.get(&format!("{P}/paycheck-drafts/{draft}/paystub"), b(&w.owner)).await.code(), 404);
    let sha = homebrew_server::util::sha256_hex(PDF);
    let body = json!({"bill_id": bill, "due_date": day(ts, 12), "amount": "5", "files": [{"role": "statement", "sha256": sha}]});
    assert_eq!(ts.post(&format!("{P}/bill-statements"), b(&w.member), &body).await.code(), 400);
}
