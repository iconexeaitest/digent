//! Weekly run: fetch every enabled source in parallel, store new items, compile
//! a draft, and (for scheduled runs) send it to the seniors for review.

use crate::app::{AppError, AppRef, AppResult};
use crate::compiler::{build_payload, Candidate, Coverage};
use crate::db::{audit, now_utc};
use crate::fetch::{fetch_source, FetchOutcome, FetchStatus};
use crate::sources::{self, SourceInput};
use crate::{hitl, recipients};
use chrono::Duration;
use rusqlite::params;
use serde::Serialize;
use std::sync::Arc;
use tokio::sync::Semaphore;

const PARALLEL_FETCHES: usize = 4;
/// Unapproved items stay on offer this long, so a rejected week rolls into the next draft.
const CARRY_OVER_DAYS: i64 = 31;

#[derive(Debug, Serialize, Default)]
pub struct RunSummary {
    pub run_id: String,
    pub sources_ok: usize,
    pub sources_failed: usize,
    pub new_items: usize,
    pub digest_id: Option<String>,
    pub included_items: usize,
    pub submitted: bool,
    pub notes: Vec<String>,
}

pub async fn run(app: &AppRef, trigger: &str, auto_submit: bool) -> AppResult<RunSummary> {
    let _guard = app
        .run_lock
        .try_lock()
        .map_err(|_| AppError::Conflict("a run is already in progress".into()))?;

    let run_id = uuid::Uuid::new_v4().to_string();
    app.db
        .with(|c| {
            c.execute(
                "INSERT INTO runs (id, trigger, started_at, status) VALUES (?1, ?2, ?3, 'running')",
                params![run_id, trigger, now_utc()],
            )?;
            Ok(())
        })
        .map_err(hitl::lift)?;
    tracing::info!(run_id, trigger, "run started");

    let result = run_inner(app, &run_id, trigger, auto_submit).await;
    let (status, err) = match &result {
        Ok(_) => ("finished", None),
        Err(e) => ("failed", Some(e.to_string())),
    };
    let summary = result.as_ref().ok();
    let _ = app.db.with(|c| {
        c.execute(
            "UPDATE runs SET finished_at = ?1, status = ?2, sources_ok = ?3, sources_failed = ?4, new_items = ?5,
                 digest_id = ?6, error = ?7 WHERE id = ?8",
            params![
                now_utc(),
                status,
                summary.map_or(0, |s| s.sources_ok) as i64,
                summary.map_or(0, |s| s.sources_failed) as i64,
                summary.map_or(0, |s| s.new_items) as i64,
                summary.and_then(|s| s.digest_id.clone()),
                err,
                run_id
            ],
        )?;
        Ok(())
    });
    tracing::info!(run_id, status, "run finished");
    result
}

async fn run_inner(app: &AppRef, run_id: &str, trigger: &str, auto_submit: bool) -> AppResult<RunSummary> {
    let srcs: Vec<SourceInput> = sources::list(&app.db)
        .map_err(hitl::lift)?
        .into_iter()
        .filter(|s| s.input.enabled)
        .map(|s| s.input)
        .collect();
    if srcs.is_empty() {
        return Err(AppError::BadRequest("no enabled sources; add or enable one under Sources".into()));
    }

    let sem = Arc::new(Semaphore::new(PARALLEL_FETCHES));
    let mut set = tokio::task::JoinSet::new();
    for s in srcs.iter().filter(|s| s.kind != crate::intake::KIND) {
        let client = app.http.clone();
        let sem = sem.clone();
        let s = s.clone();
        set.spawn(async move {
            let _permit = sem.acquire_owned().await.expect("semaphore open");
            fetch_source(&client, &s).await
        });
    }

    let mut summary = RunSummary { run_id: run_id.to_string(), ..Default::default() };
    while let Some(joined) = set.join_next().await {
        let outcome = match joined {
            Ok(o) => o,
            Err(e) => {
                summary.notes.push(format!("worker crashed: {e}"));
                summary.sources_failed += 1;
                continue;
            }
        };
        if outcome.status == FetchStatus::Ok {
            summary.sources_ok += 1;
        } else {
            summary.sources_failed += 1;
        }
        let new = store_outcome(app, run_id, &outcome).map_err(hitl::lift)?;
        summary.new_items += new;
        tracing::info!(source = outcome.source_id, status = outcome.status.as_str(), found = outcome.items.len(), new, "source done");
    }

    for s in srcs.iter().filter(|s| s.kind == crate::intake::KIND) {
        if !log_hand_check(app, run_id, &s.id).map_err(hitl::lift)? {
            summary.notes.push(format!("{} still needs a hand check", s.name));
        }
    }

    let digest_id = compile(app, Some(run_id), trigger)?;
    let d = hitl::get(app, &digest_id)?;
    summary.included_items = d.included;
    summary.digest_id = Some(digest_id.clone());

    if auto_submit {
        if d.included == 0 {
            summary.notes.push("nothing new this week; draft kept for the office instead of emailing seniors".into());
        } else if recipients::active_emails(app, "senior").map_err(hitl::lift)?.is_empty() && !crate::automation::enabled(&app.cfg) {
            summary.notes.push("no senior reviewers configured; draft kept in the app".into());
        } else {
            let rep = hitl::submit(app, &digest_id, trigger).await?;
            summary.submitted = true;
            summary.notes.extend(rep.failed.into_iter().map(|f| format!("delivery failed: {f}")));
        }
    }
    Ok(summary)
}

/// Carries this period's hand check into the run, or records that nobody checked.
fn log_hand_check(app: &AppRef, run_id: &str, source_id: &str) -> anyhow::Result<bool> {
    let latest = crate::intake::latest(app, source_id)?;
    let done = latest.is_some();
    let (status, at, found, new, note) = match latest {
        Some((at, who, listed, added)) => (FetchStatus::Checked, at, listed, added, format!("Checked by {who}. {added} added.")),
        None => (FetchStatus::NeedsCheck, now_utc(), 0, 0, "Nobody has recorded a hand check for this period.".to_string()),
    };
    app.db.with(|c| {
        c.execute(
            "INSERT INTO fetch_log (run_id, source_id, at, status, found, new_items, error) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![run_id, source_id, at, status.as_str(), found, new, note],
        )?;
        c.execute(
            "UPDATE sources SET last_run_at = ?1, last_status = ?2, last_error = ?3, last_found = ?4, last_new = ?5 WHERE id = ?6",
            params![at, status.as_str(), note, found, new, source_id],
        )?;
        Ok(())
    })?;
    Ok(done)
}

fn store_outcome(app: &AppRef, run_id: &str, o: &FetchOutcome) -> anyhow::Result<usize> {
    let today = app.today();
    let window_start = today - Duration::days(app.cfg.digest.lookback_days);
    let archive_cutoff = window_start - Duration::days(30);

    if app.cfg.data.keep_snapshots {
        if let (Some(sha), Some(body)) = (&o.snapshot_sha256, &o.body) {
            let dir = app.data_dir.join("snapshots");
            let path = dir.join(format!("{sha}.html"));
            if !path.exists() {
                std::fs::create_dir_all(&dir)?;
                std::fs::write(&path, body)?;
            }
        }
    }

    let now = now_utc();
    app.db.tx(|c| {
        let baseline_done: bool = c.query_row("SELECT baseline_done FROM sources WHERE id = ?1", [&o.source_id], |r| {
            Ok(r.get::<_, i64>(0)? == 1)
        })?;
        let snapshot = o.snapshot_sha256.clone().unwrap_or_default();
        let mut new = 0usize;
        for item in &o.items {
            // First successful read of a page: everything already listed is history,
            // except items whose own date falls inside this week's window.
            // Later reads: anything new is news, unless it is dated long ago
            // (an archive page reshuffled).
            let baseline = match (baseline_done, item.published) {
                (false, Some(d)) => d < window_start,
                (false, None) => true,
                (true, Some(d)) => d < archive_cutoff,
                (true, None) => false,
            };
            let n = c.execute(
                "INSERT OR IGNORE INTO items (source_id, item_key, url, title, published, reference, first_seen_at, baseline, snapshot_sha256)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    o.source_id,
                    item.key(),
                    item.url,
                    item.title,
                    item.published.map(|d| d.to_string()),
                    item.reference,
                    now,
                    baseline as i64,
                    snapshot
                ],
            )?;
            if n == 1 && !baseline {
                new += 1;
            }
        }
        // A short list where everything is new may have pushed older notices off the page.
        let note = (o.status == FetchStatus::Ok && new >= 5 && new == o.items.len())
            .then(|| format!("All {new} notices listed are new, so earlier ones from this period may no longer be on the list. Look at the portal once."))
            .or_else(|| o.error.clone());
        if o.status == FetchStatus::Ok && !baseline_done {
            c.execute("UPDATE sources SET baseline_done = 1 WHERE id = ?1", [&o.source_id])?;
        }
        c.execute(
            "UPDATE sources SET last_run_at = ?1, last_status = ?2, last_error = ?3, last_found = ?4, last_new = ?5 WHERE id = ?6",
            params![now, o.status.as_str(), note, o.items.len() as i64, new as i64, o.source_id],
        )?;
        c.execute(
            "INSERT INTO fetch_log (run_id, source_id, at, status, http_status, found, new_items, error, snapshot_sha256, duration_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                run_id,
                o.source_id,
                now,
                o.status.as_str(),
                o.http_status.map(i64::from),
                o.items.len() as i64,
                new as i64,
                note,
                o.snapshot_sha256,
                o.duration_ms as i64
            ],
        )?;
        Ok(new)
    })
}

/// Builds a new Draft from stored items. `run_id` selects whose fetch results feed
/// the coverage table; without it the latest result per source is used.
pub fn compile(app: &AppRef, run_id: Option<&str>, actor: &str) -> AppResult<String> {
    let today = app.today();
    let period_start = today - Duration::days(app.cfg.digest.lookback_days);
    let carry_from = (chrono::Utc::now() - Duration::days(CARRY_OVER_DAYS)).format("%Y-%m-%dT%H:%M:%SZ").to_string();

    let (candidates, coverage) = app
        .db
        .with(|c| {
            let mut st = c.prepare(
                "SELECT i.id, i.title, i.url, i.published, i.reference, i.source_id, s.name, coalesce(i.category, s.category), i.first_seen_at, i.snapshot_sha256
                 FROM items i JOIN sources s ON s.id = i.source_id
                 WHERE i.baseline = 0 AND i.claimed_by IS NULL AND s.enabled = 1 AND i.first_seen_at >= ?1
                 ORDER BY i.id",
            )?;
            let cands = st
                .query_map([&carry_from], |r| {
                    Ok(Candidate {
                        item_id: r.get(0)?,
                        title: r.get(1)?,
                        url: r.get(2)?,
                        published: r.get(3)?,
                        reference: r.get(4)?,
                        source_id: r.get(5)?,
                        source_name: r.get(6)?,
                        category: r.get(7)?,
                        first_seen: r.get(8)?,
                        snapshot_sha256: r.get(9)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            let mut st = c.prepare(
                "SELECT s.id, s.name, s.category,
                    f.status, f.at, f.found, f.new_items, f.error
                 FROM sources s
                 LEFT JOIN fetch_log f ON f.id = (
                    SELECT id FROM fetch_log WHERE source_id = s.id AND (?1 IS NULL OR run_id = ?1) ORDER BY id DESC LIMIT 1)
                 WHERE s.enabled = 1 AND s.kind != 'manual' ORDER BY s.category, s.name",
            )?;
            let cov = st
                .query_map([run_id], |r| {
                    Ok(Coverage {
                        source_id: r.get(0)?,
                        source_name: r.get(1)?,
                        category: r.get(2)?,
                        status: r.get::<_, Option<String>>(3)?.unwrap_or_else(|| "not_run".into()),
                        checked_at: r.get(4)?,
                        found: r.get::<_, Option<i64>>(5)?.unwrap_or(0),
                        new_items: r.get::<_, Option<i64>>(6)?.unwrap_or(0),
                        error: r.get(7)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok((cands, cov))
        })
        .map_err(hitl::lift)?;

    let order = crate::categories::names(&app.db).map_err(hitl::lift)?;
    let payload = build_payload(&app.cfg.digest, &order, period_start, today, &now_utc(), candidates, coverage, "");
    let id = hitl::insert_draft(app, &payload, run_id, None, actor)?;
    Ok(id)
}

pub fn record_scheduled_run(app: &AppRef, at: &str) {
    let _ = app.db.with(|c| {
        c.execute("INSERT OR REPLACE INTO meta (key, value) VALUES ('last_scheduled_run', ?1)", [at])?;
        audit(c, "scheduler", "schedule.fired", None, at)?;
        Ok(())
    });
}
