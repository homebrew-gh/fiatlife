//! [F9] The server never writes records to relays, and the agent tools work over stdio (SCHEMA §5).
#![allow(non_snake_case)]

mod common;
use common::*;

#[tokio::test(flavor = "multi_thread")]
async fn TestInvServerNeverPublishesRecords() {
    // Nothing in this app's own code opens a connection or builds an event; the crate's only
    // outgoing Nostr traffic is notices to a channel a person set up (its SPEC).
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = 0;
    let import = src.join("import");
    for f in [&src, &import].into_iter().flat_map(|d| std::fs::read_dir(d).unwrap().flatten()).filter(|f| f.path().is_file()) {
        let text = std::fs::read_to_string(f.path()).unwrap();
        // The importer checks an export's signatures (B14: from the zip alone), so it may name events.
        let importer = f.path().starts_with(&import);
        for word in ["ws://", "wss://", "TcpStream", "reqwest", "tungstenite", "nostr::", "EventBuilder", "outbound", "30078", "sign_with"] {
            // One file may reach out, and only through the crate's clients.
            let net = f.file_name() == "net.rs";
            let allowed = importer && ["nostr::", "30078"].contains(&word) || net && word == "outbound";
            assert!(allowed || !text.contains(word), "[F9][B14] {} mentions {word}", f.path().display());
        }
        files += 1;
    }
    assert!(files >= 10, "[B19] only {files} files read");
    // Writing, editing, paying and deleting every type queues nothing that could leave the server.
    let w = world();
    let ts = &w.ts;
    let made = make_all(ts, b(&w.owner), "home", "household", 1).await;
    let bill = url("home", "bill", &of(&made, "bill"));
    let r = ts.post(&format!("{bill}/pay"), b(&w.owner), &json!({"paid_date": "2024-05-01", "amount": "1", "expected_version": 1})).await;
    assert_eq!(r.code(), 200, "{}", r.json);
    for (t, i) in made.iter().rev() {
        assert_eq!(ts.delete(&url("home", t, i), b(&w.owner)).await.code(), 204);
    }
    assert_eq!(ts.count("SELECT count(*) FROM jobs"), 0, "[F9] a record write queued a job");
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_tools_work_over_stdio() {
    use std::io::Write;
    let w = world();
    let made = make_all(&w.ts, b(&w.owner), "home", "household", 1).await;
    let (_, tok) = w.ts.mint(&w.owner, "mcp", &["read", "draft"], &["*"], &["private", "household"]);
    let company = of(&made, "company");
    let (_, _, dir) = w.ts.stop();
    let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_fiatlife"))
        .args(["mcp", "--data", dir.path().to_str().unwrap()])
        .env("FIATLIFE_MCP_TOKEN", &tok)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let calls = [
        ("list_records", json!({"household": "home", "type": "bill", "filters": {"owner": "me"}}), "Electric 1"),
        ("bills_due", json!({"household": "home", "within_days": 366}), "carried_amount"),
        ("net_worth", json!({"household": "home"}), "\\\"cash\\\":\\\"1800.25\\\""),
        ("company_history", json!({"household": "home", "company_id": company}), "118.20"),
    ];
    let mut stdin = c.stdin.take().unwrap();
    for (n, (tool, args, _)) in calls.iter().enumerate() {
        writeln!(stdin, "{}", json!({"jsonrpc": "2.0", "id": n, "method": "tools/call", "params": {"name": tool, "arguments": args}})).unwrap();
    }
    drop(stdin);
    let out = c.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), calls.len(), "{text} {}", String::from_utf8_lossy(&out.stderr));
    for (l, (tool, _, want)) in lines.iter().zip(&calls) {
        assert!(l.contains(want) && !l.contains("\"isError\":true"), "{tool}: {l}");
    }
}
