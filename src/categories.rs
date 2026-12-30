//! The office's own list of categories: the sections of the email, the filters
//! on every list, and the rows of the dashboard map. A source belongs to one;
//! a single notice can be moved to another.

use crate::app::{AppError, AppRef, AppResult};
use crate::db::{audit, meta_get, meta_set, now_utc, Db};
use crate::extract::collapse;
use crate::hitl;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

/// Offered on a new or upgraded install beside the regulators' sections.
const WIDER: &[&str] = &["Economics", "Geopolitics", "Data Protection"];
const MOST: i64 = 60;

/// SQL for a notice's category: its own if someone moved it, else its source's.
pub const OF_ITEM: &str = "coalesce(i.category, s.category)";

#[derive(Debug, Serialize)]
pub struct Category {
    pub name: String,
    pub sources: i64,
    pub notices: i64,
}

/// First start of this version: the order in digent.toml, whatever the office
/// already uses, then the wider topics.
pub fn seed(db: &Db, order: &[String]) -> Result<()> {
    db.tx(|c| {
        if meta_get(c, "categories_seeded").is_some() {
            return Ok(());
        }
        let used: Vec<String> = c
            .prepare("SELECT DISTINCT category FROM sources ORDER BY category")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for n in order.iter().map(String::as_str).chain(used.iter().map(String::as_str)).chain(WIDER.iter().copied()) {
            ensure(c, n)?;
        }
        meta_set(c, "categories_seeded", &now_utc())
    })
}

/// The category as the list spells it; added at the end when it is new.
pub fn ensure(c: &Connection, name: &str) -> Result<String> {
    let name = collapse(name.trim());
    if let Some(n) = find(c, &name)? {
        return Ok(n);
    }
    c.execute("INSERT INTO categories (name, position) VALUES (?1, (SELECT coalesce(max(position), 0) + 1 FROM categories))", [&name])?;
    Ok(name)
}

fn find(c: &Connection, name: &str) -> Result<Option<String>> {
    Ok(c.query_row("SELECT name FROM categories WHERE name = ?1", [name.trim()], |r| r.get(0)).optional()?)
}

pub fn names(db: &Db) -> Result<Vec<String>> {
    db.with(|c| Ok(c.prepare("SELECT name FROM categories ORDER BY position, name")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?))
}

pub fn list(db: &Db) -> Result<Vec<Category>> {
    db.with(|c| {
        let sql = format!(
            "SELECT name, (SELECT count(*) FROM sources s WHERE s.category = c.name COLLATE NOCASE AND s.kind != 'manual'),
                 (SELECT count(*) FROM items i JOIN sources s ON s.id = i.source_id WHERE {OF_ITEM} = c.name COLLATE NOCASE)
             FROM categories c ORDER BY position, name"
        );
        let rows = c
            .prepare(&sql)?
            .query_map([], |r| Ok(Category { name: r.get(0)?, sources: r.get(1)?, notices: r.get(2)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    })
}

fn checked(name: &str) -> AppResult<String> {
    let n = collapse(name.trim());
    if !(2..=40).contains(&n.chars().count()) || n.chars().any(char::is_control) {
        return Err(AppError::BadRequest("a category name has 2 to 40 characters".into()));
    }
    Ok(n)
}

fn refuse(e: AppError) -> anyhow::Error {
    anyhow::Error::new(e)
}

pub fn add(app: &AppRef, name: &str, actor: &str) -> AppResult<String> {
    let name = checked(name)?;
    app.db
        .tx(|c| {
            if let Some(n) = find(c, &name)? {
                return Err(refuse(AppError::Conflict(format!("there is already a category called {n}"))));
            }
            if c.query_row("SELECT count(*) FROM categories", [], |r| r.get::<_, i64>(0))? >= MOST {
                return Err(refuse(AppError::BadRequest(format!("at most {MOST} categories"))));
            }
            ensure(c, &name)?;
            audit(c, actor, "category.added", None, &name)
        })
        .map_err(hitl::lift)?;
    Ok(name)
}

/// Renames it everywhere it is used, the open draft included. Digests that left
/// Draft keep the name they were approved with.
pub fn rename(app: &AppRef, from: &str, to: &str, actor: &str) -> AppResult<()> {
    let to = checked(to)?;
    let from = app
        .db
        .tx(|c| {
            let from = find(c, from)?.ok_or_else(|| refuse(AppError::NotFound(format!("there is no category called {from}"))))?;
            if let Some(n) = find(c, &to)?.filter(|n| *n != from) {
                return Err(refuse(AppError::Conflict(format!("there is already a category called {n}"))));
            }
            c.execute("UPDATE categories SET name = ?1 WHERE name = ?2", params![to, from])?;
            c.execute("UPDATE sources SET category = ?1 WHERE category = ?2 COLLATE NOCASE", params![to, from])?;
            c.execute("UPDATE items SET category = ?1 WHERE category = ?2 COLLATE NOCASE", params![to, from])?;
            audit(c, actor, "category.renamed", None, &format!("{from} is now {to}"))?;
            Ok(from)
        })
        .map_err(hitl::lift)?;
    hitl::rename_section(app, &from, &to, actor)
}

/// The order of the sections in the email. Names left out keep their place after the rest.
pub fn reorder(app: &AppRef, order: &[String], actor: &str) -> AppResult<()> {
    app.db
        .tx(|c| {
            c.execute("UPDATE categories SET position = position + 1000", [])?;
            for (i, n) in order.iter().enumerate() {
                if c.execute("UPDATE categories SET position = ?1 WHERE name = ?2", params![i as i64 + 1, n])? == 0 {
                    return Err(refuse(AppError::NotFound(format!("there is no category called {n}"))));
                }
            }
            audit(c, actor, "category.reordered", None, &order.join(", "))
        })
        .map_err(hitl::lift)
}

pub fn remove(app: &AppRef, name: &str, actor: &str) -> AppResult<()> {
    app.db
        .tx(|c| {
            let name = find(c, name)?.ok_or_else(|| refuse(AppError::NotFound(format!("there is no category called {name}"))))?;
            let sources: i64 = c.query_row("SELECT count(*) FROM sources WHERE category = ?1 COLLATE NOCASE", [&name], |r| r.get(0))?;
            let notices: i64 = c.query_row("SELECT count(*) FROM items WHERE category = ?1 COLLATE NOCASE", [&name], |r| r.get(0))?;
            if sources + notices > 0 {
                return Err(refuse(AppError::Conflict(format!(
                    "{name} is in use by {sources} source(s) and {notices} moved notice(s); give them another category first"
                ))));
            }
            c.execute("DELETE FROM categories WHERE name = ?1", [&name])?;
            audit(c, actor, "category.removed", None, &name)
        })
        .map_err(hitl::lift)
}
