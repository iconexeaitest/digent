//! Hand checks for portals that refuse automated readers (MCA circulars).
//!
//! A person opens the portal in their own browser, copies the list (or saves the
//! page) and pastes it here. Digent reads the rows out of the paste, the person
//! ticks what is new, and the check is logged with their name. The review email
//! then says "Checked by hand" with who and when, or that nobody checked.

use crate::app::{AppError, AppRef, AppResult};
use crate::compiler::{Coverage, PayloadItem};
use crate::db::{audit, now_utc};
use crate::extract::{clean_title, collapse, find_date, find_reference, sha256_hex, ExtractedItem};
use crate::hitl;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use url::Url;

pub const KIND: &str = "assisted";

#[derive(Debug, Deserialize)]
pub struct ParseReq {
    pub source_id: String,
    /// Rich clipboard content or a saved page.
    #[serde(default)]
    pub html: String,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct ParsedRow {
    #[serde(flatten)]
    pub item: ExtractedItem,
    /// Already stored earlier for this source.
    pub known: bool,
    /// Dated inside the current digest period.
    pub recent: bool,
}

fn source(app: &AppRef, id: &str) -> AppResult<crate::sources::Source> {
    let s = crate::sources::get(&app.db, id).map_err(hitl::lift)?.ok_or_else(|| AppError::NotFound("no such source".into()))?;
    if s.input.kind != KIND {
        return Err(AppError::BadRequest("this source is read automatically; hand checks are for portals that refuse automated readers".into()));
    }
    Ok(s)
}

pub fn parse(app: &AppRef, r: &ParseReq) -> AppResult<Vec<ParsedRow>> {
    let src = source(app, &r.source_id)?;
    let base = Url::parse(&src.input.url).map_err(|e| AppError::Internal(e.into()))?;
    let mut items = if r.html.trim().is_empty() { Vec::new() } else { from_html(&r.html, &base) };
    if items.is_empty() {
        items = from_text(&r.text, &base);
    }
    items.truncate(500);
    let start = app.today() - chrono::Duration::days(app.cfg.digest.lookback_days);
    app.db
        .with(|c| {
            let mut st = c.prepare("SELECT 1 FROM items WHERE source_id = ?1 AND item_key = ?2")?;
            items
                .into_iter()
                .map(|item| {
                    let known = st.exists(params![r.source_id, item.key()])?;
                    let recent = item.published.is_some_and(|d| d >= start);
                    Ok(ParsedRow { item, known, recent })
                })
                .collect()
        })
        .map_err(hitl::lift)
}

fn from_html(html: &str, base: &Url) -> Vec<ExtractedItem> {
    let a = crate::detect::analyse(html.as_bytes(), base);
    a.suggestions.into_iter().next().map(|s| s.items).unwrap_or_default()
}

/// Plain text: one notice per line. A line that is only a date or a number
/// belongs to the title next to it.
fn from_text(text: &str, base: &Url) -> Vec<ExtractedItem> {
    let mut out: Vec<ExtractedItem> = Vec::new();
    let mut pending_date = None;
    for line in text.lines() {
        let line = collapse(&line.replace('\t', " "));
        if line.is_empty() {
            continue;
        }
        let date = find_date(&line);
        let url = line.split(' ').find(|w| w.starts_with("https://") || w.starts_with("http://")).and_then(|w| Url::parse(w).ok());
        let title = clean_title(&line.split(' ').filter(|w| !w.starts_with("http")).collect::<Vec<_>>().join(" "));
        if title.chars().filter(|c| c.is_alphabetic()).count() < 15 {
            match (date, out.last_mut()) {
                (Some(d), Some(last)) if last.published.is_none() => last.published = Some(d),
                (Some(d), _) => pending_date = Some(d),
                _ => {}
            }
            if let (Some(u), Some(last)) = (url, out.last_mut()) {
                last.url = u.to_string();
            }
            continue;
        }
        out.push(ExtractedItem {
            reference: find_reference(&title),
            title,
            url: url.unwrap_or_else(|| base.clone()).to_string(),
            published: date.or_else(|| pending_date.take()),
        });
    }
    out
}

#[derive(Debug, Deserialize)]
pub struct CheckReq {
    pub source_id: String,
    /// How many rows the person looked at.
    #[serde(default)]
    pub listed: i64,
    #[serde(default)]
    pub items: Vec<CheckItem>,
}

#[derive(Debug, Deserialize)]
pub struct CheckItem {
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub published: Option<String>,
    #[serde(default)]
    pub reference: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CheckResult {
    pub added: usize,
    pub already_known: usize,
    /// The open draft the new items went into, if there was one.
    pub digest_id: Option<String>,
}

/// Stores the ticked rows, logs the check and updates the open draft.
pub fn check(app: &AppRef, r: &CheckReq, actor: &str) -> AppResult<CheckResult> {
    let src = source(app, &r.source_id)?;
    if r.items.len() > 200 {
        return Err(AppError::BadRequest("at most 200 items in one check".into()));
    }
    let mut clean: Vec<ExtractedItem> = Vec::new();
    for i in &r.items {
        let title = collapse(i.title.trim());
        if title.chars().count() < 5 || title.len() > 600 {
            return Err(AppError::BadRequest(format!("a title must be 5 to 600 characters: '{}'", title.chars().take(60).collect::<String>())));
        }
        if !Url::parse(i.url.trim()).is_ok_and(|u| matches!(u.scheme(), "http" | "https")) {
            return Err(AppError::BadRequest(format!("the link for '{title}' is not a web address")));
        }
        clean.push(ExtractedItem {
            title,
            url: i.url.trim().to_string(),
            published: i.published.as_deref().and_then(find_date),
            reference: i.reference.clone().map(|s| collapse(s.trim())).filter(|s| !s.is_empty()),
        });
    }

    let now = now_utc();
    let snapshot = sha256_hex(serde_json::to_string(&clean).map_err(|e| AppError::Internal(e.into()))?.as_bytes());
    let detail = |added: usize| format!("Checked by {actor}. {added} added.");
    let mut new_items: Vec<PayloadItem> = Vec::new();
    app.db
        .tx(|c| {
            for i in &clean {
                let n = c.execute(
                    "INSERT OR IGNORE INTO items (source_id, item_key, url, title, published, reference, first_seen_at, snapshot_sha256)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![r.source_id, i.key(), i.url, i.title, i.published.map(|d| d.to_string()), i.reference, now, snapshot],
                )?;
                if n == 1 {
                    new_items.push(PayloadItem {
                        item_id: c.last_insert_rowid(),
                        title: i.title.clone(),
                        url: i.url.clone(),
                        published: i.published.map(|d| d.to_string()),
                        reference: i.reference.clone(),
                        source_id: r.source_id.clone(),
                        source_name: src.input.name.clone(),
                        first_seen: now.clone(),
                        snapshot_sha256: snapshot.clone(),
                        included: true,
                        quote: None,
                    });
                }
            }
            let added = new_items.len();
            let listed = r.listed.clamp(added as i64, 100_000);
            c.execute(
                "INSERT INTO hand_checks (source_id, at, actor, listed, added) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![r.source_id, now, actor, listed, added as i64],
            )?;
            c.execute(
                "UPDATE sources SET baseline_done = 1, last_run_at = ?1, last_status = 'checked', last_error = ?2, last_found = ?3, last_new = ?4 WHERE id = ?5",
                params![now, detail(added), listed, added as i64, r.source_id],
            )?;
            c.execute(
                "INSERT INTO fetch_log (run_id, source_id, at, status, found, new_items, error) VALUES ('hand', ?1, ?2, 'checked', ?3, ?4, ?5)",
                params![r.source_id, now, listed, added as i64, detail(added)],
            )?;
            audit(c, actor, "source.checked_by_hand", None, &format!("{}: {listed} looked at, {added} added", r.source_id))?;
            Ok(())
        })
        .map_err(hitl::lift)?;

    let added = new_items.len();
    let cov = Coverage {
        source_id: r.source_id.clone(),
        source_name: src.input.name.clone(),
        category: src.input.category.clone(),
        status: "checked".into(),
        checked_at: Some(now),
        found: r.listed.max(added as i64),
        new_items: added as i64,
        error: Some(detail(added)),
    };
    let digest_id = hitl::merge_hand_check(app, &src.input.category, new_items, cov, actor)?;
    Ok(CheckResult { added, already_known: clean.len() - added, digest_id })
}

/// Latest hand check of a source inside the digest period, as (when, who, looked at, added).
pub fn latest(app: &AppRef, source_id: &str) -> anyhow::Result<Option<(String, String, i64, i64)>> {
    let from = (chrono::Utc::now() - chrono::Duration::days(app.cfg.digest.lookback_days)).format("%Y-%m-%dT%H:%M:%SZ").to_string();
    app.db.with(|c| {
        Ok(c.query_row(
            "SELECT at, actor, listed, added FROM hand_checks WHERE source_id = ?1 AND at >= ?2 ORDER BY id DESC LIMIT 1",
            params![source_id, from],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .ok())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn base() -> Url {
        Url::parse("https://www.mca.gov.in/content/mca/global/en/acts-rules/ebooks/circulars.html").unwrap()
    }

    #[test]
    fn reads_a_copied_table() {
        let html = r#"<table><tbody>
          <tr><td>General Circular No. 08/2026</td><td>Relaxation of additional fees for filing annual forms</td><td>18/12/2026</td><td><a href="/bin/dms/getdocument?mds=a1">Download</a></td></tr>
          <tr><td>General Circular No. 07/2026</td><td>Clarification on holding of annual general meeting through video conference</td><td>02/12/2026</td><td><a href="/bin/dms/getdocument?mds=b2">Download</a></td></tr>
          <tr><td>General Circular No. 06/2026</td><td>Extension of time for filing the cost audit report</td><td>10/11/2026</td><td><a href="/bin/dms/getdocument?mds=c3">Download</a></td></tr>
        </tbody></table>"#;
        let v = from_html(html, &base());
        assert_eq!(v.len(), 3, "{v:?}");
        assert!(v[0].title.contains("Relaxation of additional fees"));
        assert!(v[0].url.starts_with("https://www.mca.gov.in/bin/dms/"));
        assert_eq!(v[0].published, NaiveDate::from_ymd_opt(2026, 12, 18));
    }

    #[test]
    fn reads_plain_text_with_dates_on_their_own_line() {
        let t = "Relaxation of additional fees for filing annual forms\n18/12/2026\n\nClarification on holding of annual general meeting through VC 02/12/2026 https://www.mca.gov.in/x.pdf\n";
        let v = from_text(t, &base());
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].published, NaiveDate::from_ymd_opt(2026, 12, 18));
        assert_eq!(v[0].url, base().to_string());
        assert_eq!(v[1].url, "https://www.mca.gov.in/x.pdf");
    }
}
