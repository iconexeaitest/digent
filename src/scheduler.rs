//! Weekly schedule with catch-up: if the PC was off or asleep at the scheduled
//! time, the run happens at the next start (within 3 days of the missed slot).

use crate::app::AppRef;
use crate::pipeline;
use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use cron::Schedule;
use std::str::FromStr;

pub fn parse_cron(expr: &str) -> Result<Schedule> {
    Schedule::from_str(expr.trim()).map_err(|e| {
        anyhow::anyhow!("schedule.cron '{expr}' is invalid ({e}). Use six fields: sec min hour day month weekday, e.g. \"0 30 7 * * Mon\"")
    })
}

pub fn next_run(app: &AppRef) -> Option<DateTime<Utc>> {
    if !app.cfg.schedule.enabled {
        return None;
    }
    let s = parse_cron(&app.cfg.schedule.cron).ok()?;
    s.upcoming(app.tz).next().map(|d| d.with_timezone(&Utc))
}

fn last_due(s: &Schedule, tz: chrono_tz::Tz, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let from = (now - Duration::days(8)).with_timezone(&tz);
    s.after(&from).take_while(|d| d.with_timezone(&Utc) <= now).last().map(|d| d.with_timezone(&Utc))
}

fn fmt(d: DateTime<Utc>) -> String {
    d.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub async fn run_forever(app: AppRef) {
    let Ok(schedule) = parse_cron(&app.cfg.schedule.cron) else { return };
    let last_run: Option<String> = app
        .db
        .with(|c| Ok(c.query_row("SELECT value FROM meta WHERE key = 'last_scheduled_run'", [], |r| r.get(0)).ok()))
        .ok()
        .flatten();

    match (last_run, last_due(&schedule, app.tz, Utc::now())) {
        (None, _) => {
            // Fresh install: start counting from now rather than firing immediately.
            pipeline::record_scheduled_run(&app, &fmt(Utc::now()));
        }
        (Some(last), Some(due)) if last < fmt(due) && Utc::now() - due < Duration::days(3) => {
            tracing::info!("missed scheduled run at {due}; running catch-up now");
            fire(&app, due).await;
        }
        _ => {}
    }

    loop {
        let Some(next) = schedule.upcoming(app.tz).next().map(|d| d.with_timezone(&Utc)) else { return };
        tracing::info!("next scheduled run: {}", next.with_timezone(&app.tz));
        // Wake every minute so laptop sleep or clock changes cannot make us oversleep.
        while Utc::now() < next {
            let left = (next - Utc::now()).to_std().unwrap_or_default();
            tokio::time::sleep(left.min(std::time::Duration::from_secs(60))).await;
        }
        fire(&app, next).await;
    }
}

async fn fire(app: &AppRef, slot: DateTime<Utc>) {
    pipeline::record_scheduled_run(app, &fmt(slot));
    match pipeline::run(app, "schedule", app.cfg.schedule.auto_submit).await {
        Ok(s) => tracing::info!(?s, "scheduled run complete"),
        Err(e) => tracing::error!("scheduled run failed: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn last_due_finds_previous_monday() {
        let s = parse_cron("0 30 7 * * Mon").unwrap();
        let tz: chrono_tz::Tz = "Asia/Kolkata".parse().unwrap();
        // Saturday 19 Dec 2026, 10:00 UTC -> previous slot Monday 14 Dec 07:30 IST = 02:00 UTC.
        let now = Utc.with_ymd_and_hms(2026, 12, 19, 10, 0, 0).unwrap();
        assert_eq!(last_due(&s, tz, now), Some(Utc.with_ymd_and_hms(2026, 12, 14, 2, 0, 0).unwrap()));
        assert!(parse_cron("every monday").is_err());
    }
}
