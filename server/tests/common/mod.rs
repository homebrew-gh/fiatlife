//! Shared test setup: a household with every role, and one record of every type.
#![allow(dead_code)]

pub mod bridge;
pub mod export;
pub mod rebuild;

#[allow(unused_imports)]
pub use homebrew_server::testkit::{Cred, Person, Resp, TestServer};
pub use serde_json::{json, Value};

pub struct World {
    pub ts: TestServer,
    /// Household `home`: olive (owner), max (contributor), rita (reader).
    pub home: String,
    /// Household `away`: sam (owner).
    pub away: String,
    pub owner: Person,
    pub member: Person,
    pub reader: Person,
    pub stranger: Person,
    pub admin: Person,
}

/// The app with nothing to reach: no test ever leaves this computer.
pub fn app() -> homebrew_server::App {
    fiatlife::app_with(bridge::Bridge::new(), Default::default())
}

pub fn world() -> World {
    world_with(app())
}

/// The same world on an app the test changed first.
pub fn world_with(app: homebrew_server::App) -> World {
    let ts = TestServer::new(app);
    let owner = ts.person("olive", false);
    let member = ts.person("max", false);
    let reader = ts.person("rita", false);
    let stranger = ts.person("sam", false);
    let admin = ts.person("ada", true);
    let home = ts.household("home", &owner);
    ts.join(&home, &member, "contributor");
    ts.join(&home, &reader, "reader");
    let away = ts.household("away", &stranger);
    World { ts, home, away, owner, member, reader, stranger, admin }
}

pub fn b(p: &Person) -> Cred<'_> {
    Cred::Bearer(&p.session)
}

pub fn id(v: &Value) -> String {
    v["id"].as_str().unwrap_or_else(|| panic!("no id in {v}")).to_string()
}

/// Every record type: (type, plural).
pub const TYPES: &[(&str, &str)] = &[
    ("company", "companies"),
    ("bank_account", "bank-accounts"),
    ("credit_account", "credit-accounts"),
    ("bill", "bills"),
    ("bill_payment", "bill-payments"),
    ("bill_statement", "bill-statements"),
    ("btc_wallet", "btc-wallets"),
    ("cash_holding", "cash-holdings"),
    ("goal", "goals"),
    ("monthly_budget", "monthly-budgets"),
    ("paycheck_settings", "paycheck-settings"),
    ("pay_change", "pay-changes"),
    ("paycheck", "paychecks"),
];

/// Types that take their parent's owner and visibility.
pub const CHILDREN: &[&str] = &["bill_payment", "bill_statement", "pay_change", "paycheck"];
/// Bills are always shared, and so are their payments, their statements and the household's budget.
pub const ALWAYS_SHARED: &[&str] = &["bill", "bill_payment", "bill_statement", "monthly_budget"];
/// At most one live record: the budget per household, paycheck settings per person.
pub const ONE_EACH: &[&str] = &["monthly_budget", "paycheck_settings"];

pub fn plural(t: &str) -> &'static str {
    TYPES.iter().find(|(n, _)| *n == t).map(|(_, p)| *p).unwrap_or_else(|| panic!("type {t}"))
}

pub fn url(slug: &str, t: &str, id: &str) -> String {
    format!("/api/v1/households/{slug}/{}/{id}", plural(t))
}

/// The body for one record of type `t`; `parents` names already-made records by type.
pub fn body_for(t: &str, parents: &std::collections::HashMap<&'static str, String>, n: usize) -> Value {
    let p = |k: &str| parents.get(k).cloned().unwrap_or_default();
    match t {
        "company" => json!({"name": format!("Power Co {n}")}),
        "bank_account" => json!({"name": format!("Checking {n}"), "account_type": "CHECKING", "balance": "1500.25", "balance_as_of_utc": "2024-05-01T12:00:00Z"}),
        "credit_account" => json!({"name": format!("Card {n}"), "account_type": "CREDIT_CARD", "institution": "Acme Bank", "account_number_last4": "4242", "apr": 0.2199, "current_balance": "400", "credit_limit": "5000", "due_day": 12}),
        "bill" => json!({"name": format!("Electric {n}"), "amount": "120.50", "subcategory": "ELECTRIC", "due_day": 15, "company_id": p("company"), "pay_from_bank_account_id": p("bank_account"), "notes": "autopay later"}),
        "bill_payment" => json!({"bill_id": p("bill"), "paid_date": "2024-04-14", "amount": "118.20", "note": "April"}),
        // A bill has one for each due date.
        "bill_statement" => json!({"bill_id": p("bill"), "due_date": fiatlife::rules::shift_days("2024-04-17", -(n as i64)).unwrap(), "amount": "118.20", "period_start": "2024-03-01", "period_end": "2024-03-31", "note": "meter read"}),
        "btc_wallet" => json!({"name": format!("Cold {n}"), "sats": 250000, "notes": "steel plate"}),
        "cash_holding" => json!({"name": format!("Safe {n}"), "amount": "300"}),
        "goal" => json!({"name": format!("Truck {n}"), "category": "CAR_PURCHASE", "target_amount": "10000", "current_amount": "2500", "target_date": "2027-01-01"}),
        "monthly_budget" => json!({"period_month": "2024-05", "categories": [{"key": "UTILITIES", "target": "300"}, {"key": "DINING", "target": "200", "manual_spent": "45.10"}]}),
        "paycheck_settings" => json!({"name": format!("Job {n}"), "hourly_rate": "42.50", "pre_tax_deductions": [{"name": "401k", "amount": 5}]}),
        "pay_change" => json!({"paycheck_settings_id": p("paycheck_settings"), "effective_date": "2024-01-01", "hourly_rate": "40", "note": "raise"}),
        "paycheck" => json!({"paycheck_settings_id": p("paycheck_settings"), "pay_date": "2024-05-03", "gross_pay": "3400", "net_pay": "2510.33", "notes": "stub"}),
        _ => panic!("type {t}"),
    }
}

/// One record of every type, made by `who` in `slug` with `visibility` (children take their
/// parent's; bills are always shared). A one-per-person record is made only when `who` has none, and
/// reused otherwise. Returns (type, id) in creation order.
pub async fn make_all(ts: &TestServer, who: Cred<'_>, slug: &str, visibility: &str, n: usize) -> Vec<(&'static str, String)> {
    let mut made: std::collections::HashMap<&'static str, String> = Default::default();
    let mut out = vec![];
    for (t, pl) in TYPES {
        let mut body = body_for(t, &made, n);
        if !CHILDREN.contains(t) {
            body["visibility"] = json!(if ALWAYS_SHARED.contains(t) { "household" } else { visibility });
        }
        let r = ts.post(&format!("/api/v1/households/{slug}/{pl}"), who, &body).await;
        if r.code() == 409 && ONE_EACH.contains(t) {
            let l = ts.get(&format!("/api/v1/households/{slug}/{pl}?owner={}", if *t == "monthly_budget" { "all" } else { "me" }), who).await;
            made.insert(t, id(&l.json[pl.replace('-', "_")][0]));
            continue;
        }
        assert_eq!(r.code(), 201, "create {t}: {}", String::from_utf8_lossy(&r.body));
        let i = id(&r.json);
        made.insert(t, i.clone());
        out.push((*t, i));
    }
    out
}

/// Remove the one-per-person records (and what hangs off them), so another can be made.
pub fn clear_one_each(ts: &TestServer) {
    ts.sql(|c| c.execute_batch("DELETE FROM paychecks; DELETE FROM pay_changes; DELETE FROM paycheck_settings; DELETE FROM monthly_budgets;").unwrap());
}

/// Call an MCP tool over `/mcp`; returns `(is_error, text)`.
pub async fn mcp(ts: &TestServer, token: &str, tool: &str, args: Value) -> (bool, String) {
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}});
    let r = ts.post("/mcp", Cred::Bearer(token), &call).await;
    assert_eq!(r.code(), 200, "mcp {tool}: {}", String::from_utf8_lossy(&r.body));
    let res = &r.json["result"];
    (res["isError"].as_bool().unwrap_or(false), res["content"][0]["text"].as_str().unwrap_or("").to_string())
}

/// The id of the first made record of type `t`.
pub fn of(made: &[(&'static str, String)], t: &str) -> String {
    made.iter().find(|(n, _)| *n == t).unwrap_or_else(|| panic!("no {t}")).1.clone()
}

/// Send an export zip to the importer, as the web page does.
pub async fn import(ts: &TestServer, who: &Person, zip: &[u8], query: &str) -> Resp {
    ts.send_bytes("POST", &format!("/api/v1/households/home/import/export-zip?timezone=America/New_York{query}"), b(who), Some(zip), Some("application/zip")).await
}

/// Every row of every table except `skip`, as text.
pub fn dump(ts: &TestServer, skip: &[&str]) -> std::collections::BTreeMap<String, Vec<String>> {
    ts.sql(|c| {
        let names: Vec<String> = c.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        names
            .into_iter()
            .filter(|n| !skip.contains(&n.as_str()))
            .map(|n| {
                let mut st = c.prepare(&format!("SELECT * FROM {n} ORDER BY rowid")).unwrap();
                let k = st.column_count();
                let rows = st.query_map([], |r| Ok((0..k).map(|i| format!("{:?}", r.get_ref(i).unwrap())).collect::<Vec<_>>().join("|"))).unwrap().collect::<Result<_, _>>().unwrap();
                (n, rows)
            })
            .collect()
    })
}

/// Every file under a folder of the data folder, by path, with its hash.
pub fn tree(ts: &TestServer, sub: &str) -> std::collections::BTreeMap<String, String> {
    fn walk(p: &std::path::Path, out: &mut std::collections::BTreeMap<String, String>) {
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                out.insert(e.path().display().to_string(), "folder".into());
                walk(&e.path(), out);
            } else {
                out.insert(e.path().display().to_string(), homebrew_server::util::sha256_hex(&std::fs::read(e.path()).unwrap()));
            }
        }
    }
    let mut out = Default::default();
    walk(&ts.dir.path().join(sub), &mut out);
    out
}
