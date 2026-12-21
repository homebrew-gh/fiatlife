//! Bills: always shared, whose they are, who covers them, paying them and when they are due
//! (SCHEMA §1.6, §2.2, §3.2, §6.1).
#![allow(non_snake_case)]

mod common;
use common::*;

const BILLS: &str = "/api/v1/households/home/bills";

async fn bill(w: &World, p: &Person, extra: Value) -> Value {
    let mut v = json!({"name": "Phone", "amount": "100", "subcategory": "PHONE", "due_day": 15});
    v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    w.ts.create(b(p), "home", "bills", v).await
}
fn today(w: &World) -> String {
    w.ts.state.today()
}
fn day(w: &World, n: i64) -> String {
    fiatlife::rules::shift_days(&today(w), n).unwrap()
}

#[tokio::test]
async fn TestInvBillsAlwaysShared() {
    let w = &world();
    let ts = &w.ts;
    let err = json!({"error": "validation error: visibility"});
    // Alone in a household, where other records default to private.
    let a = ts.create(b(&w.stranger), "away", "bills", json!({"name": "x", "amount": "1", "subcategory": "OTHER"})).await;
    assert_eq!(a["visibility"], "household", "[F15]");
    let r = ts.post(BILLS, b(&w.owner), &json!({"name": "x", "amount": "1", "subcategory": "OTHER", "visibility": "private"})).await;
    assert_eq!((r.code(), r.json.clone()), (400, err.clone()), "[F15] create");
    let x = bill(w, &w.owner, json!({})).await;
    let u = url("home", "bill", &id(&x));
    let r = ts.patch(&u, b(&w.owner), &json!({"expected_version": 1, "visibility": "private"})).await;
    assert_eq!((r.code(), r.json.clone()), (400, err), "[F15] edit");
    let r = ts.post("/api/v1/households/home/share", b(&w.owner), &json!({"visibility": "private", "ids": [id(&x)]})).await;
    assert_eq!(r.code(), 400, "[F15] bulk share");
    let r = ts.post("/api/v1/households/home/share", b(&w.owner), &json!({"visibility": "private", "types": ["bill"]})).await;
    assert_eq!(r.code(), 400, "[F15] bulk share by type");
    // A draft can't get round it.
    let d = ts.post("/api/v1/households/home/drafts", b(&w.owner), &json!({"record_type": "bill", "content": {"name": "d", "amount": "1", "subcategory": "OTHER", "visibility": "private"}})).await;
    if d.code() == 201 {
        let r = ts.post(&format!("/api/v1/households/home/drafts/{}/done", id(&d.json)), b(&w.owner), &json!({})).await;
        assert!(r.code() >= 400 || r.json["visibility"] == "household", "[F15] draft: {}", r.json);
    }
    let p = ts.create(b(&w.member), "home", "bill-payments", json!({"bill_id": id(&x), "paid_date": "2024-01-01", "amount": "1"})).await;
    assert_eq!(p["visibility"], "household");
    assert_eq!(ts.count("SELECT count(*) FROM bills WHERE visibility <> 'household'") + ts.count("SELECT count(*) FROM bill_payments WHERE visibility <> 'household'"), 0, "[F15]");
}

#[tokio::test]
async fn a_bill_names_a_member_or_nobody() {
    let w = &world();
    let ts = &w.ts;
    let x = bill(w, &w.owner, json!({"person_user_id": w.member.id})).await;
    assert_eq!(x["person_user_id"], json!(w.member.id));
    for who in [&w.stranger.id, &homebrew_server::util::new_id(), &"nope".to_string()] {
        let r = ts.post(BILLS, b(&w.owner), &json!({"name": "x", "amount": "1", "subcategory": "OTHER", "person_user_id": who})).await;
        assert_eq!((r.code(), r.json["error"].clone()), (400, json!("validation error: person_user_id")), "an outsider and a made-up id answer alike");
    }
    let untouched = bill(w, &w.owner, json!({"person_user_id": w.member.id})).await;
    // Leaving the household clears the tag: at once in answers, and in the row by the next scan.
    let u = url("home", "bill", &id(&x));
    ts.sql(|c| c.execute("DELETE FROM household_members WHERE user_id = ?1", [&w.member.id]).unwrap());
    assert_eq!(ts.get(&u, b(&w.owner)).await.json["person_user_id"], Value::Null);
    let r = ts.patch(&u, b(&w.owner), &json!({"expected_version": 1, "name": "still editable"})).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    homebrew_server::jobs::scheduler_once(&ts.state).await.unwrap();
    ts.run_jobs().await;
    assert_eq!(ts.count("SELECT count(*) FROM bills WHERE person_user_id IS NOT NULL"), 0, "the scan left a tag");
    let (items, _, _) = ts.feed_all(b(&w.owner), "home", 500).await;
    assert_eq!(items.iter().rev().find(|x| x["id"] == untouched["id"]).unwrap()["person_user_id"], Value::Null);
}

#[tokio::test]
async fn TestInvCoveredBillsLeaveTotals() {
    let w = &world();
    let ts = &w.ts;
    let due = day(w, 5);
    let one = |v: Value| {
        let mut v = v;
        v["is_recurring"] = json!(false);
        v["renewal_date"] = json!(due);
        v
    };
    bill(w, &w.owner, one(json!({"name": "Mine", "amount": "100", "person_user_id": w.owner.id}))).await;
    bill(w, &w.owner, one(json!({"name": "Son's phone", "amount": "40.10", "person_user_id": w.owner.id, "coverage": "full", "covered_by": "Son"}))).await;
    bill(w, &w.member, one(json!({"name": "Plan", "amount": "90", "coverage": "partial", "covered_amount": "30.05", "person_user_id": w.member.id}))).await;
    bill(w, &w.member, one(json!({"name": "House", "amount": "0.95"}))).await;
    let r = ts.get(&format!("{BILLS}/due"), b(&w.reader)).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    let list = r.json["due"].as_array().unwrap();
    assert_eq!(list.len(), 4, "a covered bill stays in view: {}", r.json);
    let row = |n: &str| list.iter().find(|x| x["name"] == json!(n)).unwrap().clone();
    let s = row("Son's phone");
    assert_eq!((s["amount"].clone(), s["carried_amount"].clone(), s["coverage"].clone(), s["days_until"].clone()), (json!("40.10"), json!("0.00"), json!("full"), json!(5)), "[F15]");
    assert_eq!(row("Plan")["carried_amount"], "59.95");
    assert_eq!(r.json["total"], json!({"count": 4, "amount": "231.05", "carried_amount": "160.90"}), "[F15]");
    let bp = &r.json["by_person"];
    assert_eq!(bp[&w.owner.id], json!({"count": 2, "amount": "140.10", "carried_amount": "100.00"}));
    assert_eq!(bp[&w.member.id], json!({"count": 2, "amount": "90.95", "carried_amount": "60.90"}), "an untagged bill is its owner's");
    assert_eq!((row("House")["person"].clone(), bp["joint"].clone()), (json!(w.member.id), Value::Null));
    // Coverage and its amount go together.
    for v in [json!({"coverage": "partial"}), json!({"coverage": "full", "covered_amount": "5"}), json!({"coverage": "partial", "covered_amount": "-1"}), json!({"coverage": "partial", "covered_amount": "101"})] {
        let mut x = json!({"name": "x", "amount": "100", "subcategory": "OTHER"});
        x.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
        let r = ts.post(BILLS, b(&w.owner), &x).await;
        assert_eq!((r.code(), r.json["error"].clone()), (400, json!("validation error: covered_amount")), "{v}");
    }
}

#[tokio::test]
async fn paying_a_bill() {
    let w = &world();
    let ts = &w.ts;
    let due = day(w, 3);
    let x = bill(w, &w.owner, json!({"renewal_date": due, "due_day": due[8..].parse::<i64>().unwrap()})).await;
    assert_eq!(x["next_due_date"], json!(due));
    let u = url("home", "bill", &id(&x));
    let pay = format!("{u}/pay");
    let t = today(w);
    let body = json!({"paid_date": t, "amount": "99.50", "expected_version": 1});
    assert_eq!(ts.post(&pay, b(&w.reader), &body).await.code(), 403);
    assert_eq!(ts.post(&pay, b(&w.stranger), &body).await.code(), 404);
    let r = ts.post(&pay, b(&w.member), &json!({"paid_date": t, "amount": "99.50", "expected_version": 7})).await;
    assert_eq!(r.code(), 409);
    for bad in [json!({"amount": "1", "expected_version": 1}), json!({"paid_date": t, "expected_version": 1}), json!({"paid_date": t, "amount": "0", "expected_version": 1}), json!({"paid_date": t, "amount": "1"}), json!({"paid_date": t, "amount": "1", "expected_version": 1, "name": "sneaky"})] {
        assert_eq!(ts.post(&pay, b(&w.member), &bad).await.code(), 400, "{bad}");
    }
    assert_eq!(ts.count("SELECT count(*) FROM bill_payments"), 0, "[B5] a refused payment wrote something");
    let r = ts.post(&pay, b(&w.member), &body).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!((r.json["is_paid"].clone(), r.json["last_paid_date"].clone(), r.json["version"].clone()), (json!(true), json!(t), json!(2)));
    let l = ts.get(&format!("/api/v1/households/home/bill-payments?bill_id={}", id(&x)), b(&w.owner)).await;
    let p = &l.json["bill_payments"][0];
    assert_eq!((p["amount"].clone(), p["created_by"].clone(), p["owner_user_id"].clone()), (json!("99.50"), json!(format!("user:{}", w.member.id)), json!(w.owner.id)));
    // An older payment entered late doesn't move the last paid date back.
    let r = ts.post(&pay, b(&w.member), &json!({"paid_date": "2020-01-01", "amount": "1", "expected_version": 2})).await;
    assert_eq!(r.json["last_paid_date"], json!(t));
}

#[tokio::test]
async fn TestInvDueDatesMatchTheRule() {
    let w = &world();
    let ts = &w.ts;
    let next = |i: String| async move { ts.get(&url("home", "bill", &i), b(&w.owner)).await.json["next_due_date"].clone() };
    let check = |when: &str| {
        let c = ts.sql(|c| fiatlife::check::due_dates(&ts.state, c).unwrap());
        assert!(c.is_empty(), "[F10] after {when}: {c:?}");
    };
    let t = today(w);
    // Due yesterday, monthly: shown as overdue until paid.
    let y = day(w, -1);
    let x = bill(w, &w.owner, json!({"due_day": y[8..].parse::<i64>().unwrap(), "initial_purchase_date": day(w, -400)})).await;
    let i = id(&x);
    let first = next(i.clone()).await;
    assert!(first.as_str().unwrap() <= t.as_str(), "[F10] {first}");
    check("a create");
    // A payment moves it on; deleting the payment moves it back; restoring moves it on again.
    let p = ts.create(b(&w.member), "home", "bill-payments", json!({"bill_id": i, "paid_date": t, "amount": "100"})).await;
    let after = next(i.clone()).await;
    assert!(after.as_str().unwrap() > t.as_str(), "[F10] {after}");
    check("a payment");
    let pu = url("home", "bill_payment", &id(&p));
    ts.delete(&pu, b(&w.owner)).await;
    assert_eq!(next(i.clone()).await, first, "[F10] payment deleted");
    ts.post(&format!("{pu}/restore"), b(&w.owner), &json!({})).await;
    assert_eq!(next(i.clone()).await, after, "[F10] payment restored");
    assert_eq!(ts.delete(&format!("{pu}?hard=true"), b(&w.owner)).await.code(), 204);
    assert_eq!(next(i.clone()).await, first, "[F10] payment gone for good");
    check("payment deletes");
    // The feed carries the new date.
    let (items, _, _) = ts.feed_all(b(&w.member), "home", 500).await;
    assert_eq!(items.iter().rev().find(|x| x["id"] == json!(i)).unwrap()["next_due_date"], first);
    // Time passing alone moves dates, through the daily scan.
    let u = url("home", "bill", &i);
    let r = ts.patch(&u, b(&w.owner), &json!({"expected_version": 1, "is_paid": true, "last_paid_date": t})).await;
    assert_eq!(r.code(), 200);
    for d in 0..70 {
        ts.advance(86_400);
        homebrew_server::jobs::scheduler_once(&ts.state).await.unwrap();
        ts.run_jobs().await;
        check(&format!("day {d}"));
    }
    let now: String = ts.sql(|c| c.query_row("SELECT next_due_date FROM bills WHERE id = ?1", [&i], |r| r.get(0)).unwrap());
    assert!(now.as_str() > after.as_str().unwrap(), "[F10] seventy days later: {now}");
    // A bill in another zone uses that zone's day; an unknown zone means the home zone.
    let fresh = ts.person("fresh", false);
    ts.join(&w.home, &fresh, "contributor");
    for z in ["Pacific/Kiritimati", "Not/AZone"] {
        bill(w, &fresh, json!({"recurrence_timezone": z})).await;
    }
    check("other zones");
    let c = ts.sql(|c| {
        c.execute("UPDATE bills SET next_due_date = '1999-01-01' WHERE id = ?1", [&i]).unwrap();
        fiatlife::check::due_dates(&ts.state, c).unwrap()
    });
    assert_eq!(c.len(), 1, "[F10] check misses a wrong date: {c:?}");
}

#[tokio::test]
async fn due_list_and_company_history() {
    let w = &world();
    let ts = &w.ts;
    let c = ts.create(b(&w.owner), "home", "companies", json!({"name": "Power Co", "visibility": "household"})).await;
    let at = |n: i64| json!({"is_recurring": false, "renewal_date": day(w, n), "company_id": id(&c)});
    let late = bill(w, &w.owner, at(-3)).await;
    bill(w, &w.owner, at(30)).await;
    bill(w, &w.owner, at(31)).await;
    let mut gone = at(2);
    gone["is_cancelled"] = json!(true);
    bill(w, &w.owner, gone).await;
    let days = |v: &Value| v["due"].as_array().unwrap().iter().map(|x| x["days_until"].as_i64().unwrap()).collect::<Vec<_>>();
    assert_eq!(days(&ts.get(&format!("{BILLS}/due"), b(&w.member)).await.json), [-3, 30]);
    assert_eq!(days(&ts.get(&format!("{BILLS}/due?within_days=31"), b(&w.member)).await.json), [-3, 30, 31]);
    assert_eq!(days(&ts.get(&format!("{BILLS}/due?within_days=0"), b(&w.member)).await.json), [-3]);
    for q in ["within_days=367", "within_days=-1", "within_days=x", "owner=x"] {
        assert_eq!(ts.get(&format!("{BILLS}/due?{q}"), b(&w.member)).await.code(), 400, "{q}");
    }
    // A card's minimum payment shows too, unless a bill already stands for it.
    let t = today(w);
    let d: i64 = t[8..].parse().unwrap();
    let card = ts.create(b(&w.owner), "home", "credit-accounts", json!({"name": "Visa", "account_type": "CREDIT_CARD", "current_balance": "1000", "due_day": d, "visibility": "household"})).await;
    ts.create(b(&w.owner), "home", "credit-accounts", json!({"name": "Paid off", "due_day": d, "visibility": "household"})).await;
    let r = ts.get(&format!("{BILLS}/due"), b(&w.member)).await;
    assert_eq!(r.json["debt"].as_array().unwrap().len(), 1, "{}", r.json);
    let v = &r.json["debt"][0];
    assert_eq!((v["name"].clone(), v["amount"].clone(), v["next_due_date"].clone()), (json!("Visa"), json!("20.00"), json!(t)));
    let linked = bill(w, &w.owner, json!({"credit_account_id": id(&card), "due_day": d})).await;
    assert_eq!(ts.get(&format!("{BILLS}/due"), b(&w.member)).await.json["debt"], json!([]));
    ts.delete(&url("home", "bill", &id(&linked)), b(&w.owner)).await;
    // History.
    for (d, a) in [("2024-03-01", "10.10"), ("2024-05-01", "20.20")] {
        ts.create(b(&w.owner), "home", "bill-payments", json!({"bill_id": id(&late), "paid_date": d, "amount": a})).await;
    }
    let r = ts.get(&format!("/api/v1/households/home/companies/{}/history", id(&c)), b(&w.member)).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!(r.json["bills"].as_array().unwrap().len(), 4);
    assert_eq!((r.json["total_paid"].clone(), r.json["payment_count"].clone(), r.json["last_paid_date"].clone()), (json!("30.30"), json!(2), json!("2024-05-01")));
    assert_eq!(r.json["payments"][0]["paid_date"], "2024-05-01", "newest first");
    // A private company answers as a missing one.
    let hid = ts.create(b(&w.owner), "home", "companies", json!({"name": "Hidden", "visibility": "private"})).await;
    assert_eq!(ts.get(&format!("/api/v1/households/home/companies/{}/history", id(&hid)), b(&w.member)).await.code(), 404);
}
