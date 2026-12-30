//! Deterministic digest compiler.
//!
//! Input: stored items and this week's fetch results. Output: a canonical payload,
//! its SHA-256, and email renderings. Nothing here writes prose: every line in
//! the email is either an official title with its link, a date, a reference
//! number found in the source text, or text a human typed (the editor's note).

use crate::config::DigestConfig;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Payload {
    pub title: String,
    pub firm_name: String,
    pub period_start: String,
    pub period_end: String,
    pub compiled_at: String,
    pub editor_note: String,
    pub sections: Vec<Section>,
    pub coverage: Vec<Coverage>,
    pub disclaimer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Section {
    pub category: String,
    pub items: Vec<PayloadItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PayloadItem {
    pub item_id: i64,
    pub title: String,
    pub url: String,
    pub published: Option<String>,
    pub reference: Option<String>,
    pub source_id: String,
    pub source_name: String,
    pub first_seen: String,
    pub snapshot_sha256: String,
    pub included: bool,
    /// A passage a person picked from the video's transcript, word for word.
    /// Left out when absent, so digests from earlier versions keep their fingerprint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Coverage {
    pub source_id: String,
    pub source_name: String,
    pub category: String,
    pub status: String,
    pub checked_at: Option<String>,
    pub found: i64,
    pub new_items: i64,
    pub error: Option<String>,
}

/// A candidate item as read from the database.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub item_id: i64,
    pub title: String,
    pub url: String,
    pub published: Option<String>,
    pub reference: Option<String>,
    pub source_id: String,
    pub source_name: String,
    pub category: String,
    pub first_seen: String,
    pub snapshot_sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    /// Senior's copy: draft banner, coverage table, approve/reject buttons.
    Review,
    /// What clients receive.
    Client,
}

impl Payload {
    pub fn included_count(&self) -> usize {
        self.sections.iter().flat_map(|s| &s.items).filter(|i| i.included).count()
    }

    pub fn total_count(&self) -> usize {
        self.sections.iter().map(|s| s.items.len()).sum()
    }

    /// SHA-256 of the canonical JSON. Any change to an item, its inclusion,
    /// the note or the coverage changes this value and voids earlier approvals.
    pub fn sha256(&self) -> String {
        let bytes = serde_json::to_vec(self).expect("payload serialises");
        crate::extract::sha256_hex(&bytes)
    }

    pub fn subject(&self) -> String {
        format!("{} | {} to {}", self.title, fmt_date(&self.period_start), fmt_date(&self.period_end))
    }

    pub fn set_included(&mut self, item_id: i64, included: bool) -> bool {
        for s in &mut self.sections {
            for i in &mut s.items {
                if i.item_id == item_id {
                    i.included = included;
                    return true;
                }
            }
        }
        false
    }

    pub fn included_item_ids(&self) -> Vec<i64> {
        self.sections.iter().flat_map(|s| &s.items).filter(|i| i.included).map(|i| i.item_id).collect()
    }
}

fn normalise_key(title: &str) -> String {
    title.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

#[allow(clippy::too_many_arguments)]
pub fn build_payload(
    cfg: &DigestConfig,
    order: &[String],
    period_start: NaiveDate,
    period_end: NaiveDate,
    compiled_at: &str,
    candidates: Vec<Candidate>,
    coverage: Vec<Coverage>,
    editor_note: &str,
) -> Payload {
    // The same document is often listed by two sources (e.g. CBIC GST and CBIC Customs pages).
    let mut seen_url = HashSet::new();
    let mut seen_title = HashSet::new();
    let mut by_cat: BTreeMap<String, Vec<Candidate>> = BTreeMap::new();
    for c in candidates {
        let url_key = c.url.trim().to_lowercase();
        let title_key = normalise_key(&c.title);
        let dup_url = !url_key.is_empty() && !seen_url.insert(url_key);
        let dup_title = !seen_title.insert(title_key);
        if dup_url && dup_title {
            continue;
        }
        by_cat.entry(c.category.clone()).or_default().push(c);
    }

    let mut cats: Vec<String> = by_cat.keys().cloned().collect();
    cats.sort_by_key(|c| {
        let pos = order.iter().position(|o| o.eq_ignore_ascii_case(c)).unwrap_or(usize::MAX);
        (pos, c.to_lowercase())
    });

    let sections = cats
        .into_iter()
        .map(|cat| {
            let mut items = by_cat.remove(&cat).unwrap_or_default();
            // Newest first; undated items after dated ones; title as a stable tie-break.
            items.sort_by(|a, b| {
                b.published.cmp(&a.published).then_with(|| a.title.cmp(&b.title)).then(a.item_id.cmp(&b.item_id))
            });
            let items = items
                .into_iter()
                .enumerate()
                .map(|(idx, c)| PayloadItem {
                    included: idx < cfg.max_items_per_section,
                    item_id: c.item_id,
                    title: c.title,
                    url: c.url,
                    published: c.published,
                    reference: c.reference,
                    source_id: c.source_id,
                    source_name: c.source_name,
                    first_seen: c.first_seen,
                    snapshot_sha256: c.snapshot_sha256,
                    quote: None,
                })
                .collect();
            Section { category: cat, items }
        })
        .collect();

    Payload {
        title: cfg.title.clone(),
        firm_name: cfg.firm_name.clone(),
        period_start: period_start.to_string(),
        period_end: period_end.to_string(),
        compiled_at: compiled_at.to_string(),
        editor_note: editor_note.trim().to_string(),
        sections,
        coverage,
        disclaimer: cfg.disclaimer.clone(),
    }
}

// --------------------------------------------------------------------------
// Rendering
// --------------------------------------------------------------------------

pub fn fmt_date(iso: &str) -> String {
    NaiveDate::parse_from_str(iso.get(..10).unwrap_or(iso), "%Y-%m-%d")
        .map(|d| d.format("%d %b %Y").to_string())
        .unwrap_or_else(|_| iso.to_string())
}

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(ch),
        }
    }
    o
}

fn note_html(note: &str) -> String {
    note.split("\n\n")
        .filter(|p| !p.trim().is_empty())
        .map(|p| format!("<p style=\"margin:0 0 10px 0;\">{}</p>", esc(p.trim()).replace('\n', "<br>")))
        .collect()
}

/// Review-only links shown above the digest in the senior's copy.
pub struct ReviewLinks {
    pub approve_url: String,
    pub reject_url: String,
    pub expires: String,
    pub digest_sha256: String,
}

const FONT: &str = "'Open Sans', Roboto, Arial, Helvetica, sans-serif";
// Grayscale house palette; colour only for status words.
const INK: &str = "#1A1A1A";
const INK2: &str = "#595959";
const RULE: &str = "#BFBFBF";
const PANEL: &str = "#F2F2F2";

pub fn render_html(p: &Payload, audience: Audience, links: Option<&ReviewLinks>) -> String {
    let mut h = String::new();
    h.push_str(&format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
         <title>{}</title></head><body style=\"margin:0;padding:0;background:#ffffff;\">\
         <table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" style=\"background:#ffffff;\"><tr><td align=\"center\" style=\"padding:24px 12px;\">\
         <table role=\"presentation\" width=\"660\" cellpadding=\"0\" cellspacing=\"0\" style=\"max-width:660px;width:100%;background:#ffffff;font-family:{FONT};font-size:15px;line-height:1.55;color:{INK};text-align:left;\">",
        esc(&p.subject())
    ));

    if audience == Audience::Review {
        h.push_str(&format!("<tr><td style=\"background:{PANEL};padding:16px 24px;font-size:14px;\">"));
        h.push_str("<div style=\"font-size:12px;font-weight:bold;color:#9A6B1F;letter-spacing:0.03em;\">DRAFT, AWAITING YOUR APPROVAL</div>");
        h.push_str("<div style=\"margin-top:4px;\">Clients have not received this. ");
        h.push_str(&format!(
            "{} item(s) included, {} held back. ",
            p.included_count(),
            p.total_count() - p.included_count()
        ));
        h.push_str("</div>");
        if let Some(l) = links {
            h.push_str(&format!(
                "<div style=\"margin-top:14px;\">\
                 <a href=\"{}\" style=\"display:inline-block;background:{INK};color:#ffffff;text-decoration:none;padding:9px 18px;font-weight:bold;border:1px solid {INK};margin-right:8px;\">Approve</a>\
                 <a href=\"{}\" style=\"display:inline-block;background:#ffffff;color:{INK};border:1px solid {INK};text-decoration:none;padding:9px 18px;font-weight:bold;\">Reject with a reason</a></div>\
                 <div style=\"margin-top:10px;font-size:12px;color:{INK2};\">Each link opens a confirmation page; nothing is decided until you press the button there. Links expire {}. Version {}.</div>",
                esc(&l.approve_url),
                esc(&l.reject_url),
                esc(&l.expires),
                &l.digest_sha256[..12.min(l.digest_sha256.len())]
            ));
        }
        h.push_str("</td></tr>");
    }

    // Header
    h.push_str(&format!(
        "<tr><td style=\"padding:28px 24px 14px 24px;border-bottom:1px solid {RULE};\">\
         <div style=\"font-size:13px;color:{INK2};\">{}</div>\
         <div style=\"font-size:24px;font-weight:bold;margin-top:2px;\">{}</div>\
         <div style=\"font-size:14px;color:{INK2};margin-top:2px;\">{} to {}</div></td></tr>",
        esc(&p.firm_name),
        esc(&p.title),
        fmt_date(&p.period_start),
        fmt_date(&p.period_end)
    ));

    if !p.editor_note.is_empty() {
        h.push_str(&format!("<tr><td style=\"padding:16px 24px 4px 24px;\">{}</td></tr>", note_html(&p.editor_note)));
    }

    let included = p.included_count();
    if included == 0 {
        h.push_str("<tr><td style=\"padding:16px 24px;\">No new notifications, circulars or orders were published on the tracked portals in this period.</td></tr>");
    }

    for s in &p.sections {
        let items: Vec<&PayloadItem> = s.items.iter().filter(|i| i.included).collect();
        if items.is_empty() {
            continue;
        }
        h.push_str(&format!(
            "<tr><td style=\"padding:22px 24px 2px 24px;\"><div style=\"font-size:17px;font-weight:bold;\">{} <span style=\"font-weight:normal;color:{INK2};font-size:14px;\">{}</span></div></td></tr>",
            esc(&s.category),
            items.len()
        ));
        h.push_str("<tr><td style=\"padding:2px 24px 0 24px;\"><table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\">");
        for i in items {
            let meta = [
                i.published.as_deref().map(fmt_date),
                i.reference.clone(),
                Some(i.source_name.clone()),
            ]
            .into_iter()
            .flatten()
            .map(|m| esc(&m))
            .collect::<Vec<_>>()
            .join(" &middot; ");
            h.push_str(&format!(
                "<tr><td style=\"padding:10px 0;border-top:1px solid {RULE};\">\
                 <a href=\"{}\" style=\"color:{INK};text-decoration:underline;font-weight:bold;\">{}</a>\
                 <div style=\"font-size:13px;color:{INK2};margin-top:2px;\">{}</div>{}</td></tr>",
                esc(&i.url),
                esc(&i.title),
                meta,
                i.quote.as_deref().map(|q| format!("<div style=\"font-size:14px;margin-top:8px;padding-left:12px;border-left:2px solid {RULE};\">&ldquo;{}&rdquo;<div style=\"font-size:12px;color:{INK2};\">Quoted from the video</div></div>", esc(q))).unwrap_or_default()
            ));
        }
        h.push_str("</table></td></tr>");
    }

    if audience == Audience::Review && !p.coverage.is_empty() {
        h.push_str(&format!("<tr><td style=\"padding:28px 24px 4px 24px;\"><div style=\"font-size:15px;font-weight:bold;\">Portals checked for this draft</div>\
                    <div style=\"font-size:13px;color:{INK2};\">Anything not marked Read or Checked by hand was not covered this week. Check those portals by hand before approving.</div></td></tr>"));
        h.push_str("<tr><td style=\"padding:6px 24px 0 24px;\"><table role=\"presentation\" width=\"100%\" cellpadding=\"5\" cellspacing=\"0\" style=\"font-size:13px;border-collapse:collapse;\">");
        h.push_str(&format!("<tr><th align=\"left\" style=\"border-top:1px solid {INK};border-bottom:1px solid {INK};padding-left:0;\">Portal</th><th align=\"left\" style=\"border-top:1px solid {INK};border-bottom:1px solid {INK};\">Result</th><th align=\"right\" style=\"border-top:1px solid {INK};border-bottom:1px solid {INK};\">Listed</th><th align=\"right\" style=\"border-top:1px solid {INK};border-bottom:1px solid {INK};padding-right:0;\">New</th></tr>"));
        for c in &p.coverage {
            let (label, color) = match c.status.as_str() {
                "ok" => ("Read", "#3E7A4F"),
                "empty" => ("Nothing matched", "#9A6B1F"),
                "blocked" => ("Blocked by portal", "#A33A3A"),
                "js_only" => ("Needs a browser", "#A33A3A"),
                "checked" => ("Checked by hand", "#3E7A4F"),
                "needs_check" => ("Not checked by hand yet", "#A33A3A"),
                "not_run" => ("Not checked", "#A33A3A"),
                _ => ("Error", "#A33A3A"),
            };
            let detail = c.error.as_deref().map(|e| format!("<div style=\"color:{INK2};\">{}</div>", esc(e))).unwrap_or_default();
            h.push_str(&format!(
                "<tr><td style=\"border-bottom:1px solid {RULE};padding-left:0;vertical-align:top;\">{}<div style=\"color:{INK2};\">{}</div></td><td style=\"border-bottom:1px solid {RULE};vertical-align:top;\"><span style=\"color:{color};font-weight:bold;\">{label}</span>{detail}</td><td align=\"right\" style=\"border-bottom:1px solid {RULE};vertical-align:top;\">{}</td><td align=\"right\" style=\"border-bottom:1px solid {RULE};padding-right:0;vertical-align:top;\">{}</td></tr>",
                esc(&c.source_name),
                esc(&c.category),
                c.found,
                c.new_items
            ));
        }
        h.push_str("</table></td></tr>");
    }

    h.push_str(&format!(
        "<tr><td style=\"padding:28px 24px 28px 24px;font-size:12px;color:{INK2};\">{}</td></tr>",
        esc(&p.disclaimer)
    ));
    h.push_str("</table></td></tr></table></body></html>");
    h
}

pub fn render_text(p: &Payload, audience: Audience, links: Option<&ReviewLinks>) -> String {
    let mut t = String::new();
    if audience == Audience::Review {
        t.push_str("DRAFT FOR YOUR APPROVAL. Clients have not received this.\n");
        if let Some(l) = links {
            t.push_str(&format!("Approve: {}\nReject:  {}\nLinks expire {}.\n", l.approve_url, l.reject_url, l.expires));
        }
        t.push('\n');
    }
    t.push_str(&format!("{}\n{}\n{} to {}\n\n", p.firm_name, p.title, fmt_date(&p.period_start), fmt_date(&p.period_end)));
    if !p.editor_note.is_empty() {
        t.push_str(&p.editor_note);
        t.push_str("\n\n");
    }
    if p.included_count() == 0 {
        t.push_str("No new notifications, circulars or orders were published on the tracked portals in this period.\n\n");
    }
    for s in &p.sections {
        let items: Vec<&PayloadItem> = s.items.iter().filter(|i| i.included).collect();
        if items.is_empty() {
            continue;
        }
        t.push_str(&format!("{} ({})\n{}\n", s.category, items.len(), "-".repeat(s.category.len() + 4)));
        for i in items {
            t.push_str(&format!("* {}\n", i.title));
            let meta = [i.published.as_deref().map(fmt_date), i.reference.clone(), Some(i.source_name.clone())]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" | ");
            t.push_str(&format!("  {meta}\n  {}\n", i.url));
            if let Some(q) = &i.quote {
                t.push_str(&format!("  Quoted from the video: \"{q}\"\n"));
            }
        }
        t.push('\n');
    }
    if audience == Audience::Review {
        t.push_str("Portals checked:\n");
        for c in &p.coverage {
            t.push_str(&format!(
                "  {} [{}] listed {}, new {}{}\n",
                c.source_name,
                c.status,
                c.found,
                c.new_items,
                c.error.as_deref().map(|e| format!(" - {e}")).unwrap_or_default()
            ));
        }
        t.push('\n');
    }
    t.push_str(&p.disclaimer);
    t.push('\n');
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(id: i64, cat: &str, title: &str, url: &str, date: Option<&str>) -> Candidate {
        Candidate {
            item_id: id,
            title: title.into(),
            url: url.into(),
            published: date.map(str::to_string),
            reference: None,
            source_id: "s".into(),
            source_name: "Source".into(),
            category: cat.into(),
            first_seen: "2026-12-18T00:00:00Z".into(),
            snapshot_sha256: "a".repeat(64),
        }
    }

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn orders_sections_dedupes_and_hashes_stably() {
        let cfg = DigestConfig::default();
        let cands = vec![
            cand(1, "SEBI", "Circular on mutual funds", "https://x/1", Some("2026-12-10")),
            cand(2, "GST", "Notification on GSTR-3B due date", "https://x/2", Some("2026-12-11")),
            cand(3, "GST", "Notification on GSTR-3B due date", "https://x/2", Some("2026-12-11")),
            cand(4, "GST", "Advisory on e-invoice", "https://x/4", Some("2026-12-15")),
        ];
        let p = build_payload(&cfg, &cfg.section_order, d("2026-12-12"), d("2026-12-19"), "t", cands.clone(), vec![], "");
        assert_eq!(p.sections[0].category, "GST");
        assert_eq!(p.sections[0].items.len(), 2);
        assert_eq!(p.sections[0].items[0].item_id, 4);
        let p2 = build_payload(&cfg, &cfg.section_order, d("2026-12-12"), d("2026-12-19"), "t", cands, vec![], "");
        assert_eq!(p.sha256(), p2.sha256());

        let mut p3 = p.clone();
        p3.set_included(4, false);
        assert_ne!(p.sha256(), p3.sha256());
        assert_eq!(p3.included_count(), 2);
    }

    #[test]
    fn renders_escape_html_and_hide_excluded() {
        let cfg = DigestConfig::default();
        let mut p = build_payload(
            &cfg,
            &cfg.section_order,
            d("2026-12-12"),
            d("2026-12-19"),
            "t",
            vec![cand(1, "GST", "Rule <script>", "https://x/1", None), cand(2, "GST", "Held back item", "https://x/2", None)],
            vec![],
            "Note from partner",
        );
        p.set_included(2, false);
        let html = render_html(&p, Audience::Client, None);
        assert!(html.contains("Rule &lt;script&gt;"));
        assert!(!html.contains("Held back item"));
        assert!(!html.contains("AWAITING YOUR APPROVAL"));
        assert!(html.contains("Note from partner"));
        let review = render_html(&p, Audience::Review, None);
        assert!(review.contains("DRAFT, AWAITING YOUR APPROVAL"));
    }
}
