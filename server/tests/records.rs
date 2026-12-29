//! [B3] Import IDs never cross owners, and [B4] unknown fields survive, for all 12 types.
#![allow(non_snake_case)]

mod common;
use common::*;
use std::collections::HashMap;

fn normalize(r: &Resp) -> (u16, String) {
    let mut v = r.json.clone();
    if let Some(o) = v.as_object_mut() {
        for k in ["id", "ref", "created_utc", "updated_utc", "external_id", "name", "normalized_name", "due_date"] {
            if o.contains_key(k) {
                o.insert(k.into(), json!("_"));
            }
        }
    }
    (r.code(), v.to_string())
}

#[tokio::test]
async fn TestInvExternalIDNoCrossOwner() {
    let w = world();
    let ts = &w.ts;
    let hh: HashMap<&'static str, String> = make_all(ts, b(&w.owner), "home", "household", 1).await.into_iter().collect();
    let away: HashMap<&'static str, String> = make_all(ts, b(&w.stranger), "away", "household", 2).await.into_iter().collect();
    let (_, narrow) = ts.mint(&w.owner, "api", &["read", "draft", "write"], &["*"], &["household"]);
    let k = std::cell::Cell::new(100);
    // Create one, answering (status, id, comparable text). The one-per-person types make room first.
    let make = |cred: String, slug: &'static str, t: &'static str, vis: &'static str, ext: String| {
        k.set(k.get() + 1);
        let mut body = body_for(t, if slug == "home" { &hh } else { &away }, k.get());
        if !CHILDREN.contains(&t) {
            body["visibility"] = json!(vis);
        }
        body["external_id"] = json!(ext);
        async move { ts.post(&format!("/api/v1/households/{slug}/{}", plural(t)), Cred::Bearer(&cred), &body).await }
    };
    let mut n = 0;
    for (t, _) in TYPES {
        let vis = if ALWAYS_SHARED.contains(t) { "household" } else { "private" };
        let ext = format!("client:{t}");
        let table = fiatlife::app().record(t).unwrap().table;
        if ONE_EACH.contains(t) {
            ts.sql(|c| c.execute(&format!("UPDATE {table} SET external_id = ?1 WHERE creator_user_id = ?2"), [&ext, &w.owner.id]).unwrap());
        } else {
            let a = make(w.owner.session.clone(), "home", t, vis, ext.clone()).await;
            assert_eq!(a.code(), 201, "{t}: {}", a.json);
        }
        let row = |who: &Person| ts.sql(|c| c.query_row(&format!("SELECT id FROM {table} WHERE external_id = ?1 AND creator_user_id = ?2"), [&ext, &who.id], |r| r.get::<_, String>(0)).unwrap());
        let mine = row(&w.owner);
        for (who, slug) in [(&w.member, "home"), (&w.reader, "home"), (&w.stranger, "away")] {
            let drop_new = || {
                if ONE_EACH.contains(t) {
                    ts.sql(|c| c.execute(&format!("DELETE FROM {table} WHERE owner_user_id = ?1 AND id NOT IN (SELECT ?2)"), [&who.id, &away.get(t).cloned().unwrap_or_default()]).unwrap());
                }
            };
            drop_new();
            let x = make(who.session.clone(), slug, t, vis, ext.clone()).await;
            drop_new();
            let y = make(who.session.clone(), slug, t, vis, format!("client:fresh:{}", k.get())).await;
            drop_new();
            assert_eq!(normalize(&x), normalize(&y), "[B3] {} creating a {t} with the owner's import id", who.username);
            assert_ne!(x.json["id"], json!(mine), "[B3]");
            n += 1;
        }
        assert_eq!(row(&w.owner), mine, "[B3] {t}: the owner's record was touched");
        // The owner's own retry returns it; their household-only token learns nothing about a private one.
        let r = make(w.owner.session.clone(), "home", t, vis, ext.clone()).await;
        assert_eq!((r.code(), r.json["id"].clone()), (200, json!(mine)), "[B3] {t}: retry");
        let r = make(narrow.clone(), "home", t, "household", ext.clone()).await;
        let hidden = !ALWAYS_SHARED.contains(t) && !CHILDREN.contains(t) && !ONE_EACH.contains(t);
        if hidden {
            assert_eq!((r.code(), r.json.clone()), (409, json!({"error": "conflict"})), "[B3] {t}: narrower token");
        } else {
            assert_eq!((r.code(), r.json["id"].clone()), (200, json!(mine)), "[B3] {t}");
        }
        n += 2;
    }
    assert!(n >= 12 * 5, "[B19] only {n} import-ID checks ran");
}

#[tokio::test]
async fn TestInvUnknownFieldsSurvive() {
    let w = world();
    let ts = &w.ts;
    let made = make_all(ts, b(&w.owner), "home", "household", 1).await;
    let future = json!({"keep": ["me", 1, {"deep": true}]});
    let url = |t: &str, i: &str| format!("/api/v1/households/home/{}/{i}", plural(t));
    let ver = |t: &str, i: &str| {
        let tbl = fiatlife::app().record(t).unwrap().table;
        ts.count(&format!("SELECT version FROM {tbl} WHERE id = '{i}'"))
    };
    // Plant unknown fields on every record, through the API and straight in the row.
    for (t, i) in &made {
        let r = ts.patch(&url(t, i), b(&w.owner), &json!({"expected_version": ver(t, i), "x_future": future, "x_plain": format!("plain {t}")})).await;
        assert_eq!(r.code(), 200, "{t}: {}", String::from_utf8_lossy(&r.body));
        let tbl = fiatlife::app().record(t).unwrap().table;
        ts.sql(|c| c.execute(&format!("UPDATE {tbl} SET extensions_json = json_set(extensions_json, '$.x_db', json('{{\"from\":\"db\"}}')) WHERE id = ?1"), [i]).unwrap());
    }
    // Every kind of rewrite: edits, links, files, parent narrowing and widening (which rewrite
    // every child), soft delete and restore, draft approval.
    let mut rewrites = 0;
    for (t, i) in &made {
        let mut bodies = vec![json!({"x_other": 1}), json!({"files": []})];
        if !CHILDREN.contains(t) {
            bodies.push(json!({"links": [{"ref": "cypherlog:item:1"}]}));
        }
        for body in bodies {
            let mut b2 = body.clone();
            b2["expected_version"] = json!(ver(t, i));
            let r = ts.patch(&url(t, i), b(&w.owner), &b2).await;
            assert_eq!(r.code(), 200, "{t} {body}: {}", String::from_utf8_lossy(&r.body));
            rewrites += 1;
        }
        // An approved edit draft (drafts may change known fields only) keeps the unknown ones.
        let app = fiatlife::app();
        let rt = app.record(t).unwrap();
        let text = ["notes", "note", "name", "period_month"].into_iter().find(|k| rt.field(k).is_some()).unwrap_or_else(|| panic!("{t} has no text field"));
        let d = ts.post("/api/v1/households/home/drafts", b(&w.owner), &json!({"record_type": t, "target_id": i, "content": {text: if text == "period_month" { "2024-06" } else { "from a draft" }}})).await;
        assert_eq!(d.code(), 201, "{t}: {}", String::from_utf8_lossy(&d.body));
        let r = ts.post(&format!("/api/v1/households/home/drafts/{}/done", id(&d.json)), b(&w.owner), &json!({})).await;
        assert_eq!(r.code(), 200, "{t} approve: {}", String::from_utf8_lossy(&r.body));
        rewrites += 1;
    }
    // Narrowing a parent rewrites its children (paychecks and pay changes with their settings).
    for t in ["company", "bank_account", "credit_account", "btc_wallet", "cash_holding", "goal", "paycheck_settings"] {
        let i = of(&made, t);
        for vis in ["private", "household"] {
            let r = ts.patch(&url(t, &i), b(&w.owner), &json!({"expected_version": ver(t, &i), "visibility": vis})).await;
            assert_eq!(r.code(), 200, "{t} -> {vis}: {}", String::from_utf8_lossy(&r.body));
            rewrites += 1;
        }
    }
    for t in ["bill", "paycheck_settings", "goal"] {
        let i = of(&made, t);
        assert_eq!(ts.delete(&url(t, &i), b(&w.owner)).await.code(), 204);
        assert_eq!(ts.post(&format!("{}/restore", url(t, &i)), b(&w.owner), &json!({})).await.code(), 200);
        rewrites += 2;
    }
    // Every record kept all three, read back, in the feed and in the export.
    let (items, _, _) = ts.feed_all(b(&w.member), "home", 500).await;
    for (t, i) in &made {
        let g = ts.get(&url(t, i), b(&w.member)).await;
        assert_eq!(g.code(), 200, "{t}");
        assert_eq!(g.json["x_future"], future, "[B4] {t} lost x_future: {}", g.json);
        assert_eq!(g.json["x_db"], json!({"from": "db"}), "[B4] {t} lost x_db");
        assert_eq!(g.json["x_plain"], json!(format!("plain {t}")), "[B4] {t} lost x_plain");
        let f = items.iter().find(|it| it["id"] == json!(i)).unwrap_or_else(|| panic!("{t} not in the feed"));
        assert_eq!(f["x_future"], future, "[B4] {t} lost x_future in the feed");
    }
    // A create draft's unknown fields come through approval. (Exported first: making room for the
    // one-per-person drafts removes those rows.)
    let out = homebrew_server::testkit::TempDir::new("export");
    let dest = out.path().join("x");
    homebrew_server::backup::export(&ts.state, &w.owner.username, &dest).await.unwrap();
    let text = std::fs::read_to_string(dest.join("export.json")).unwrap();
    for (t, _) in TYPES {
        assert!(text.contains(&format!("plain {t}")), "[B4] the export lost {t}'s unknown field");
    }
    let parents: HashMap<&'static str, String> = made.iter().cloned().collect();
    for (t, _) in TYPES {
        let person = ts.person(&format!("drafter{}", t.replace('_', "")), false);
        ts.join(&w.home, &person, "contributor");
        if *t == "monthly_budget" {
            ts.sql(|c| c.execute("DELETE FROM monthly_budgets", []).unwrap()); // one per household
        }
        let mut content = body_for(t, &parents, 50);
        content["x_from_draft"] = json!({"t": t});
        let d = ts.post("/api/v1/households/home/drafts", b(&person), &json!({"record_type": t, "content": content})).await;
        assert_eq!(d.code(), 201, "{t}: {}", String::from_utf8_lossy(&d.body));
        let r = ts.post(&format!("/api/v1/households/home/drafts/{}/done", id(&d.json)), b(&person), &json!({})).await;
        assert_eq!(r.code(), 200, "{t}: {}", String::from_utf8_lossy(&r.body));
        let g = ts.get(&url(t, &id(&r.json)), b(&person)).await;
        assert_eq!(g.json["x_from_draft"], json!({"t": t}), "[B4] a create draft's unknown field was lost on {t}");
    }
    // Known fields always win over an unknown key of the same name.
    let r = ts.post("/api/v1/households/home/goals", b(&w.owner), &json!({"name": "Real", "extensions": {"name": "fake"}})).await;
    assert_eq!(r.json["name"], "Real");
    assert!(rewrites >= 12 * 3 + 20, "[B19] only {rewrites} rewrites ran");
}
