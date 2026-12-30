//! Closing a year of paychecks, and its W-2s and tax return (SCHEMA §2.23).
#![allow(non_snake_case)]

mod common;
use common::*;

const P: &str = "/api/v1/households/home";
const PDF: &[u8] = b"%PDF-1.4 a made-up tax return";

fn w2() -> Value {
    json!({"employer": "Acme", "wages": 74100, "federal_withheld": "8200.5", "social_security": "4836", "medicare": "1131", "state_withheld": 0})
}
fn ret(refund: &str) -> Value {
    json!({"filing_status": "SINGLE", "agi": "74100", "taxable_income": "58000", "total_tax": "7600", "federal_withheld": "8200.50", "refund": refund})
}
fn year(shared: bool, r: Value, files: Value, version: i64) -> Value {
    json!({"shared": shared, "w2s": [w2()], "return": r, "files": files, "expected_version": version})
}
async fn put(w: &World, who: Cred<'_>, y: i64, v: &Value) -> Resp {
    w.ts.send("PUT", &format!("{P}/tax-years/{y}"), who, Some(v)).await
}
async fn upload(w: &World, who: Cred<'_>) -> String {
    let r = w.ts.send_bytes("POST", &format!("{P}/files"), who, Some(PDF), Some("application/pdf")).await;
    assert!(r.code() < 300, "{}", r.json);
    r.json["sha256"].as_str().unwrap().into()
}

#[tokio::test]
async fn a_year_is_saved_changed_and_taken_away() {
    let w = world();
    let me = || b(&w.owner);
    let sha = upload(&w, me()).await;
    let files = json!([{"role": "tax_return", "sha256": sha, "name": "2026 return.pdf"}]);
    let r = put(&w, me(), 2026, &year(false, Value::Null, json!([]), 0)).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    assert_eq!((&r.json["w2s"][0]["wages"], &r.json["w2s"][0]["federal_withheld"], &r.json["return"], &r.json["version"]), (&json!("74100.00"), &json!("8200.50"), &Value::Null, &json!(1)));
    assert_eq!(put(&w, me(), 2026, &year(false, ret("600.5"), files.clone(), 0)).await.code(), 409, "a stale copy");
    let r = put(&w, me(), 2026, &year(false, ret("-600.5"), files.clone(), 1)).await;
    assert_eq!((r.code(), &r.json["return"]["refund"]), (200, &json!("-600.50")), "what was owed is below zero");

    // Days later the upload has lapsed; the year still holds its file, and can be saved again with it.
    w.ts.sql(|c| c.execute("DELETE FROM file_uploads", []).unwrap());
    let r = put(&w, me(), 2026, &year(false, ret("0"), files, 2)).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    let f = w.ts.get(&format!("{P}/tax-files/{}", r.json["files"][0]["id"].as_str().unwrap()), me()).await;
    assert_eq!(&f.body[..], PDF);

    for bad in [
        json!({"shared": false, "w2s": [], "return": null, "files": []}),
        year(false, json!({"filing_status": "SINGLE"}), json!([]), 3),
        year(false, json!({"filing_status": "OTHER", "agi": 1, "taxable_income": 1, "total_tax": 1, "federal_withheld": 1, "refund": 1}), json!([]), 3),
        json!({"shared": false, "w2s": [{"employer": "A", "wages": -1, "federal_withheld": 0, "social_security": 0, "medicare": 0, "state_withheld": 0}], "return": null, "files": [], "expected_version": 3}),
        json!({"shared": false, "w2s": [{"employer": "A", "ssn": "x", "wages": 1, "federal_withheld": 0, "social_security": 0, "medicare": 0, "state_withheld": 0}], "return": null, "files": [], "expected_version": 3}),
        year(false, Value::Null, json!([{"role": "paystub", "sha256": "0".repeat(64)}]), 3),
        year(false, Value::Null, json!([{"role": "w2", "sha256": "0".repeat(64)}]), 3),
    ] {
        assert_eq!(put(&w, me(), 2026, &bad).await.code(), 400, "{bad}");
    }
    assert_eq!(w.ts.send("DELETE", &format!("{P}/tax-years/2026"), me(), None).await.code(), 200);
    assert_eq!(w.ts.send("DELETE", &format!("{P}/tax-years/2026"), me(), None).await.code(), 404);
    assert_eq!(w.ts.count("SELECT count(*) FROM tax_files"), 0);
}

#[tokio::test]
async fn TestInvTaxReturnsStayPrivate() {
    let w = world();
    let sha = upload(&w, b(&w.owner)).await;
    let files = json!([{"role": "tax_return", "sha256": sha, "name": null}]);
    let r = put(&w, b(&w.owner), 2026, &year(false, ret("1"), files.clone(), 0)).await;
    let path = format!("{P}/tax-files/{}", r.json["files"][0]["id"].as_str().unwrap());
    let missing = format!("{P}/tax-files/{}", homebrew_server::util::new_id());
    let years = |r: &Resp| r.json["tax_years"].as_array().unwrap().len();

    assert_eq!(years(&w.ts.get(&format!("{P}/tax-years"), b(&w.member)).await), 0);
    let (x, y) = (w.ts.get(&path, b(&w.member)).await, w.ts.get(&missing, b(&w.member)).await);
    assert_eq!((x.code(), &x.body), (y.code(), &y.body), "hidden is the same as missing");
    assert_eq!(x.code(), 404);
    // Knowing a file's hash opens nothing, and another person's year is never the one saved or deleted.
    assert_eq!(put(&w, b(&w.member), 2026, &year(false, Value::Null, files.clone(), 0)).await.code(), 400);
    assert_eq!(w.ts.send("DELETE", &format!("{P}/tax-years/2026"), b(&w.member), None).await.code(), 404);
    // No key reads it, whatever it may read.
    for kind in ["mcp", "api"] {
        let key = w.ts.mint(&w.owner, kind, &["read"], &["*"], &["private", "household"]).1;
        assert_eq!(w.ts.get(&path, Cred::Bearer(&key)).await.code(), 401);
        assert_eq!(w.ts.get(&format!("{P}/tax-years"), Cred::Bearer(&key)).await.code(), 401);
    }

    let r = put(&w, b(&w.owner), 2026, &year(true, ret("1"), files, 1)).await;
    let path = format!("{P}/tax-files/{}", r.json["files"][0]["id"].as_str().unwrap());
    assert_eq!(years(&w.ts.get(&format!("{P}/tax-years"), b(&w.member)).await), 1, "shared");
    assert_eq!(w.ts.get(&path, b(&w.member)).await.code(), 200);
}

#[tokio::test]
async fn a_closed_years_paychecks_stay_as_they_are() {
    let w = world();
    let ts = &w.ts;
    let own = &w.owner;
    let me = || b(own);
    ts.sql(|c| c.execute("DELETE FROM paycheck_settings", []).unwrap());
    let s = ts.create(me(), "home", "paycheck-settings", json!({"name": "Pay"})).await;
    let sid = id(&s);
    let check = |d: &str| json!({"paycheck_settings_id": sid, "pay_date": d, "gross_pay": "3000", "net_pay": "2200"});
    let post = |v: Value| async move { ts.post(&format!("{P}/paychecks"), b(own), &v).await };
    let old = post(check("2026-12-25")).await.json;
    let new = post(check("2027-01-08")).await.json;
    let set = |v: Value| async move {
        let version = ts.get(&format!("{P}/paycheck-settings/{}", id(&v)), b(own)).await.json["version"].clone();
        ts.send("PATCH", &format!("{P}/paycheck-settings/{}", id(&v)), b(own), Some(&json!({"closed_years": v["to"], "expected_version": version}))).await
    };
    let to = |l: Value| json!({"id": sid, "to": l});
    for bad in [json!([{"year": "2026"}]), json!([{}]), json!([{"year": 2026}, {"year": 2026}])] {
        assert_eq!(set(to(bad)).await.code(), 400);
    }
    assert_eq!(set(to(json!([{"year": 2026}]))).await.code(), 200);

    let edit = |p: Value, v: Value| async move { ts.send("PATCH", &format!("{P}/paychecks/{}", id(&p)), b(own), Some(&v)).await };
    let r = edit(old.clone(), json!({"net_pay": "1", "expected_version": old["version"]})).await;
    assert_eq!(r.code(), 400);
    assert!(r.json.to_string().contains("2026 is closed"), "{}", r.json);
    assert_eq!(edit(old.clone(), json!({"pay_date": "2027-01-01", "expected_version": old["version"]})).await.code(), 400, "nor moved out");
    assert_eq!(edit(new.clone(), json!({"pay_date": "2026-12-31", "expected_version": new["version"]})).await.code(), 400, "nor in");
    assert_eq!(post(check("2026-12-11")).await.code(), 400);
    assert_eq!(ts.send("DELETE", &format!("{P}/paychecks/{}", id(&old)), me(), None).await.code(), 400);
    assert_eq!(ts.count("SELECT count(*) FROM paychecks WHERE deleted_utc IS NULL"), 2, "nothing was half done");
    assert_eq!(edit(new.clone(), json!({"net_pay": "2201", "expected_version": new["version"]})).await.code(), 200, "the next year goes on");

    // The whole paycheck record can still go and come back.
    assert_eq!(ts.send("DELETE", &format!("{P}/paycheck-settings/{sid}"), me(), None).await.code(), 204);
    assert_eq!(ts.send("POST", &format!("{P}/paycheck-settings/{sid}/restore"), me(), Some(&json!({}))).await.code(), 200);
    assert_eq!(ts.count("SELECT count(*) FROM paychecks WHERE deleted_utc IS NULL"), 2);

    assert_eq!(set(to(json!([]))).await.code(), 200);
    assert_eq!(ts.send("DELETE", &format!("{P}/paychecks/{}", id(&old)), me(), None).await.code(), 204, "reopened");
}
