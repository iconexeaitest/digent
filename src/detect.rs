//! "Add your own portal": look at one page and propose how to read it.
//!
//! Given the bytes of a page, `analyse` tries, in order:
//! 1. a feed (RSS/Atom) in the response itself;
//! 2. a JSON response: it finds the list of rows and guesses which fields hold
//!    the title, date, reference and link;
//! 3. an HTML page: a feed advertised in <link rel="alternate">, then a set of
//!    common row selectors, keeping the one that yields the most dated items.
//!
//! Nothing is saved here. The office sees the proposal with sample items and
//! decides. Pure functions, so every rule is unit-tested without the network.

use crate::extract::{find_date, parse_feed, parse_html, parse_json, resolve_url, ExtractedItem};
use crate::sources::JsonMap;
use scraper::{Html, Selector};
use serde::Serialize;
use serde_json::Value;
use url::Url;

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub kind: String,
    pub url: String,
    pub item_selector: String,
    pub json: JsonMap,
    pub found: usize,
    pub dated: usize,
    /// Plain-language description shown to the user.
    pub note: String,
    pub items: Vec<ExtractedItem>,
}

impl Suggestion {
    fn new(kind: &str, url: &str, items: Vec<ExtractedItem>, note: String) -> Self {
        let dated = items.iter().filter(|i| i.published.is_some()).count();
        Self {
            kind: kind.into(),
            url: url.into(),
            item_selector: String::new(),
            json: JsonMap::default(),
            found: items.len(),
            dated,
            note,
            items,
        }
    }
    /// Dated items count most; rows that do not read like a notice title
    /// (menu entries, icons, stray CSS) count against, so a site menu never
    /// beats the real list.
    fn score(&self) -> i64 {
        let good = self
            .items
            .iter()
            .filter(|i| i.title.chars().count() >= 25 && !i.title.contains('{') && !i.title.contains('▼'))
            .count() as i64;
        let (found, dated) = (self.found as i64, self.dated as i64);
        dated * 3 + good - (found - good) * 2
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Analysis {
    pub page_title: String,
    /// Feed URLs the page advertises; the caller fetches and checks them.
    pub feed_links: Vec<String>,
    pub suggestions: Vec<Suggestion>,
}

const ROW_SELECTORS: &[&str] = &[
    "table tbody tr",
    "table tr",
    ".views-row",
    "article",
    ".list-group-item",
    "ul li",
    "ol li",
    "div.item",
    "div.card",
    "li",
];

pub fn analyse(body: &[u8], base: &Url) -> Analysis {
    let mut a = Analysis::default();
    let url = base.as_str();

    if let Ok(items) = parse_feed(body, base) {
        if !items.is_empty() {
            let n = items.len();
            a.suggestions.push(Suggestion::new("rss", url, items, format!("This address is a feed with {n} entries. Feeds are the most reliable source.")));
            return a;
        }
    }

    if let Ok(v) = serde_json::from_slice::<Value>(body) {
        a.suggestions = json_suggestions(&v, body, base);
        return a;
    }

    let text = String::from_utf8_lossy(body);
    let doc = Html::parse_document(&text);
    if let Ok(sel) = Selector::parse("title") {
        if let Some(t) = doc.select(&sel).next() {
            a.page_title = crate::extract::collapse(&t.text().collect::<String>());
        }
    }
    if let Ok(sel) = Selector::parse(r#"link[rel="alternate"]"#) {
        for l in doc.select(&sel) {
            let ty = l.value().attr("type").unwrap_or("").to_lowercase();
            if ty.contains("rss") || ty.contains("atom") {
                if let Some(h) = l.value().attr("href").and_then(|h| resolve_url(base, h)) {
                    if !a.feed_links.contains(&h) {
                        a.feed_links.push(h);
                    }
                }
            }
        }
    }

    let mut cands: Vec<Suggestion> = Vec::new();
    for sel in ROW_SELECTORS {
        if let Ok(items) = parse_html(&text, base, sel, "") {
            if items.len() >= 3 {
                let mut s = Suggestion::new("html", url, items, String::new());
                s.item_selector = (*sel).into();
                s.note = format!("Rows matched by \"{sel}\": {} items, {} with a date.", s.found, s.dated);
                cands.push(s);
            }
        }
    }
    if let Ok(items) = parse_html(&text, base, "", "") {
        if !items.is_empty() {
            let mut s = Suggestion::new("html", url, items, String::new());
            s.note = format!("Automatic: links that read like notifications or point at PDFs. {} items, {} with a date.", s.found, s.dated);
            cands.push(s);
        }
    }
    // Best first; on a tie prefer the automatic mode, then the earlier (more specific) selector.
    cands.sort_by(|x, y| y.score().cmp(&x.score()).then_with(|| x.item_selector.is_empty().cmp(&y.item_selector.is_empty()).reverse()));
    let mut seen = std::collections::HashSet::new();
    cands.retain(|c| seen.insert((c.found, c.dated, c.items.first().map(|i| i.title.clone()))));
    cands.truncate(4);
    a.suggestions = cands;
    a
}

// ---------------------------------------------------------------- JSON ----

/// Every array of objects at the root or up to two levels down, with its path.
fn arrays<'a>(v: &'a Value, path: String, depth: usize, out: &mut Vec<(String, &'a Vec<Value>)>) {
    match v {
        Value::Array(a) if a.iter().take(5).filter(|x| x.is_object()).count() >= 1 => out.push((path, a)),
        Value::Object(m) if depth < 3 => {
            for (k, child) in m {
                let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                arrays(child, p, depth + 1, out);
            }
        }
        _ => {}
    }
}

fn str_at<'a>(o: &'a Value, k: &str) -> Option<&'a str> {
    o.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn guess_map(rows: &[Value], base: &Url) -> Option<JsonMap> {
    let sample: Vec<&Value> = rows.iter().filter(|r| r.is_object()).take(25).collect();
    let first = sample.first()?.as_object()?;
    let keys: Vec<&String> = first.keys().collect();
    let lc = |k: &str| k.to_lowercase();
    let share = |k: &str, f: &dyn Fn(&str) -> bool| sample.iter().filter(|r| str_at(r, k).is_some_and(f)).count() * 100 / sample.len().max(1);
    let avg_len = |k: &str| sample.iter().filter_map(|r| str_at(r, k)).map(str::len).sum::<usize>() / sample.len().max(1);

    let is_url = |s: &str| s.starts_with("http") || s.starts_with('/') || s.to_lowercase().ends_with(".pdf");
    let is_date = |s: &str| find_date(s).is_some();

    let date = keys
        .iter()
        .filter(|k| share(k, &is_date) >= 60)
        .max_by_key(|k| {
            let l = lc(k);
            (l.contains("date") || l.ends_with("dt") || l.contains("publish") || l.contains("issue"), !l.contains("update") && !l.contains("creat"))
        })
        .map(|k| k.to_string());

    let title = keys
        .iter()
        .filter(|k| Some(k.to_string()) != date && share(k, &|s: &str| !is_url(s) && !is_date(s)) >= 60 && avg_len(k) >= 12)
        .max_by_key(|k| {
            let l = lc(k);
            let named = ["title", "name", "subject", "heading", "description", "desc"].iter().any(|w| l.contains(w));
            (named, avg_len(k).min(300))
        })
        .map(|k| k.to_string())?;

    let link = keys
        .iter()
        .filter(|k| share(k, &is_url) >= 60)
        .max_by_key(|k| {
            let l = lc(k);
            (["url", "link", "href"].iter().any(|w| l.contains(w)), l.contains("path") || l.contains("file"))
        })
        .map(|k| k.to_string());

    let reference = keys
        .iter()
        .filter(|k| {
            let l = lc(k);
            **k != &title && (l.ends_with("no") || l.contains("number") || l.ends_with("ref") || l.contains("reference"))
                && share(k, &|s: &str| s.chars().any(|c| c.is_ascii_digit())) >= 60
        })
        .min_by_key(|k| k.len())
        .map(|k| format!("{{{k}}}"));

    let filter = if first.get("isActive").is_some() { "isActive!=N".to_string() } else { String::new() };
    let url = link.map(|k| format!("{{{k}}}")).unwrap_or_else(|| base.to_string());
    Some(JsonMap { ministry: String::new(), office: String::new(), items: String::new(), title: format!("{{{title}}}"), date: date.unwrap_or_default(), reference: reference.unwrap_or_default(), url, filter })
}

fn json_suggestions(v: &Value, body: &[u8], base: &Url) -> Vec<Suggestion> {
    let mut found = Vec::new();
    arrays(v, String::new(), 0, &mut found);
    let mut out = Vec::new();
    for (path, rows) in found {
        let Some(mut map) = guess_map(rows, base) else { continue };
        map.items = path.clone();
        let Ok(items) = parse_json(body, base, &map) else { continue };
        if items.is_empty() {
            continue;
        }
        let where_ = if path.is_empty() { "the response".to_string() } else { format!("\"{path}\"") };
        let mut s = Suggestion::new("json", base.as_str(), items, String::new());
        s.note = format!(
            "Data endpoint: {} rows in {where_}. Title from {}, date from {}.{}",
            s.found,
            map.title,
            if map.date.is_empty() { "nowhere (no date field found)".to_string() } else { map.date.clone() },
            if map.url == base.as_str() { " No link field found; items will link to this address. Edit the link template if the portal has a document URL pattern." } else { "" }
        );
        s.json = map;
        out.push(s);
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.score()));
    out.truncate(3);
    out
}

/// A section name from the portal's host, so the user rarely has to type one.
pub fn guess_category(u: &Url) -> &'static str {
    let h = u.host_str().unwrap_or("").to_lowercase();
    match () {
        _ if h.contains("cbic") || h.contains("gst") => "GST",
        _ if h.contains("incometax") => "Income Tax",
        _ if h.contains("rbi.org") || h.contains("fema") => "RBI / FEMA",
        _ if h.contains("sebi") => "SEBI",
        _ if h.contains("mca.gov") || h.contains("egazette") => "Corporate Laws",
        _ if h.contains("icai") => "ICAI",
        _ if h.contains("dgft") || h.contains("customs") => "Customs",
        _ => "Other",
    }
}

/// A unique-looking id from host and path ("www.ifsca.gov.in/circulars" -> "ifsca-circulars").
pub fn guess_id(u: &Url) -> String {
    let host = u.host_str().unwrap_or("portal").trim_start_matches("www.");
    let main = host.split('.').next().unwrap_or("portal");
    let last = u.path_segments().and_then(|s| s.filter(|p| !p.is_empty()).last()).unwrap_or("");
    let last = last.split('.').next().unwrap_or("");
    let raw = if last.is_empty() { main.to_string() } else { format!("{main}-{last}") };
    let mut id: String = raw.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    while id.contains("--") {
        id = id.replace("--", "-");
    }
    id.trim_matches('-').chars().take(40).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://portal.example.gov.in/notices/list.html").unwrap()
    }

    #[test]
    fn detects_feed() {
        let rss = br#"<?xml version="1.0"?><rss version="2.0"><channel><title>x</title>
            <item><title>Circular on KYC norms for regulated entities</title><link>https://x.in/a</link><pubDate>Mon, 14 Dec 2026 10:00:00 +0530</pubDate></item>
            </channel></rss>"#;
        let a = analyse(rss, &base());
        assert_eq!(a.suggestions[0].kind, "rss");
    }

    #[test]
    fn detects_json_fields() {
        let body = br#"{"status":"ok","result":{"rows":[
            {"id":11,"circularNo":"IFSCA/2026/12","subject":"Framework for fund management entities in IFSC","issueDate":"15/12/2026","pdfUrl":"/docs/12.pdf","updatedOn":"2026-12-16"},
            {"id":10,"circularNo":"IFSCA/2026/11","subject":"Amendment to listing regulations for IFSC exchanges","issueDate":"02/12/2026","pdfUrl":"/docs/11.pdf","updatedOn":"2026-12-03"}
        ]}}"#;
        let a = analyse(body, &base());
        let s = &a.suggestions[0];
        assert_eq!(s.kind, "json");
        assert_eq!(s.json.items, "result.rows");
        assert_eq!(s.json.title, "{subject}");
        assert_eq!(s.json.date, "issueDate");
        assert_eq!(s.json.reference, "{circularNo}");
        assert_eq!(s.json.url, "{pdfUrl}");
        assert_eq!(s.items[0].url, "https://portal.example.gov.in/docs/12.pdf");
        assert_eq!(s.dated, 2);
    }

    #[test]
    fn menu_does_not_beat_a_short_dated_list() {
        let mut menu = String::new();
        for i in 0..40 {
            menu.push_str(&format!("<li><a href=\"/m{i}\">Menu {i}</a></li>"));
        }
        let html = format!(
            r#"<html><body><ul>{menu}</ul><div class="list-group">
            <a class="list-group-item" href="/a/1">Examination schedule announced for the December 2026 session - (09-12-2026)</a>
            <a class="list-group-item" href="/a/2">Virtual classes for students appearing in May 2027 exams - (08-12-2026)</a>
            <a class="list-group-item" href="/a/3">Revised guidelines on articleship registration published - (05-12-2026)</a>
            </div></body></html>"#
        );
        let a = analyse(html.as_bytes(), &base());
        assert_eq!(a.suggestions[0].dated, 3, "{:?}", a.suggestions.iter().map(|s| (&s.item_selector, s.found)).collect::<Vec<_>>());
    }

    #[test]
    fn picks_dated_table_rows_over_menus() {
        let html = r#"<html><head><title>Notices | Example Authority</title>
            <link rel="alternate" type="application/rss+xml" href="/feed.xml"></head><body>
            <ul class="menu"><li><a href="/">Home</a></li><li><a href="/about">About us</a></li><li><a href="/contact">Contact</a></li><li><a href="/rti">RTI</a></li></ul>
            <table><thead><tr><th>Date</th><th>Subject</th></tr></thead><tbody>
            <tr><td>18-12-2026</td><td><a href="/n/3.pdf">Notification regarding revised filing timelines for annual returns</a></td></tr>
            <tr><td>11-12-2026</td><td><a href="/n/2.pdf">Circular on clarification of exemption under section 10</a></td></tr>
            <tr><td>04-12-2026</td><td><a href="/n/1.pdf">Notification amending the fee schedule for registrations</a></td></tr>
            </tbody></table></body></html>"#;
        let a = analyse(html.as_bytes(), &base());
        assert_eq!(a.page_title, "Notices | Example Authority");
        assert_eq!(a.feed_links, vec!["https://portal.example.gov.in/feed.xml"]);
        let best = &a.suggestions[0];
        assert_eq!(best.kind, "html");
        assert_eq!(best.dated, 3);
        assert!(best.items.iter().all(|i| i.url.ends_with(".pdf")));
    }

    #[test]
    fn ids_and_sections() {
        let u = Url::parse("https://www.ifsca.gov.in/Legal/Circulars").unwrap();
        assert_eq!(guess_id(&u), "ifsca-circulars");
        assert_eq!(guess_category(&u), "Other");
        assert_eq!(guess_category(&Url::parse("https://www.gst.gov.in/x").unwrap()), "GST");
    }
}
