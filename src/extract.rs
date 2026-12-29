//! Pure extraction functions: page bytes in, items out. No network, no database,
//! no generated text. Titles are reproduced as published; only whitespace,
//! file-size labels and "NEW" badges are removed.

use anyhow::{Context, Result};
use chrono::NaiveDate;
use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::LazyLock;
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedItem {
    pub title: String,
    pub url: String,
    pub published: Option<NaiveDate>,
    pub reference: Option<String>,
}

impl ExtractedItem {
    /// Stable identity of an item within one source.
    pub fn key(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.url.trim().as_bytes());
        h.update(b"|");
        h.update(self.title.to_lowercase().as_bytes());
        hex::encode(h.finalize())
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

// --------------------------------------------------------------------------
// RSS / Atom
// --------------------------------------------------------------------------

pub fn parse_feed(body: &[u8], base: &Url) -> Result<Vec<ExtractedItem>> {
    let feed = feed_rs::parser::parse(body).context("not a valid RSS/Atom feed")?;
    let mut out = Vec::new();
    for entry in feed.entries {
        let title = entry.title.map(|t| clean_title(&t.content)).unwrap_or_default();
        if title.len() < 5 {
            continue;
        }
        let url = entry
            .links
            .first()
            .and_then(|l| resolve_url(base, &l.href))
            .unwrap_or_default();
        let published = entry
            .published
            .or(entry.updated)
            .map(|d| d.date_naive());
        let summary = entry.summary.map(|s| s.content).unwrap_or_default();
        // Some portals (RBI) send pubDate without a timezone, which feed parsers reject.
        // Fall back to the date printed in the item body, then to one in the title
        // (a title date may be an event date, so it comes last).
        let published = published
            .or_else(|| find_date(&collapse(&strip_tags(&summary))))
            .or_else(|| find_date(&title));
        let reference = find_reference(&title).or_else(|| find_reference(&summary));
        out.push(ExtractedItem { title, url, published, reference });
    }
    Ok(dedupe(out))
}

// --------------------------------------------------------------------------
// JSON (the data endpoints that portal web apps call themselves)
// --------------------------------------------------------------------------

fn json_path<'a>(v: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    let mut cur = v;
    for part in path.split('.').map(str::trim).filter(|p| !p.is_empty()) {
        cur = match cur {
            serde_json::Value::Object(m) => m.get(part)?,
            serde_json::Value::Array(a) => a.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

fn json_text(v: &serde_json::Value, path: &str) -> String {
    match json_path(v, path) {
        Some(serde_json::Value::String(s)) => s.trim().to_string(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(serde_json::Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{([^{}]+)\}").expect("placeholder"));

/// Fills `{field}` / `{a|b}` placeholders. A bare field name with no braces is
/// read as `{name}`. Returns None when any placeholder is empty.
fn render_template(tpl: &str, row: &serde_json::Value) -> Option<String> {
    let tpl = tpl.trim();
    if tpl.is_empty() {
        return None;
    }
    let tpl = if tpl.contains('{') { tpl.to_string() } else { format!("{{{tpl}}}") };
    let mut missing = false;
    let out = PLACEHOLDER.replace_all(&tpl, |c: &regex::Captures| {
        let v = c[1].split('|').map(|p| json_text(row, p)).find(|t| !t.is_empty());
        if v.is_none() {
            missing = true;
        }
        v.unwrap_or_default()
    });
    (!missing).then(|| out.into_owned())
}

fn json_filter_ok(row: &serde_json::Value, filter: &str) -> bool {
    filter.split(';').map(str::trim).filter(|f| !f.is_empty()).all(|f| {
        if let Some((k, v)) = f.split_once("!=") {
            json_text(row, k) != v.trim()
        } else if let Some((k, v)) = f.split_once('=') {
            json_text(row, k) == v.trim()
        } else {
            !json_text(row, f).is_empty()
        }
    })
}

pub fn parse_json(body: &[u8], base: &Url, map: &crate::sources::JsonMap) -> Result<Vec<ExtractedItem>> {
    let root: serde_json::Value = serde_json::from_slice(body).context("response is not JSON")?;
    let rows = json_path(&root, &map.items)
        .and_then(|v| v.as_array())
        .with_context(|| format!("no array at '{}' in the JSON response", if map.items.is_empty() { "(root)" } else { &map.items }))?;
    let mut out = Vec::new();
    for row in rows {
        if !json_filter_ok(row, &map.filter) {
            continue;
        }
        let Some(raw_title) = render_template(&map.title, row) else { continue };
        let title = clean_title(&strip_tags(&raw_title));
        if title.chars().count() < 5 {
            continue;
        }
        let url = render_template(&map.url, row).and_then(|u| resolve_url(base, &u)).unwrap_or_else(|| base.to_string());
        let published = if map.date.trim().is_empty() { None } else { find_date(&json_text(row, &map.date)) };
        let reference = render_template(&map.reference, row)
            .map(|r| collapse(&r))
            .filter(|r| r.chars().any(|c| c.is_ascii_digit()))
            .or_else(|| find_reference(&title));
        out.push(ExtractedItem { title, url, published, reference });
    }
    Ok(dedupe(out))
}

// --------------------------------------------------------------------------
// HTML
// --------------------------------------------------------------------------

static KEYWORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(notification|circular|instruction|order|press release|amendment|advisory|guideline|guidance|rules?|regulations?|master direction|direction|clarification|ordinance|act,|faq|consultation|discussion paper|exposure draft|announcement|public notice|trade notice|extension|due date)\b",
    )
    .expect("keyword regex")
});

fn selector(s: &str) -> Result<Selector> {
    Selector::parse(s).map_err(|e| anyhow::anyhow!("invalid CSS selector '{s}': {e}"))
}

/// Extracts items from an HTML page.
///
/// With `item_selector` set, each matching element is one item: its first
/// `link_selector` match (default `a[href]`) gives the link, the element's text
/// gives date and reference. Without it, a heuristic keeps links whose text reads
/// like a regulatory document or which point at a PDF.
pub fn parse_html(body: &str, base: &Url, item_selector: &str, link_selector: &str) -> Result<Vec<ExtractedItem>> {
    let doc = Html::parse_document(body);
    let link_sel = selector(if link_selector.trim().is_empty() { "a[href]" } else { link_selector })?;
    let mut out = Vec::new();

    if !item_selector.trim().is_empty() {
        let item_sel = selector(item_selector)?;
        for el in doc.select(&item_sel) {
            let row_text = collapse(&el.text().collect::<Vec<_>>().join(" "));
            let link = el.select(&link_sel).next();
            let link_text = link.map(|a| collapse(&a.text().collect::<Vec<_>>().join(" "))).unwrap_or_default();
            let href = link.and_then(|a| a.value().attr("href")).and_then(|h| resolve_url(base, h));
            // Prefer the link text; fall back to the longest cell when the link is "Download" / "View".
            let title_src = if link_text.chars().count() >= 15 { link_text } else { longest_cell(el).unwrap_or(row_text.clone()) };
            let title = clean_title(&title_src);
            if title.chars().count() < 8 {
                continue;
            }
            out.push(ExtractedItem {
                published: find_date(&row_text),
                reference: find_reference(&row_text),
                url: href.unwrap_or_else(|| base.to_string()),
                title,
            });
        }
        return Ok(dedupe(out));
    }

    for a in doc.select(&link_sel) {
        let Some(href) = a.value().attr("href") else { continue };
        let href_l = href.trim().to_lowercase();
        if href_l.is_empty() || href_l.starts_with('#') || href_l.starts_with("javascript:") || href_l.starts_with("mailto:") {
            continue;
        }
        let text = collapse(&a.text().collect::<Vec<_>>().join(" "));
        let text = if text.is_empty() { a.value().attr("title").map(collapse).unwrap_or_default() } else { text };
        let is_doc = href_l.split(['?', '#']).next().unwrap_or("").ends_with(".pdf");
        if text.chars().count() < 15 || !(is_doc || KEYWORDS.is_match(&text)) {
            continue;
        }
        let context = context_text(a);
        let title = clean_title(&text);
        if title.chars().count() < 15 {
            continue;
        }
        let Some(url) = resolve_url(base, href) else { continue };
        out.push(ExtractedItem {
            published: find_date(&context).or_else(|| find_date(&title)),
            reference: find_reference(&title).or_else(|| find_reference(&context)),
            url,
            title,
        });
    }
    Ok(dedupe(out))
}

/// Text of the nearest row-like ancestor, used to find a date next to a link.
fn context_text(a: ElementRef) -> String {
    for node in a.ancestors().take(4) {
        if let Some(el) = ElementRef::wrap(node) {
            let name = el.value().name();
            if matches!(name, "tr" | "li" | "p" | "div" | "article" | "dd") {
                let t = collapse(&el.text().collect::<Vec<_>>().join(" "));
                if t.len() <= 800 {
                    return t;
                }
                break;
            }
        }
    }
    String::new()
}

fn longest_cell(el: ElementRef) -> Option<String> {
    let td = Selector::parse("td, th, p").ok()?;
    el.select(&td)
        .map(|c| collapse(&c.text().collect::<Vec<_>>().join(" ")))
        .filter(|t| find_date(t).map(|_| t.len() > 14).unwrap_or(true))
        .max_by_key(|t| t.chars().count())
}

fn dedupe(items: Vec<ExtractedItem>) -> Vec<ExtractedItem> {
    let mut seen = std::collections::HashSet::new();
    items.into_iter().filter(|i| seen.insert(i.key())).collect()
}

// --------------------------------------------------------------------------
// Text helpers
// --------------------------------------------------------------------------

fn strip_tags(s: &str) -> String {
    Html::parse_fragment(s).root_element().text().collect::<Vec<_>>().join(" ")
}

pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

static SIZE_TAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[\s\-|]*[\[(]?\s*(pdf|doc|docx|xls|xlsx)?\s*[,|-]?\s*\d+(\.\d+)?\s*(kb|mb)\s*[\])]?\s*$").expect("size regex")
});
static PDF_TAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)[\s\-|]*[\[(]\s*pdf\s*[\])]\s*$").expect("pdf regex"));
static NEW_BADGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(new!?|new\s*:)\s+|\s+(new!?)$").expect("badge regex"));
static SERIAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{1,3}[.)]\s+").expect("serial regex"));
static TRAIL_NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*[-|]?\s*(download|view|click here|read more|english|hindi)\s*$").expect("noise regex")
});

/// Removes layout noise from a title. Never rewrites wording.
pub fn clean_title(raw: &str) -> String {
    let mut t = collapse(raw);
    for _ in 0..3 {
        let before = t.clone();
        t = SIZE_TAIL.replace(&t, "").into_owned();
        t = PDF_TAIL.replace(&t, "").into_owned();
        t = NEW_BADGE.replace_all(&t, "").into_owned();
        t = TRAIL_NOISE.replace(&t, "").into_owned();
        t = SERIAL.replace(&t, "").into_owned();
        t = t.trim_matches(|c: char| c.is_whitespace() || c == '|' || c == '-' || c == ':').to_string();
        if t == before {
            break;
        }
    }
    t
}

pub fn resolve_url(base: &Url, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() {
        return None;
    }
    let mut u = base.join(href).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    u.set_fragment(None);
    Some(u.to_string())
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

fn month_num(s: &str) -> Option<u32> {
    let s = s.to_lowercase();
    let p = s.get(..3)?;
    MONTHS.iter().position(|m| *m == p).map(|i| i as u32 + 1)
}

static DATE_DMY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(\d{1,2})[./-](\d{1,2})[./-](\d{4})\b").expect("dmy"));
static DATE_ISO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(\d{4})-(\d{2})-(\d{2})(?:T|\b)").expect("iso"));
static DATE_D_MON_Y: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(\d{1,2})(?:st|nd|rd|th)?[\s\-.]+(jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec)[a-z]*[\s,\-.]+(\d{4})\b").expect("dmony")
});
static DATE_MON_D_Y: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec)[a-z]*\.?\s+(\d{1,2})(?:st|nd|rd|th)?,?\s+(\d{4})\b").expect("mondy")
});

/// Finds the first plausible date in `text`. Numeric dates are read day-first (Indian usage).
pub fn find_date(text: &str) -> Option<NaiveDate> {
    let mut found: Vec<(usize, NaiveDate)> = Vec::new();
    for c in DATE_ISO.captures_iter(text) {
        if let (Ok(y), Ok(m), Ok(d)) = (c[1].parse(), c[2].parse(), c[3].parse()) {
            if let Some(dt) = NaiveDate::from_ymd_opt(y, m, d) {
                found.push((c.get(0).map_or(0, |m| m.start()), dt));
            }
        }
    }
    for c in DATE_DMY.captures_iter(text) {
        if let (Ok(d), Ok(m), Ok(y)) = (c[1].parse(), c[2].parse(), c[3].parse()) {
            if let Some(dt) = NaiveDate::from_ymd_opt(y, m, d) {
                found.push((c.get(0).map_or(0, |m| m.start()), dt));
            }
        }
    }
    for c in DATE_D_MON_Y.captures_iter(text) {
        if let (Ok(d), Some(m), Ok(y)) = (c[1].parse(), month_num(&c[2]), c[3].parse()) {
            if let Some(dt) = NaiveDate::from_ymd_opt(y, m, d) {
                found.push((c.get(0).map_or(0, |m| m.start()), dt));
            }
        }
    }
    for c in DATE_MON_D_Y.captures_iter(text) {
        if let (Some(m), Ok(d), Ok(y)) = (month_num(&c[1]), c[2].parse(), c[3].parse()) {
            if let Some(dt) = NaiveDate::from_ymd_opt(y, m, d) {
                found.push((c.get(0).map_or(0, |m| m.start()), dt));
            }
        }
    }
    found
        .into_iter()
        .filter(|(_, d)| (1990..=2100).contains(&chrono::Datelike::year(d)))
        .min_by_key(|(pos, _)| *pos)
        .map(|(_, d)| d)
}

static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\b(?:",
        r"(?:notification|circular|instruction|order|advisory|trade notice|public notice|press release|master direction)\s*(?:no\.?|number)\s*[:.\-]?\s*[A-Z0-9][\w./()\-]*(?:\s(?:Tax|Cess|\(Rate\)|\(N\.?T\.?\))){0,2}",
        r"|(?:G\.?\s?S\.?\s?R\.?|S\.?\s?O\.?)\s*\d+\s*\(\s*[A-Z]\s*\)",
        r"|RBI/\d{4}-\d{2,4}/\d+",
        r"|SEBI/[A-Z0-9/_\-]+/\d{4}/\d+",
        r")"
    ))
    .expect("reference regex")
});

/// Finds an official reference number (Notification No., G.S.R., RBI/...) in `text`.
pub fn find_reference(text: &str) -> Option<String> {
    REFERENCE
        .find(text)
        .map(|m| m.as_str().trim_end_matches(|c: char| c == '.' || c == ',' || c == '-' || c.is_whitespace()).to_string())
        .filter(|r| r.chars().any(|c| c.is_ascii_digit()))
}

/// Applies a source's include/exclude title filters (case-insensitive regex).
pub fn apply_filters(items: Vec<ExtractedItem>, include: &str, exclude: &str) -> Result<Vec<ExtractedItem>> {
    let inc = if include.trim().is_empty() { None } else { Some(Regex::new(&format!("(?i){include}"))?) };
    let exc = if exclude.trim().is_empty() { None } else { Some(Regex::new(&format!("(?i){exclude}"))?) };
    Ok(items
        .into_iter()
        .filter(|i| inc.as_ref().map_or(true, |r| r.is_match(&i.title)))
        .filter(|i| exc.as_ref().map_or(true, |r| !r.is_match(&i.title)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://portal.example.gov.in/notifications/index.html").unwrap()
    }

    #[test]
    fn dates_in_indian_formats() {
        assert_eq!(find_date("dated 05/11/2026"), NaiveDate::from_ymd_opt(2026, 11, 5));
        assert_eq!(find_date("05-11-2026"), NaiveDate::from_ymd_opt(2026, 11, 5));
        assert_eq!(find_date("12th December, 2026"), NaiveDate::from_ymd_opt(2026, 12, 12));
        assert_eq!(find_date("Dec 3, 2026"), NaiveDate::from_ymd_opt(2026, 12, 3));
        assert_eq!(find_date("2026-12-01 issued"), NaiveDate::from_ymd_opt(2026, 12, 1));
        assert_eq!(find_date("no date here"), None);
        assert_eq!(find_date("31/02/2026"), None);
    }

    #[test]
    fn references() {
        assert_eq!(
            find_reference("Notification No. 18/2026-Central Tax dated 1.12.2026").as_deref(),
            Some("Notification No. 18/2026-Central Tax")
        );
        assert_eq!(find_reference("G.S.R. 812(E) amending rules").as_deref(), Some("G.S.R. 812(E)"));
        assert_eq!(find_reference("RBI/2026-27/141 Master Direction").as_deref(), Some("RBI/2026-27/141"));
        assert_eq!(find_reference("General news item"), None);
    }

    #[test]
    fn title_cleaning_keeps_wording() {
        assert_eq!(clean_title("  NEW  Seeks to amend   rules (PDF, 245 KB) "), "Seeks to amend rules");
        assert_eq!(clean_title("1. Circular on extension of due date [PDF]"), "Circular on extension of due date");
        assert_eq!(clean_title("Clarification on ITC - Download"), "Clarification on ITC");
    }

    #[test]
    fn html_with_selector() {
        let html = r#"<table><tbody>
            <tr><td>1</td><td>Notification No. 18/2026-Central Tax</td><td>Seeks to extend the due date for filing GSTR-3B</td><td>02/12/2026</td><td><a href="/docs/n18.pdf">Download</a></td></tr>
            <tr><td>2</td><td>-</td><td>x</td><td></td><td></td></tr>
        </tbody></table>"#;
        let items = parse_html(html, &base(), "table tbody tr", "").unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Seeks to extend the due date for filing GSTR-3B");
        assert_eq!(items[0].url, "https://portal.example.gov.in/docs/n18.pdf");
        assert_eq!(items[0].published, NaiveDate::from_ymd_opt(2026, 12, 2));
        assert_eq!(items[0].reference.as_deref(), Some("Notification No. 18/2026-Central Tax"));
    }

    #[test]
    fn html_heuristic_skips_navigation() {
        let html = r#"<ul>
            <li><a href="/">Home</a></li>
            <li><a href="/about">About the Department of Revenue</a></li>
            <li>15 Dec 2026 <a href="c/45.pdf">Circular No. 45/2026 on faceless assessment procedure</a></li>
            <li><a href="javascript:void(0)">Press release on something</a></li>
        </ul>"#;
        let items = parse_html(html, &base(), "", "").unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].url, "https://portal.example.gov.in/notifications/c/45.pdf");
        assert_eq!(items[0].published, NaiveDate::from_ymd_opt(2026, 12, 15));
    }

    #[test]
    fn rss_feed() {
        let xml = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>t</title>
            <item><title>Master Direction on KYC amended</title><link>https://rbi.example/x?id=1</link>
            <pubDate>Mon, 14 Dec 2026 10:00:00 +0530</pubDate><description>RBI/2026-27/150</description></item>
            </channel></rss>"#;
        let items = parse_feed(xml.as_bytes(), &base()).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].published, NaiveDate::from_ymd_opt(2026, 12, 14));
        assert_eq!(items[0].reference.as_deref(), Some("RBI/2026-27/150"));
    }

    #[test]
    fn rss_without_timezone_uses_body_date() {
        let xml = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>t</title>
            <item><title>Branch Authorisation Amendment Directions, 2026</title><link>https://rbi.example/n</link>
            <pubDate>Tue, 15 Dec 2026 19:20:00</pubDate>
            <description><![CDATA[<p>RBI/2026-27/338<br> DOR.LIC.REC.No.282/07-01-000/2026-27</p><p align="right">December 15, 2026</p><p>refer to Directions dated December 04, 2025</p>]]></description></item>
            </channel></rss>"#;
        let items = parse_feed(xml.as_bytes(), &base()).unwrap();
        assert_eq!(items[0].published, NaiveDate::from_ymd_opt(2026, 12, 15));
        assert_eq!(items[0].reference.as_deref(), Some("RBI/2026-27/338"));
    }

    #[test]
    fn drupal_news_rows_with_click_here_links() {
        let html = r#"<div class="view-content">
          <div class="views-row"><div class="up-date"> 16-Dec-2026</div>
            <div><p><span>CBDT has notified the Income-tax (Twelfth Amendment) Rules, 2026, vide Notification No. 167/2026 dated 14th December 2026.</span><a href="/files/n167.pdf###">Click here</a></p></div></div>
        </div>"#;
        let items = parse_html(html, &base(), "div.view-content .views-row", "").unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0].title.starts_with("CBDT has notified"), "{}", items[0].title);
        assert!(!items[0].title.to_lowercase().contains("click here"));
        assert_eq!(items[0].published, NaiveDate::from_ymd_opt(2026, 12, 16));
        assert_eq!(items[0].reference.as_deref(), Some("Notification No. 167/2026"));
        assert_eq!(items[0].url, "https://portal.example.gov.in/files/n167.pdf");
    }

    #[test]
    fn json_cbic_style_rows() {
        let body = br#"[
          {"id": 1010436, "isActive": "Y", "notificationNo": "21/2026-Central Tax", "notificationName": "Seeks to extend the due date of GSTR-3B", "notificationDt": "2026-12-17T00:00:00.000+05:30", "tax": {"id": 1000001}},
          {"id": 1010001, "isActive": "N", "notificationNo": "1/2017-Central Tax", "notificationName": "Withdrawn row", "notificationDt": "2017-06-19", "tax": {"id": 1000001}},
          {"id": 1010437, "isActive": "Y", "notificationNo": "5/2026-Customs", "notificationName": "Customs row", "notificationDt": "2026-12-16", "tax": {"id": 1000002}}
        ]"#;
        let map = crate::sources::JsonMap { ministry: String::new(), office: String::new(),
            items: String::new(),
            title: "{notificationName}".into(),
            date: "notificationDt".into(),
            reference: "Notification No. {notificationNo}".into(),
            url: "https://taxinformation.cbic.gov.in/view-pdf/{id}/ENG/Notifications".into(),
            filter: "isActive!=N; tax.id=1000001".into(),
        };
        let items = parse_json(body, &base(), &map).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].reference.as_deref(), Some("Notification No. 21/2026-Central Tax"));
        assert_eq!(items[0].published, NaiveDate::from_ymd_opt(2026, 12, 17));
        assert_eq!(items[0].url, "https://taxinformation.cbic.gov.in/view-pdf/1010436/ENG/Notifications");
    }

    #[test]
    fn json_gstn_style_wrapped_rows() {
        let body = br#"{"data":[{"id":"694","title":"Advisory on amendment of <b>PPoB</b>","date":"01/12/2026"}]}"#;
        let map = crate::sources::JsonMap {
            items: "data".into(),
            title: "title".into(),
            date: "date".into(),
            url: "https://www.gst.gov.in/newsandupdates/read/{id}".into(),
            ..Default::default()
        };
        let items = parse_json(body, &base(), &map).unwrap();
        assert_eq!(items[0].title, "Advisory on amendment of PPoB");
        assert_eq!(items[0].published, NaiveDate::from_ymd_opt(2026, 12, 1));
        assert_eq!(items[0].url, "https://www.gst.gov.in/newsandupdates/read/694");
    }

    #[test]
    fn filters() {
        let mk = |t: &str| ExtractedItem { title: t.into(), url: String::new(), published: None, reference: None };
        let out = apply_filters(vec![mk("Tender for canteen"), mk("Circular on GST")], "", "tender|recruitment").unwrap();
        assert_eq!(out.len(), 1);
    }
}
