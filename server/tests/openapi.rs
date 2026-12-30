//! `docs/openapi.json` lists every route with its credential, and fails when it and the server's
//! routes drift (B §6, SCHEMA §3). After changing routes, rewrite it with:
//! `FIATLIFE_WRITE_OPENAPI=1 cargo test --test openapi`.
#![allow(non_snake_case)]

mod common;
use common::*;
use homebrew_server::testkit::{openapi_doc, openapi_drift};

fn type_of(plural: &str) -> Option<&'static str> {
    TYPES.iter().find(|(_, p)| *p == plural).map(|(t, _)| *t)
}

/// A one-line summary for each route.
fn describe(m: &str, path: &str) -> String {
    let rest = path.trim_start_matches("/api/v1");
    let parts: Vec<&str> = rest.trim_start_matches('/').split('/').collect();
    if parts.first() == Some(&"households") && parts.len() >= 3 {
        if let Some(t) = type_of(parts[2]) {
            let t = t.replace('_', " ");
            return match (m, &parts[3..]) {
                ("GET", []) => format!("List {}, with the type's filters and paging", parts[2].replace('-', " ")),
                ("POST", []) => format!("Create a {t} (a repeated external_id returns the existing one)"),
                ("GET", ["{id}"]) => format!("Read a {t}"),
                ("PATCH", ["{id}"]) => format!("Edit a {t}; expected_version must match, else 409"),
                ("DELETE", ["{id}"]) => format!("Delete a {t}: soft by default, ?hard=true removes it for good (people only)"),
                ("POST", ["{id}", "restore"]) => format!("Restore a soft-deleted {t}"),
                ("POST", ["{id}", "links"]) => format!("Link a {t} to another record"),
                ("DELETE", ["{id}", "links"]) => format!("Remove a link from a {t}"),
                ("GET", ["{id}", "files", "{file_id}"]) => format!("Download a file attached to a {t}"),
                ("PUT", ["{id}", "nomoxcel"]) => "Take a bitcoin wallet's sats from a NoMoXcel wallet ({ref}), or type them by hand again (null)".into(),
                ("GET", ["due"]) => "Bills and card minimums due within ?within_days (default 30, at most 366), overdue first, with totals by person (?owner=)".into(),
                ("POST", ["{id}", "pay"]) => "Pay a bill: adds the payment and marks the bill paid, in one write".into(),
                ("GET", ["{id}", "history"]) => "A company's bills and payments, newest first, with totals".into(),
                _ => format!("{m} {path}"),
            };
        }
    }
    let known: &[(&str, &str, &str)] = &[
        ("GET", "/health", "Liveness"),
        ("GET", "/households", "The caller's households"),
        ("POST", "/households", "Create a household"),
        ("GET", "/households/{slug}/members", "A household's members and roles"),
        ("PATCH", "/households/{slug}/members/{user_id}", "Change a member's role (owner only)"),
        ("DELETE", "/households/{slug}/members/{user_id}", "Remove a member, or leave"),
        ("GET", "/households/{slug}/invitations", "Open invitations (owner only)"),
        ("POST", "/households/{slug}/invitations", "Invite someone (owner only)"),
        ("DELETE", "/households/{slug}/invitations/{id}", "Withdraw an invitation"),
        ("POST", "/invitations/accept", "Accept an invitation"),
        ("GET", "/households/{slug}/preferences", "The household's shared settings"),
        ("PUT", "/households/{slug}/preferences", "Replace the household's shared settings"),
        ("POST", "/auth/nostr/challenge", "A sign-in challenge for a Nostr key"),
        ("POST", "/auth/nostr/verify", "Sign in with a signed Nostr challenge"),
        ("POST", "/auth/login", "Sign in with a password"),
        ("POST", "/auth/logout", "Sign out"),
        ("POST", "/auth/password-reset", "Ask for a password reset email (always the same answer)"),
        ("POST", "/auth/password-reset/confirm", "Set a new password from a reset link"),
        ("POST", "/auth/email-verify/confirm", "Confirm an email address"),
        ("POST", "/auth/device/authorize", "Start pairing a device"),
        ("POST", "/auth/device/approve", "Approve a device pairing (signed in)"),
        ("POST", "/auth/device/token", "A paired device collects its token"),
        ("GET", "/auth/tokens", "The caller's API, MCP and peer tokens"),
        ("POST", "/auth/tokens", "Mint a token"),
        ("PATCH", "/auth/tokens/{id}", "Rename or narrow a token"),
        ("DELETE", "/auth/tokens/{id}", "Revoke a token"),
        ("GET", "/me/profile", "The caller's profile"),
        ("PATCH", "/me/profile", "Edit the caller's profile (credential changes need step-up)"),
        ("GET", "/me/nostr-keys", "The caller's Nostr keys"),
        ("POST", "/me/nostr-keys", "Add a Nostr key (step-up)"),
        ("DELETE", "/me/nostr-keys/{pubkey}", "Remove a Nostr key (step-up)"),
        ("GET", "/me/devices", "Trusted devices"),
        ("DELETE", "/me/devices/{id}", "Forget a trusted device"),
        ("GET", "/households/{slug}/search", "Search the records the caller can see"),
        ("GET", "/records/{ref}", "Read any record by its ref"),
        ("GET", "/households/{slug}/changes", "The change feed for sync, from a cursor (410 means resync)"),
        ("GET", "/households/{slug}/drafts", "The caller's drafts"),
        ("POST", "/households/{slug}/drafts", "Propose a create or an edit (agents only draft)"),
        ("PUT", "/households/{slug}/drafts/{id}", "Change a draft"),
        ("DELETE", "/households/{slug}/drafts/{id}", "Discard a draft"),
        ("POST", "/households/{slug}/drafts/{id}/done", "Approve a draft: a person applies it"),
        ("GET", "/cards/{ref}", "A record's card"),
        ("POST", "/cards", "Cards for many refs; hidden ones are left out"),
        ("GET", "/links", "A record's links and the records that link to it"),
        ("POST", "/backlinks", "Another suite app says one of its records links here"),
        ("GET", "/peer-cards", "Cards from the suite's other apps"),
        ("GET", "/me/peer-tokens", "Tokens for reaching the suite's other apps"),
        ("POST", "/me/peer-tokens", "Store a token for another suite app"),
        ("DELETE", "/me/peer-tokens/{id}", "Forget a peer token"),
        ("POST", "/households/{slug}/files", "Upload a file (?expect_sha256 to check its hash)"),
        ("GET", "/me/notifications/channels", "Notification channels"),
        ("POST", "/me/notifications/channels", "Add a notification channel"),
        ("PATCH", "/me/notifications/channels/{id}", "Change a channel's events or label"),
        ("DELETE", "/me/notifications/channels/{id}", "Remove a channel"),
        ("POST", "/me/notifications/channels/{id}/test", "Send a test notice"),
        ("POST", "/me/notifications/channels/{id}/verify", "Confirm a channel with its test code"),
        ("GET", "/notifications/nostr-sender", "The server's notification key"),
        ("GET", "/admin/credentials", "Server credentials (admin)"),
        ("POST", "/admin/credentials", "Add a server credential (admin)"),
        ("PUT", "/admin/credentials/{id}", "Replace a server credential (admin)"),
        ("DELETE", "/admin/credentials/{id}", "Remove a server credential (admin)"),
        ("GET", "/households/{slug}/net-worth", "Net worth, combined and by person (?owner=me, a user id, or all)"),
        ("GET", "/households/{slug}/net-worth/history", "Net worth and each account's balance day by day (?days=1 to 1830, ?owner)"),
        ("GET", "/households/{slug}/transactions", "Bank transactions, newest first (?id, ?from, ?to, ?category or NONE, ?source, ?merchant, ?account_id, ?q, ?owner, ?limit, ?cursor)"),
        ("POST", "/households/{slug}/transactions/categorize", "Set up to 500 categories; an agent's key skips what a person chose or a rule covers"),
        ("GET", "/households/{slug}/transactions/batches", "What the caller's agents sorted, run by run"),
        ("POST", "/households/{slug}/transactions/batches/{id}/undo", "Take back one run of an agent's categories"),
        ("POST", "/households/{slug}/transactions/{id}/split", "Divide a transaction among categories, or join it again"),
        ("POST", "/households/{slug}/transactions/{id}/bill", "Say which bill a transaction paid (recording the payment), or that it paid none (taking back a payment recorded because of it)"),
        ("POST", "/households/{slug}/transactions/{id}/price", "Make what a transaction paid its bill's price, or keep the price"),
        ("GET", "/households/{slug}/transaction-rules", "The caller's merchant rules"),
        ("POST", "/households/{slug}/transaction-rules", "Make or change a merchant rule; an agent's key can't change a person's"),
        ("DELETE", "/households/{slug}/transaction-rules/{id}", "Remove a merchant rule; an agent's key can't remove a person's"),
        ("PUT", "/households/{slug}/transactions/{id}/links/{role}", "Say which CypherLog business or project (role) a payment belongs to, or that it belongs to none"),
        ("GET", "/households/{slug}/link-rules", "The caller's rules that link a merchant's payments to a CypherLog business"),
        ("POST", "/households/{slug}/link-rules", "Link a merchant's past and future payments to a CypherLog business"),
        ("DELETE", "/households/{slug}/link-rules/{id}", "Remove a link rule, and the links it made"),
        ("GET", "/linked-targets", "CypherLog's businesses or projects (?type=company or project, ?q), asked with the caller's own key"),
        ("GET", "/households/{slug}/nomoxcel-wallets", "The caller's wallets in NoMoXcel, asked with their own key, and which wallet here follows each"),
        ("GET", "/linked-payments", "The payments linked to a CypherLog business or project (?ref), for CypherLog's key only"),
        ("POST", "/households/{slug}/paycheck-drafts", "Propose a paycheck read from a paystub, or correct one (draft_id); refused unless its lines add up"),
        ("POST", "/households/{slug}/paycheck-drafts/{id}/paystub", "Attach the paystub to a paycheck waiting for review (PDF or picture, ?name)"),
        ("GET", "/households/{slug}/paycheck-drafts/{id}/paystub", "The paystub attached to a paycheck waiting for review"),
        ("POST", "/households/{slug}/statement-drafts", "Propose a bill's statement (amount, due date, billing period), or correct one (draft_id)"),
        ("POST", "/households/{slug}/statement-drafts/{id}/file", "Attach the statement to one waiting for review (PDF or picture, ?name)"),
        ("GET", "/households/{slug}/statement-drafts/{id}/file", "The file attached to a statement waiting for review"),
        ("GET", "/households/{slug}/tax-years", "The caller's W-2s and tax returns by year, and those shared with the household (people only)"),
        ("PUT", "/households/{slug}/tax-years/{year}", "Save the caller's year whole: {shared, w2s, return, files, expected_version}, version 0 for a new one"),
        ("DELETE", "/households/{slug}/tax-years/{year}", "Take away the caller's year, with its files"),
        ("GET", "/households/{slug}/tax-figures", "The tax figures saved by year, and those waiting for a person to use them"),
        ("PUT", "/households/{slug}/tax-figures/{year}", "Save a year's figures whole: {figures, sources, expected_version, draft_id?}, version 0 for a new one"),
        ("DELETE", "/households/{slug}/tax-figures/{year}", "Go back to the apps' own figures for a year"),
        ("POST", "/households/{slug}/tax-figure-drafts", "Propose a year's figures, with where they are from"),
        ("DELETE", "/households/{slug}/tax-figure-drafts/{id}", "Discard figures waiting for a person"),
        ("GET", "/households/{slug}/tax-files/{id}", "A W-2 or tax return's file"),
        ("GET", "/households/{slug}/spending", "Spending by category for each of the last ?months (default 6), and income (?owner)"),
        ("POST", "/households/{slug}/share", "Share or unshare many of the caller's own records at once"),
        ("POST", "/households/{slug}/import/export-zip", "Import an Export everything zip (household owner; ?dry_run=true writes nothing; ?timezone); answers the report"),
        ("GET", "/households/{slug}/import/runs", "The caller's past imports, newest first"),
        ("GET", "/households/{slug}/import/runs/{id}", "One past import with its report"),
        ("GET", "/households/{slug}/simplefin", "The caller's SimpleFIN connection and the accounts it last returned; never its address"),
        ("POST", "/households/{slug}/simplefin/connect", "Connect SimpleFIN with a setup token, replacing any connection the caller has"),
        ("POST", "/households/{slug}/simplefin/sync", "Fetch the caller's balances now, if the last fetch was over an hour ago"),
        ("DELETE", "/households/{slug}/simplefin", "Disconnect the caller's SimpleFIN (needs a step-up)"),
        ("GET", "/btc/price", "The latest bitcoin price, or 404 when there is none"),
    ];
    if path == "/mcp" {
        return "MCP over HTTP (JSON-RPC), for MCP tokens only".into();
    }
    known.iter().find(|(km, kp, _)| *km == m && *kp == rest).map(|(_, _, s)| s.to_string()).unwrap_or_default()
}

fn file() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/openapi.json")
}

#[tokio::test]
async fn TestOpenAPIMatchesRoutes() {
    let w = world();
    let app = fiatlife::app();
    let doc = openapi_doc(&app, &w.ts.routes, describe);
    if std::env::var("FIATLIFE_WRITE_OPENAPI").is_ok() {
        std::fs::write(file(), serde_json::to_string_pretty(&doc).unwrap() + "\n").unwrap();
    }
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(file()).expect("docs/openapi.json is missing")).expect("docs/openapi.json isn't JSON");
    let drift = openapi_drift(&stored, &w.ts.routes);
    assert!(drift.is_empty(), "docs/openapi.json and the routes drift:\n{}", drift.join("\n"));
    // Every operation says what it does.
    let mut n = 0;
    for (p, ops) in stored["paths"].as_object().unwrap() {
        for (m, op) in ops.as_object().unwrap() {
            assert!(op["summary"].as_str().is_some_and(|s| !s.is_empty() && !s.starts_with(&m.to_uppercase())), "{m} {p} has no summary");
            n += 1;
        }
    }
    assert_eq!(n, w.ts.routes.len());
    // The drift check notices a missing route, an extra one, and a changed credential.
    let mut broken = stored.clone();
    broken["paths"].as_object_mut().unwrap().remove("/api/v1/households/{slug}/goals");
    broken["paths"]["/api/v1/nosuch"] = json!({"get": {"x-access": "public"}});
    broken["paths"]["/api/v1/households/{slug}/bills/due"]["get"]["x-access"] = json!("public");
    assert_eq!(openapi_drift(&broken, &w.ts.routes).len(), 2 + 2 + 1);
}
