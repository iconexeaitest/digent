//! Sign-in, sessions and what each role may do.
//!
//! Three roles: `admin` (super user: users, settings and everything else),
//! `reviewer` (approves or rejects) and `worker` (prepares the digest). The
//! access table below is checked on the server for every API call. A path that is
//! not in the table is admin-only.

use crate::app::{AppError, AppRef, AppResult};
use crate::db::{audit, now_utc, Db};
use crate::extract::sha256_hex;
use anyhow::Result;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::http::Method;
use rand::RngCore;
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const COOKIE: &str = "digent_session";
const MAX_FAILURES: u32 = 5;
const LOCK_FOR: Duration = Duration::from_secs(15 * 60);
const MIN_PASSWORD: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Admin,
    Reviewer,
    Worker,
    /// The API key used by Power Automate. Never a person.
    Automation,
}

impl Role {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "admin" => Some(Self::Admin),
            "reviewer" => Some(Self::Reviewer),
            "worker" => Some(Self::Worker),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Reviewer => "reviewer",
            Self::Worker => "worker",
            Self::Automation => "automation",
        }
    }
}

/// Who is making a request. Written into the audit log.
#[derive(Debug, Clone)]
pub struct Identity {
    pub username: String,
    pub name: String,
    pub role: Role,
    pub user_id: Option<i64>,
    pub must_change_password: bool,
}

/// May `role` call `method path`? `path` is relative to /api.
pub fn allowed(role: Role, method: &Method, path: &str) -> bool {
    use Role::*;
    if role == Admin {
        return true;
    }
    let seg: Vec<&str> = path.trim_matches('/').split('/').collect();
    let get = method == Method::GET;
    let post = method == Method::POST;
    match (seg.as_slice(), get, post) {
        // Reading the work is open to everyone who can sign in.
        (["status" | "dashboard" | "runs" | "digests" | "notices" | "categories"], true, _) => true,
        (["notices", _, "transcript"], true, _) => true,
        (["digests", _] | ["digests", _, "preview"], true, _) => true,
        (["sources" | "recipients"] | ["ask", "unanswered" | "knowledge"], true, _) => role != Automation,
        (["ask"], _, true) => role != Automation,
        // Preparing the digest.
        (["runs"] | ["digests", "compile"], _, true) => matches!(role, Worker | Automation),
        (["digests", _, "items"] | ["digests", _, "items", _] | ["digests", _, "note"], _, true) => matches!(role, Worker | Automation),
        (["digests", _, "submit" | "recall" | "resend-review" | "revise"], _, true) => matches!(role, Worker | Automation),
        (["digests", _, "release" | "mark-forwarded"], _, true) => true,
        (["notices", _, "category" | "transcript"], _, true) => role == Worker,
        // Removing a category is for the admin.
        (["categories"] | ["categories", "rename" | "order"], _, true) => role == Worker,
        (["intake", ..], _, true) => role == Worker,
        (["sources"] | ["sources", "test" | "detect" | "channels"], _, true) => role == Worker,
        (["sources", "export"], true, _) => role == Worker,
        // Client addresses; the handler keeps senior reviewers admin-only.
        (["recipients"] | ["recipients", _], _, _) => role == Worker,
        // Deciding.
        (["digests", _, "decision"], _, true) => matches!(role, Reviewer | Automation),
        (["audit"] | ["audit", "verify"], true, _) => role == Reviewer,
        _ => false,
    }
}

// ----- passwords ---------------------------------------------------------------

const COMMON: &[&str] = &["password", "qwerty", "123456", "welcome", "letmein", "admin", "digent", "iloveyou", "india123"];

pub fn check_password_rules(password: &str, username: &str) -> Result<(), AppError> {
    let n = password.chars().count();
    if n < MIN_PASSWORD {
        return Err(AppError::BadRequest(format!("the password needs at least {MIN_PASSWORD} characters")));
    }
    if n > 200 {
        return Err(AppError::BadRequest("the password is too long (200 characters at most)".into()));
    }
    let low = password.to_lowercase();
    if username.len() >= 3 && low.contains(&username.to_lowercase()) {
        return Err(AppError::BadRequest("the password must not contain the user name".into()));
    }
    let mut chars: Vec<char> = low.chars().collect();
    chars.sort_unstable();
    chars.dedup();
    // A known weak word that makes up most of the password.
    let weak = COMMON.iter().any(|w| low.contains(w) && n < w.len() + 8);
    if chars.len() < 5 || weak {
        return Err(AppError::BadRequest("that password is too easy to guess; try four unrelated words".into()));
    }
    Ok(())
}

fn hash_password(password: &str) -> Result<String> {
    let mut salt = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt);
    let salt = SaltString::encode_b64(&salt).map_err(|e| anyhow::anyhow!("salt: {e}"))?;
    Ok(Argon2::default().hash_password(password.as_bytes(), &salt).map_err(|e| anyhow::anyhow!("hash: {e}"))?.to_string())
}

fn verify_password(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> AppResult<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| AppError::Internal(e.into()))
}

/// Failed sign-ins per user name, kept in memory. Unknown names count too, so the
/// answer does not reveal which names exist.
#[derive(Default)]
pub struct Throttle(Mutex<HashMap<String, (u32, Instant)>>);

impl Throttle {
    fn locked_for(&self, user: &str) -> Option<Duration> {
        let m = self.0.lock().ok()?;
        let (n, at) = m.get(user)?;
        (*n >= MAX_FAILURES).then(|| LOCK_FOR.checked_sub(at.elapsed())).flatten()
    }
    /// Counts a failure; returns true when this one locks the name.
    fn fail(&self, user: &str) -> bool {
        let Ok(mut m) = self.0.lock() else { return false };
        m.retain(|_, (_, at)| at.elapsed() < LOCK_FOR);
        if m.len() > 10_000 {
            m.clear();
        }
        let e = m.entry(user.to_string()).or_insert((0, Instant::now()));
        e.0 += 1;
        e.1 = Instant::now();
        e.0 == MAX_FAILURES
    }
    fn clear(&self, user: &str) {
        if let Ok(mut m) = self.0.lock() {
            m.remove(user);
        }
    }
}

// ----- users -------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub name: String,
    pub email: String,
    pub role: Role,
    pub active: bool,
    pub must_change_password: bool,
    pub created_at: String,
    pub last_login_at: Option<String>,
}

fn user_row(r: &Row) -> rusqlite::Result<User> {
    Ok(User {
        id: r.get("id")?,
        username: r.get("username")?,
        name: r.get("name")?,
        email: r.get("email")?,
        role: Role::parse(&r.get::<_, String>("role")?).unwrap_or(Role::Worker),
        active: r.get::<_, i64>("active")? == 1,
        must_change_password: r.get::<_, i64>("must_change_password")? == 1,
        created_at: r.get("created_at")?,
        last_login_at: r.get("last_login_at")?,
    })
}

pub fn setup_required(db: &Db) -> Result<bool> {
    db.with(|c| Ok(c.query_row("SELECT count(*) FROM users", [], |r| r.get::<_, i64>(0))? == 0))
}

pub fn list_users(db: &Db) -> Result<Vec<User>> {
    db.with(|c| {
        let mut st = c.prepare("SELECT * FROM users ORDER BY active DESC, role, username")?;
        let v = st.query_map([], user_row)?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    })
}

#[derive(Debug, Deserialize)]
pub struct NewUser {
    pub username: String,
    pub name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub role: String,
    pub password: String,
}

/// `first`: the first start creates the admin, and only while there are no users.
pub async fn create_user(app: &AppRef, u: NewUser, actor: &str, first: bool) -> AppResult<User> {
    let username = u.username.trim().to_lowercase();
    let name = crate::extract::collapse(u.name.trim());
    let email = u.email.trim().to_lowercase();
    if !(3..=40).contains(&username.len()) || !username.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) {
        return Err(AppError::BadRequest("the user name needs 3 to 40 letters, digits, dots, dashes or underscores".into()));
    }
    if ["api", "schedule", "seed", "operator", "auto-release", "scheduler", "system"].contains(&username.as_str()) {
        return Err(AppError::BadRequest("that user name is reserved".into()));
    }
    if name.is_empty() || name.len() > 80 {
        return Err(AppError::BadRequest("enter the person's name (80 characters at most)".into()));
    }
    check_email(&email)?;
    let role = if first { Role::Admin } else { Role::parse(&u.role).ok_or_else(|| AppError::BadRequest("role must be admin, reviewer or worker".into()))? };
    check_password_rules(&u.password, &username)?;
    let hash = blocking(move || hash_password(&u.password)).await??;
    let actor = if first { username.clone() } else { actor.to_string() };
    app.db
        .tx(|c| {
            if first && c.query_row("SELECT count(*) FROM users", [], |r| r.get::<_, i64>(0))? > 0 {
                return Err(AppError::Conflict("Digent already has an admin; sign in instead".into()).into());
            }
            let n = c.execute(
                "INSERT OR IGNORE INTO users (username, name, email, role, password_hash, must_change_password, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![username, name, email, role.as_str(), hash, i64::from(!first), now_utc()],
            )?;
            if n == 0 {
                return Err(AppError::Conflict(format!("the user name '{username}' is taken")).into());
            }
            audit(c, &actor, "user.created", None, &format!("{username} as {}", role.as_str()))?;
            Ok(c.query_row("SELECT * FROM users WHERE username = ?1", [&username], user_row)?)
        })
        .map_err(crate::hitl::lift)
}

fn check_email(email: &str) -> AppResult<()> {
    if !email.is_empty() && email.parse::<lettre::Address>().is_err() {
        return Err(AppError::BadRequest("that email address is not valid".into()));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct EditUser {
    pub name: Option<String>,
    pub email: Option<String>,
    pub role: Option<String>,
    pub active: Option<bool>,
}

pub fn edit_user(app: &AppRef, id: i64, e: &EditUser, actor: &str) -> AppResult<User> {
    if let Some(m) = &e.email {
        check_email(m.trim())?;
    }
    app.db
        .tx(|c| {
            let old = c
                .query_row("SELECT * FROM users WHERE id = ?1", [id], user_row)
                .optional()?
                .ok_or_else(|| AppError::NotFound("no such user".into()))?;
            let role = match &e.role {
                Some(r) => Role::parse(r).ok_or_else(|| AppError::BadRequest("role must be admin, reviewer or worker".into()))?,
                None => old.role,
            };
            let active = e.active.unwrap_or(old.active);
            if old.role == Role::Admin && old.active && (role != Role::Admin || !active) {
                let others: i64 =
                    c.query_row("SELECT count(*) FROM users WHERE role = 'admin' AND active = 1 AND id <> ?1", [id], |r| r.get(0))?;
                if others == 0 {
                    return Err(AppError::Conflict("this is the only active admin; make another admin first".into()).into());
                }
            }
            let name = e.name.as_deref().map(|n| crate::extract::collapse(n.trim())).filter(|n| !n.is_empty()).unwrap_or(old.name.clone());
            let email = e.email.as_deref().map(|m| m.trim().to_lowercase()).unwrap_or(old.email.clone());
            c.execute(
                "UPDATE users SET name = ?1, email = ?2, role = ?3, active = ?4 WHERE id = ?5",
                params![name, email, role.as_str(), i64::from(active), id],
            )?;
            // A changed role or a switched-off account takes effect at once.
            if role != old.role || !active {
                c.execute("DELETE FROM sessions WHERE user_id = ?1", [id])?;
            }
            let mut what = Vec::new();
            if role != old.role {
                what.push(format!("role {} to {}", old.role.as_str(), role.as_str()));
            }
            if active != old.active {
                what.push(if active { "switched on".into() } else { "switched off".into() });
            }
            if name != old.name || email != old.email {
                what.push("name or email".into());
            }
            audit(c, actor, "user.changed", None, &format!("{}: {}", old.username, what.join(", ")))?;
            Ok(c.query_row("SELECT * FROM users WHERE id = ?1", [id], user_row)?)
        })
        .map_err(crate::hitl::lift)
}

/// Sets a password and signs the person out everywhere. `must_change` asks for a
/// new one at the next sign-in (used when an admin sets it).
pub async fn set_password(app: &AppRef, id: i64, password: String, must_change: bool, actor: &str) -> AppResult<()> {
    let username: String = app
        .db
        .with(|c| Ok(c.query_row("SELECT username FROM users WHERE id = ?1", [id], |r| r.get(0)).optional()?))
        .map_err(crate::hitl::lift)?
        .ok_or_else(|| AppError::NotFound("no such user".into()))?;
    check_password_rules(&password, &username)?;
    let hash = blocking(move || hash_password(&password)).await??;
    app.db
        .tx(|c| {
            c.execute("UPDATE users SET password_hash = ?1, must_change_password = ?2 WHERE id = ?3", params![hash, i64::from(must_change), id])?;
            c.execute("DELETE FROM sessions WHERE user_id = ?1", [id])?;
            audit(c, actor, "user.password_set", None, &username)?;
            Ok(())
        })
        .map_err(crate::hitl::lift)?;
    app.throttle.clear(&username);
    Ok(())
}

pub async fn change_own_password(app: &AppRef, who: &Identity, old: String, new: String) -> AppResult<String> {
    let id = who.user_id.ok_or_else(|| AppError::Forbidden("an API key has no password".into()))?;
    if old == new {
        return Err(AppError::BadRequest("choose a password that differs from the old one".into()));
    }
    let hash: String =
        app.db.with(|c| Ok(c.query_row("SELECT password_hash FROM users WHERE id = ?1", [id], |r| r.get(0))?)).map_err(crate::hitl::lift)?;
    if let Some(d) = app.throttle.locked_for(&who.username) {
        return Err(locked(d));
    }
    if !blocking(move || verify_password(&hash, &old)).await? {
        app.throttle.fail(&who.username);
        return Err(AppError::Forbidden("the current password is not right".into()));
    }
    set_password(app, id, new, false, &who.username).await?;
    new_session(app, id)
}

// ----- sessions ------------------------------------------------------------------

fn locked(d: Duration) -> AppError {
    AppError::TooMany(format!("Too many failed attempts. Try again in {} minutes.", d.as_secs() / 60 + 1))
}

fn stamp(t: chrono::DateTime<chrono::Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn new_session(app: &AppRef, user_id: i64) -> AppResult<String> {
    let mut b = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut b);
    let token = hex::encode(b);
    let expires = stamp(chrono::Utc::now() + chrono::Duration::hours(app.cfg.security.session_hours));
    app.db
        .with(|c| {
            c.execute("DELETE FROM sessions WHERE expires_at < ?1", [now_utc()])?;
            c.execute(
                "INSERT INTO sessions (token_sha256, user_id, created_at, last_seen_at, expires_at) VALUES (?1, ?2, ?3, ?3, ?4)",
                params![sha256_hex(token.as_bytes()), user_id, now_utc(), expires],
            )?;
            Ok(())
        })
        .map_err(crate::hitl::lift)?;
    Ok(token)
}

/// Checks name and password; returns a new session token.
pub async fn login(app: &AppRef, username: &str, password: String) -> AppResult<String> {
    let username: String = username.trim().to_lowercase().chars().take(60).collect();
    if let Some(d) = app.throttle.locked_for(&username) {
        return Err(locked(d));
    }
    let row: Option<(i64, String)> = app
        .db
        .with(|c| {
            Ok(c.query_row("SELECT id, password_hash FROM users WHERE username = ?1 AND active = 1", [&username], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?)
        })
        .map_err(crate::hitl::lift)?;
    // An unknown name does the same work as a known one.
    let ok = blocking(move || match &row {
        Some((id, hash)) => verify_password(hash, &password).then_some(*id),
        None => {
            let _ = hash_password(&password);
            None
        }
    })
    .await?;
    let Some(id) = ok else {
        let now_locked = app.throttle.fail(&username);
        let _ = app.db.with(|c| audit(c, &username, if now_locked { "user.locked" } else { "user.login_failed" }, None, ""));
        return Err(AppError::Unauthorized("The user name or password is not right.".into()));
    };
    app.throttle.clear(&username);
    app.db
        .with(|c| {
            c.execute("UPDATE users SET last_login_at = ?1 WHERE id = ?2", params![now_utc(), id])?;
            audit(c, &username, "user.signed_in", None, "")
        })
        .map_err(crate::hitl::lift)?;
    new_session(app, id)
}

pub fn logout(app: &AppRef, token: &str) -> AppResult<()> {
    app.db
        .with(|c| {
            c.execute("DELETE FROM sessions WHERE token_sha256 = ?1", [sha256_hex(token.as_bytes())])?;
            Ok(())
        })
        .map_err(crate::hitl::lift)
}

/// The person behind a session cookie. `touch` counts as activity; the page's own
/// background refreshes do not, so an unattended screen still signs out.
pub fn resolve(app: &AppRef, token: &str, touch: bool) -> AppResult<Option<Identity>> {
    let idle = stamp(chrono::Utc::now() - chrono::Duration::minutes(app.cfg.security.session_idle_minutes));
    let hash = sha256_hex(token.as_bytes());
    app.db
        .with(|c| {
            let u = c
                .query_row(
                    "SELECT u.* FROM sessions s JOIN users u ON u.id = s.user_id
                     WHERE s.token_sha256 = ?1 AND s.expires_at > ?2 AND s.last_seen_at > ?3 AND u.active = 1",
                    params![hash, now_utc(), idle],
                    user_row,
                )
                .optional()?;
            if u.is_some() && touch {
                c.execute("UPDATE sessions SET last_seen_at = ?1 WHERE token_sha256 = ?2", params![now_utc(), hash])?;
            }
            Ok(u.map(|u| Identity {
                username: u.username,
                name: u.name,
                role: u.role,
                user_id: Some(u.id),
                must_change_password: u.must_change_password,
            }))
        })
        .map_err(crate::hitl::lift)
}

/// Token the page must send back on every change. Derived from the session, so
/// another site cannot know it.
pub fn csrf_for(session_token: &str) -> String {
    sha256_hex(format!("digent-csrf|{session_token}").as_bytes())
}

/// May this address decide through the API key? It must belong to an active
/// senior reviewer or to an active reviewer or admin user.
pub fn is_known_reviewer(app: &AppRef, email: &str) -> AppResult<bool> {
    let e = email.trim().to_lowercase();
    app.db
        .with(|c| {
            Ok(c.query_row(
                "SELECT EXISTS (SELECT 1 FROM recipients WHERE email = ?1 AND role = 'senior' AND active = 1)
                     OR EXISTS (SELECT 1 FROM users WHERE email = ?1 AND email <> '' AND role IN ('reviewer','admin') AND active = 1)",
                [e],
                |r| r.get(0),
            )?)
        })
        .map_err(crate::hitl::lift)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_table() {
        use Role::*;
        let g = Method::GET;
        let p = Method::POST;
        let d = Method::DELETE;
        // (method, path, worker, reviewer, automation)
        let table: &[(&Method, &str, bool, bool, bool)] = &[
            (&g, "/dashboard", true, true, true),
            (&g, "/digests/abc", true, true, true),
            (&g, "/sources", true, true, false),
            (&p, "/runs", true, false, true),
            (&p, "/digests/compile", true, false, true),
            (&p, "/digests/abc/items/4", true, false, true),
            (&p, "/digests/abc/submit", true, false, true),
            (&p, "/digests/abc/decision", false, true, true),
            (&p, "/digests/abc/release", true, true, true),
            (&p, "/intake/check", true, false, false),
            (&p, "/sources", true, false, false),
            (&p, "/sources/import", false, false, false),
            (&d, "/sources/rbi", false, false, false),
            (&p, "/recipients", true, false, false),
            (&g, "/audit", false, true, false),
            (&g, "/users", false, false, false),
            (&p, "/users", false, false, false),
            (&p, "/users/1", false, false, false),
            (&p, "/users/1/password", false, false, false),
            (&p, "/settings/security", false, false, false),
            (&p, "/mail/test", false, false, false),
            (&g, "/notices", true, true, true),
            (&g, "/notices/4/transcript", true, true, true),
            (&p, "/notices/4/transcript", true, false, false),
            (&p, "/notices/4/category", true, false, false),
            (&g, "/categories", true, true, true),
            (&p, "/categories", true, false, false),
            (&p, "/categories/rename", true, false, false),
            (&p, "/categories/order", true, false, false),
            (&p, "/categories/remove", false, false, false),
            (&p, "/sources/channels", true, false, false),
            (&g, "/something/new", false, false, false),
        ];
        for (m, path, w, r, a) in table {
            assert_eq!(allowed(Worker, m, path), *w, "worker {m} {path}");
            assert_eq!(allowed(Reviewer, m, path), *r, "reviewer {m} {path}");
            assert_eq!(allowed(Automation, m, path), *a, "automation {m} {path}");
            assert!(allowed(Admin, m, path));
        }
    }

    #[test]
    fn password_rules() {
        assert!(check_password_rules("short", "asha").is_err());
        assert!(check_password_rules("password1234", "asha").is_err());
        assert!(check_password_rules("aaaaaaaaaaaaaaaa", "asha").is_err());
        assert!(check_password_rules("asha-likes-mango", "asha").is_err());
        assert!(check_password_rules("mango ledger river kite", "asha").is_ok());
    }

    #[test]
    fn hashes_are_salted_and_checked() {
        let a = hash_password("mango ledger river kite").unwrap();
        let b = hash_password("mango ledger river kite").unwrap();
        assert_ne!(a, b);
        assert!(a.starts_with("$argon2id$"));
        assert!(verify_password(&a, "mango ledger river kite"));
        assert!(!verify_password(&a, "mango ledger river kit"));
        assert!(!verify_password("not a hash", "x"));
    }

    #[test]
    fn throttle_locks_after_five() {
        let t = Throttle::default();
        for _ in 0..4 {
            assert!(!t.fail("asha"));
        }
        assert!(t.locked_for("asha").is_none());
        assert!(t.fail("asha"));
        assert!(t.locked_for("asha").is_some());
        assert!(t.locked_for("ravi").is_none());
        t.clear("asha");
        assert!(t.locked_for("asha").is_none());
    }
}
