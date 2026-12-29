//! Figures behind the home page. Everything is counted from stored rows.

use crate::app::{AppRef, AppResult};
use crate::auth::Role;
use crate::db::now_utc;
use crate::{hitl, intake, scheduler};
use chrono::{Datelike, Duration, NaiveDate};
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

    let mut v = app
        .db
        .with(|c| {
            // Notices by week of publication and section. History counts: it is what the portals published.
            let mut st = c.prepare(
                "SELECT i.published, s.category, count(*) FROM items i JOIN sources s ON s.id = i.source_id
                 WHERE i.published >= ?1 AND i.published <= ?2 GROUP BY 1, 2",
            )?;
            let mut weeks: Vec<BTreeMap<String, i64>> = vec![BTreeMap::new(); WEEKS as usize];
            let mut rows = st.query(params![first.to_string(), today.to_string()])?;
            while let Some(r) = rows.next()? {
                let Ok(d) = r.get::<_, String>(0)?.parse::<NaiveDate>() else { continue };
                let w = ((d - first).num_days() / 7) as usize;
                if let Some(m) = weeks.get_mut(w) {
                    *m.entry(r.get(1)?).or_default() += r.get::<_, i64>(2)?;
                }
            }
            let weekly: Vec<Value> = weeks
                .into_iter()
                .enumerate()
                .map(|(i, m)| json!({"week": (first + Duration::weeks(i as i64)).to_string(), "by_category": m}))
                .collect();

            // Each portal's result in the latest runs, oldest first.
            let mut run_ids: Vec<(String, String)> = c
                .prepare("SELECT id, started_at FROM runs WHERE finished_at IS NOT NULL ORDER BY started_at DESC LIMIT ?1")?
                .query_map([RUNS as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            run_ids.reverse();
            let sources: Vec<(String, String, String, String, Option<String>, Option<String>, Option<String>, Option<i64>, Option<i64>, String)> = c
                .prepare(
                    "SELECT id, name, category, kind, last_status, last_error, last_run_at, last_found, last_new, url FROM sources
                     WHERE enabled = 1 AND kind != 'manual' ORDER BY category, name",
                )?
                .query_map([], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let mut st = c.prepare("SELECT status, found, new_items FROM fetch_log WHERE run_id = ?1 AND source_id = ?2 ORDER BY id DESC LIMIT 1")?;
            let mut portals = Vec::new();
            for (id, name, category, kind, status, error, at, found, new, url) in sources {
                let mut history = Vec::new();
                for (run, _) in &run_ids {
                    history.push(
                        st.query_row(params![run, id], |r| {
                            Ok(json!({"status": r.get::<_, String>(0)?, "found": r.get::<_, i64>(1)?, "new": r.get::<_, i64>(2)?}))
                        })
                        .unwrap_or(Value::Null),
                    );
                }
                portals.push(json!({"id": id, "name": name, "category": category, "kind": kind, "status": status, "error": error,
                    "checked_at": at, "found": found, "new": new, "url": url, "history": history}));
            }

            let latest: Vec<Value> = c
                .prepare(
                    "SELECT i.title, i.url, i.published, i.reference, s.category, s.name FROM items i JOIN sources s ON s.id = i.source_id
                     WHERE i.published IS NOT NULL AND i.published <= ?1 ORDER BY i.published DESC, i.id DESC LIMIT 7",
                )?
                .query_map([today.to_string()], |r| {
                    Ok(json!({"title": r.get::<_, String>(0)?, "url": r.get::<_, String>(1)?, "published": r.get::<_, String>(2)?,
                        "reference": r.get::<_, Option<String>>(3)?, "category": r.get::<_, String>(4)?, "source": r.get::<_, String>(5)?}))
                })?
                .collect::<rusqlite::Result<_>>()?;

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
                "weekly": weekly,
                "runs": run_ids.iter().map(|(_, at)| at).collect::<Vec<_>>(),
                "portals": portals,
                "latest": latest,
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
    v["running"] = json!(app.run_lock.try_lock().is_err());
    v["next_run"] = json!(scheduler::next_run(app).map(|d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string()));
    v["period"] = json!({"from": window.to_string(), "to": today.to_string()});
    v["now"] = json!(now_utc());
    v["mail_is_file"] = json!(app.cfg.smtp.transport == crate::config::MailTransport::File);
    v["public_url_is_local"] = json!(app.cfg.public_url().contains("localhost") || app.cfg.public_url().contains("127.0.0.1"));
    Ok(v)
}
