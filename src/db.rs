//! SQLite storage. The HITL rules are enforced here as well as in code:
//! triggers refuse to change a digest's content after it leaves Draft, refuse
//! `Approved` unless the digest was `PendingReview`, refuse `Sent` unless it was
//! `Approved`, and make the audit log append-only.

use anyhow::{Context, Result};
use rusqlite::Connection;
use std::path::Path;
use std::sync::{Arc, Mutex};

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS sources (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    category        TEXT NOT NULL,
    url             TEXT NOT NULL,
    kind            TEXT NOT NULL,
    item_selector   TEXT NOT NULL DEFAULT '',
    link_selector   TEXT NOT NULL DEFAULT '',
    include_pattern TEXT NOT NULL DEFAULT '',
    exclude_pattern TEXT NOT NULL DEFAULT '',
    enabled         INTEGER NOT NULL DEFAULT 1,
    notes           TEXT NOT NULL DEFAULT '',
    options         TEXT NOT NULL DEFAULT '{}',
    baseline_done   INTEGER NOT NULL DEFAULT 0,
    last_run_at     TEXT,
    last_status     TEXT,
    last_error      TEXT,
    last_found      INTEGER,
    last_new        INTEGER,
    created_at      TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS items (
    id               INTEGER PRIMARY KEY,
    source_id        TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    item_key         TEXT NOT NULL,
    url              TEXT NOT NULL,
    title            TEXT NOT NULL,
    published        TEXT,
    reference        TEXT,
    first_seen_at    TEXT NOT NULL,
    baseline         INTEGER NOT NULL DEFAULT 0,
    snapshot_sha256  TEXT NOT NULL,
    claimed_by       TEXT,  -- digest id that approved this item; it will not be offered again
    UNIQUE (source_id, item_key)
);
CREATE INDEX IF NOT EXISTS idx_items_seen ON items(first_seen_at);

CREATE TABLE IF NOT EXISTS runs (
    id             TEXT PRIMARY KEY,
    trigger        TEXT NOT NULL,
    started_at     TEXT NOT NULL,
    finished_at    TEXT,
    status         TEXT NOT NULL,
    sources_ok     INTEGER NOT NULL DEFAULT 0,
    sources_failed INTEGER NOT NULL DEFAULT 0,
    new_items      INTEGER NOT NULL DEFAULT 0,
    digest_id      TEXT,
    error          TEXT
);

CREATE TABLE IF NOT EXISTS fetch_log (
    id              INTEGER PRIMARY KEY,
    run_id          TEXT NOT NULL,
    source_id       TEXT NOT NULL,
    at              TEXT NOT NULL,
    status          TEXT NOT NULL,
    http_status     INTEGER,
    found           INTEGER NOT NULL DEFAULT 0,
    new_items       INTEGER NOT NULL DEFAULT 0,
    error           TEXT,
    snapshot_sha256 TEXT,
    duration_ms     INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS digests (
    id             TEXT PRIMARY KEY,
    revision       INTEGER NOT NULL DEFAULT 1,
    parent_id      TEXT,
    run_id         TEXT,
    period_start   TEXT NOT NULL,
    period_end     TEXT NOT NULL,
    status         TEXT NOT NULL CHECK (status IN
                     ('Draft','PendingReview','Approved','Rejected','Sent','Superseded')),
    payload_json   TEXT NOT NULL,
    digest_sha256  TEXT NOT NULL,
    subject        TEXT NOT NULL,
    created_at     TEXT NOT NULL,
    submitted_at   TEXT,
    decided_at     TEXT,
    decided_by     TEXT,
    decision_note  TEXT,
    sent_at        TEXT
);

CREATE TABLE IF NOT EXISTS review_tokens (
    id             TEXT PRIMARY KEY,
    digest_id      TEXT NOT NULL REFERENCES digests(id),
    digest_sha256  TEXT NOT NULL,
    reviewer       TEXT NOT NULL,
    token_sha256   TEXT NOT NULL UNIQUE,
    created_at     TEXT NOT NULL,
    expires_at     TEXT NOT NULL,
    used_at        TEXT,
    revoked        INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS dispatches (
    id             TEXT PRIMARY KEY,
    digest_id      TEXT NOT NULL,
    digest_sha256  TEXT NOT NULL,
    stage          TEXT NOT NULL CHECK (stage IN ('review','client','event')),
    channel        TEXT NOT NULL,
    recipients     INTEGER NOT NULL DEFAULT 0,
    status         TEXT NOT NULL CHECK (status IN ('ok','failed')),
    detail         TEXT NOT NULL DEFAULT '',
    at             TEXT NOT NULL
);
-- A digest version can reach clients through one channel only once.
CREATE UNIQUE INDEX IF NOT EXISTS uq_client_dispatch
    ON dispatches(digest_sha256, channel) WHERE stage = 'client' AND status = 'ok';

CREATE TABLE IF NOT EXISTS recipients (
    id         INTEGER PRIMARY KEY,
    email      TEXT NOT NULL,
    name       TEXT NOT NULL DEFAULT '',
    role       TEXT NOT NULL CHECK (role IN ('senior','client')),
    active     INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    UNIQUE (email, role)
);

CREATE TABLE IF NOT EXISTS audit_log (
    id        INTEGER PRIMARY KEY,
    at        TEXT NOT NULL,
    actor     TEXT NOT NULL,
    action    TEXT NOT NULL,
    digest_id TEXT,
    detail    TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- Full-text index over item titles and references, for the search assistant.
CREATE VIRTUAL TABLE IF NOT EXISTS items_fts USING fts5(
    title, reference, content='items', content_rowid='id', tokenize='porter unicode61'
);
CREATE TRIGGER IF NOT EXISTS trg_items_fts_ai AFTER INSERT ON items BEGIN
    INSERT INTO items_fts (rowid, title, reference) VALUES (new.id, new.title, coalesce(new.reference, ''));
END;
CREATE TRIGGER IF NOT EXISTS trg_items_fts_ad AFTER DELETE ON items BEGIN
    INSERT INTO items_fts (items_fts, rowid, title, reference) VALUES ('delete', old.id, old.title, coalesce(old.reference, ''));
END;

-- Questions the assistant could not answer, so an admin can add knowledge entries.
CREATE TABLE IF NOT EXISTS bot_log (
    id        INTEGER PRIMARY KEY,
    at        TEXT NOT NULL,
    actor     TEXT NOT NULL,
    question  TEXT NOT NULL,
    intent    TEXT NOT NULL,
    results   INTEGER NOT NULL DEFAULT 0
);

-- ---- HITL guards ---------------------------------------------------------
CREATE TRIGGER IF NOT EXISTS trg_digest_frozen
BEFORE UPDATE OF payload_json, digest_sha256 ON digests
WHEN OLD.status <> 'Draft'
BEGIN
    SELECT RAISE(ABORT, 'HITL: digest content is frozen once it leaves Draft');
END;

CREATE TRIGGER IF NOT EXISTS trg_digest_approve_only_from_review
BEFORE UPDATE OF status ON digests
WHEN NEW.status IN ('Approved','Rejected') AND OLD.status <> 'PendingReview'
BEGIN
    SELECT RAISE(ABORT, 'HITL: only a digest pending review can be approved or rejected');
END;

CREATE TRIGGER IF NOT EXISTS trg_digest_send_only_when_approved
BEFORE UPDATE OF status ON digests
WHEN NEW.status = 'Sent' AND OLD.status <> 'Approved'
BEGIN
    SELECT RAISE(ABORT, 'HITL: only an approved digest can be marked Sent');
END;

CREATE TRIGGER IF NOT EXISTS trg_client_dispatch_needs_approval
BEFORE INSERT ON dispatches
WHEN NEW.stage = 'client' AND NEW.status = 'ok' AND NOT EXISTS (
    SELECT 1 FROM digests d
    WHERE d.id = NEW.digest_id
      AND d.digest_sha256 = NEW.digest_sha256
      AND d.status IN ('Approved','Sent')
)
BEGIN
    SELECT RAISE(ABORT, 'HITL: client dispatch requires an approved digest with a matching hash');
END;

CREATE TRIGGER IF NOT EXISTS trg_audit_no_update
BEFORE UPDATE ON audit_log
BEGIN
    SELECT RAISE(ABORT, 'audit log is append-only');
END;

CREATE TRIGGER IF NOT EXISTS trg_audit_no_delete
BEFORE DELETE ON audit_log
BEGIN
    SELECT RAISE(ABORT, 'audit log is append-only');
END;
"#;

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        Self::init(conn)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        migrate(&conn).context("migrating database")?;
        conn.execute_batch(SCHEMA).context("applying schema")?;
        conn.execute_batch("INSERT INTO items_fts (items_fts) VALUES ('rebuild');").ok();
        Ok(Self { conn: Arc::new(Mutex::new(conn)) })
    }

    /// Runs `f` with exclusive access to the connection. Keep the closure short:
    /// no network calls inside.
    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let guard = self.conn.lock().map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
        f(&guard)
    }

    /// Runs `f` inside a transaction that commits only if `f` returns Ok.
    pub fn tx<T>(&self, f: impl FnOnce(&rusqlite::Transaction) -> Result<T>) -> Result<T> {
        let mut guard = self.conn.lock().map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
        let tx = guard.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }
}

/// Upgrades databases created by 0.2.0: the sources table gains an `options`
/// column and loses the CHECK that only allowed rss/html.
fn migrate(conn: &Connection) -> Result<()> {
    let sql: Option<String> = conn
        .query_row("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'sources'", [], |r| r.get(0))
        .ok();
    let Some(sql) = sql else { return Ok(()) };
    if sql.contains("options") {
        return Ok(());
    }
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         BEGIN;
         CREATE TABLE sources_v2 (
            id TEXT PRIMARY KEY, name TEXT NOT NULL, category TEXT NOT NULL, url TEXT NOT NULL,
            kind TEXT NOT NULL, item_selector TEXT NOT NULL DEFAULT '', link_selector TEXT NOT NULL DEFAULT '',
            include_pattern TEXT NOT NULL DEFAULT '', exclude_pattern TEXT NOT NULL DEFAULT '',
            enabled INTEGER NOT NULL DEFAULT 1, notes TEXT NOT NULL DEFAULT '', options TEXT NOT NULL DEFAULT '{}',
            baseline_done INTEGER NOT NULL DEFAULT 0, last_run_at TEXT, last_status TEXT, last_error TEXT,
            last_found INTEGER, last_new INTEGER, created_at TEXT NOT NULL);
         INSERT INTO sources_v2 (id, name, category, url, kind, item_selector, link_selector, include_pattern,
            exclude_pattern, enabled, notes, baseline_done, last_run_at, last_status, last_error, last_found, last_new, created_at)
         SELECT id, name, category, url, kind, item_selector, link_selector, include_pattern,
            exclude_pattern, enabled, notes, baseline_done, last_run_at, last_status, last_error, last_found, last_new, created_at
         FROM sources;
         DROP TABLE sources;
         ALTER TABLE sources_v2 RENAME TO sources;
         COMMIT;
         PRAGMA foreign_keys = ON;",
    )?;
    Ok(())
}

pub fn now_utc() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub fn audit(conn: &Connection, actor: &str, action: &str, digest_id: Option<&str>, detail: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO audit_log (at, actor, action, digest_id, detail) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![now_utc(), actor, action, digest_id, detail],
    )?;
    Ok(())
}

#[cfg(test)]
mod fts_probe {
    #[test]
    fn fts5_available() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE VIRTUAL TABLE t USING fts5(a); INSERT INTO t VALUES ('hello world');").unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM t WHERE t MATCH 'hello'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }
}
