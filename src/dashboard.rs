//! Figures behind the home page. Everything is counted from stored rows.

use crate::app::{AppRef, AppResult};
use crate::auth::Role;
use crate::db::now_utc;
use crate::categories::{self, OF_ITEM};
use crate::{hitl, intake, scheduler, sources};
use chrono::{Datelike, Duration};
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const WEEKS: i64 = 12;
const RUNS: usize = 8;

#[allow(clippy::type_complexity)]
pub fn build(app: &AppRef, role: Role) -> AppResult<Value> {
    let today = app.today();
    let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));
    let first = monday - Duration::weeks(WEEKS - 1);
    let window = today - Duration::days(app.cfg.digest.lookback_days);

    let digest = hitl::list(app, 10)?.into_iter().find(|d| d.status != "Superseded").map(|d| {
        json!({"id": d.id, "status": d.status, "subject": d.subject, "included": d.included, "total": d.total,
               "created_at": d.created_at, "submitted_at": d.submitted_at, "decided_at": d.decided_at,
               "decided_by": d.decided_by, "decision_note": d.decision_note, "sent_at": d.sent_at,
               "submitted_by": d.submitted_by,
               "by_section": d.payload.sections.iter().map(|s| json!({"category": s.category,
                    "included": s.items.iter().filter(|i| i.included).count(), "total": s.items.len()})).collect::<Vec<_>>()})
    });

    let sources = sources::list(&app.db).map_err(hitl::lift)?;
    let mut v = app
        .db
        .with(|c| {
            // Notices by day of publication and category. History counts: it is what the portals published.
            let mut st = c.prepare(&format!(
                "SELECT i.published, {OF_ITEM}, count(*) FROM items i JOIN sources s ON s.id = i.source_id
                 WHERE i.published >= ?1 AND i.published <= ?2 GROUP BY 1, 2"
            ))?;
            let mut days: BTreeMap<String, BTreeMap<String, i64>> = BTreeMap::new();
            let mut rows = st.query(params![first.to_string(), today.to_string()])?;
            while let Some(r) = rows.next()? {
                days.entry(r.get(0)?).or_default().insert(r.get(1)?, r.get(2)?);
            }

            // Each portal's result in the latest runs, oldest first.
            let mut run_ids: Vec<(String, String)> = c
                .prepare("SELECT id, started_at FROM runs WHERE finished_at IS NOT NULL ORDER BY started_at DESC LIMIT ?1")?
                .query_map([RUNS as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            run_ids.reverse();
            let mut st = c.prepare("SELECT status, found, new_items FROM fetch_log WHERE run_id = ?1 AND source_id = ?2 ORDER BY id DESC LIMIT 1")?;
            let mut portals = Vec::new();
            for s in sources.iter().filter(|s| s.input.enabled) {
                let mut history = Vec::new();
                for (run, _) in &run_ids {
                    history.push(
                        st.query_row(params![run, s.input.id], |r| {
                            Ok(json!({"status": r.get::<_, String>(0)?, "found": r.get::<_, i64>(1)?, "new": r.get::<_, i64>(2)?}))
                        })
                        .unwrap_or(Value::Null),
                    );
                }
                portals.push(json!({"id": s.input.id, "name": s.input.name, "category": s.input.category, "kind": s.input.kind,
                    "status": s.last_status, "error": s.last_error, "checked_at": s.last_run_at, "found": s.last_found, "new": s.last_new,
                    "url": s.open_url, "history": history}));
            }

            let activity: Vec<Value> = if matches!(role, Role::Admin | Role::Reviewer) {
                c.prepare("SELECT at, actor, action, digest_id FROM audit_log ORDER BY id DESC LIMIT 7")?
                    .query_map([], |r| {
                        Ok(json!({"at": r.get::<_, String>(0)?, "actor": r.get::<_, String>(1)?, "action": r.get::<_, String>(2)?,
                            "digest_id": r.get::<_, Option<String>>(3)?}))
                    })?
                    .collect::<rusqlite::Result<_>>()?
            } else {
                Vec::new()
            };

            let n = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
            let new_items: i64 = c.query_row(
                "SELECT count(*) FROM items i JOIN sources s ON s.id = i.source_id
                 WHERE i.baseline = 0 AND (i.published >= ?1 OR (i.published IS NULL AND i.first_seen_at >= ?1))",
                [window.to_string()],
                |r| r.get(0),
            )?;
            let hours: Option<f64> = c.query_row(
                "SELECT avg((julianday(decided_at) - julianday(submitted_at)) * 24) FROM
                   (SELECT decided_at, submitted_at FROM digests WHERE decided_at IS NOT NULL AND submitted_at IS NOT NULL
                    ORDER BY decided_at DESC LIMIT 10)",
                [],
                |r| r.get(0),
            )?;
            Ok(json!({
                "map": {"first": first.to_string(), "weeks": WEEKS, "days": days},
                "runs": run_ids.iter().map(|(_, at)| at).collect::<Vec<_>>(),
                "portals": portals,
                "activity": activity,
                "new_items": new_items,
                "review_hours": hours,
                "counts": {
                    "items": n("SELECT count(*) FROM items"),
                    "seniors": n("SELECT count(*) FROM recipients WHERE role = 'senior' AND active = 1"),
                    "clients": n("SELECT count(*) FROM recipients WHERE role = 'client' AND active = 1"),
                    "sent": n("SELECT count(*) FROM digests WHERE status = 'Sent'"),
                    "reviewers": n("SELECT count(*) FROM users WHERE role IN ('reviewer','admin') AND active = 1"),
                },
            }))
        })
        .map_err(hitl::lift)?;

    // Hand checks still open for this period.
    if let Some(list) = v["portals"].as_array_mut() {
        for p in list.iter_mut().filter(|p| p["kind"] == intake::KIND) {
            let id = p["id"].as_str().unwrap_or_default().to_string();
            p["due"] = json!(intake::latest(app, &id).map_err(hitl::lift)?.is_none());
        }
    }
    v["digest"] = json!(digest);
    v["categories"] = json!(categories::names(&app.db).map_err(hitl::lift)?);
    v["running"] = json!(app.run_lock.try_lock().is_err());
    v["next_run"] = json!(scheduler::next_run(app).map(|d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string()));
    v["period"] = json!({"from": window.to_string(), "to": today.to_string()});
    v["now"] = json!(now_utc());
    v["mail_is_file"] = json!(app.cfg.smtp.transport == crate::config::MailTransport::File);
    v["public_url_is_local"] = json!(app.cfg.public_url().contains("localhost") || app.cfg.public_url().contains("127.0.0.1"));
    Ok(v)
}
