//! Relay reads for the data export: every event of the given kinds by the
//! user, from one relay, captured byte-for-byte as the relay sent it.
//!
//! This is stricter than the app's sync path (`nostr_support`):
//! - it speaks raw WebSocket for every relay (ws://, wss://, private TLS), so
//!   the exact JSON text of each event survives for `raw.jsonl`;
//! - it pages with `until` until a page brings nothing new, so a relay whose
//!   own cap is below our `limit` cannot end the read early (see
//!   `docs/RELAY_SYNC_RELIABILITY.md`);
//! - a page without EOSE, a closed subscription, a dropped connection, a page
//!   cap that may hide events sharing one second, or running out of pages all
//!   mark the relay incomplete with a reason, instead of a log line.
//!
//! It is read-only: the only things sent are REQ, CLOSE and NIP-42 AUTH.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use anyhow::{anyhow, Context};
use futures_util::{SinkExt, StreamExt};
use nostr::{Event, EventId, JsonUtil, Keys, PublicKey};
use serde_json::value::RawValue;
use tokio::time::{timeout, Instant};
use tokio_tungstenite::tungstenite::Message;

use crate::config::resolve_relay_url;
use crate::relay_raw::{build_auth_event_json, connect, RelayConnectOptions, WsStream};

/// One event exactly as received, plus its parsed and verified form.
#[derive(Debug, Clone)]
pub struct RawEvent {
    pub raw: String,
    pub event: Event,
}

#[derive(Debug, Clone, Copy)]
pub struct FetchTuning {
    pub insecure_tls: bool,
    /// How long to wait for a NIP-42 challenge after connecting.
    pub auth_wait: Duration,
    /// How long one page may take to reach EOSE.
    pub page_timeout: Duration,
    pub page_limit: usize,
    pub max_pages: usize,
}

impl FetchTuning {
    pub fn for_export(insecure_tls: bool) -> Self {
        Self {
            insecure_tls,
            auth_wait: Duration::from_secs(5),
            page_timeout: Duration::from_secs(60),
            page_limit: 500,
            max_pages: 2000,
        }
    }
}

/// An event the relay sent that is not exported, and why.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RejectedEvent {
    pub event_id: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct RelayFetchResult {
    /// As configured in Settings.
    pub url: String,
    /// What was actually dialled (StartOS rewrites some hosts).
    pub resolved_url: String,
    /// Unique by event id, in the order first received.
    pub events: Vec<RawEvent>,
    /// Unique events received per kind.
    pub per_kind: BTreeMap<u16, usize>,
    /// False when anything below may have hidden events.
    pub complete: bool,
    pub errors: Vec<String>,
    pub rejected: Vec<RejectedEvent>,
}

/// What to do after a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageStep {
    /// Ask again with this `until`. `truncation` is set when the page was a full
    /// page of one second that brought nothing new: events at that second
    /// beyond the relay's cap cannot be reached by `until` paging.
    Continue {
        until: u64,
        truncation: Option<String>,
    },
    Done,
}

/// Decide the next `until` from one page's `created_at` values.
///
/// - an empty page ends the read;
/// - a page with new events continues from its oldest second (`until` is
///   inclusive; overlap is deduped by id);
/// - a page with nothing new steps one second back, flagging possible
///   truncation when the whole page sat on one second and was as long as the
///   longest page seen (the relay's apparent cap).
pub fn next_page(created_ats: &[u64], new_count: usize, max_page_len_seen: usize) -> PageStep {
    let Some(&oldest) = created_ats.iter().min() else {
        return PageStep::Done;
    };
    if new_count > 0 {
        return PageStep::Continue {
            until: oldest,
            truncation: None,
        };
    }
    if oldest == 0 {
        return PageStep::Done;
    }
    let one_second = created_ats.iter().all(|&t| t == oldest);
    let truncation = (one_second
        && created_ats.len() > 1
        && created_ats.len() >= max_page_len_seen)
        .then(|| {
            format!(
                "{} events share created_at {oldest}, the relay's page cap; \
                 more events at that second may exist that paging by time cannot reach",
                created_ats.len()
            )
        });
    PageStep::Continue {
        until: oldest - 1,
        truncation,
    }
}

struct RelaySession<'a> {
    ws: WsStream,
    keys: &'a Keys,
    /// The URL used in NIP-42 AUTH events.
    relay_url: String,
    auth_sent: bool,
    sub_seq: u64,
    tuning: FetchTuning,
}

struct Page {
    frames: Vec<String>,
    eose: bool,
}

fn json_str(raw: &RawValue) -> Option<String> {
    serde_json::from_str::<String>(raw.get()).ok()
}

impl RelaySession<'_> {
    async fn read(&mut self, wait: Duration) -> anyhow::Result<Option<Message>> {
        if wait.is_zero() {
            return Ok(None);
        }
        match timeout(wait, self.ws.next()).await {
            Ok(Some(Ok(msg))) => Ok(Some(msg)),
            Ok(Some(Err(e))) => Err(anyhow!("websocket: {e}")),
            Ok(None) => Err(anyhow!("relay closed the connection")),
            Err(_) => Ok(None),
        }
    }

    async fn answer_auth(&mut self, challenge: &str) -> anyhow::Result<()> {
        let auth = build_auth_event_json(self.keys, &self.relay_url, challenge)?;
        self.ws
            .send(Message::Text(format!(r#"["AUTH",{auth}]"#).into()))
            .await
            .context("send AUTH")?;
        self.auth_sent = true;
        Ok(())
    }

    /// Wait up to `wait` for a NIP-42 challenge and answer it. Returns early
    /// once answered; a silent relay simply needs no auth.
    async fn await_auth(&mut self, wait: Duration) -> anyhow::Result<()> {
        let deadline = Instant::now() + wait;
        while !self.auth_sent {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let Some(msg) = self.read(remaining).await? else {
                break;
            };
            let Message::Text(text) = msg else { continue };
            let Ok(arr) = serde_json::from_str::<Vec<&RawValue>>(&text) else {
                continue;
            };
            if arr.first().and_then(|v| json_str(v)).as_deref() == Some("AUTH") {
                if let Some(challenge) = arr.get(1).and_then(|v| json_str(v)) {
                    self.answer_auth(&challenge).await?;
                }
            }
        }
        // Give the relay a moment to record the AUTH before the first REQ.
        if self.auth_sent {
            let settle = Instant::now() + Duration::from_millis(300);
            loop {
                let remaining = settle.saturating_duration_since(Instant::now());
                if self.read(remaining).await?.is_none() {
                    break;
                }
            }
        }
        Ok(())
    }

    async fn req_page(&mut self, filter: &serde_json::Value) -> anyhow::Result<Page> {
        let mut retried_after_auth = false;
        'request: loop {
            self.sub_seq += 1;
            let sub = format!("fiatlife-export-{}", self.sub_seq);
            let req = serde_json::json!(["REQ", sub, filter]).to_string();
            self.ws
                .send(Message::Text(req.into()))
                .await
                .context("send REQ")?;

            let mut frames = Vec::new();
            let deadline = Instant::now() + self.tuning.page_timeout;
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let Some(msg) = self.read(remaining).await? else {
                    // Timed out before EOSE.
                    self.close_sub(&sub).await;
                    return Ok(Page {
                        frames,
                        eose: false,
                    });
                };
                let Message::Text(text) = msg else { continue };
                let Ok(arr) = serde_json::from_str::<Vec<&RawValue>>(&text) else {
                    continue;
                };
                let label = arr.first().and_then(|v| json_str(v)).unwrap_or_default();
                let for_us = arr.get(1).and_then(|v| json_str(v)).as_deref() == Some(sub.as_str());
                match label.as_str() {
                    "EVENT" if for_us => {
                        if let Some(ev) = arr.get(2) {
                            frames.push(ev.get().to_string());
                        }
                    }
                    "EOSE" if for_us => {
                        self.close_sub(&sub).await;
                        return Ok(Page { frames, eose: true });
                    }
                    "CLOSED" if for_us => {
                        let reason = arr.get(2).and_then(|v| json_str(v)).unwrap_or_default();
                        if reason.starts_with("auth-required") && !retried_after_auth {
                            retried_after_auth = true;
                            if !self.auth_sent {
                                self.await_auth(self.tuning.auth_wait).await?;
                            }
                            if self.auth_sent {
                                continue 'request;
                            }
                        }
                        return Err(anyhow!("relay closed the subscription: {reason}"));
                    }
                    "AUTH" => {
                        if let Some(challenge) = arr.get(1).and_then(|v| json_str(v)) {
                            self.answer_auth(&challenge).await?;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    async fn close_sub(&mut self, sub: &str) {
        let close = serde_json::json!(["CLOSE", sub]).to_string();
        let _ = self.ws.send(Message::Text(close.into())).await;
    }
}

fn validate(raw: &str, pubkey: &PublicKey, kind: u16) -> Result<Event, RejectedEvent> {
    let event = Event::from_json(raw).map_err(|e| RejectedEvent {
        event_id: None,
        reason: format!("unparseable event: {e}"),
    })?;
    let id = Some(event.id.to_hex());
    if event.verify().is_err() {
        return Err(RejectedEvent {
            event_id: id,
            reason: "id or signature does not verify".into(),
        });
    }
    if event.pubkey != *pubkey {
        return Err(RejectedEvent {
            event_id: id,
            reason: format!("signed by {}, not by you", event.pubkey.to_hex()),
        });
    }
    if event.kind.as_u16() != kind {
        return Err(RejectedEvent {
            event_id: id,
            reason: format!(
                "kind {} returned for a kind-{kind} query",
                event.kind.as_u16()
            ),
        });
    }
    Ok(event)
}

fn created_at_of(raw: &str) -> Option<u64> {
    #[derive(serde::Deserialize)]
    struct Ts {
        created_at: u64,
    }
    serde_json::from_str::<Ts>(raw).ok().map(|t| t.created_at)
}

async fn fetch_kind(
    session: &mut RelaySession<'_>,
    kind: u16,
    seen: &mut HashSet<EventId>,
    rejected_seen: &mut HashSet<(Option<String>, String)>,
    result: &mut RelayFetchResult,
) -> anyhow::Result<()> {
    let pubkey = session.keys.public_key();
    let tuning = session.tuning;
    let mut until: Option<u64> = None;
    let mut max_len = 0usize;
    for page_index in 0..tuning.max_pages {
        let mut filter = serde_json::json!({
            "authors": [pubkey.to_hex()],
            "kinds": [kind],
            "limit": tuning.page_limit,
        });
        if let Some(until) = until {
            filter["until"] = serde_json::json!(until);
        }
        let page = session.req_page(&filter).await?;
        let mut created_ats = Vec::with_capacity(page.frames.len());
        let mut new_count = 0usize;
        for raw in page.frames {
            if let Some(ts) = created_at_of(&raw) {
                created_ats.push(ts);
            }
            match validate(&raw, &pubkey, kind) {
                Ok(event) => {
                    if seen.insert(event.id) {
                        new_count += 1;
                        *result.per_kind.entry(kind).or_insert(0) += 1;
                        result.events.push(RawEvent { raw, event });
                    }
                }
                Err(rejected) => {
                    if rejected_seen.insert((rejected.event_id.clone(), rejected.reason.clone())) {
                        result.rejected.push(rejected);
                    }
                }
            }
        }
        if !page.eose {
            return Err(anyhow!(
                "page {} got no EOSE within {}s ({} events received on it)",
                page_index + 1,
                tuning.page_timeout.as_secs(),
                created_ats.len()
            ));
        }
        max_len = max_len.max(created_ats.len());
        match next_page(&created_ats, new_count, max_len) {
            PageStep::Done => return Ok(()),
            PageStep::Continue {
                until: next,
                truncation,
            } => {
                if let Some(warning) = truncation {
                    result.complete = false;
                    result.errors.push(format!("kind {kind}: {warning}"));
                }
                // A page with nothing new must move the cursor back, even if
                // the relay returns events newer than the `until` it was given.
                let next = match until {
                    Some(prev) if new_count == 0 && next >= prev => match prev.checked_sub(1) {
                        Some(stepped) => stepped,
                        None => return Ok(()),
                    },
                    _ => next,
                };
                until = Some(next);
            }
        }
    }
    Err(anyhow!(
        "stopped after {} pages; more events may exist",
        tuning.max_pages
    ))
}

/// Read every event of `kinds` by the user from one relay. Never fails: what
/// went wrong is in `errors`, and `complete` is false whenever events may be
/// missing.
pub async fn fetch_relay(
    keys: &Keys,
    relay_url: &str,
    kinds: &[u16],
    tuning: FetchTuning,
) -> RelayFetchResult {
    let resolved = resolve_relay_url(relay_url);
    let mut result = RelayFetchResult {
        url: relay_url.to_string(),
        resolved_url: resolved.clone(),
        events: Vec::new(),
        per_kind: kinds.iter().map(|&k| (k, 0)).collect(),
        complete: true,
        errors: Vec::new(),
        rejected: Vec::new(),
    };
    let opts = RelayConnectOptions {
        insecure_tls: tuning.insecure_tls,
    };
    let ws = match connect(&resolved, opts).await {
        Ok(ws) => ws,
        Err(e) => {
            result.complete = false;
            result.errors.push(format!("{e}"));
            return result;
        }
    };
    let mut session = RelaySession {
        ws,
        keys,
        relay_url: resolved,
        auth_sent: false,
        sub_seq: 0,
        tuning,
    };
    if let Err(e) = session.await_auth(tuning.auth_wait).await {
        result.complete = false;
        result.errors.push(format!("{e}"));
        return result;
    }
    let mut seen = HashSet::new();
    let mut rejected_seen = HashSet::new();
    for &kind in kinds {
        if let Err(e) = fetch_kind(
            &mut session,
            kind,
            &mut seen,
            &mut rejected_seen,
            &mut result,
        )
        .await
        {
            result.complete = false;
            result.errors.push(format!("kind {kind}: {e}"));
        }
    }
    let _ = session.ws.close(None).await;
    result
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use futures_util::{SinkExt, StreamExt};
    use nostr::{EventBuilder, JsonUtil, Kind, Tag, Timestamp};
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::Message;

    /// A stored event on the fake relay: the exact text it sends.
    #[derive(Clone)]
    pub(crate) struct Stored {
        pub raw: String,
        pub kind: u16,
        pub created_at: u64,
        pub id: String,
    }

    impl Stored {
        pub(crate) fn from_event(event: &Event) -> Self {
            Self::with_raw(event, event.as_json())
        }

        pub(crate) fn with_raw(event: &Event, raw: String) -> Self {
            Self {
                raw,
                kind: event.kind.as_u16(),
                created_at: event.created_at.as_secs(),
                id: event.id.to_hex(),
            }
        }
    }

    #[derive(Clone, Default)]
    pub(crate) struct FakeRelay {
        pub events: Vec<Stored>,
        /// The relay's own per-REQ cap (0 = none).
        pub cap: usize,
        pub require_auth: bool,
        pub never_eose: bool,
        /// Drop the connection after this many REQs (0 = never).
        pub drop_after_reqs: usize,
    }

    impl FakeRelay {
        /// Serve on 127.0.0.1; returns the ws:// URL and a REQ counter.
        pub(crate) async fn spawn(self) -> (String, Arc<AtomicUsize>) {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let reqs = Arc::new(AtomicUsize::new(0));
            let relay = Arc::new(self);
            let counter = reqs.clone();
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let relay = relay.clone();
                    let counter = counter.clone();
                    tokio::spawn(async move {
                        let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                            return;
                        };
                        relay.serve(ws, counter).await;
                    });
                }
            });
            (format!("ws://{addr}"), reqs)
        }

        async fn serve(
            &self,
            mut ws: tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
            reqs: Arc<AtomicUsize>,
        ) {
            let challenge = "fake-challenge";
            let mut authed = !self.require_auth;
            if self.require_auth {
                let _ = ws
                    .send(Message::Text(format!(r#"["AUTH","{challenge}"]"#).into()))
                    .await;
            }
            let mut served = 0usize;
            while let Some(Ok(msg)) = ws.next().await {
                let Message::Text(text) = msg else { continue };
                let arr: serde_json::Value = serde_json::from_str(&text).unwrap();
                match arr[0].as_str().unwrap() {
                    "AUTH" => {
                        let ev = Event::from_json(arr[1].to_string()).unwrap();
                        ev.verify().unwrap();
                        let ok = ev.kind.as_u16() == 22242
                            && ev.tags.iter().any(|t| {
                                let v = t.clone().to_vec();
                                v.first().map(String::as_str) == Some("challenge")
                                    && v.get(1).map(String::as_str) == Some(challenge)
                            });
                        authed = ok;
                        let reply = serde_json::json!(["OK", ev.id.to_hex(), ok, ""]);
                        let _ = ws.send(Message::Text(reply.to_string().into())).await;
                    }
                    "REQ" => {
                        served += 1;
                        reqs.fetch_add(1, Ordering::SeqCst);
                        let sub = arr[1].as_str().unwrap().to_string();
                        if !authed {
                            let closed =
                                serde_json::json!(["CLOSED", sub, "auth-required: sign in"]);
                            let _ = ws.send(Message::Text(closed.to_string().into())).await;
                            continue;
                        }
                        if self.drop_after_reqs > 0 && served > self.drop_after_reqs {
                            return;
                        }
                        let filter = &arr[2];
                        let kinds: Vec<u64> = filter["kinds"]
                            .as_array()
                            .map(|a| a.iter().filter_map(|v| v.as_u64()).collect())
                            .unwrap_or_default();
                        let until = filter["until"].as_u64().unwrap_or(u64::MAX);
                        let limit = filter["limit"].as_u64().unwrap_or(u64::MAX) as usize;
                        let mut hits: Vec<&Stored> = self
                            .events
                            .iter()
                            .filter(|e| kinds.contains(&(e.kind as u64)) && e.created_at <= until)
                            .collect();
                        hits.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
                        let mut take = limit;
                        if self.cap > 0 {
                            take = take.min(self.cap);
                        }
                        for e in hits.into_iter().take(take) {
                            let frame = format!(r#"["EVENT","{sub}",{}]"#, e.raw);
                            if ws.send(Message::Text(frame.into())).await.is_err() {
                                return;
                            }
                        }
                        if !self.never_eose {
                            let eose = serde_json::json!(["EOSE", sub]);
                            let _ = ws.send(Message::Text(eose.to_string().into())).await;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub(crate) fn fast_tuning() -> FetchTuning {
        FetchTuning {
            insecure_tls: false,
            auth_wait: Duration::from_millis(300),
            page_timeout: Duration::from_secs(2),
            page_limit: 500,
            max_pages: 200,
        }
    }

    pub(crate) fn app_event(keys: &Keys, d_tag: &str, content: &str, created_at: u64) -> Event {
        EventBuilder::new(Kind::Custom(30078), content)
            .tag(Tag::identifier(d_tag))
            .custom_created_at(Timestamp::from(created_at))
            .sign_with_keys(keys)
            .unwrap()
    }

    /// Same event, serialized with reversed key order and extra spaces: still
    /// valid, but not what `as_json()` would produce.
    pub(crate) fn odd_json(event: &Event) -> String {
        let v: serde_json::Value = serde_json::from_str(&event.as_json()).unwrap();
        let obj = v.as_object().unwrap();
        let mut parts: Vec<String> = obj.iter().map(|(k, v)| format!("\"{k}\" : {v}")).collect();
        parts.reverse();
        format!("{{ {} }}", parts.join(" , "))
    }

    #[test]
    fn next_page_ends_on_empty_page() {
        assert_eq!(next_page(&[], 0, 100), PageStep::Done);
    }

    #[test]
    fn next_page_continues_from_oldest_while_new_events_arrive() {
        // Short page (below our limit) still continues: the relay's own cap
        // may be lower than ours.
        assert_eq!(
            next_page(&[300, 200, 150], 3, 3),
            PageStep::Continue {
                until: 150,
                truncation: None
            }
        );
    }

    #[test]
    fn next_page_steps_back_one_second_when_nothing_is_new() {
        assert_eq!(
            next_page(&[150, 150], 0, 100),
            PageStep::Continue {
                until: 149,
                truncation: None
            }
        );
    }

    #[test]
    fn next_page_flags_a_full_page_stuck_on_one_second() {
        match next_page(&[150; 100], 0, 100) {
            PageStep::Continue {
                until: 149,
                truncation: Some(msg),
            } => {
                assert!(msg.contains("150"), "{msg}");
            }
            other => panic!("expected truncation warning, got {other:?}"),
        }
    }

    #[test]
    fn next_page_stops_at_time_zero() {
        assert_eq!(next_page(&[0, 0], 0, 100), PageStep::Done);
    }

    #[tokio::test]
    async fn pages_past_a_relay_cap_and_keeps_raw_bytes() {
        let keys = Keys::generate();
        let mut stored = Vec::new();
        let mut expected = HashSet::new();
        for i in 0..250u64 {
            let ev = app_event(&keys, &format!("fiatlife/bill/{i}"), "c", 1_000 + i);
            expected.insert(odd_json(&ev));
            stored.push(Stored::with_raw(&ev, odd_json(&ev)));
        }
        let (url, reqs) = FakeRelay {
            events: stored,
            cap: 100,
            ..Default::default()
        }
        .spawn()
        .await;

        let got = fetch_relay(&keys, &url, &[30078], fast_tuning()).await;

        assert!(got.complete, "errors: {:?}", got.errors);
        assert!(got.errors.is_empty());
        assert_eq!(
            got.events.len(),
            250,
            "all events despite a 100-event relay cap"
        );
        assert_eq!(got.per_kind.get(&30078), Some(&250));
        let raws: HashSet<String> = got.events.iter().map(|e| e.raw.clone()).collect();
        assert_eq!(raws, expected, "raw text is exactly what the relay sent");
        assert!(reqs.load(Ordering::SeqCst) >= 3, "needed several pages");
    }

    #[tokio::test]
    async fn fetches_each_kind_requested() {
        let keys = Keys::generate();
        let app = app_event(&keys, "fiatlife/goal/1", "c", 100);
        let del = EventBuilder::new(Kind::Custom(5), "")
            .tag(
                Tag::parse(["a", &format!("30078:{}:fiatlife/goal/1", keys.public_key())]).unwrap(),
            )
            .custom_created_at(Timestamp::from(200))
            .sign_with_keys(&keys)
            .unwrap();
        let (url, _) = FakeRelay {
            events: vec![Stored::from_event(&app), Stored::from_event(&del)],
            ..Default::default()
        }
        .spawn()
        .await;

        let got = fetch_relay(&keys, &url, &[30078, 5], fast_tuning()).await;
        assert!(got.complete, "{:?}", got.errors);
        assert_eq!(got.per_kind.get(&30078), Some(&1));
        assert_eq!(got.per_kind.get(&5), Some(&1));
    }

    #[tokio::test]
    async fn answers_nip42_auth_then_reads() {
        let keys = Keys::generate();
        let ev = app_event(&keys, "fiatlife/salary", "c", 100);
        let (url, _) = FakeRelay {
            events: vec![Stored::from_event(&ev)],
            require_auth: true,
            ..Default::default()
        }
        .spawn()
        .await;

        let got = fetch_relay(&keys, &url, &[30078], fast_tuning()).await;
        assert!(got.complete, "{:?}", got.errors);
        assert_eq!(got.events.len(), 1);
    }

    #[tokio::test]
    async fn missing_eose_is_reported_and_received_events_kept() {
        let keys = Keys::generate();
        let ev = app_event(&keys, "fiatlife/salary", "c", 100);
        let (url, _) = FakeRelay {
            events: vec![Stored::from_event(&ev)],
            never_eose: true,
            ..Default::default()
        }
        .spawn()
        .await;

        let got = fetch_relay(&keys, &url, &[30078], fast_tuning()).await;
        assert!(!got.complete);
        assert!(
            got.errors.iter().any(|e| e.contains("EOSE")),
            "errors: {:?}",
            got.errors
        );
        assert_eq!(got.events.len(), 1, "what did arrive is still exported");
    }

    #[tokio::test]
    async fn a_dropped_connection_mid_read_is_reported() {
        let keys = Keys::generate();
        let events: Vec<Stored> = (0..30u64)
            .map(|i| {
                Stored::from_event(&app_event(
                    &keys,
                    &format!("fiatlife/bill/{i}"),
                    "c",
                    100 + i,
                ))
            })
            .collect();
        let (url, _) = FakeRelay {
            events,
            cap: 10,
            drop_after_reqs: 1,
            ..Default::default()
        }
        .spawn()
        .await;

        let got = fetch_relay(&keys, &url, &[30078], fast_tuning()).await;
        assert!(!got.complete);
        assert!(!got.errors.is_empty());
        assert_eq!(got.events.len(), 10, "first page kept");
    }

    #[tokio::test]
    async fn unreachable_relay_is_reported() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let keys = Keys::generate();

        let got = fetch_relay(&keys, &format!("ws://{addr}"), &[30078], fast_tuning()).await;
        assert!(!got.complete);
        assert!(!got.errors.is_empty());
        assert!(got.events.is_empty());
    }

    #[tokio::test]
    async fn one_second_overflow_is_reported_as_incomplete() {
        let keys = Keys::generate();
        let events: Vec<Stored> = (0..150u64)
            .map(|i| Stored::from_event(&app_event(&keys, &format!("fiatlife/bill/{i}"), "c", 500)))
            .collect();
        let (url, _) = FakeRelay {
            events,
            cap: 100,
            ..Default::default()
        }
        .spawn()
        .await;

        let got = fetch_relay(&keys, &url, &[30078], fast_tuning()).await;
        assert!(
            !got.complete,
            "150 events in one second behind a 100 cap cannot all be read"
        );
        assert!(
            got.errors.iter().any(|e| e.contains("500")),
            "{:?}",
            got.errors
        );
    }

    #[tokio::test]
    async fn rejects_foreign_wrong_kind_and_forged_events() {
        let keys = Keys::generate();
        let other = Keys::generate();
        let good = app_event(&keys, "fiatlife/bill/1", "c", 100);
        let foreign = app_event(&other, "fiatlife/bill/2", "c", 101);
        let forged_raw = good
            .as_json()
            .replace("\"content\":\"c\"", "\"content\":\"tampered\"");
        assert_ne!(forged_raw, good.as_json());
        let wrong_kind = EventBuilder::new(Kind::Custom(1), "hi")
            .custom_created_at(Timestamp::from(102))
            .sign_with_keys(&keys)
            .unwrap();
        let mut forged = Stored::from_event(&good);
        forged.raw = forged_raw;
        forged.created_at = 99;
        forged.id = "0".repeat(64);
        let mut wrong = Stored::from_event(&wrong_kind);
        wrong.kind = 30078; // the relay misfiles it under our query
        let (url, _) = FakeRelay {
            events: vec![
                Stored::from_event(&good),
                Stored::from_event(&foreign),
                forged,
                wrong,
            ],
            ..Default::default()
        }
        .spawn()
        .await;

        let got = fetch_relay(&keys, &url, &[30078], fast_tuning()).await;
        assert_eq!(got.events.len(), 1);
        assert_eq!(got.events[0].event.id, good.id);
        assert_eq!(got.rejected.len(), 3, "{:?}", got.rejected);
        assert!(
            got.complete,
            "rejections do not hide anything we asked for: {:?}",
            got.errors
        );
    }
}
