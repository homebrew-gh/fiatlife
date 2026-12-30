//! The FiatLife server: bills, accounts, goals, budgets, paychecks and net worth on the shared
//! `homebrew-server` crate.
//!
//! What every app has (accounts, sign-in, tokens, the change feed, drafts, files, jobs, backups,
//! MCP) is the crate's; this crate adds what SCHEMA.md says FiatLife adds.

// SQL rows are read as tuples beside their query, as in the crate (its SPEC §7).
#![allow(clippy::type_complexity, clippy::too_many_arguments)]

use std::sync::Arc;

use homebrew_server::App;

pub mod balances;
pub mod btc;
pub mod cards;
pub mod check;
pub mod figures;
pub mod files;
pub mod import;
pub mod jobs;
pub mod links;
pub mod mcp;
pub mod net;
pub mod nomoxcel;
pub mod paystubs;
pub mod routes;
pub mod rules;
pub mod schema;
pub mod simplefin;
pub mod spending;
pub mod statements;
pub mod taxes;
pub mod transactions;
pub mod types;

/// The app description the crate runs.
pub fn app() -> App {
    app_with(Arc::new(net::Real), btc::Prices::from_env())
}

/// The app on a given network: the real one, or a test's.
pub fn app_with(net: Arc<dyn net::Net>, prices: btc::Prices) -> App {
    let mut a = App::new("fiatlife", env!("CARGO_PKG_VERSION"), schema::MIGRATIONS);
    a.records = types::record_types();
    // Household records are shared work (SCHEMA §1.4, proposal F7).
    a.edit_policy = homebrew_server::records::EditPolicy::HouseholdContributors;
    let n = net.clone();
    a.routes = Some(Arc::new(move |t| {
        routes::register(t);
        spending::register(t);
        links::register(t);
        nomoxcel::register(t);
        files::register(t);
        paystubs::register(t);
        statements::register(t);
        taxes::register(t);
        figures::register(t);
        import::register(t);
        simplefin::register(t, n.clone());
    }));
    a.jobs = vec![
        ("bill_due_scan", jobs::bill_due_scan_handler()),
        ("balance_day", balances::day_handler()),
        ("simplefin_sync", simplefin::sync_handler(net.clone())),
        ("nomoxcel_sync", nomoxcel::sync_handler()),
        ("btc_price", btc::price_handler(net, prices.clone())),
    ];
    a.events = vec![jobs::BILL_DUE, simplefin::FAILED];
    a.scheduler = vec![jobs::producer(), balances::producer(), simplefin::producer(), nomoxcel::producer(), btc::producer(prices)];
    a.mcp_tools = mcp::tools();
    a.file_refs = vec![("record_files", "sha256"), ("draft_paystubs", "sha256"), ("tax_files", "sha256")];
    a.checks = vec![Arc::new(check::due_dates), Arc::new(check::sharing)];
    // A child's card opens its parent's page (SCHEMA §4).
    a.card_url = Some(Arc::new(|_slug, rt, rec| match rt.name {
        "bill_payment" | "bill_statement" => format!("/bills/{}", rec.str("bill_id").unwrap_or("")),
        "pay_change" | "paycheck" => format!("/paycheck-settings/{}", rec.str("paycheck_settings_id").unwrap_or("")),
        _ => format!("/{}/{}", rt.plural, rec.id),
    }));
    a
}
