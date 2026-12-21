//! [F10] The server's due dates and net worth give the answers in `docs/vectors/`, the files every
//! client is held to. [F11] Money sums are exact.
#![allow(non_snake_case)]

use fiatlife::rules::{self, NetWorth};
use serde_json::{json, Map, Value};

fn vectors(name: &str) -> Value {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/vectors").join(name);
    serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap()
}

fn due(c: &Value, added: &str) -> Value {
    let pays: Vec<(String, String)> =
        c["payments"].as_array().unwrap().iter().map(|p| (p["paid_date"].as_str().unwrap().into(), p["amount"].as_str().unwrap().into())).collect();
    json!(rules::next_due(c["bill"].as_object().unwrap(), &pays, added, c["today"].as_str().unwrap()))
}

#[test]
fn TestBillScheduleVectors() {
    let v = vectors("bill_schedule.json");
    let cases = v["cases"].as_array().unwrap();
    assert!(cases.len() >= 500, "[B19] only {} cases", cases.len());
    let bad: Vec<String> = cases
        .iter()
        .filter_map(|c| {
            let got = due(c, c["added"].as_str().unwrap_or("2025-01-01"));
            (got != c["next_due_date"]).then(|| format!("{}: got {got}, want {}", c["name"], c["next_due_date"]))
        })
        .collect();
    assert!(bad.is_empty(), "[F10] {} of {} disagree:\n{}", bad.len(), cases.len(), bad.join("\n"));
}

#[test]
fn TestNetWorthVectors() {
    let v = vectors("net_worth.json");
    for c in v["cases"].as_array().unwrap() {
        let mut n = NetWorth::default();
        for (key, t) in [("bank_accounts", "bank_account"), ("btc_wallets", "btc_wallet"), ("cash_holdings", "cash_holding"), ("credit_accounts", "credit_account")] {
            for r in c[key].as_array().unwrap() {
                n.add(t, r.as_object().unwrap());
            }
        }
        assert_eq!(Value::Object(n.to_json(c["btc_usd"].as_str())), c["expect"], "[F10] {}", c["name"]);
    }
}

#[test]
fn TestInvMoneySumsAreExact() {
    let sum = |v: &[&str]| rules::fmt_money(v.iter().map(|s| rules::money(s).unwrap()).sum());
    assert_eq!(sum(&["0.1"; 10]), "1.00", "[F11]");
    assert_eq!(sum(&["0.1", "0.2"]), "0.30");
    assert_eq!(sum(&["999999999999999.99999999", "0.00000001"]), "1000000000000000.00");
    assert_eq!(sum(&["-2", "0.50"]), "-1.50");
    assert_eq!(sum(&["-0.05"]), "-0.05");
    assert_eq!(rules::money("1e3"), None);
    assert_eq!(rules::money(""), None);
    // A bitcoin holding whose dollar value a double can't hold exactly.
    let mut n = NetWorth::default();
    n.add("btc_wallet", json!({"sats": 2_100_000_000_000_000i64}).as_object().unwrap());
    assert_eq!(n.to_json(Some("98765.43"))["bitcoin_usd"], json!("2074074030000.00"));
    let _: Map<String, Value> = n.to_json(None);
}
