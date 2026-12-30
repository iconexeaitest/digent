//! Source registry: seeded once from `sources.toml`, then edited in the app.

use crate::db::{audit, now_utc, Db};
use anyhow::{bail, Context, Result};
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceInput {
    pub id: String,
    pub name: String,
    pub category: String,
    pub url: String,
    /// The page a person opens, when `url` is a feed or a data address.
    #[serde(default)]
    pub page_url: String,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub item_selector: String,
    #[serde(default)]
    pub link_selector: String,
    #[serde(default)]
    pub include_pattern: String,
    #[serde(default)]
    pub exclude_pattern: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub notes: String,
    /// JSON sources: where the list is and how to read each row.
    #[serde(default)]
    pub json: JsonMap,
}

/// Field mapping for `kind = "json"`. Templates use `{field}` or `{a.b}`;
/// `{a|b}` takes the first non-empty field.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct JsonMap {
    /// Dot path to the array of rows; empty when the response itself is the array.
    pub items: String,
    pub title: String,
    /// Field holding the date (any common Indian or ISO format).
    pub date: String,
    pub reference: String,
    pub url: String,
    /// Conditions joined by ';', each `path=value` or `path!=value`.
    pub filter: String,
    /// Gazette sources: the ministry's exact name on egazette.gov.in.
    pub ministry: String,
    /// Gazette sources: keep only this department or office (part of the name).
    pub office: String,
}

fn default_kind() -> String {
    "html".into()
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
pub struct Source {
    #[serde(flatten)]
    pub input: SourceInput,
    /// Where the source's name links to: always a page made for people.
    pub open_url: String,
    pub baseline_done: bool,
    pub last_run_at: Option<String>,
    pub last_status: Option<String>,
    pub last_error: Option<String>,
    pub last_found: Option<i64>,
    pub last_new: Option<i64>,
}

#[derive(Deserialize, Serialize)]
pub struct SourcesFile {
    #[serde(default)]
    pub sources: Vec<SourceInput>,
}

/// The office's sources as a sources.toml file, for backup or sharing.
pub fn export_toml(db: &Db) -> Result<String> {
    let sources: Vec<SourceInput> = list(db)?.into_iter().map(|s| s.input).collect();
    let body = toml::to_string(&SourcesFile { sources })?;
    Ok(format!(
        "# Digent sources exported {}. Import on the Sources tab, or use as sources.toml.\n\n{body}",
        now_utc()
    ))
}

/// Adds or updates every source in a sources.toml text. All are checked before any is saved.
pub fn import_toml(db: &Db, text: &str, actor: &str) -> Result<Vec<String>> {
    let file: SourcesFile = toml::from_str(text).context("not a valid sources file")?;
    anyhow::ensure!(!file.sources.is_empty(), "the file has no [[sources]] entries");
    anyhow::ensure!(file.sources.len() <= 200, "at most 200 sources per import");
    for s in &file.sources {
        s.validate().with_context(|| format!("source '{}'", s.id))?;
        anyhow::ensure!(s.kind != "manual", "source '{}': kind manual cannot be imported", s.id);
    }
    for s in &file.sources {
        upsert(db, s, actor)?;
    }
    Ok(file.sources.iter().map(|s| s.name.clone()).collect())
}

impl SourceInput {
    /// The page to open in a browser. A feed or data address shows raw text there,
    /// so without a page of its own the link goes to the site's front page.
    pub fn open_url(&self) -> String {
        if !self.page_url.trim().is_empty() {
            return self.page_url.trim().into();
        }
        match url::Url::parse(self.url.trim()) {
            Ok(u) if matches!(self.kind.as_str(), "json" | "rss") => format!("{}/", u.origin().ascii_serialization()),
            _ => self.url.clone(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.id.trim().is_empty() || !self.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            bail!("source id must be letters, digits, '-' or '_'");
        }
        if self.name.trim().is_empty() || self.category.trim().is_empty() {
            bail!("source name and category are required");
        }
        let u = url::Url::parse(self.url.trim()).context("source url is not a valid URL")?;
        if !matches!(u.scheme(), "http" | "https") {
            bail!("source url must be http or https");
        }
        if !matches!(self.kind.as_str(), "rss" | "html" | "json" | "egazette" | "youtube" | "assisted") {
            bail!("source kind must be 'rss', 'html', 'json', 'egazette', 'youtube' or 'assisted'");
        }
        if !self.page_url.trim().is_empty() && !url::Url::parse(self.page_url.trim()).is_ok_and(|u| matches!(u.scheme(), "http" | "https")) {
            bail!("the page to open must be a web address");
        }
        if self.kind == "youtube" && crate::youtube::channel_id(&self.url).is_none() {
            bail!("a YouTube source needs the channel's address, like https://www.youtube.com/channel/UC…");
        }
        if self.kind == "egazette" && self.json.ministry.trim().is_empty() {
            bail!("a Gazette source needs the ministry's name");
        }
        if self.kind == "json" && self.json.title.trim().is_empty() {
            bail!("a JSON source needs a title template, e.g. {{title}}");
        }
        for sel in [&self.item_selector, &self.link_selector] {
            if !sel.trim().is_empty() {
                scraper::Selector::parse(sel).map_err(|e| anyhow::anyhow!("invalid CSS selector '{sel}': {e}"))?;
            }
        }
        for pat in [&self.include_pattern, &self.exclude_pattern] {
            if !pat.trim().is_empty() {
                regex::Regex::new(pat).with_context(|| format!("invalid regex '{pat}'"))?;
            }
        }
        Ok(())
    }
}

fn from_row(r: &Row) -> rusqlite::Result<Source> {
    let input = SourceInput {
        id: r.get("id")?,
        name: r.get("name")?,
        category: r.get("category")?,
        url: r.get("url")?,
        page_url: r.get("page_url")?,
        kind: r.get("kind")?,
        item_selector: r.get("item_selector")?,
        link_selector: r.get("link_selector")?,
        include_pattern: r.get("include_pattern")?,
        exclude_pattern: r.get("exclude_pattern")?,
        enabled: r.get::<_, i64>("enabled")? == 1,
        notes: r.get("notes")?,
        json: serde_json::from_str(&r.get::<_, String>("options")?).unwrap_or_default(),
    };
    Ok(Source {
        open_url: input.open_url(),
        input,
        baseline_done: r.get::<_, i64>("baseline_done")? == 1,
        last_run_at: r.get("last_run_at")?,
        last_status: r.get("last_status")?,
        last_error: r.get("last_error")?,
        last_found: r.get("last_found")?,
        last_new: r.get("last_new")?,
    })
}

pub fn seed_from_file(db: &Db, path: &Path) -> Result<usize> {
    let seeded = db.with(|c| {
        Ok(c.query_row("SELECT value FROM meta WHERE key = 'sources_seeded'", [], |r| r.get::<_, String>(0))
            .optional()?
            .is_some())
    })?;
    if seeded {
        return Ok(0);
    }
    if !path.exists() {
        tracing::warn!("{} not found; starting with no sources", path.display());
        return Ok(0);
    }
    let raw = std::fs::read_to_string(path)?;
    let file: SourcesFile = toml::from_str(&raw).with_context(|| format!("parsing {}", path.display()))?;
    let mut n = 0;
    for s in &file.sources {
        s.validate().with_context(|| format!("source '{}'", s.id))?;
        upsert(db, s, "seed")?;
        n += 1;
    }
    db.with(|c| {
        c.execute("INSERT OR REPLACE INTO meta (key, value) VALUES ('sources_seeded', ?1)", [now_utc()])?;
        Ok(())
    })?;
    Ok(n)
}

/// Source ids that shipped with 0.2.0, before default ids were tracked.
const IDS_V020: &[&str] = &[
    "rbi-notifications", "rbi-press", "sebi", "it-efiling-news", "it-notifications", "it-circulars",
    "gst-portal-news", "cbic-gst-central-tax", "mca-notifications", "icai-announcements",
];

/// Adds default sources introduced by a newer Digent version, once each. A default
/// the office has already seen (and perhaps deleted) is never added back.
/// Returns the names added.
/// `fresh_install`: the sources file was seeded in this start, so nothing is added.
pub fn add_new_defaults(db: &Db, defaults_toml: &str, fresh_install: bool) -> Result<Vec<String>> {
    let file: SourcesFile = toml::from_str(defaults_toml).context("parsing built-in sources")?;
    let (known_meta, seeded, in_db): (Option<String>, bool, Vec<String>) = db.with(|c| {
        let k = c.query_row("SELECT value FROM meta WHERE key = 'sources_known_ids'", [], |r| r.get(0)).optional()?;
        let seeded = c.query_row("SELECT 1 FROM meta WHERE key = 'sources_seeded'", [], |_| Ok(())).optional()?.is_some();
        let mut st = c.prepare("SELECT id FROM sources")?;
        let ids = st.query_map([], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
        Ok((k, seeded, ids))
    })?;
    let mut known: std::collections::BTreeSet<String> = match &known_meta {
        Some(j) => serde_json::from_str(j).unwrap_or_default(),
        // Upgrade from 0.2.0: its defaults count as seen.
        None if seeded => IDS_V020.iter().map(|s| s.to_string()).collect(),
        None => Default::default(),
    };
    known.extend(in_db.iter().cloned());
    let mut added = Vec::new();
    for s in &file.sources {
        if fresh_install || known.contains(&s.id) {
            continue;
        }
        s.validate().with_context(|| format!("built-in source '{}'", s.id))?;
        upsert(db, s, "upgrade")?;
        added.push(s.name.clone());
        known.insert(s.id.clone());
    }
    for s in &file.sources {
        known.insert(s.id.clone());
    }
    let j = serde_json::to_string(&known)?;
    db.with(|c| {
        c.execute("INSERT OR REPLACE INTO meta (key, value) VALUES ('sources_known_ids', ?1)", [j])?;
        Ok(())
    })?;
    Ok(added)
}

/// 0.3.0 tried to read the MCA portal, which refuses automated readers. In
/// version 2 that entry becomes a hand check; the Gazette covers notifications.
/// Runs once, and leaves an entry the office has changed alone.
pub fn upgrade_v2(db: &Db) -> Result<()> {
    db.with(|c| {
        if crate::db::meta_get(c, "sources_v2").is_some() {
            return Ok(());
        }
        let n = c.execute(
            "UPDATE sources SET kind = 'assisted', name = 'MCA: General Circulars', baseline_done = 1,
                 url = 'https://www.mca.gov.in/content/mca/global/en/acts-rules/ebooks/circulars.html',
                 last_status = NULL, last_error = NULL, last_run_at = NULL,
                 notes = 'MCA refuses automated readers (HTTP 403), and circulars are not published in the Gazette. Open the page in your browser once a week and record what you find.'
             WHERE id = 'mca-notifications' AND kind = 'html' AND url LIKE 'https://www.mca.gov.in/%'",
            [],
        )?;
        if n > 0 {
            audit(c, "upgrade", "source.updated", None, "mca-notifications is now a hand check")?;
        }
        // The certificate is built in since 0.4, so the old advice only confuses.
        c.execute(
            "UPDATE sources SET notes = replace(notes, ' On Linux and Docker, CBIC serves an incomplete certificate chain: set [fetch] extra_ca_file (see README). Windows fetches the missing certificate itself.', '')",
            [],
        )?;
        crate::db::meta_set(c, "sources_v2", &now_utc())
    })
}

/// 2.1: links open the portal's page instead of the raw data, and the Income Tax
/// Department's pages, which refuse automated readers, become hand checks. Runs
/// once, and leaves entries the office has changed alone.
pub fn upgrade_v21(db: &Db, defaults_toml: &str) -> Result<()> {
    let file: SourcesFile = toml::from_str(defaults_toml).context("parsing built-in sources")?;
    db.tx(|c| {
        if crate::db::meta_get(c, "sources_v21").is_some() {
            return Ok(());
        }
        for d in file.sources.iter().filter(|d| !d.page_url.is_empty()) {
            c.execute("UPDATE sources SET page_url = ?1 WHERE url = ?2 AND page_url = ''", params![d.page_url, d.url])?;
        }
        for d in file.sources.iter().filter(|d| matches!(d.id.as_str(), "it-notifications" | "it-circulars")) {
            let n = c.execute(
                "UPDATE sources SET kind = 'assisted', name = ?1, url = ?2, notes = ?3, enabled = 1, baseline_done = 1,
                     last_status = NULL, last_error = NULL, last_run_at = NULL
                 WHERE id = ?4 AND kind = 'html' AND url LIKE 'https://www.incometaxindia.gov.in/Pages/communications/%'",
                params![d.name, d.url, d.notes, d.id],
            )?;
            if n > 0 {
                audit(c, "upgrade", "source.updated", None, &format!("{} is now a hand check", d.id))?;
            }
        }
        crate::db::meta_set(c, "sources_v21", &now_utc())
    })
}

pub fn list(db: &Db) -> Result<Vec<Source>> {
    db.with(|c| {
        let mut st = c.prepare("SELECT * FROM sources WHERE kind != 'manual' ORDER BY category, name")?;
        let rows = st.query_map([], from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
}

pub fn get(db: &Db, id: &str) -> Result<Option<Source>> {
    db.with(|c| Ok(c.query_row("SELECT * FROM sources WHERE id = ?1", [id], from_row).optional()?))
}

pub fn upsert(db: &Db, s: &SourceInput, actor: &str) -> Result<()> {
    s.validate()?;
    db.tx(|c| {
        let category = crate::categories::ensure(c, &s.category)?;
        let existing: Option<String> =
            c.query_row("SELECT url FROM sources WHERE id = ?1", [&s.id], |r| r.get(0)).optional()?;
        c.execute(
            "INSERT INTO sources (id, name, category, url, kind, item_selector, link_selector,
                 include_pattern, exclude_pattern, enabled, notes, created_at, options, page_url)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, category = excluded.category,
                 url = excluded.url, kind = excluded.kind, item_selector = excluded.item_selector,
                 link_selector = excluded.link_selector, include_pattern = excluded.include_pattern,
                 exclude_pattern = excluded.exclude_pattern, enabled = excluded.enabled, notes = excluded.notes,
                 options = excluded.options, page_url = excluded.page_url",
            params![
                s.id.trim(),
                s.name.trim(),
                category,
                s.url.trim(),
                s.kind,
                s.item_selector.trim(),
                s.link_selector.trim(),
                s.include_pattern.trim(),
                s.exclude_pattern.trim(),
                s.enabled as i64,
                s.notes.trim(),
                now_utc(),
                serde_json::to_string(&s.json)?,
                s.page_url.trim()
            ],
        )?;
        // A new URL means a new page: take a fresh baseline so old entries are not reported as new.
        if existing.as_deref().is_some_and(|u| u != s.url.trim()) {
            c.execute("UPDATE sources SET baseline_done = 0 WHERE id = ?1", [&s.id])?;
        }
        if actor != "seed" {
            audit(c, actor, if existing.is_some() { "source.updated" } else { "source.added" }, None, &s.id)?;
        }
        Ok(())
    })
}

pub fn delete(db: &Db, id: &str, actor: &str) -> Result<()> {
    db.with(|c| {
        let n = c.execute("DELETE FROM sources WHERE id = ?1", [id])?;
        if n == 0 {
            bail!("source '{id}' not found");
        }
        audit(c, actor, "source.deleted", None, id)?;
        Ok(())
    })
}

#[cfg(test)]
mod upgrade_tests {
    use super::*;

    const V3: &str = r#"
[[sources]]
id = "rbi-notifications"
name = "RBI"
category = "RBI / FEMA"
kind = "rss"
url = "https://www.rbi.org.in/notifications_rss.xml"

[[sources]]
id = "gstn-news"
name = "GSTN"
category = "GST"
kind = "json"
url = "https://www.gst.gov.in/fomessage/newsupdates"
[sources.json]
items = "data"
title = "{title}"
"#;

    #[test]
    fn upgrade_adds_new_defaults_once_and_respects_deletion() {
        let db = Db::open_in_memory().unwrap();
        // Simulate a 0.2.0 install: seeded, with rbi-notifications deleted by the office.
        db.with(|c| {
            c.execute("INSERT INTO meta (key, value) VALUES ('sources_seeded', 'x')", [])?;
            Ok(())
        })
        .unwrap();
        let added = add_new_defaults(&db, V3, false).unwrap();
        assert_eq!(added, vec!["GSTN"]);
        assert!(get(&db, "rbi-notifications").unwrap().is_none());
        delete(&db, "gstn-news", "t").unwrap();
        assert!(add_new_defaults(&db, V3, false).unwrap().is_empty(), "deleted default is not added back");
    }

    #[test]
    fn fresh_install_adds_nothing_extra() {
        let db = Db::open_in_memory().unwrap();
        assert!(add_new_defaults(&db, V3, true).unwrap().is_empty());
        assert!(list(&db).unwrap().is_empty());
    }

    #[test]
    fn upgrade_to_2_1_opens_pages_and_makes_income_tax_a_hand_check() {
        let db = Db::open_in_memory().unwrap();
        let shipped = include_str!("../sources.toml");
        db.with(|c| {
            for (id, kind, url) in [
                ("it-circulars", "html", "https://www.incometaxindia.gov.in/Pages/communications/circulars.aspx"),
                ("it-notifications", "html", "https://office.example.in/own-copy"),
                ("mine", "json", "https://data.example.in/api/list"),
            ] {
                c.execute("INSERT INTO sources (id, name, category, url, kind, enabled, created_at) VALUES (?1, ?1, 'Income Tax', ?3, ?2, 0, 't')", params![id, kind, url])?;
            }
            let file: SourcesFile = toml::from_str(shipped)?;
            let cbic = file.sources.iter().find(|s| s.id.starts_with("cbic-")).unwrap();
            c.execute("INSERT INTO sources (id, name, category, url, kind, created_at) VALUES ('renamed-cbic', 'x', 'GST', ?1, 'json', 't')", [&cbic.url])?;
            Ok(())
        })
        .unwrap();
        upgrade_v21(&db, shipped).unwrap();
        let s = |id: &str| get(&db, id).unwrap().unwrap();
        assert_eq!((s("it-circulars").input.kind.as_str(), s("it-circulars").input.enabled), ("assisted", true));
        assert_eq!(s("it-circulars").open_url, "https://www.incometaxindia.gov.in/circulars");
        assert_eq!(s("it-notifications").input.kind, "html", "a source the office changed is left alone");
        assert!(s("renamed-cbic").open_url.contains("/content-page/explore-"));
        assert_eq!(s("mine").open_url, "https://data.example.in/");
        // Once only: an office that turns the check off keeps it off.
        db.with(|c| Ok(c.execute("UPDATE sources SET enabled = 0 WHERE id = 'it-circulars'", [])?)).unwrap();
        upgrade_v21(&db, shipped).unwrap();
        assert!(!s("it-circulars").input.enabled);
    }

    #[test]
    fn every_shipped_source_opens_a_page_a_person_can_read() {
        let file: SourcesFile = toml::from_str(include_str!("../sources.toml")).unwrap();
        for s in file.sources {
            s.validate().unwrap();
            assert!(!matches!(s.kind.as_str(), "json" | "rss") || !s.page_url.is_empty(), "{} opens raw data", s.id);
        }
    }
}
