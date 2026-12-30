//! Every notice on record, with filters; moving one to another category; and the
//! transcript a person pasted for a video.

use crate::app::{AppError, AppRef, AppResult};
use crate::categories::{self, OF_ITEM};
use crate::db::{audit, now_utc};
use crate::extract::collapse;
use crate::hitl;
use chrono::NaiveDate;
use rusqlite::{params, params_from_iter, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const PAGE: i64 = 50;
const LONGEST_TRANSCRIPT: usize = 600_000;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub category: String,
    pub source: String,
    /// Date of publication, both ends included.
    pub from: String,
    pub to: String,
    pub q: String,
    pub page: i64,
    pub limit: i64,
}

#[derive(Debug, Serialize)]
pub struct Notice {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub published: Option<String>,
    pub first_seen: String,
    pub reference: Option<String>,
    pub category: String,
    /// The source's own category, when someone moved this notice.
    pub moved_from: Option<String>,
    pub source_id: String,
    pub source: String,
    /// "history" | "new" | "approved"
    pub state: String,
    pub digest_id: Option<String>,
    pub transcript: bool,
    /// Where the words were found in the transcript.
    pub excerpt: Option<String>,
}

fn date(s: &str) -> AppResult<Option<String>> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    s.parse::<NaiveDate>().map(|d| Some(d.to_string())).map_err(|_| AppError::BadRequest(format!("'{s}' is not a date like 2026-12-19")))
}

/// The notices that match, newest first, with how many there are in each category
/// if the category filter were taken off.
pub fn find(app: &AppRef, f: &Filter) -> AppResult<Value> {
    let mut wh = vec!["1 = 1".to_string()];
    let mut args: Vec<String> = Vec::new();
    if let Some(d) = date(&f.from)? {
        wh.push("i.published >= ?".into());
        args.push(d);
    }
    if let Some(d) = date(&f.to)? {
        wh.push("i.published <= ?".into());
        args.push(d);
    }
    if !f.source.trim().is_empty() {
        wh.push("s.id = ?".into());
        args.push(f.source.trim().into());
    }
    let words: Vec<String> = f.q.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(12).map(str::to_lowercase).collect();
    let fts = crate::bot::fts_query(&words, false);
    if !words.is_empty() {
        wh.push("(i.id IN (SELECT rowid FROM items_fts WHERE items_fts MATCH ?) OR i.id IN (SELECT rowid FROM transcripts_fts WHERE transcripts_fts MATCH ?))".into());
        args.extend([fts.clone(), fts.clone()]);
    }
    let from = "FROM items i JOIN sources s ON s.id = i.source_id LEFT JOIN transcripts t ON t.item_id = i.id";
    let limit = if f.limit > 0 { f.limit.min(200) } else { PAGE };
    let offset = f.page.clamp(0, 100_000) * limit;
    app.db
        .with(|c| {
            let by_category = c
                .prepare(&format!("SELECT {OF_ITEM}, count(*) {from} WHERE {} GROUP BY 1", wh.join(" AND ")))?
                .query_map(params_from_iter(&args), |r| Ok((r.get::<_, String>(0)?, json!(r.get::<_, i64>(1)?))))?
                .collect::<rusqlite::Result<serde_json::Map<_, _>>>()?;
            if !f.category.trim().is_empty() {
                wh.push(format!("{OF_ITEM} = ? COLLATE NOCASE"));
                args.push(f.category.trim().into());
            }
            let wh = wh.join(" AND ");
            let total: i64 = c.query_row(&format!("SELECT count(*) {from} WHERE {wh}"), params_from_iter(&args), |r| r.get(0))?;
            let mut excerpt = c.prepare("SELECT snippet(transcripts_fts, 0, '', '', ' … ', 24) FROM transcripts_fts WHERE rowid = ?1 AND transcripts_fts MATCH ?2")?;
            let items = c
                .prepare(&format!(
                    "SELECT i.id, i.title, i.url, i.published, i.first_seen_at, i.reference, {OF_ITEM}, i.category IS NOT NULL AND i.category != s.category,
                         s.category, s.id, s.name, i.baseline, i.claimed_by, t.item_id IS NOT NULL
                     {from} WHERE {wh} ORDER BY coalesce(i.published, substr(i.first_seen_at, 1, 10)) DESC, i.id DESC LIMIT {limit} OFFSET {offset}"
                ))?
                .query_map(params_from_iter(&args), |r| {
                    let (baseline, digest_id): (bool, Option<String>) = (r.get(11)?, r.get(12)?);
                    Ok(Notice {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        url: r.get(2)?,
                        published: r.get(3)?,
                        first_seen: r.get(4)?,
                        reference: r.get(5)?,
                        category: r.get(6)?,
                        moved_from: if r.get(7)? { Some(r.get(8)?) } else { None },
                        source_id: r.get(9)?,
                        source: r.get(10)?,
                        state: if digest_id.is_some() { "approved" } else if baseline { "history" } else { "new" }.into(),
                        digest_id,
                        transcript: r.get(13)?,
                        excerpt: None,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
                .into_iter()
                .map(|mut n| {
                    if n.transcript && !words.is_empty() {
                        n.excerpt = excerpt.query_row(params![n.id, fts], |r| r.get(0)).optional()?;
                    }
                    Ok(n)
                })
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(json!({"total": total, "page_size": limit, "by_category": by_category, "items": items}))
        })
        .map_err(hitl::lift)
}

/// Moves one notice to another category; an empty name gives it back its source's.
pub fn classify(app: &AppRef, id: i64, category: &str, actor: &str) -> AppResult<String> {
    let category = category.trim();
    if !category.is_empty() && !categories::names(&app.db).map_err(hitl::lift)?.iter().any(|n| n.eq_ignore_ascii_case(category)) {
        return Err(AppError::BadRequest(format!("there is no category called {category}")));
    }
    let now_in = app
        .db
        .tx(|c| {
            let own: String = c
                .query_row("SELECT s.category FROM items i JOIN sources s ON s.id = i.source_id WHERE i.id = ?1", [id], |r| r.get(0))
                .optional()?
                .ok_or_else(|| anyhow::Error::new(AppError::NotFound("no such notice".into())))?;
            let to = if category.is_empty() { own.clone() } else { categories::ensure(c, category)? };
            c.execute("UPDATE items SET category = ?1 WHERE id = ?2", params![(to != own).then_some(&to), id])?;
            audit(c, actor, "notice.moved", None, &format!("{id} to {to}"))?;
            Ok(to)
        })
        .map_err(hitl::lift)?;
    hitl::move_item(app, id, &now_in, actor)?;
    Ok(now_in)
}

fn is_video(url: &str) -> bool {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).is_some_and(|h| h == "youtube.com" || h == "youtu.be")
}

pub fn transcript(app: &AppRef, id: i64) -> AppResult<Value> {
    app.db
        .with(|c| {
            Ok(c.query_row(
                "SELECT i.title, i.url, s.name, t.text, t.added_by, t.added_at FROM items i JOIN sources s ON s.id = i.source_id
                 LEFT JOIN transcripts t ON t.item_id = i.id WHERE i.id = ?1",
                [id],
                |r| {
                    Ok(json!({"id": id, "title": r.get::<_, String>(0)?, "url": r.get::<_, String>(1)?, "source": r.get::<_, String>(2)?,
                        "text": r.get::<_, Option<String>>(3)?, "added_by": r.get::<_, Option<String>>(4)?, "added_at": r.get::<_, Option<String>>(5)?}))
                },
            )
            .optional()?)
        })
        .map_err(hitl::lift)?
        .ok_or_else(|| AppError::NotFound("no such notice".into()))
}

/// Stores the transcript a person copied from the video's page. Empty text removes it.
pub fn set_transcript(app: &AppRef, id: i64, text: &str, actor: &str) -> AppResult<()> {
    let text = text.trim().replace("\r\n", "\n");
    if text.len() > LONGEST_TRANSCRIPT {
        return Err(AppError::BadRequest("that is longer than any transcript should be (600,000 characters)".into()));
    }
    let url = transcript(app, id)?["url"].as_str().unwrap_or_default().to_string();
    if !is_video(&url) {
        return Err(AppError::BadRequest("a transcript belongs to a YouTube video; this notice is not one".into()));
    }
    app.db
        .tx(|c| {
            c.execute("DELETE FROM transcripts WHERE item_id = ?1", [id])?;
            if !text.is_empty() {
                c.execute("INSERT INTO transcripts (item_id, text, added_by, added_at) VALUES (?1, ?2, ?3, ?4)", params![id, text, actor, now_utc()])?;
            }
            audit(c, actor, if text.is_empty() { "transcript.removed" } else { "transcript.added" }, None, &format!("{id}, {} characters", text.chars().count()))
        })
        .map_err(hitl::lift)
}

/// The transcript as running text: the time stamps on their own lines are dropped,
/// the words are untouched.
pub fn spoken(text: &str) -> String {
    let stamp = |l: &str| l.contains(':') && l.chars().all(|c| c.is_ascii_digit() || c == ':');
    collapse(&text.lines().map(str::trim).filter(|l| !stamp(l)).collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_stamps_go_and_words_stay() {
        assert_eq!(spoken("0:00\nGood morning.\n0:04\nThe ratio is 3:1 today\n1:02:11\nand holds."), "Good morning. The ratio is 3:1 today and holds.");
    }

    #[test]
    fn only_videos_take_a_transcript() {
        assert!(is_video("https://www.youtube.com/watch?v=abc") && is_video("https://youtu.be/abc"));
        assert!(!is_video("https://youtube.com.example.org/watch") && !is_video("https://www.rbi.org.in/"));
    }
}
