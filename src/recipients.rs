//! Senior reviewers and client recipients.

use crate::app::AppRef;
use crate::db::{audit, now_utc, Db};
use anyhow::{bail, Result};
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recipient {
    pub id: i64,
    pub email: String,
    pub name: String,
    pub role: String,
    pub active: bool,
    pub created_at: String,
}

fn valid_email(e: &str) -> bool {
    e.parse::<lettre::Address>().is_ok()
}

fn check_role(role: &str) -> Result<()> {
    if role != "senior" && role != "client" {
        bail!("role must be 'senior' or 'client'");
    }
    Ok(())
}

pub fn list(db: &Db) -> Result<Vec<Recipient>> {
    db.with(|c| {
        let mut st = c.prepare("SELECT id, email, name, role, active, created_at FROM recipients ORDER BY role DESC, email")?;
        let rows = st
            .query_map([], |r| {
                Ok(Recipient {
                    id: r.get(0)?,
                    email: r.get(1)?,
                    name: r.get(2)?,
                    role: r.get(3)?,
                    active: r.get::<_, i64>(4)? == 1,
                    created_at: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
}

pub fn active_emails(app: &AppRef, role: &str) -> Result<Vec<String>> {
    app.db.with(|c| {
        let mut st = c.prepare("SELECT email FROM recipients WHERE role = ?1 AND active = 1 ORDER BY email")?;
        let rows = st.query_map([role], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
}

#[derive(Debug, Serialize)]
pub struct BulkResult {
    pub added: Vec<String>,
    pub skipped: Vec<String>,
}

/// Adds addresses from free text: one per line or separated by commas/semicolons.
/// "Name <email>" and bare "email" are both accepted.
pub fn add_bulk(db: &Db, role: &str, text: &str, actor: &str) -> Result<BulkResult> {
    check_role(role)?;
    let mut res = BulkResult { added: vec![], skipped: vec![] };
    db.with(|c| {
        for raw in text.split(['\n', ',', ';']).map(str::trim).filter(|s| !s.is_empty()) {
            let (name, email) = match (raw.find('<'), raw.rfind('>')) {
                (Some(a), Some(b)) if b > a => (raw[..a].trim().trim_matches('"').to_string(), raw[a + 1..b].trim().to_string()),
                _ => (String::new(), raw.to_string()),
            };
            let email = email.to_lowercase();
            if !valid_email(&email) {
                res.skipped.push(format!("{raw} (not an email address)"));
                continue;
            }
            let n = c.execute(
                "INSERT OR IGNORE INTO recipients (email, name, role, active, created_at) VALUES (?1, ?2, ?3, 1, ?4)",
                params![email, name, role, now_utc()],
            )?;
            if n == 1 {
                res.added.push(email);
            } else {
                res.skipped.push(format!("{email} (already listed)"));
            }
        }
        if !res.added.is_empty() && actor != "seed" {
            audit(c, actor, "recipients.added", None, &format!("{role}: {}", res.added.join(", ")))?;
        }
        Ok(())
    })?;
    Ok(res)
}

pub fn set_active(db: &Db, id: i64, active: bool, actor: &str) -> Result<()> {
    db.with(|c| {
        let n = c.execute("UPDATE recipients SET active = ?1 WHERE id = ?2", params![active as i64, id])?;
        if n == 0 {
            bail!("recipient not found");
        }
        audit(c, actor, if active { "recipient.activated" } else { "recipient.paused" }, None, &id.to_string())?;
        Ok(())
    })
}

pub fn delete(db: &Db, id: i64, actor: &str) -> Result<()> {
    db.with(|c| {
        let email: Option<String> = c.query_row("SELECT email FROM recipients WHERE id = ?1", [id], |r| r.get(0)).ok();
        let Some(email) = email else { bail!("recipient not found") };
        c.execute("DELETE FROM recipients WHERE id = ?1", [id])?;
        audit(c, actor, "recipient.removed", None, &email)?;
        Ok(())
    })
}

pub fn seed(db: &Db, seniors: &[String], clients: &[String]) -> Result<()> {
    let done = db.with(|c| {
        Ok(c.query_row("SELECT 1 FROM meta WHERE key = 'recipients_seeded'", [], |_| Ok(())).is_ok())
    })?;
    if done {
        return Ok(());
    }
    add_bulk(db, "senior", &seniors.join("\n"), "seed")?;
    add_bulk(db, "client", &clients.join("\n"), "seed")?;
    db.with(|c| {
        c.execute("INSERT OR REPLACE INTO meta (key, value) VALUES ('recipients_seeded', ?1)", [now_utc()])?;
        Ok(())
    })
}
