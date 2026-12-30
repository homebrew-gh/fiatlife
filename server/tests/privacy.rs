//! [B1] Hidden is the same as missing, over every FiatLife route, record type and caller kind
//! (INVARIANTS Part B, B1; B §16 rule 1).
#![allow(non_snake_case)]

mod common;
use common::*;
use homebrew_server::testkit::{fill, hidden_equals_missing_sweep, HiddenWorld};

/// Parent-id list filters per plural (SCHEMA §3.1), and the type each one names.
const ID_FILTERS: &[(&str, &str, &str)] = &[
    ("bills", "company_id", "company"),
    ("bills", "credit_account_id", "credit_account"),
    ("bill-payments", "bill_id", "bill"),
    ("pay-changes", "paycheck_settings_id", "paycheck_settings"),
    ("paychecks", "paycheck_settings_id", "paycheck_settings"),
];

async fn compare(ts: &TestServer, cred: Cred<'_>, label: &str, a_path: &str, z_path: &str) -> usize {
    let a = ts.get(a_path, cred).await;
    let z = ts.get(z_path, cred).await;
    assert_eq!((a.code(), &a.body), (z.code(), &z.body), "[B1] {label}: {a_path} differs from a missing id");
    1
}

#[tokio::test]
async fn TestInvHiddenEqualsMissingSweep() {
    let w = world();
    let ts = &w.ts;
    // Hidden kind 3: soft-deleted household records, seen by a member who may not restore them.
    // First, so the one-per-person records make room for the private ones.
    let deleted = make_all(ts, b(&w.owner), "home", "household", 2).await;
    for (t, i) in deleted.iter().rev().filter(|(t, _)| !CHILDREN.contains(t)) {
        assert_eq!(ts.delete(&url("home", t, i), b(&w.owner)).await.code(), 204, "delete {t}");
    }
    // Hidden kind 1: another member's private records (children are private with their parent). The
    // bill made with them is shared, as every bill is, and names the private company and account.
    let private = make_all(ts, b(&w.owner), "home", "private", 1).await;
    // Hidden kind 2: another household's records.
    let away = make_all(ts, b(&w.stranger), "away", "household", 1).await;
    let mut n = 0;
    for viewer in [&w.member, &w.reader] {
        for set in [&private, &deleted] {
            let hw = HiddenWorld {
                slug: "home".into(),
                other_slug: "away".into(),
                viewer: viewer.clone(),
                owner: w.owner.clone(),
                admin: w.admin.clone(),
                hidden: set.iter().filter(|(t, _)| std::ptr::eq(set, &deleted) || !ALWAYS_SHARED.contains(t)).map(|(t, i)| (*t, plural(t), i.clone(), of(&away, t))).collect(),
            };
            n += hidden_equals_missing_sweep(ts, &hw).await;
        }
    }
    // Hidden kind 4: a household record seen through the owner's own token that allows only
    // `private`, and through a peer_app token (cards only).
    let extra = ts.person("extra", false);
    ts.join(&w.home, &extra, "contributor");
    let visible = make_all(ts, b(&extra), "home", "household", 3).await;
    let (_, narrow) = ts.mint(&extra, "api", &["read", "draft", "write"], &["*"], &["private"]);
    let (_, peer) = ts.mint(&extra, "peer_app", &["read"], &["*"], &["private"]);
    for (t, i) in &visible {
        let missing = homebrew_server::util::new_id();
        let pl = plural(t);
        for (label, tok) in [("private-only token", &narrow), ("private-only peer token", &peer)] {
            for p in [
                format!("/api/v1/households/home/{pl}/{{id}}"),
                "/api/v1/cards/fiatlife:{t}:{id}".to_string(),
                "/api/v1/records/fiatlife:{t}:{id}".to_string(),
                "/api/v1/links?ref=fiatlife:{t}:{id}".to_string(),
            ] {
                let a = fill(&p.replace("{t}", t), &[("id", i)]).replace("%7Bid%7D", i);
                let a = a.replace("{id}", i);
                let z = p.replace("{t}", t).replace("{id}", &missing);
                n += compare(ts, Cred::Bearer(tok), label, &a, &z).await;
            }
        }
    }
    // FiatLife's own routes and filters, for every hidden kind and caller.
    let missing = homebrew_server::util::new_id();
    let callers: Vec<(&str, String)> = vec![
        ("member", w.member.session.clone()),
        ("reader", w.reader.session.clone()),
        ("admin", w.admin.session.clone()),
        ("member api", ts.mint(&w.member, "api", &["read", "draft", "write"], &["*"], &["private", "household"]).1),
        ("member mcp", ts.mint(&w.member, "mcp", &["read", "draft"], &["*"], &["private", "household"]).1),
    ];
    for (label, tok) in &callers {
        let cred = Cred::Bearer(tok);
        for (set, slug) in [(&private, "home"), (&away, "away"), (&deleted, "home")] {
            // The bill made beside the private records is shared, so it isn't hidden.
            for (pl, key, t) in ID_FILTERS.iter().filter(|(_, _, t)| !std::ptr::eq(set, &private) || !ALWAYS_SHARED.contains(t)) {
                let hidden = of(set, t);
                n += compare(
                    ts,
                    cred,
                    label,
                    &format!("/api/v1/households/{slug}/{pl}?{key}={hidden}"),
                    &format!("/api/v1/households/{slug}/{pl}?{key}={missing}"),
                )
                .await;
            }
            let hidden = of(set, "company");
            n += compare(ts, cred, label, &format!("/api/v1/households/{slug}/companies/{hidden}/history"), &format!("/api/v1/households/{slug}/companies/{missing}/history")).await;
            // Paying a hidden bill, and naming a hidden record in a write, answer as a missing one.
            if !std::ptr::eq(set, &private) {
                let pay = json!({"paid_date": "2024-01-01", "amount": "1", "expected_version": 1});
                let hidden = of(set, "bill");
                let x = ts.post(&format!("/api/v1/households/{slug}/bills/{hidden}/pay"), cred, &pay).await;
                let y = ts.post(&format!("/api/v1/households/{slug}/bills/{missing}/pay"), cred, &pay).await;
                assert_eq!((x.code(), &x.body), (y.code(), &y.body), "[B1] {label}: paying a hidden bill");
                n += 1;
            }
            for (key, t) in [("company_id", "company"), ("credit_account_id", "credit_account"), ("pay_from_bank_account_id", "bank_account"), ("pay_from_credit_account_id", "credit_account")] {
                let body = |i: &str| json!({"name": "x", "amount": "1", "subcategory": "OTHER", key: i});
                let x = ts.post("/api/v1/households/home/bills", cred, &body(&of(set, t))).await;
                let y = ts.post("/api/v1/households/home/bills", cred, &body(&missing)).await;
                assert!(x.code() >= 400, "[B1] {label} pointed a bill at a hidden {t}");
                assert_eq!((x.code(), &x.body), (y.code(), &y.body), "[B1] {label}: a bill naming a hidden {t}");
                n += 1;
            }
            let share = |i: &str| json!({"visibility": "household", "ids": [i]});
            for (t, i) in set.iter().filter(|(t, _)| !std::ptr::eq(set, &private) || !ALWAYS_SHARED.contains(t)) {
                let x = ts.post("/api/v1/households/home/share", cred, &share(i)).await;
                let y = ts.post("/api/v1/households/home/share", cred, &share(&missing)).await;
                assert_eq!((x.code(), &x.body), (y.code(), &y.body), "[B1] {label}: sharing a hidden {t}");
                n += 1;
            }
        }
    }
    // MCP tools answer a hidden record exactly as a missing one.
    let (_, mcp_tok) = ts.mint(&w.member, "mcp", &["read", "draft"], &["*"], &["private", "household"]);
    for (set, slug) in [(&private, "home"), (&away, "away"), (&deleted, "home")] {
        for (t, i) in set.iter().filter(|(t, _)| !std::ptr::eq(set, &private) || !ALWAYS_SHARED.contains(t)) {
            let r = format!("fiatlife:{t}:{i}");
            let m = format!("fiatlife:{t}:{missing}");
            for (tool, a, z) in [
                ("get", json!({"ref": r}), json!({"ref": m})),
                ("get_card", json!({"ref": r}), json!({"ref": m})),
                ("list_links", json!({"ref": r}), json!({"ref": m})),
            ] {
                let x = mcp(ts, &mcp_tok, tool, a).await;
                let y = mcp(ts, &mcp_tok, tool, z).await;
                assert_eq!(x, y, "[B1] mcp {tool} on a hidden {t} differs from a missing one");
                n += 1;
            }
        }
        let x = mcp(ts, &mcp_tok, "company_history", json!({"household": slug, "company_id": of(set, "company")})).await;
        let y = mcp(ts, &mcp_tok, "company_history", json!({"household": slug, "company_id": missing})).await;
        assert_eq!(x, y, "[B1] mcp company_history on a hidden company");
        n += 1;
    }
    // Floor (B19): every type, both sweeps, every caller.
    assert!(n >= 2000, "[B19] the sweep made only {n} comparisons");
}

/// Routes the sweep doesn't drive, each with why it can never touch a FiatLife record.
const EXCLUDED: &[(&str, &str)] = &[
    ("/api/v1/households/{slug}/members/{user_id}", "household membership, crate auth suite"),
    ("/api/v1/households/{slug}/invitations/{id}", "invitations, crate auth suite"),
    ("/api/v1/households/{slug}/drafts/{id}", "drafts, crate sweep (a draft is not a record until approved)"),
    ("/api/v1/households/{slug}/drafts/{id}/done", "drafts, crate sweep"),
    ("/api/v1/households/{slug}/paycheck-drafts/{id}/paystub", "the caller's own drafts; TestInvPaystubsStayWithTheirDraft compares a hidden one with a missing one"),
    ("/api/v1/households/{slug}/statement-drafts/{id}/file", "the caller's own drafts; TestInvStatementsStayWithTheirDraft compares a hidden one with a missing one"),
    ("/api/v1/households/{slug}/tax-figures/{year}", "published figures the household shares, nobody's record"),
    ("/api/v1/households/{slug}/tax-figure-drafts/{id}", "published figures the household shares, nobody's record"),
    ("/api/v1/auth/tokens/{id}", "the caller's own tokens"),
    ("/api/v1/me/devices/{id}", "the caller's own trusted devices"),
    ("/api/v1/me/nostr-keys/{pubkey}", "the caller's own keys"),
    ("/api/v1/me/notifications/channels/{id}", "the caller's own channels"),
    ("/api/v1/me/notifications/channels/{id}/test", "the caller's own channels"),
    ("/api/v1/me/notifications/channels/{id}/verify", "the caller's own channels"),
    ("/api/v1/me/peer-tokens/{id}", "the caller's own peer tokens"),
    ("/api/v1/admin/credentials/{id}", "server credentials, admin only"),
    ("/api/v1/households/{slug}/import/runs/{id}", "the caller's own import runs; TestImportNeedsOwnerSession compares a hidden one with a missing one"),
    ("/api/v1/households/{slug}/transactions/{id}/split", "not a record; TestInvTransactionsFollowTheirAccount compares a hidden one with a missing one"),
    ("/api/v1/households/{slug}/transactions/{id}/bill", "not a record; TestInvTransactionsFollowTheirAccount compares a hidden one with a missing one"),
    ("/api/v1/households/{slug}/transactions/{id}/price", "not a record; TestInvTransactionsFollowTheirAccount compares a hidden one with a missing one"),
    ("/api/v1/households/{slug}/transactions/batches/{id}/undo", "the caller's own agents' runs; TestInvTransactionsFollowTheirAccount compares a hidden one with a missing one"),
    ("/api/v1/households/{slug}/transactions/{id}/links/{role}", "not a record; TestInvLinkedPaymentsHidePrivateAccounts compares a hidden one with a missing one"),
    ("/api/v1/households/{slug}/link-rules/{id}", "the caller's own rules; TestInvLinkRulesNeverOverrideAPerson tries another person's"),
    ("/api/v1/households/{slug}/tax-years/{year}", "the caller's own year only; TestInvTaxReturnsStayPrivate tries another person's"),
    ("/api/v1/households/{slug}/tax-files/{id}", "not a record; TestInvTaxReturnsStayPrivate compares a hidden one with a missing one"),
    ("/api/v1/households/{slug}/transaction-rules/{id}", "the caller's own rules; TestInvTransactionsFollowTheirAccount compares a hidden one with a missing one"),
];

#[tokio::test]
async fn TestInvSweepCoversEveryRouteAndType() {
    let w = world();
    let ts = &w.ts;
    let mut uncovered = vec![];
    let mut driven = 0;
    for e in &ts.routes {
        let p = e.path.as_str();
        if p.matches('{').count() == p.matches("{slug}").count() {
            continue;
        }
        let by_sweep = TYPES.iter().any(|(_, pl)| p.contains(&format!("/{pl}/{{id}}"))) || p.contains("{ref}");
        if by_sweep {
            driven += 1;
        } else if !EXCLUDED.iter().any(|(x, _)| *x == p) {
            uncovered.push(format!("{} {p}", e.method));
        }
    }
    assert!(uncovered.is_empty(), "[B1] routes with an id that the sweep neither drives nor excludes: {uncovered:?}");
    // Each type: read, edit, delete, restore, links add and remove. Files for three types, paying
    // a bill, a company's history, and the two routes that take a ref.
    assert!(driven >= 12 * 6 + 3 + 2 + 2, "[B19] the sweep drives only {driven} routes");
    for (x, why) in EXCLUDED {
        assert!(ts.routes.iter().any(|e| e.path == *x), "stale exclusion {x} ({why})");
    }
    // Every registered record type is in the sweep's list, and the reverse.
    let registered: std::collections::BTreeSet<&str> = fiatlife::app().records.iter().map(|r| r.name).collect();
    assert_eq!(registered, TYPES.iter().map(|(t, _)| *t).collect(), "[B1] the sweep's type list is out of date");
    // Query-string routes that take an id are driven by the sweep's own loops.
    for (pl, key, _) in ID_FILTERS {
        let rt = fiatlife::app().record_by_plural(pl).map(|r| r.filters.contains(key) || r.parent.as_ref().is_some_and(|p| p.field == *key));
        assert_eq!(rt, Some(true), "{pl}?{key} is not a filter");
    }
}
