//! `fiatlife check` passes on an empty database and on a generated household of at least 2,000
//! records (MILESTONES M1), run as the real binary on the data folder.
#![allow(non_snake_case)]

mod common;
use common::*;

const BIN: &str = env!("CARGO_BIN_EXE_fiatlife");

fn check(dir: &std::path::Path) -> (bool, String) {
    let out = std::process::Command::new(BIN).args(["check", "--data", dir.to_str().unwrap()]).env_remove("FIATLIFE_DATA").output().unwrap();
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

#[tokio::test]
async fn TestCheckOnEmptyDatabase() {
    let ts = TestServer::new(fiatlife::app());
    let (_, _, dir) = ts.stop();
    let (ok, out) = check(dir.path());
    assert!(ok, "{out}");
    assert!(out.contains("database integrity: ok"), "{out}");
}

#[tokio::test(flavor = "multi_thread")]
async fn TestCheckOnGeneratedHousehold() {
    let w = world();
    let ts = &w.ts;
    let (_, key) = ts.mint(&w.owner, "api", &["read", "draft", "write"], &["*"], &["private", "household"]);
    let (_, mkey) = ts.mint(&w.member, "api", &["read", "draft", "write"], &["*"], &["private", "household"]);
    let mut n = 0;
    for i in 0..180 {
        let (cred, vis) = match i % 3 {
            0 => (Cred::Bearer(&key), "household"),
            1 => (Cred::Bearer(&key), "private"),
            _ => (Cred::Bearer(&mkey), "household"),
        };
        let made = make_all(ts, cred, "home", vis, i).await;
        n += made.len();
        let m = of(&made, "bill");
        for k in 0..2 {
            let r = ts.post("/api/v1/households/home/bill-payments", cred, &json!({"bill_id": m, "amount": "19.99", "paid_date": format!("202{}-0{}-1{}", 3 + k, 1 + i % 9, i % 10)})).await;
            assert_eq!(r.code(), 201, "{}", String::from_utf8_lossy(&r.body));
            n += 1;
        }
        if i % 5 == 0 {
            let bytes = format!("statement {i}").into_bytes();
            let r = ts.send_bytes("POST", "/api/v1/households/home/files", cred, Some(&bytes), Some("application/octet-stream")).await;
            let card = of(&made, "credit_account");
            let v = ts.get(&format!("/api/v1/households/home/credit-accounts/{card}"), cred).await.json["version"].clone();
            let r = ts.patch(&format!("/api/v1/households/home/credit-accounts/{card}"), cred, &json!({"expected_version": v, "files": [{"role": "statement", "sha256": r.json["sha256"]}]})).await;
            assert_eq!(r.code(), 200);
        }
        if i % 7 == 0 {
            ts.delete(&format!("/api/v1/households/home/goals/{}", of(&made, "goal")), cred).await;
        }
    }
    // A year of daily scans.
    for _ in 0..12 {
        ts.advance(30 * 86_400);
        homebrew_server::jobs::scheduler_once(&ts.state).await.unwrap();
        ts.run_jobs().await;
    }
    assert!(n >= 2000, "[B19] only {n} records");
    let (_, _, dir) = w.ts.stop();
    let (ok, out) = check(dir.path());
    assert!(ok, "check failed on a {n}-record household:\n{out}");
    assert!(out.contains("files: 36 stored, 0 missing or damaged"), "{out}");
}
