//! Fetch worker: one HTTP GET per source, honest about what it could not read.
//!
//! The worker never tries to get past a CAPTCHA, WAF or login. It reports the
//! block so the reviewer sees the coverage gap in the review email.

use crate::extract::{apply_filters, parse_feed, parse_html, sha256_hex, ExtractedItem};
use crate::sources::SourceInput;
use serde::Serialize;
use std::time::{Duration, Instant};

pub const USER_AGENT: &str = concat!(
    "Mozilla/5.0 (compatible; Digent/",
    env!("CARGO_PKG_VERSION"),
    "; regulatory digest; +https://github.com/iconexeaitest/digent)"
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FetchStatus {
    /// Page read and at least one item extracted.
    Ok,
    /// Page read but no item matched. Usually a layout change or a wrong selector.
    Empty,
    /// The portal refused the request (WAF, CAPTCHA, 403/429).
    Blocked,
    /// The page is built in the browser by JavaScript; plain HTTP sees an empty shell.
    JsOnly,
    /// Network, TLS, HTTP 5xx or parse error.
    Error,
    /// A person checked this portal by hand within the digest period.
    Checked,
    /// This portal must be checked by hand, and nobody has yet.
    NeedsCheck,
}

impl FetchStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Empty => "empty",
            Self::Blocked => "blocked",
            Self::JsOnly => "js_only",
            Self::Error => "error",
            Self::Checked => "checked",
            Self::NeedsCheck => "needs_check",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FetchOutcome {
    pub source_id: String,
    pub status: FetchStatus,
    pub http_status: Option<u16>,
    pub items: Vec<ExtractedItem>,
    pub error: Option<String>,
    pub snapshot_sha256: Option<String>,
    #[serde(skip)]
    pub body: Option<Vec<u8>>,
    /// Address after redirects.
    #[serde(skip)]
    pub final_url: Option<String>,
    pub duration_ms: u64,
}

/// Public intermediates that some portals fail to send (see certs/README.md).
const BUNDLED_INTERMEDIATES: &[&[u8]] = &[
    include_bytes!("../certs/sectigo-public-server-authentication-ca-ov-r36.pem"),
    include_bytes!("../certs/lets-encrypt-yr1.pem"),
    include_bytes!("../certs/isrg-root-yr-by-x1.pem"),
];

/// Largest page Digent will read. The biggest real list (CBIC customs) is about 2 MB.
const MAX_BODY: usize = 30 * 1024 * 1024;

/// Client for portals. Addresses come from users, so it refuses private ones.
#[derive(Clone)]
pub struct PortalClient {
    pub http: reqwest::Client,
    pub allow_private: bool,
    pub youtube: crate::youtube::Access,
}

pub fn portal_client(extra_ca: Option<&std::path::Path>, allow_private: bool, youtube: crate::youtube::Access) -> anyhow::Result<PortalClient> {
    let mut b = builder(extra_ca)?.redirect(crate::guard::redirect_policy(allow_private));
    if !allow_private {
        b = b.dns_resolver(std::sync::Arc::new(crate::guard::PublicResolver::from_env()));
    }
    Ok(PortalClient { http: b.build()?, allow_private, youtube })
}

/// Client for the Power Automate and Apps Script addresses the owner configured.
pub fn hook_client(extra_ca: Option<&std::path::Path>) -> anyhow::Result<reqwest::Client> {
    Ok(builder(extra_ca)?.redirect(reqwest::redirect::Policy::limited(8)).build()?)
}

/// Reads a body up to MAX_BODY, so a hostile or broken site cannot fill memory.
pub async fn read_limited(mut resp: reqwest::Response) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| anyhow::anyhow!("reading body: {}", describe_reqwest_error(&e)))? {
        if out.len() + chunk.len() > MAX_BODY {
            anyhow::bail!("the page is larger than {} MB; Digent stopped reading", MAX_BODY / 1024 / 1024);
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

fn builder(extra_ca: Option<&std::path::Path>) -> anyhow::Result<reqwest::ClientBuilder> {
    let mut b = reqwest::Client::builder();
    for block in BUNDLED_INTERMEDIATES.iter().flat_map(|p| split_pem(p)) {
        b = b.add_root_certificate(reqwest::Certificate::from_pem(&block)?);
    }
    if let Some(path) = extra_ca {
        use anyhow::Context;
        let pem = std::fs::read(path).with_context(|| format!("reading extra_ca_file {}", path.display()))?;
        let mut n = 0;
        for block in split_pem(&pem) {
            let cert = reqwest::Certificate::from_pem(&block).with_context(|| format!("bad certificate in {}", path.display()))?;
            b = b.add_root_certificate(cert);
            n += 1;
        }
        anyhow::ensure!(n > 0, "no PEM certificates found in {}", path.display());
        tracing::info!("trusting {n} extra certificate(s) from {}", path.display());
    }
    Ok(b
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(40))
        .connect_timeout(Duration::from_secs(15))
        .gzip(true))
}

/// Splits a PEM bundle into one buffer per certificate (native-tls reads only the first).
fn split_pem(pem: &[u8]) -> Vec<Vec<u8>> {
    let text = String::from_utf8_lossy(pem);
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.lines() {
        if line.starts_with("-----BEGIN CERTIFICATE") {
            cur.clear();
        }
        cur.push_str(line);
        cur.push('\n');
        if line.starts_with("-----END CERTIFICATE") {
            out.push(std::mem::take(&mut cur).into_bytes());
        }
    }
    out
}

pub async fn fetch_source(portal: &PortalClient, src: &SourceInput) -> FetchOutcome {
    let started = Instant::now();
    let client = &portal.http;
    let mut out = FetchOutcome {
        source_id: src.id.clone(),
        status: FetchStatus::Error,
        http_status: None,
        items: Vec::new(),
        error: None,
        snapshot_sha256: None,
        body: None,
        final_url: None,
        duration_ms: 0,
    };

    let address = match url::Url::parse(src.url.trim()).map_err(anyhow::Error::from).and_then(|u| crate::guard::check_url(&u, portal.allow_private).map(|()| u)) {
        Ok(u) => u,
        Err(e) => {
            out.error = Some(format!("{e:#}"));
            return out;
        }
    };
    if src.kind == crate::intake::KIND {
        out.status = FetchStatus::NeedsCheck;
        out.error = Some("Digent does not read this portal. Open it in your browser and record a hand check.".into());
        return out;
    }
    if src.kind == "youtube" {
        match crate::youtube::read(portal, src.url.trim()).await {
            Ok((items, body)) => {
                out.http_status = Some(200);
                out.snapshot_sha256 = Some(sha256_hex(&body));
                out.body = Some(body);
                match apply_filters(items, &src.include_pattern, &src.exclude_pattern) {
                    Ok(items) => (out.status, out.items) = (FetchStatus::Ok, items),
                    Err(e) => out.error = Some(format!("{e:#}")),
                }
            }
            Err(e) => out.error = Some(format!("{e:#}")),
        }
        out.duration_ms = started.elapsed().as_millis() as u64;
        return out;
    }
    if src.kind == "egazette" {
        fetch_gazette(client, src, &address, &mut out).await;
        out.duration_ms = started.elapsed().as_millis() as u64;
        return out;
    }

    let mut last_err = String::new();
    let mut response = None;
    for attempt in 0..3u32 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_secs(3 * u64::from(attempt))).await;
        }
        match client
            .get(src.url.trim())
            .header(
                "Accept",
                if src.kind == "json" { "application/json, text/plain, */*" } else { "text/html,application/xhtml+xml,application/rss+xml,application/xml;q=0.9,*/*;q=0.8" },
            )
            .header("Accept-Language", "en-IN,en;q=0.9")
            .send()
            .await
        {
            Ok(r) if r.status().is_server_error() => {
                last_err = format!("HTTP {}", r.status().as_u16());
                out.http_status = Some(r.status().as_u16());
            }
            Ok(r) => {
                response = Some(r);
                break;
            }
            Err(e) => last_err = describe_reqwest_error(&e),
        }
    }

    let Some(resp) = response else {
        out.error = Some(last_err);
        out.duration_ms = started.elapsed().as_millis() as u64;
        return out;
    };

    let code = resp.status().as_u16();
    out.http_status = Some(code);
    let final_url = resp.url().clone();
    out.final_url = Some(final_url.to_string());
    let body = match read_limited(resp).await {
        Ok(b) => b,
        Err(e) => {
            out.error = Some(format!("{e:#}"));
            out.duration_ms = started.elapsed().as_millis() as u64;
            return out;
        }
    };
    out.snapshot_sha256 = Some(sha256_hex(&body));
    let text = String::from_utf8_lossy(&body).to_string();
    out.body = Some(body.clone());

    if let Some(reason) = detect_block(code, &text) {
        out.status = FetchStatus::Blocked;
        out.error = Some(reason);
    } else if !(200..300).contains(&code) {
        out.error = Some(format!("HTTP {code}"));
    } else {
        let parsed = match src.kind.as_str() {
            "rss" => parse_feed(&body, &final_url),
            "json" => crate::extract::parse_json(&body, &final_url, &src.json),
            _ => parse_html(&text, &final_url, &src.item_selector, &src.link_selector),
        };
        match parsed.and_then(|items| apply_filters(items, &src.include_pattern, &src.exclude_pattern)) {
            Ok(items) if !items.is_empty() => {
                out.status = FetchStatus::Ok;
                out.items = items;
            }
            Ok(_) if src.kind == "html" && looks_js_only(&text) => {
                out.status = FetchStatus::JsOnly;
                out.error = Some(
                    "Page content is drawn by JavaScript. Point this source at the portal's RSS feed or data URL instead."
                        .into(),
                );
            }
            Ok(_) => {
                out.status = FetchStatus::Empty;
                out.error = Some("Page loaded but no items matched. Check the selector or filters with 'Test'.".into());
            }
            Err(e) => out.error = Some(format!("{e:#}")),
        }
    }
    out.duration_ms = started.elapsed().as_millis() as u64;
    out
}

/// The Gazette search takes several steps, and the site is slow at times: one retry.
async fn fetch_gazette(client: &reqwest::Client, src: &SourceInput, base: &url::Url, out: &mut FetchOutcome) {
    let today = (chrono::Utc::now() + chrono::Duration::minutes(330)).date_naive(); // the Gazette's dates are IST
    let mut result = crate::egazette::read(client, base, &src.json.ministry, &src.json.office, today).await;
    if result.as_ref().is_err_and(|e| e.downcast_ref::<crate::egazette::Refused>().is_none()) {
        tokio::time::sleep(Duration::from_secs(4)).await;
        result = crate::egazette::read(client, base, &src.json.ministry, &src.json.office, today).await;
    }
    match result {
        Ok(g) => {
            out.http_status = Some(200);
            out.snapshot_sha256 = Some(sha256_hex(&g.body));
            out.body = Some(g.body);
            out.final_url = Some(base.to_string());
            match apply_filters(g.items, &src.include_pattern, &src.exclude_pattern) {
                // A ministry with no notification in two months is a normal answer.
                Ok(items) => {
                    out.items = items;
                    out.status = FetchStatus::Ok;
                    out.error = g.shortfall;
                    if out.error.is_some() {
                        out.status = FetchStatus::Error;
                    }
                }
                Err(e) => out.error = Some(format!("{e:#}")),
            }
        }
        Err(e) => {
            if e.downcast_ref::<crate::egazette::Refused>().is_some() {
                out.status = FetchStatus::Blocked;
            }
            out.error = Some(format!("{e:#}"));
        }
    }
}

pub fn describe_reqwest_error(e: &reqwest::Error) -> String {
    let mut msg = e.to_string();
    let mut src = std::error::Error::source(e);
    while let Some(s) = src {
        msg.push_str(": ");
        msg.push_str(&s.to_string());
        src = s.source();
    }
    if msg.to_lowercase().contains("certificate") {
        msg.push_str(
            " (the portal's TLS certificate chain could not be verified; if the portal sends an incomplete chain, \
             put its intermediate certificate in a PEM file and set [fetch] extra_ca_file)",
        );
    }
    if e.is_timeout() {
        msg = format!("timed out: {msg}");
    }
    msg
}

pub fn detect_block(code: u16, body: &str) -> Option<String> {
    let head: String = body.chars().take(20_000).collect::<String>().to_lowercase();
    let markers = [
        ("captcha", "CAPTCHA challenge"),
        ("the requested url was rejected", "Web application firewall rejected the request"),
        ("request rejected", "Web application firewall rejected the request"),
        ("access denied", "Access denied by the portal"),
        ("cf-chl", "Cloudflare challenge"),
        ("attention required", "Cloudflare challenge"),
        ("are you a robot", "Bot check"),
    ];
    for (needle, label) in markers {
        if head.contains(needle) && (code >= 400 || body.len() < 30_000) {
            return Some(format!("{label} (HTTP {code})"));
        }
    }
    match code {
        401 | 403 => Some(format!("Portal refused access (HTTP {code})")),
        429 => Some("Rate limited by portal (HTTP 429)".into()),
        _ => None,
    }
}

pub fn looks_js_only(body: &str) -> bool {
    let lower = body.to_lowercase();
    let markers = ["<app-root", "ng-version", "id=\"root\"", "id=\"app\"", "__next_data__", "enable javascript"];
    let visible = scraper::Html::parse_document(body)
        .root_element()
        .text()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::len)
        .sum::<usize>();
    markers.iter().any(|m| lower.contains(m)) || visible < 400
}

/// Used by "Test source": fetch without storing anything.
pub async fn preview(client: &PortalClient, src: &SourceInput) -> FetchOutcome {
    let mut out = fetch_source(client, src).await;
    out.body = None;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_detection() {
        assert!(detect_block(200, "<html>Please solve the CAPTCHA</html>").is_some());
        assert!(detect_block(403, "").is_some());
        assert!(detect_block(200, "<html>normal page with notifications</html>").is_none());
    }

    #[test]
    fn js_only_detection() {
        assert!(looks_js_only("<html><body><app-root></app-root><script src=main.js></script></body></html>"));
        let big = format!("<html><body><p>{}</p></body></html>", "Notification text ".repeat(50));
        assert!(!looks_js_only(&big));
    }
}
