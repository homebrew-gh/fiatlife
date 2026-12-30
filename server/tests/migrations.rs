//! [B16] FiatLife's migrations re-run safely after a crash between applying and recording.
//! Alone in its own test binary: it sets the crate's process-wide crash switch.
#![allow(non_snake_case)]

mod common;
use common::*;

fn schema(ts: &TestServer) -> Vec<String> {
    ts.sql(|c| {
        let mut st = c.prepare("SELECT type || ' ' || name || ' ' || coalesce(sql, '') FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    })
}

#[tokio::test]
async fn TestInvMigrationsRerunnable() {
    use homebrew_server::testkit::TempDir;
    let clean = TestServer::new(fiatlife::app());
    let want = schema(&clean);
    drop(clean);
    let ids: Vec<&'static str> = homebrew_server::migrations::CRATE.iter().map(|m| m.id).chain(fiatlife::app().migrations.iter().map(|m| m.id)).collect();
    let own: Vec<&str> = fiatlife::app().migrations.iter().map(|m| m.id).collect();
    assert!(!own.is_empty());
    let mut crashed = 0;
    for (i, crash_at) in ids.iter().enumerate() {
        if !own.contains(crash_at) {
            continue;
        }
        let dir = TempDir::new("migr");
        let mut cfg = homebrew_server::config::Config::for_app("fiatlife");
        cfg.public_url = homebrew_server::testkit::PUBLIC_URL.into();
        *homebrew_server::db::FAIL_AFTER_APPLY.lock().unwrap() = Some(crash_at.to_string());
        let res = TestServer::start(fiatlife::app(), cfg.clone(), dir, homebrew_server::clock::Clock::fake());
        *homebrew_server::db::FAIL_AFTER_APPLY.lock().unwrap() = None;
        let (err, dir) = match res {
            Err(e) => e,
            Ok(_) => panic!("[B16] the injected crash after {crash_at} didn't stop startup"),
        };
        assert!(err.contains(crash_at), "{err}");
        {
            let c = rusqlite::Connection::open(dir.path().join("fiatlife.db")).unwrap();
            let applied: Vec<String> = c.prepare("SELECT id FROM schema_migrations ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
            let mut before: Vec<String> = ids[..i].iter().map(|s| s.to_string()).collect();
            before.sort();
            assert_eq!(applied, before, "[B16] after a crash in {crash_at}");
            // What the crashed migration makes.
            let makes = match *crash_at {
                "fiatlife_0001" => "'bills', 'companies', 'record_files', 'due_notices'",
                "fiatlife_0002" => "'import_runs', 'import_items'",
                "fiatlife_0003" => "'nothing'", // columns; compared below
                "fiatlife_0004" => "'balance_days', 'btc_price_days'",
                "fiatlife_0005" => "'bank_transactions', 'transaction_accounts', 'merchant_rules', 'category_batches'",
                "fiatlife_0006" => "'transaction_links', 'link_rules'",
                "fiatlife_0007" => "'wallet_links'",
                "fiatlife_0008" => "'draft_paystubs'",
                "fiatlife_0009" => "'bill_merchants'",
                "fiatlife_0010" => "'bill_statements'",
                "fiatlife_0011" => "'tax_years', 'tax_files'",
                "fiatlife_0012" => "'tax_figures', 'tax_figure_drafts'",
                "fiatlife_0013" | "fiatlife_0014" => "'nothing'", // a column
                other => panic!("[B16] say which tables {other} makes"),
            };
            let has: i64 = c.query_row(&format!("SELECT count(*) FROM sqlite_master WHERE name IN ({makes})"), [], |r| r.get(0)).unwrap();
            assert_eq!(has, 0, "[B16] {crash_at} left tables behind");
        }
        let ts = TestServer::start(fiatlife::app(), cfg, dir, homebrew_server::clock::Clock::fake()).map_err(|e| e.0).expect("[B16] restart after the crash");
        assert_eq!(schema(&ts), want, "[B16] after recovering from a crash in {crash_at}");
        let p = ts.person("olive", false);
        ts.household("home", &p);
        assert_eq!(ts.post("/api/v1/households/home/goals", b(&p), &json!({"name": "Truck"})).await.code(), 201);
        crashed += 1;
    }
    assert_eq!(crashed, own.len(), "[B19] not every FiatLife migration was crashed");
}
