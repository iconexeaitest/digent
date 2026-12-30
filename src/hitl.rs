//! Human-in-the-loop state machine.
//!
//! ```text
//!  Draft ──submit──▶ PendingReview ──approve──▶ Approved ──release──▶ Sent
//!    ▲                 │      │                    (auto, manual, or
//!    └──── recall ─────┘      └──reject──▶ Rejected ──revise──▶ new Draft
//! ```
//!
//! A senior's decision is bound to the SHA-256 of the exact payload they saw.
//! Editing a draft changes the hash, so earlier review links stop working.
//! Review links only act on POST, so mail scanners that pre-open links cannot
//! approve anything.

use crate::app::{AppError, AppRef, AppResult};
use crate::compiler::{render_html, render_text, Audience, Payload, ReviewLinks};
use crate::config::{ClientChannel, OnApproval};
use crate::db::{audit, now_utc};
use crate::extract::sha256_hex;
use crate::{automation, mailer, recipients};
use rand::RngCore;
use rusqlite::{params, OptionalExtension, Row};
use serde::Serialize;
use serde_json::json;

#[derive(Debug, Clone, Serialize)]
pub struct Digest {
    pub id: String,
    pub revision: i64,
    pub parent_id: Option<String>,
    pub run_id: Option<String>,
    pub period_start: String,
    pub period_end: String,
    pub status: String,
    pub digest_sha256: String,
    pub subject: String,
    pub created_at: String,
    pub submitted_at: Option<String>,
    pub decided_at: Option<String>,
    pub decided_by: Option<String>,
    pub decision_note: Option<String>,
    pub sent_at: Option<String>,
    pub submitted_by: Option<String>,
    pub included: usize,
    pub total: usize,
    pub payload: Payload,
}

fn digest_from_row(r: &Row) -> rusqlite::Result<Digest> {
    let raw: String = r.get("payload_json")?;
    let payload: Payload = serde_json::from_str(&raw)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e)))?;
    Ok(Digest {
        id: r.get("id")?,
        revision: r.get("revision")?,
        parent_id: r.get("parent_id")?,
        run_id: r.get("run_id")?,
        period_start: r.get("period_start")?,
        period_end: r.get("period_end")?,
        status: r.get("status")?,
        digest_sha256: r.get("digest_sha256")?,
        subject: r.get("subject")?,
        created_at: r.get("created_at")?,
        submitted_at: r.get("submitted_at")?,
        decided_at: r.get("decided_at")?,
        decided_by: r.get("decided_by")?,
        decision_note: r.get("decision_note")?,
        sent_at: r.get("sent_at")?,
        submitted_by: r.get("submitted_by")?,
        included: payload.included_count(),
        total: payload.total_count(),
        payload,
    })
}

/// Turns errors raised inside DB closures back into typed web errors.
pub fn lift(e: anyhow::Error) -> AppError {
    match e.downcast::<AppError>() {
        Ok(a) => a,
        Err(e) => {
            let msg = format!("{e:#}");
            if let Some(pos) = msg.find("HITL:") {
                AppError::Conflict(msg[pos..].to_string())
            } else {
                AppError::Internal(e)
            }
        }
    }
}

fn conflict(msg: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(AppError::Conflict(msg.into()))
}

pub fn get(app: &AppRef, id: &str) -> AppResult<Digest> {
    app.db
        .with(|c| Ok(c.query_row("SELECT * FROM digests WHERE id = ?1", [id], digest_from_row).optional()?))
        .map_err(lift)?
        .ok_or_else(|| AppError::NotFound(format!("digest {id} not found")))
}

pub fn list(app: &AppRef, limit: i64) -> AppResult<Vec<Digest>> {
    app.db
        .with(|c| {
            let mut st = c.prepare("SELECT * FROM digests ORDER BY created_at DESC, revision DESC LIMIT ?1")?;
            let rows = st.query_map([limit], digest_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .map_err(lift)
}

/// Inserts a new Draft and supersedes older drafts and digests still waiting for review.
pub fn insert_draft(app: &AppRef, payload: &Payload, run_id: Option<&str>, parent: Option<(&str, i64)>, actor: &str) -> AppResult<String> {
    let id = uuid::Uuid::new_v4().to_string();
    let sha = payload.sha256();
    app.db
        .tx(|c| {
            let older: Vec<(String, String)> = {
                let mut st = c.prepare("SELECT id, status FROM digests WHERE status IN ('Draft','PendingReview')")?;
                let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
                rows
            };
            for (old, status) in &older {
                c.execute("UPDATE digests SET status = 'Superseded' WHERE id = ?1", [old])?;
                c.execute("UPDATE review_tokens SET revoked = 1 WHERE digest_id = ?1 AND used_at IS NULL", [old])?;
                audit(c, actor, "digest.superseded", Some(old), &format!("was {status}; replaced by {id}"))?;
            }
            c.execute(
                "INSERT INTO digests (id, revision, parent_id, run_id, period_start, period_end, status,
                     payload_json, digest_sha256, subject, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'Draft', ?7, ?8, ?9, ?10)",
                params![
                    id,
                    parent.map(|p| p.1 + 1).unwrap_or(1),
                    parent.map(|p| p.0),
                    run_id,
                    payload.period_start,
                    payload.period_end,
                    serde_json::to_string(payload)?,
                    sha,
                    payload.subject(),
                    now_utc()
                ],
            )?;
            audit(
                c,
                actor,
                "digest.compiled",
                Some(&id),
                &format!("{} of {} items included; sha256 {}", payload.included_count(), payload.total_count(), sha),
            )?;
            Ok(())
        })
        .map_err(lift)?;
    Ok(id)
}

fn save_draft_payload(app: &AppRef, id: &str, payload: &Payload, actor: &str, action: &str, detail: &str) -> AppResult<Digest> {
    app.db
        .tx(|c| {
            let status: String = c.query_row("SELECT status FROM digests WHERE id = ?1", [id], |r| r.get(0))?;
            if status != "Draft" {
                return Err(conflict(format!("digest is {status}; only a Draft can be edited (recall it first)")));
            }
            c.execute(
                "UPDATE digests SET payload_json = ?1, digest_sha256 = ?2, subject = ?3 WHERE id = ?4",
                params![serde_json::to_string(payload)?, payload.sha256(), payload.subject(), id],
            )?;
            audit(c, actor, action, Some(id), detail)?;
            Ok(())
        })
        .map_err(lift)?;
    get(app, id)
}

pub fn set_item_included(app: &AppRef, id: &str, item_id: i64, included: bool, actor: &str) -> AppResult<Digest> {
    let mut d = get(app, id)?;
    if !d.payload.set_included(item_id, included) {
        return Err(AppError::NotFound(format!("item {item_id} is not in this digest")));
    }
    save_draft_payload(
        app,
        id,
        &d.payload,
        actor,
        if included { "digest.item_included" } else { "digest.item_excluded" },
        &item_id.to_string(),
    )
}

/// An item typed in by staff for a portal Digent cannot read (MCA, CBDT).
#[derive(Debug, serde::Deserialize)]
pub struct ManualItem {
    pub category: String,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub reference: String,
    #[serde(default)]
    pub published: String,
}

/// Adds a hand-entered item to a Draft. It is stored like a fetched item (under a
/// per-category "manual" source) so it carries over, is claimed on approval and is
/// searchable. Coverage is untouched: the portal still shows as Blocked.
pub fn add_manual_item(app: &AppRef, id: &str, m: &ManualItem, actor: &str) -> AppResult<Digest> {
    let title = crate::extract::collapse(m.title.trim());
    let category = crate::extract::collapse(m.category.trim());
    let url = m.url.trim();
    if title.chars().count() < 5 || title.len() > 600 {
        return Err(AppError::BadRequest("title must be 5 to 600 characters".into()));
    }
    if category.is_empty() || category.len() > 60 {
        return Err(AppError::BadRequest("choose a section".into()));
    }
    match url::Url::parse(url) {
        Ok(u) if matches!(u.scheme(), "http" | "https") => {}
        _ => return Err(AppError::BadRequest("link must be an http(s) URL to the official document".into())),
    }
    let published = if m.published.trim().is_empty() {
        None
    } else {
        Some(
            crate::extract::find_date(m.published.trim())
                .ok_or_else(|| AppError::BadRequest("date not understood; use 2026-12-19 or 19/12/2026".into()))?
                .to_string(),
        )
    };
    let reference = Some(crate::extract::collapse(m.reference.trim())).filter(|r| !r.is_empty());
    let mut d = get(app, id)?;
    if d.status != "Draft" {
        return Err(AppError::Conflict(format!("digest is {}; only a Draft can be edited (recall it first)", d.status)));
    }
    let slug: String = category
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    // Names in other scripts have no letters left for the id; their hash keeps them apart.
    let source_id = match slug.trim_matches('-') {
        "" => format!("manual-{}", &sha256_hex(category.to_lowercase().as_bytes())[..10]),
        s => format!("manual-{s}"),
    };
    let key = sha256_hex(format!("{}|{}", url, title.to_lowercase()).as_bytes());
    let now = now_utc();
    let item_id: i64 = app
        .db
        .tx(|c| {
            let category = crate::categories::ensure(c, &category)?;
            c.execute(
                "INSERT OR IGNORE INTO sources (id, name, category, url, kind, enabled, notes, created_at)
                 VALUES (?1, 'Added by hand', ?2, 'manual:', 'manual', 1, 'Items typed in by staff', ?3)",
                params![source_id, category, now],
            )?;
            c.execute(
                "INSERT INTO items (source_id, item_key, url, title, published, reference, first_seen_at, snapshot_sha256)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'manual')
                 ON CONFLICT (source_id, item_key) DO NOTHING",
                params![source_id, key, url, title, published, reference, now],
            )?;
            let iid: i64 = c.query_row(
                "SELECT id FROM items WHERE source_id = ?1 AND item_key = ?2",
                params![source_id, key],
                |r| r.get(0),
            )?;
            Ok(iid)
        })
        .map_err(lift)?;
    if d.payload.sections.iter().any(|s| s.items.iter().any(|i| i.item_id == item_id)) {
        return Err(AppError::Conflict("that item is already in this digest".into()));
    }
    let item = crate::compiler::PayloadItem {
        item_id,
        title,
        url: url.to_string(),
        published,
        reference,
        source_id,
        source_name: "Added by hand".into(),
        first_seen: now,
        snapshot_sha256: "manual".into(),
        included: true,
        quote: None,
    };
    section_mut(app, &mut d.payload, &category).items.push(item);
    save_draft_payload(app, id, &d.payload, actor, "digest.item_added_by_hand", &item_id.to_string())
}

/// Puts the result of a hand check into the open Draft: new items and the
/// coverage line. Returns the draft's id, or None when no draft is open (the
/// items then go into the next one).
pub fn merge_hand_check(
    app: &AppRef,
    category: &str,
    items: Vec<crate::compiler::PayloadItem>,
    cov: crate::compiler::Coverage,
    actor: &str,
) -> AppResult<Option<String>> {
    let Some(mut d) = list(app, 20)?.into_iter().find(|d| d.status == "Draft") else { return Ok(None) };
    let n = items.len();
    if n > 0 {
        section_mut(app, &mut d.payload, category).items.extend(items);
    }
    match d.payload.coverage.iter_mut().find(|c| c.source_id == cov.source_id) {
        Some(c) => *c = cov,
        None => d.payload.coverage.push(cov),
    }
    save_draft_payload(app, &d.id, &d.payload, actor, "digest.hand_check_added", &format!("{n} item(s)"))?;
    Ok(Some(d.id))
}

/// The section for a category, created in the configured order when missing.
fn section_mut<'a>(app: &AppRef, p: &'a mut Payload, category: &str) -> &'a mut crate::compiler::Section {
    if !p.sections.iter().any(|s| s.category.eq_ignore_ascii_case(category)) {
        let order = crate::categories::names(&app.db).unwrap_or_default();
        p.sections.push(crate::compiler::Section { category: category.to_string(), items: vec![] });
        p.sections.sort_by_key(|s| {
            (order.iter().position(|o| o.eq_ignore_ascii_case(&s.category)).unwrap_or(usize::MAX), s.category.to_lowercase())
        });
    }
    p.sections.iter_mut().find(|s| s.category.eq_ignore_ascii_case(category)).expect("section was just added")
}

fn open_draft(app: &AppRef) -> AppResult<Option<Digest>> {
    Ok(list(app, 20)?.into_iter().find(|d| d.status == "Draft"))
}

/// A category got a new name: the open Draft follows, everything older stays as it was.
pub fn rename_section(app: &AppRef, from: &str, to: &str, actor: &str) -> AppResult<()> {
    let Some(mut d) = open_draft(app)? else { return Ok(()) };
    let mut changed = false;
    for s in d.payload.sections.iter_mut().map(|s| &mut s.category).chain(d.payload.coverage.iter_mut().map(|c| &mut c.category)) {
        if s.eq_ignore_ascii_case(from) {
            *s = to.into();
            changed = true;
        }
    }
    if changed {
        save_draft_payload(app, &d.id, &d.payload, actor, "digest.section_renamed", &format!("{from} is now {to}"))?;
    }
    Ok(())
}

/// A notice got another category: it changes section in the open Draft, if it is there.
pub fn move_item(app: &AppRef, item_id: i64, category: &str, actor: &str) -> AppResult<()> {
    let Some(mut d) = open_draft(app)? else { return Ok(()) };
    let Some((s, i)) = d.payload.sections.iter().enumerate().find_map(|(s, sec)| sec.items.iter().position(|i| i.item_id == item_id).map(|i| (s, i))) else {
        return Ok(());
    };
    if d.payload.sections[s].category.eq_ignore_ascii_case(category) {
        return Ok(());
    }
    let item = d.payload.sections[s].items.remove(i);
    d.payload.sections.retain(|s| !s.items.is_empty());
    section_mut(app, &mut d.payload, category).items.push(item);
    save_draft_payload(app, &d.id, &d.payload, actor, "digest.item_moved", &format!("{item_id} to {category}"))?;
    Ok(())
}

/// Puts a passage from a video's transcript under the item, or takes it off again.
/// The passage must stand in the stored transcript word for word.
pub fn set_quote(app: &AppRef, id: &str, item_id: i64, quote: &str, actor: &str) -> AppResult<Digest> {
    let quote = crate::notices::spoken(quote);
    let mut d = get(app, id)?;
    let item = d.payload.sections.iter_mut().flat_map(|s| &mut s.items).find(|i| i.item_id == item_id);
    let item = item.ok_or_else(|| AppError::NotFound(format!("item {item_id} is not in this digest")))?;
    if quote.is_empty() {
        item.quote = None;
    } else {
        if !(20..=700).contains(&quote.chars().count()) {
            return Err(AppError::BadRequest("a quotation has 20 to 700 characters".into()));
        }
        let t = crate::notices::transcript(app, item_id)?;
        let text = t["text"].as_str().ok_or_else(|| AppError::BadRequest("paste the video's transcript first".into()))?;
        if !crate::notices::spoken(text).contains(&quote) {
            return Err(AppError::BadRequest("those words are not in the transcript; select the passage there and copy it unchanged".into()));
        }
        item.quote = Some(quote);
    }
    let action = if item.quote.is_some() { "digest.quote_added" } else { "digest.quote_removed" };
    save_draft_payload(app, id, &d.payload, actor, action, &item_id.to_string())
}

pub fn set_note(app: &AppRef, id: &str, note: &str, actor: &str) -> AppResult<Digest> {
    if note.len() > 4000 {
        return Err(AppError::BadRequest("note is limited to 4000 characters".into()));
    }
    let mut d = get(app, id)?;
    d.payload.editor_note = note.trim().to_string();
    save_draft_payload(app, id, &d.payload, actor, "digest.note_edited", &format!("{} chars", note.trim().len()))
}

fn new_token() -> String {
    let mut b = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut b);
    format!("dgt_{}", hex::encode(b))
}

#[derive(Debug, Serialize)]
pub struct DeliveryReport {
    pub delivered: Vec<String>,
    pub failed: Vec<String>,
}

impl DeliveryReport {
    fn new() -> Self {
        Self { delivered: vec![], failed: vec![] }
    }
}

/// Files an event in Google Drive when the Apps Script channel is set. Never fails the caller.
async fn to_drive(app: &AppRef, d: &Digest, event: &str, mut body: serde_json::Value, with_html: bool) {
    if !automation::drive_enabled(&app.cfg) {
        return;
    }
    if let Some(o) = body.as_object_mut() {
        o.insert("digest_id".into(), json!(d.id));
        o.insert("digest_sha256".into(), json!(d.digest_sha256));
        o.insert("subject".into(), json!(d.subject));
        o.insert("status".into(), json!(d.status));
        o.insert("period_start".into(), json!(d.period_start));
        o.insert("period_end".into(), json!(d.period_end));
        o.insert("included_items".into(), json!(d.payload.included_count()));
        if with_html {
            o.insert("html".into(), json!(render_html(&d.payload, Audience::Client, None)));
        }
    }
    if let Some(r) = automation::emit_drive(&app.cfg, &app.hooks, event, &body).await {
        let r = r.map_err(|e| format!("{e:#}"));
        if let Err(e) = &r {
            tracing::warn!("Google Drive archive failed for {}: {e}", d.id);
        }
        record_dispatch(app, d, "event", "google_apps_script", 0, &r);
    }
}

fn record_dispatch(app: &AppRef, d: &Digest, stage: &str, channel: &str, recipients: usize, result: &Result<String, String>) {
    let (status, detail) = match result {
        Ok(s) => ("ok", s.clone()),
        Err(e) => ("failed", e.clone()),
    };
    let r = app.db.with(|c| {
        c.execute(
            "INSERT INTO dispatches (id, digest_id, digest_sha256, stage, channel, recipients, status, detail, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![uuid::Uuid::new_v4().to_string(), d.id, d.digest_sha256, stage, channel, recipients as i64, status, detail, now_utc()],
        )?;
        Ok(())
    });
    if let Err(e) = r {
        tracing::error!("recording dispatch failed: {e:#}");
    }
}

/// Draft -> PendingReview. Issues one review link per senior and emails it.
pub async fn submit(app: &AppRef, id: &str, actor: &str) -> AppResult<DeliveryReport> {
    let d = get(app, id)?;
    if d.status != "Draft" {
        return Err(AppError::Conflict(format!("digest is {}; only a Draft can be sent for review", d.status)));
    }
    if d.payload.included_count() == 0 && d.payload.editor_note.is_empty() {
        return Err(AppError::BadRequest("nothing to review: include at least one item or write a note".into()));
    }
    let seniors = recipients::active_emails(app, "senior").map_err(lift)?;
    if seniors.is_empty() && !automation::enabled(&app.cfg) {
        return Err(AppError::BadRequest("add at least one senior reviewer under Recipients first".into()));
    }
    app.db
        .tx(|c| {
            let n = c.execute(
                "UPDATE digests SET status = 'PendingReview', submitted_at = ?1, submitted_by = ?4 WHERE id = ?2 AND status = 'Draft' AND digest_sha256 = ?3",
                params![now_utc(), id, d.digest_sha256, actor],
            )?;
            if n == 0 {
                return Err(conflict("digest changed while submitting; reload and try again"));
            }
            audit(c, actor, "digest.submitted", Some(id), &format!("sha256 {}; reviewers: {}", d.digest_sha256, seniors.join(", ")))?;
            Ok(())
        })
        .map_err(lift)?;
    send_review_requests(app, id, actor).await
}

/// Issues fresh review links (revoking unused ones) and sends them.
pub async fn send_review_requests(app: &AppRef, id: &str, actor: &str) -> AppResult<DeliveryReport> {
    let d = get(app, id)?;
    if d.status != "PendingReview" {
        return Err(AppError::Conflict(format!("digest is {}; review links are only issued while pending review", d.status)));
    }
    let seniors = recipients::active_emails(app, "senior").map_err(lift)?;
    let hours = app.cfg.digest.review_link_valid_hours;
    let expires = chrono::Utc::now() + chrono::Duration::hours(hours);
    let expires_s = expires.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let expires_local = expires.with_timezone(&app.tz).format("%d %b %Y %H:%M %Z").to_string();

    let mut tokens = Vec::new();
    app.db
        .tx(|c| {
            c.execute("UPDATE review_tokens SET revoked = 1 WHERE digest_id = ?1 AND used_at IS NULL", [id])?;
            for s in &seniors {
                let t = new_token();
                c.execute(
                    "INSERT INTO review_tokens (id, digest_id, digest_sha256, reviewer, token_sha256, created_at, expires_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![uuid::Uuid::new_v4().to_string(), id, d.digest_sha256, s, sha256_hex(t.as_bytes()), now_utc(), expires_s],
                )?;
                tokens.push((s.clone(), t));
            }
            audit(c, actor, "review.links_issued", Some(id), &format!("{} link(s), valid {hours}h", seniors.len()))?;
            Ok(())
        })
        .map_err(lift)?;

    let base = app.cfg.public_url();
    let mut report = DeliveryReport::new();
    for (senior, token) in &tokens {
        let links = ReviewLinks {
            approve_url: format!("{base}/review/{token}?decision=approve"),
            reject_url: format!("{base}/review/{token}?decision=reject"),
            expires: expires_local.clone(),
            digest_sha256: d.digest_sha256.clone(),
        };
        let html = render_html(&d.payload, Audience::Review, Some(&links));
        let text = render_text(&d.payload, Audience::Review, Some(&links));
        let subject = format!("[Approval needed] {}", d.subject);
        let to = vec![senior.clone()];
        let r = mailer::send(&app.cfg, &app.data_dir, &mailer::Outgoing { to: &to, bcc: &[], subject: &subject, html: &html, text: &text })
            .await
            .map_err(|e| format!("{e:#}"));
        record_dispatch(app, &d, "review", &format!("email:{senior}"), 1, &r);
        match r {
            Ok(_) => report.delivered.push(format!("review email to {senior}")),
            Err(e) => report.failed.push(format!("review email to {senior}: {e}")),
        }
    }

    to_drive(app, &d, "digest.review_requested", json!({"reviewers": seniors.len()}), false).await;
    if automation::enabled(&app.cfg) {
        let body = json!({
            "digest_id": d.id,
            "digest_sha256": d.digest_sha256,
            "subject": d.subject,
            "period_start": d.period_start,
            "period_end": d.period_end,
            "included_items": d.payload.included_count(),
            "reviewers": seniors,
            "review_page": format!("{base}/#/digest/{}", d.id),
            "decision_api": {
                "method": "POST",
                "url": format!("{base}/api/digests/{}/decision", d.id),
                "headers": {"X-Api-Key": "<your DIGENT_API_KEY>"},
                "body": {"decision": "approve | reject", "digest_sha256": d.digest_sha256, "reviewer": "<approver email>", "note": "<comments>"}
            },
            "html": render_html(&d.payload, Audience::Review, None),
            "text": render_text(&d.payload, Audience::Review, None),
        });
        for (channel, r) in automation::emit(&app.cfg, &app.hooks, "digest.review_requested", &d.id, &body).await {
            let r = r.map_err(|e| format!("{e:#}"));
            record_dispatch(app, &d, "event", &channel, 0, &r);
            match r {
                Ok(s) => report.delivered.push(format!("{channel}: {s}")),
                Err(e) => report.failed.push(format!("{channel}: {e}")),
            }
        }
    }
    Ok(report)
}

/// PendingReview -> Draft. Revokes outstanding review links.
pub fn recall(app: &AppRef, id: &str, actor: &str) -> AppResult<Digest> {
    app.db
        .tx(|c| {
            let n = c.execute("UPDATE digests SET status = 'Draft', submitted_at = NULL WHERE id = ?1 AND status = 'PendingReview'", [id])?;
            if n == 0 {
                return Err(conflict("only a digest pending review can be recalled"));
            }
            c.execute("UPDATE review_tokens SET revoked = 1 WHERE digest_id = ?1 AND used_at IS NULL", [id])?;
            audit(c, actor, "digest.recalled", Some(id), "review links revoked")?;
            Ok(())
        })
        .map_err(lift)?;
    get(app, id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Approve,
    Reject,
}

impl Decision {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "approve" | "approved" => Some(Self::Approve),
            "reject" | "rejected" => Some(Self::Reject),
            _ => None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct DecisionOutcome {
    pub digest_id: String,
    pub status: String,
    pub release: Option<DeliveryReport>,
    pub next_step: String,
}

#[derive(Debug, Serialize)]
pub struct TokenInfo {
    pub digest_id: String,
    pub reviewer: String,
    pub expires_at: String,
    pub usable: bool,
    pub problem: Option<String>,
}

/// Looks up a review link without using it.
pub fn inspect_token(app: &AppRef, token: &str) -> AppResult<TokenInfo> {
    let row = app
        .db
        .with(|c| {
            Ok(c.query_row(
                "SELECT t.digest_id, t.reviewer, t.expires_at, t.used_at, t.revoked, t.digest_sha256, d.digest_sha256, d.status
                 FROM review_tokens t JOIN digests d ON d.id = t.digest_id WHERE t.token_sha256 = ?1",
                [sha256_hex(token.as_bytes())],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                    ))
                },
            )
            .optional()?)
        })
        .map_err(lift)?
        .ok_or_else(|| AppError::NotFound("This review link is not valid.".into()))?;
    let (digest_id, reviewer, expires_at, used_at, revoked, tok_sha, cur_sha, status) = row;
    let problem = if used_at.is_some() {
        Some("This link has already been used.".to_string())
    } else if revoked == 1 {
        Some("This link was withdrawn: the draft was recalled, replaced by a newer draft, or already decided.".to_string())
    } else if expires_at.as_str() <= now_utc().as_str() {
        Some("This link has expired. Ask the office to resend the review email.".to_string())
    } else if tok_sha != cur_sha {
        Some("The draft changed after this link was issued. Use the newest review email.".to_string())
    } else if status != "PendingReview" {
        Some(format!("This digest is already {status}."))
    } else {
        None
    };
    Ok(TokenInfo { digest_id, reviewer, expires_at, usable: problem.is_none(), problem })
}

/// On unless an admin has switched it off: whoever sent a digest for review
/// cannot also approve it.
pub fn second_person_required(c: &rusqlite::Connection) -> bool {
    crate::db::meta_get(c, "second_person").as_deref() != Some("off")
}

fn same_person(c: &rusqlite::Connection, digest_id: &str, who: &str) -> anyhow::Result<bool> {
    let by: Option<String> = c.query_row("SELECT submitted_by FROM digests WHERE id = ?1", [digest_id], |r| r.get(0))?;
    let Some(by) = by else { return Ok(false) };
    if by.eq_ignore_ascii_case(who) {
        return Ok(true);
    }
    let email: Option<String> = c.query_row("SELECT email FROM users WHERE username = ?1", [&by], |r| r.get(0)).optional()?;
    let other: Option<String> = c.query_row("SELECT email FROM users WHERE username = ?1", [who], |r| r.get(0)).optional()?;
    Ok(email.filter(|e| !e.is_empty()).is_some_and(|e| e.eq_ignore_ascii_case(who) || other.is_some_and(|o| o.eq_ignore_ascii_case(&e))))
}

/// Records a senior's decision. `token` is set when the decision comes from an emailed link.
#[allow(clippy::too_many_arguments)] // each one is part of the record of the decision
pub async fn decide(
    app: &AppRef,
    id: &str,
    expected_sha: &str,
    decision: Decision,
    // `who` identifies the person for the second-person rule: a user name or an email.
    who: &str,
    reviewer: &str,
    note: &str,
    via: &str,
    token: Option<&str>,
) -> AppResult<DecisionOutcome> {
    let reviewer = reviewer.trim();
    if reviewer.is_empty() {
        return Err(AppError::BadRequest("reviewer name or email is required".into()));
    }
    if decision == Decision::Reject && note.trim().is_empty() {
        return Err(AppError::BadRequest("a reason is required when rejecting".into()));
    }
    let token_hash = token.map(|t| sha256_hex(t.as_bytes()));
    app.db
        .tx(|c| {
            let (status, sha, payload_json): (String, String, String) =
                c.query_row("SELECT status, digest_sha256, payload_json FROM digests WHERE id = ?1", [id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .optional()?
                .ok_or_else(|| anyhow::Error::new(AppError::NotFound(format!("digest {id} not found"))))?;
            if status != "PendingReview" {
                return Err(conflict(format!("digest is already {status}")));
            }
            if !constant_time_eq(sha.as_bytes(), expected_sha.trim().to_lowercase().as_bytes()) {
                return Err(conflict("digest_sha256 does not match the current draft; the content changed since it was reviewed"));
            }
            if decision == Decision::Approve && second_person_required(c) && same_person(c, id, who)? {
                return Err(anyhow::Error::new(AppError::Forbidden(
                    "You sent this digest for review, so someone else must approve it. An admin can change this rule under Users.".into(),
                )));
            }
            if let Some(th) = &token_hash {
                let n = c.execute(
                    "UPDATE review_tokens SET used_at = ?1 WHERE token_sha256 = ?2 AND digest_id = ?3 AND used_at IS NULL
                       AND revoked = 0 AND expires_at > ?1 AND digest_sha256 = ?4",
                    params![now_utc(), th, id, sha],
                )?;
                if n != 1 {
                    return Err(anyhow::Error::new(AppError::Forbidden("review link is used, expired or withdrawn".into())));
                }
            }
            let new_status = if decision == Decision::Approve { "Approved" } else { "Rejected" };
            c.execute(
                "UPDATE digests SET status = ?1, decided_at = ?2, decided_by = ?3, decision_note = ?4 WHERE id = ?5",
                params![new_status, now_utc(), reviewer, note.trim(), id],
            )?;
            c.execute("UPDATE review_tokens SET revoked = 1 WHERE digest_id = ?1 AND used_at IS NULL", [id])?;
            if decision == Decision::Approve {
                let payload: Payload = serde_json::from_str(&payload_json)?;
                for item in payload.included_item_ids() {
                    c.execute("UPDATE items SET claimed_by = ?1 WHERE id = ?2 AND claimed_by IS NULL", params![id, item])?;
                }
            }
            audit(
                c,
                reviewer,
                if decision == Decision::Approve { "digest.approved" } else { "digest.rejected" },
                Some(id),
                &format!("via {via}; sha256 {sha}; note: {}", note.trim()),
            )?;
            Ok(())
        })
        .map_err(lift)?;

    let d = get(app, id)?;
    {
        let ev = if decision == Decision::Approve { "digest.approved" } else { "digest.rejected" };
        to_drive(app, &d, ev, json!({"decided_by": reviewer, "note": note.trim()}), decision == Decision::Approve).await;
    }
    if automation::enabled(&app.cfg) {
        let ev = if decision == Decision::Approve { "digest.approved" } else { "digest.rejected" };
        let body = json!({"digest_id": d.id, "digest_sha256": d.digest_sha256, "subject": d.subject,
                          "decided_by": reviewer, "note": note.trim()});
        for (channel, r) in automation::emit(&app.cfg, &app.hooks, ev, &d.id, &body).await {
            record_dispatch(app, &d, "event", &channel, 0, &r.map_err(|e| format!("{e:#}")));
        }
    }

    if decision == Decision::Reject {
        return Ok(DecisionOutcome {
            digest_id: id.into(),
            status: d.status,
            release: None,
            next_step: "Rejected. The office can revise the draft and send it for review again.".into(),
        });
    }
    match app.cfg.digest.on_approval {
        OnApproval::Send => {
            let rep = release(app, id, "auto-release").await?;
            let status = get(app, id)?.status;
            let next = if rep.failed.is_empty() {
                "Approved and released to clients.".to_string()
            } else {
                "Approved, but some deliveries failed. The office can retry from the app.".to_string()
            };
            Ok(DecisionOutcome { digest_id: id.into(), status, release: Some(rep), next_step: next })
        }
        OnApproval::Hold => Ok(DecisionOutcome {
            digest_id: id.into(),
            status: d.status,
            release: None,
            next_step: "Approved. The office will release it to clients.".into(),
        }),
        OnApproval::RecordOnly => Ok(DecisionOutcome {
            digest_id: id.into(),
            status: d.status,
            release: None,
            next_step: "Approval recorded. Forward the email to clients yourself.".into(),
        }),
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Approved -> Sent. Each recipient/channel is delivered at most once per digest version.
pub async fn release(app: &AppRef, id: &str, actor: &str) -> AppResult<DeliveryReport> {
    let d = get(app, id)?;
    if d.status == "Sent" {
        return Err(AppError::Conflict("this digest has already been sent".into()));
    }
    if d.status != "Approved" {
        return Err(AppError::Conflict(format!("digest is {}; only an approved digest can be released", d.status)));
    }
    let delivered_channels: std::collections::HashSet<String> = app
        .db
        .with(|c| {
            let mut st = c.prepare("SELECT channel FROM dispatches WHERE digest_sha256 = ?1 AND stage = 'client' AND status = 'ok'")?;
            let rows = st.query_map([&d.digest_sha256], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
        .map_err(lift)?;

    let html = render_html(&d.payload, Audience::Client, None);
    let text = render_text(&d.payload, Audience::Client, None);
    let clients = recipients::active_emails(app, "client").map_err(lift)?;
    let mut report = DeliveryReport::new();
    let ch = app.cfg.digest.client_channel;

    if matches!(ch, ClientChannel::Email | ClientChannel::Both) {
        if clients.is_empty() {
            report.failed.push("no active client recipients".into());
        }
        let batch = app.cfg.smtp.client_batch_size.max(1);
        for group in clients.chunks(batch) {
            let channel = if batch == 1 {
                format!("email:{}", group[0])
            } else {
                format!("email-bcc:{}", &sha256_hex(group.join(",").as_bytes())[..16])
            };
            if delivered_channels.contains(&channel) {
                report.delivered.push(format!("{channel} (already delivered earlier)"));
                continue;
            }
            let (to, bcc): (Vec<String>, Vec<String>) = if batch == 1 { (group.to_vec(), vec![]) } else { (vec![], group.to_vec()) };
            let r = mailer::send(&app.cfg, &app.data_dir, &mailer::Outgoing { to: &to, bcc: &bcc, subject: &d.subject, html: &html, text: &text })
                .await
                .map_err(|e| format!("{e:#}"));
            record_dispatch(app, &d, "client", &channel, group.len(), &r);
            match r {
                Ok(_) => report.delivered.push(format!("{channel} ({} recipient(s))", group.len())),
                Err(e) => report.failed.push(format!("{channel}: {e}")),
            }
        }
    }

    if matches!(ch, ClientChannel::PowerAutomate | ClientChannel::Both) {
        if !automation::enabled(&app.cfg) {
            report.failed.push(format!(
                "client_channel needs Power Automate but neither {} nor automation.outbox_dir is set",
                app.cfg.automation.webhook_url_env
            ));
        } else if delivered_channels.iter().any(|c| c.starts_with("power_automate")) {
            report.delivered.push("power automate (already handed over earlier)".into());
        } else {
            let body = json!({"digest_id": d.id, "digest_sha256": d.digest_sha256, "subject": d.subject,
                              "approved_by": d.decided_by, "clients": clients, "html": html, "text": text});
            for (channel, r) in automation::emit(&app.cfg, &app.hooks, "digest.release", &d.id, &body).await {
                let r = r.map_err(|e| format!("{e:#}"));
                record_dispatch(app, &d, "client", &channel, clients.len(), &r);
                match r {
                    Ok(s) => report.delivered.push(format!("{channel}: {s}")),
                    Err(e) => report.failed.push(format!("{channel}: {e}")),
                }
            }
        }
    }

    app.db
        .tx(|c| {
            if report.failed.is_empty() {
                c.execute("UPDATE digests SET status = 'Sent', sent_at = ?1 WHERE id = ?2", params![now_utc(), id])?;
                audit(c, actor, "digest.sent", Some(id), &report.delivered.join("; "))?;
            } else {
                audit(c, actor, "digest.release_incomplete", Some(id), &report.failed.join("; "))?;
            }
            Ok(())
        })
        .map_err(lift)?;
    if report.failed.is_empty() {
        let d = get(app, id)?;
        to_drive(app, &d, "digest.sent", json!({"approved_by": d.decided_by, "deliveries": report.delivered.len()}), false).await;
    }
    Ok(report)
}

/// For `on_approval = "record_only"`: the senior forwarded it personally.
pub fn mark_forwarded(app: &AppRef, id: &str, actor: &str) -> AppResult<Digest> {
    app.db
        .tx(|c| {
            let n = c.execute("UPDATE digests SET status = 'Sent', sent_at = ?1 WHERE id = ?2 AND status = 'Approved'", params![now_utc(), id])?;
            if n == 0 {
                return Err(conflict("only an approved digest can be marked as forwarded"));
            }
            audit(c, actor, "digest.marked_forwarded", Some(id), "sent outside Digent")?;
            Ok(())
        })
        .map_err(lift)?;
    get(app, id)
}

/// Rejected -> new Draft revision with the same content, ready for edits.
pub fn revise(app: &AppRef, id: &str, actor: &str) -> AppResult<String> {
    let d = get(app, id)?;
    if d.status != "Rejected" {
        return Err(AppError::Conflict(format!("digest is {}; only a rejected digest can be revised", d.status)));
    }
    let mut p = d.payload.clone();
    p.compiled_at = now_utc();
    insert_draft(app, &p, d.run_id.as_deref(), Some((&d.id, d.revision)), actor)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::App;
    use crate::config::Config;
    use crate::db::Db;
    use std::sync::Arc;

    pub(crate) fn test_app(dir: &std::path::Path) -> AppRef {
        let cfg = Config::default(); // file transport, on_approval = send, client_channel = email
        let db = Db::open_in_memory().unwrap();
        db.with(|c| {
            c.execute(
                "INSERT INTO sources (id, name, category, url, kind, created_at, baseline_done) VALUES ('s1','Src','GST','https://x','html','t',1)",
                [],
            )?;
            for (i, t) in ["Notification on due date", "Advisory on e-invoice", "Circular on ITC"].iter().enumerate() {
                c.execute(
                    "INSERT INTO items (source_id, item_key, url, title, first_seen_at, baseline, snapshot_sha256)
                     VALUES ('s1', ?1, ?2, ?3, ?4, 0, ?5)",
                    params![format!("k{i}"), format!("https://x/{i}"), t, now_utc(), "a".repeat(64)],
                )?;
            }
            Ok(())
        })
        .unwrap();
        crate::recipients::add_bulk(&db, "senior", "Partner <partner@firm.test>", "test").unwrap();
        crate::recipients::add_bulk(&db, "client", "a@client.test, b@client.test", "test").unwrap();
        Arc::new(App {
            tz: cfg.timezone().unwrap(),
            cfg,
            data_dir: dir.to_path_buf(),
            db,
            http: crate::fetch::portal_client(None, true, crate::youtube::Access { api: String::new(), key: None }).unwrap(),
            hooks: reqwest::Client::new(),
            throttle: Default::default(),
            run_lock: tokio::sync::Mutex::new(()),
        })
    }

    #[tokio::test]
    async fn the_submitter_cannot_approve() {
        let dir = tempfile::tempdir().unwrap();
        let app = test_app(dir.path());
        app.db
            .with(|c| {
                c.execute("INSERT INTO users (username, name, email, role, password_hash, created_at) VALUES ('asha','Asha','asha@firm.test','admin','x','t')", [])?;
                Ok(())
            })
            .unwrap();
        let id = crate::pipeline::compile(&app, None, "asha").unwrap();
        submit(&app, &id, "asha").await.unwrap();
        let sha = get(&app, &id).unwrap().digest_sha256;
        // Neither by user name nor through a link sent to her own address.
        for who in ["asha", "Asha@firm.test"] {
            let r = decide(&app, &id, &sha, Decision::Approve, who, "Asha", "", "app", None).await;
            assert!(matches!(r, Err(AppError::Forbidden(_))), "{who}");
        }
        assert_eq!(get(&app, &id).unwrap().status, "PendingReview");
        let out = decide(&app, &id, &sha, Decision::Approve, "ravi", "Ravi", "", "app", None).await.unwrap();
        assert_eq!(out.status, "Sent");
        // With the rule off, the same person may do both.
        app.db.with(|c| crate::db::meta_set(c, "second_person", "off")).unwrap();
        let id = crate::pipeline::compile(&app, None, "asha").unwrap();
        set_note(&app, &id, "Office closed on Friday.", "asha").unwrap();
        submit(&app, &id, "asha").await.unwrap();
        let sha = get(&app, &id).unwrap().digest_sha256;
        assert!(decide(&app, &id, &sha, Decision::Approve, "asha", "Asha", "", "app", None).await.is_ok());
    }

    #[tokio::test]
    async fn hand_check_reaches_the_open_draft() {
        let dir = tempfile::tempdir().unwrap();
        let app = test_app(dir.path());
        app.db
            .with(|c| {
                c.execute("INSERT INTO sources (id, name, category, url, kind, created_at) VALUES ('mca','MCA: General Circulars','Corporate Laws','https://www.mca.gov.in/c.html','assisted','t')", [])?;
                Ok(())
            })
            .unwrap();
        let id = crate::pipeline::compile(&app, None, "test").unwrap();
        let before = get(&app, &id).unwrap();
        let req = |title: &str| crate::intake::CheckReq {
            source_id: "mca".into(),
            listed: 12,
            items: vec![crate::intake::CheckItem {
                title: title.into(),
                url: "https://www.mca.gov.in/c1.pdf".into(),
                published: Some("2026-12-18".into()),
                reference: Some("General Circular No. 08/2026".into()),
            }],
        };
        let r = crate::intake::check(&app, &req("Relaxation of additional fees"), "ravi").unwrap();
        assert_eq!((r.added, r.already_known, r.digest_id.as_deref()), (1, 0, Some(id.as_str())));
        let d = get(&app, &id).unwrap();
        assert_ne!(d.digest_sha256, before.digest_sha256);
        assert_eq!(d.total, before.total + 1);
        let cov = d.payload.coverage.iter().find(|c| c.source_id == "mca").unwrap();
        assert_eq!((cov.status.as_str(), cov.found), ("checked", 12));
        // The same row again is recognised.
        assert_eq!(crate::intake::check(&app, &req("Relaxation of additional fees"), "ravi").unwrap().already_known, 1);
        // Refused: a source that is read automatically, and a bad link.
        let mut bad = req("Some circular title");
        bad.source_id = "s1".into();
        assert!(crate::intake::check(&app, &bad, "ravi").is_err());
        let mut bad = req("Some circular title");
        bad.items[0].url = "javascript:alert(1)".into();
        assert!(crate::intake::check(&app, &bad, "ravi").is_err());
    }

    fn token_for(app: &AppRef, id: &str) -> String {
        // Tests cannot read the plain token from the DB (only its hash is stored),
        // so pull it from the review email written to the file outbox.
        let dir = crate::mailer::outbox_dir(&app.data_dir);
        let mut newest = None;
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            let body = std::fs::read_to_string(&p).unwrap().replace("=\r\n", "").replace("=3D", "=");
            if let Some(pos) = body.find("/review/dgt_") {
                let tok: String = body[pos + 8..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                let used = app.db.with(|c| {
                    Ok(c.query_row(
                        "SELECT used_at IS NULL AND revoked = 0 FROM review_tokens WHERE token_sha256 = ?1 AND digest_id = ?2",
                        params![sha256_hex(tok.as_bytes()), id],
                        |r| r.get::<_, bool>(0),
                    ).unwrap_or(false))
                }).unwrap();
                if used {
                    newest = Some(tok);
                }
            }
        }
        newest.expect("a live review token in the outbox")
    }

    #[tokio::test]
    async fn full_hitl_flow_and_guards() {
        let tmp = tempfile::tempdir().unwrap();
        let app = test_app(tmp.path());
        let id = crate::pipeline::compile(&app, None, "test").unwrap();
        let d = get(&app, &id).unwrap();
        assert_eq!(d.status, "Draft");
        assert_eq!(d.included, 3);

        // Cannot release or approve a draft.
        assert!(matches!(release(&app, &id, "t").await, Err(AppError::Conflict(_))));
        assert!(decide(&app, &id, &d.digest_sha256, Decision::Approve, "p", "p", "", "api", None).await.is_err());

        // Edit in draft changes the hash.
        let d2 = set_item_included(&app, &id, d.payload.sections[0].items[0].item_id, false, "t").unwrap();
        assert_ne!(d.digest_sha256, d2.digest_sha256);
        assert_eq!(d2.included, 2);

        // Submit: one review email to the senior.
        let rep = submit(&app, &id, "t").await.unwrap();
        assert_eq!(rep.delivered.len(), 1, "{rep:?}");
        let tok = token_for(&app, &id);

        // Content is frozen at the storage layer.
        let frozen = app.db.with(|c| Ok(c.execute("UPDATE digests SET payload_json = '{}' WHERE id = ?1", [&id])?));
        assert!(format!("{:#}", frozen.unwrap_err()).contains("HITL"));
        // Client dispatch rows are refused by trigger while not approved.
        let sneaky = app.db.with(|c| {
            Ok(c.execute(
                "INSERT INTO dispatches (id, digest_id, digest_sha256, stage, channel, status, at) VALUES ('x', ?1, ?2, 'client', 'email:z', 'ok', 't')",
                params![id, d2.digest_sha256],
            )?)
        });
        assert!(sneaky.is_err());
        assert!(set_note(&app, &id, "late edit", "t").is_err());

        // Wrong hash is refused.
        assert!(matches!(
            decide(&app, &id, &d.digest_sha256, Decision::Approve, "p", "p", "", "link", Some(&tok)).await,
            Err(AppError::Conflict(_))
        ));
        // Reject needs a reason.
        assert!(decide(&app, &id, &d2.digest_sha256, Decision::Reject, "p", "p", " ", "link", Some(&tok)).await.is_err());

        // Approve via link: auto-release to both clients.
        let out = decide(&app, &id, &d2.digest_sha256, Decision::Approve, "partner@firm.test", "partner@firm.test", "ok", "link", Some(&tok)).await.unwrap();
        assert_eq!(out.status, "Sent", "{out:?}");
        assert_eq!(out.release.as_ref().unwrap().delivered.len(), 2);

        // Link cannot be replayed; digest cannot be sent twice.
        assert!(!inspect_token(&app, &tok).unwrap().usable);
        assert!(matches!(release(&app, &id, "t").await, Err(AppError::Conflict(_))));

        // Approved items are claimed; the excluded one rolls into the next draft.
        let next = crate::pipeline::compile(&app, None, "test").unwrap();
        assert_eq!(get(&app, &next).unwrap().total, 1);

        // Audit log is append-only.
        assert!(app.db.with(|c| Ok(c.execute("DELETE FROM audit_log", [])?)).is_err());
    }

    #[tokio::test]
    async fn recall_revokes_links_and_reject_then_revise() {
        let tmp = tempfile::tempdir().unwrap();
        let app = test_app(tmp.path());
        let id = crate::pipeline::compile(&app, None, "test").unwrap();
        submit(&app, &id, "t").await.unwrap();
        let tok = token_for(&app, &id);
        recall(&app, &id, "t").unwrap();
        assert!(!inspect_token(&app, &tok).unwrap().usable);

        submit(&app, &id, "t").await.unwrap();
        let tok2 = token_for(&app, &id);
        let sha = get(&app, &id).unwrap().digest_sha256;
        let out = decide(&app, &id, &sha, Decision::Reject, "partner", "partner", "Drop the e-invoice item", "link", Some(&tok2)).await.unwrap();
        assert_eq!(out.status, "Rejected");
        let rev = revise(&app, &id, "t").unwrap();
        let r = get(&app, &rev).unwrap();
        assert_eq!((r.status.as_str(), r.revision, r.parent_id.as_deref()), ("Draft", 2, Some(id.as_str())));
    }

    #[tokio::test]
    async fn manual_item_joins_draft_and_is_frozen_after_submit() {
        let tmp = tempfile::tempdir().unwrap();
        let app = test_app(tmp.path());
        let id = crate::pipeline::compile(&app, None, "test").unwrap();
        let m = ManualItem {
            category: "Corporate Laws".into(),
            title: "Companies (Accounts) Amendment Rules, 2026".into(),
            url: "https://www.mca.gov.in/bin/dms/getdocument?doc=abc".into(),
            reference: "G.S.R. 812(E)".into(),
            published: "18/12/2026".into(),
        };
        let d = add_manual_item(&app, &id, &m, "t").unwrap();
        let sec = d.payload.sections.iter().find(|s| s.category == "Corporate Laws").unwrap();
        assert_eq!(sec.items[0].published.as_deref(), Some("2026-12-18"));
        assert!(add_manual_item(&app, &id, &m, "t").is_err(), "duplicate refused");
        // hidden from the Sources list
        assert!(crate::sources::list(&app.db).unwrap().iter().all(|s| !s.input.id.starts_with("manual-")));
        submit(&app, &id, "t").await.unwrap();
        let m2 = ManualItem { title: "Another item for the digest".into(), ..m };
        assert!(matches!(add_manual_item(&app, &id, &m2, "t"), Err(AppError::Conflict(_))));
    }

    fn section_of(app: &AppRef, id: &str, item: i64) -> Option<String> {
        get(app, id).unwrap().payload.sections.into_iter().find(|s| s.items.iter().any(|i| i.item_id == item)).map(|s| s.category)
    }

    #[tokio::test]
    async fn a_moved_notice_changes_the_draft_but_never_what_a_senior_is_reading() {
        let dir = tempfile::tempdir().unwrap();
        let app = test_app(dir.path());
        crate::categories::seed(&app.db, &app.cfg.digest.section_order).unwrap();
        let id = crate::pipeline::compile(&app, None, "t").unwrap();
        assert_eq!(crate::notices::classify(&app, 1, "economics", "t").unwrap(), "Economics");
        assert_eq!(section_of(&app, &id, 1).as_deref(), Some("Economics"));
        assert!(crate::notices::classify(&app, 1, "Nonsense", "t").is_err());
        assert!(crate::notices::classify(&app, 999, "GST", "t").is_err());
        // In use, so it stays; an unused one goes.
        assert!(matches!(crate::categories::remove(&app, "Economics", "t"), Err(AppError::Conflict(_))));
        crate::categories::remove(&app, "Geopolitics", "t").unwrap();
        crate::categories::rename(&app, "Economics", "World Economy", "t").unwrap();
        assert_eq!(section_of(&app, &id, 1).as_deref(), Some("World Economy"));

        submit(&app, &id, "t").await.unwrap();
        let sha = get(&app, &id).unwrap().digest_sha256;
        crate::notices::classify(&app, 1, "GST", "t").unwrap();
        crate::categories::rename(&app, "World Economy", "Economy", "t").unwrap();
        let after = get(&app, &id).unwrap();
        assert_eq!((after.digest_sha256.as_str(), section_of(&app, &id, 1).as_deref()), (sha.as_str(), Some("World Economy")));
    }

    #[tokio::test]
    async fn a_quotation_must_stand_in_the_transcript() {
        let dir = tempfile::tempdir().unwrap();
        let app = test_app(dir.path());
        app.db.with(|c| Ok(c.execute("UPDATE items SET url = 'https://www.youtube.com/watch?v=abc' WHERE id = 1", [])?)).unwrap();
        let id = crate::pipeline::compile(&app, None, "t").unwrap();
        let words = "the policy rate stays\n0:07\nat its present level for now";
        assert!(set_quote(&app, &id, 1, words, "t").is_err(), "no transcript yet");
        assert!(crate::notices::set_transcript(&app, 2, "words", "t").is_err(), "not a video");
        crate::notices::set_transcript(&app, 1, "0:01\nGood morning, the policy rate stays\n0:07\nat its present level for now, he said.", "t").unwrap();
        assert!(set_quote(&app, &id, 1, "the policy rate will be cut at the next meeting", "t").is_err(), "invented");
        assert!(set_quote(&app, &id, 1, "Good morning", "t").is_err(), "too short");
        assert!(set_quote(&app, &id, 2, words, "t").is_err(), "another notice");
        let d = set_quote(&app, &id, 1, words, "t").unwrap();
        let quoted = "the policy rate stays at its present level for now";
        assert_eq!(d.payload.sections[0].items.iter().find(|i| i.item_id == 1).unwrap().quote.as_deref(), Some(quoted));
        submit(&app, &id, "t").await.unwrap();
        assert!(matches!(set_quote(&app, &id, 1, "", "t"), Err(AppError::Conflict(_))), "locked while in review");
    }
}
