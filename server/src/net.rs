//! The only place FiatLife's own code reaches outside the server (SCHEMA §6.2, §6.3; B §12), always
//! through the crate's outbound clients. Tests put a pretend network here.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use homebrew_server::outbound::{ip_allowed, Outbound};
use homebrew_server::State;
use url::Url;

/// The most of an answer that is read: 90 days of transactions for every account fits well inside.
const MAX_BODY: usize = 8 * 1024 * 1024;

pub struct Ask {
    pub post: bool,
    pub url: Url,
    /// Sent as HTTP Basic; never part of `url`, so never in an error or a log.
    pub auth: Option<(String, String)>,
    /// The admin's own service, which may be local when `FIATLIFE_OUTBOUND_ALLOW` lists it.
    pub local: bool,
    pub timeout: Duration,
}

/// The status and body, or nothing: no caller learns why, the log has it.
pub type Answer = Pin<Box<dyn Future<Output = Option<(u16, Vec<u8>)>> + Send>>;

pub trait Net: Send + Sync {
    fn ask(&self, st: &State, ask: Ask) -> Answer;
}

pub struct Real;

impl Net for Real {
    fn ask(&self, st: &State, ask: Ask) -> Answer {
        let out = st.outbound.clone();
        Box::pin(async move {
            // The crate's client checks names after DNS and every redirect; an address written as
            // an IP needs no DNS, so it is checked here.
            let ip = match ask.url.host()? {
                url::Host::Ipv4(ip) => Some(ip.into()),
                url::Host::Ipv6(ip) => Some(ip.into()),
                url::Host::Domain(_) => None,
            };
            if !ask.local && (ask.url.scheme() != "https" || ip.is_some_and(|ip| !ip_allowed(ip))) {
                tracing::warn!(target: "outbound", "refused an address that isn't https or isn't public");
                return None;
            }
            if ask.local {
                // The crate's own call checks the admin's allowlist. No secret is in these addresses.
                return out.get_bytes(false, ask.url.as_str(), MAX_BODY).await.ok().map(|b| (200, b));
            }
            let c = out.client(true);
            let mut r = if ask.post { c.post(ask.url).body("") } else { c.get(ask.url) }.timeout(ask.timeout);
            if let Some((u, p)) = &ask.auth {
                r = r.basic_auth(u, Some(p));
            }
            // `without_url`: a claim address is itself a secret.
            let r = r.send().await.map_err(|e| tracing::warn!(target: "outbound", "request failed: {}", e.without_url())).ok()?;
            if r.url().scheme() != "https" {
                tracing::warn!(target: "outbound", "redirected away from https");
                return None;
            }
            let code = r.status().as_u16();
            Outbound::body_capped(r, MAX_BODY).await.ok().map(|b| (code, b))
        })
    }
}
