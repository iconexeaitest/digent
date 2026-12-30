//! "Ask Digent": a search and help box. No language model, nothing leaves the machine.
//!
//! A question is read in three ways, in this order:
//! 1. status   ("what is pending", "last run", "blocked portals")
//! 2. learn    (a "what is / how do / why" question that matches knowledge.toml)
//! 3. search   (everything else): words go to SQLite FTS5 over every item ever
//!    read, and recognised phrases become filters: a regulator ("gst", "rbi"),
//!    a period ("last week", "since 1 dec 2026", "in november") or a
//!    reference number ("12/2026").
//!
//! Every question is logged; ones with no answer are listed for an admin, who can
//! add a knowledge entry in <data dir>/knowledge.toml.

use crate::app::{AppRef, AppResult};
use crate::db::now_utc;
use chrono::{Datelike, Duration, NaiveDate};
use regex::Regex;
use rusqlite::params_from_iter;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

const BUILTIN_KNOWLEDGE: &str = include_str!("../knowledge.toml");

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Entry {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    pub answer: String,
}

#[derive(Deserialize)]
struct KnowledgeFile {
    #[serde(default)]
    entry: Vec<Entry>,
}

#[derive(Debug, Serialize)]
pub struct Hit {
    pub item_id: i64,
    pub title: String,
    pub url: String,
    pub reference: Option<String>,
    pub published: Option<String>,
    pub first_seen: String,
    pub category: String,
    pub source_name: String,
    /// "history" | "new" | "approved"
    pub state: String,
    pub digest_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Answer {
    pub question: String,
    pub intent: String,
    /// What Digent understood, shown as small labels ("GST", "since 2026-12-01").
    pub understood: Vec<String>,
    pub text: String,
    pub explanation: Option<Entry>,
    pub results: Vec<Hit>,
    pub status: Option<serde_json::Value>,
}

pub fn knowledge(app: &AppRef) -> Vec<Entry> {
    let mut entries: Vec<Entry> = toml::from_str::<KnowledgeFile>(BUILTIN_KNOWLEDGE).map(|k| k.entry).unwrap_or_default();
    let local = app.data_dir.join("knowledge.toml");
    if let Ok(text) = std::fs::read_to_string(&local) {
        match toml::from_str::<KnowledgeFile>(&text) {
            Ok(k) => {
                for e in k.entry {
                    entries.retain(|x| x.id != e.id);
                    entries.push(e);
                }
            }
            Err(err) => tracing::warn!("{} ignored: {err}", local.display()),
        }
    }
    entries
}

fn norm(s: &str) -> String {
    s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Best knowledge entry for a question, with its score (sum of matched keyword lengths).
fn best_entry(entries: &[Entry], q: &str) -> Option<(usize, Entry)> {
    let q = format!(" {} ", norm(q));
    entries
        .iter()
        .filter_map(|e| {
            let score: usize = e
                .keywords
                .iter()
                .map(|k| norm(k))
                .filter(|k| !k.is_empty() && contains_phrase(&q, k))
                .map(|k| k.len())
                .sum();
            (score > 0).then(|| (score, e.clone()))
        })
        .max_by_key(|(s, _)| *s)
}

/// Phrase match on word boundaries for alphanumeric phrase edges.
fn contains_phrase(hay: &str, phrase: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = hay[start..].find(phrase) {
        let i = start + pos;
        let before = hay[..i].chars().last();
        let after = hay[i + phrase.len()..].chars().next();
        let first = phrase.chars().next().unwrap_or(' ');
        let last = phrase.chars().last().unwrap_or(' ');
        let ok_b = !first.is_alphanumeric() || before.is_none_or(|c| !c.is_alphanumeric());
        let ok_a = !last.is_alphanumeric() || after.is_none_or(|c| !c.is_alphanumeric());
        if ok_b && ok_a {
            return true;
        }
        start = i + phrase.len().max(1);
    }
    false
}

static LEARN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(what\s+is|what's|whats|what\s+are|what\s+does|explain|meaning|define|difference|how\s+do|how\s+to|how\s+can|how\s+does|why|when\s+does|help|can\s+i)\b")
        .expect("learn")
});
static STATUS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(status|pending|what'?s\s+pending|what\s+is\s+pending|awaiting|waiting|last\s+run|coverage|health|which\s+portals|blocked\s+portals|portal\s+status)\b")
        .expect("status")
});

static CATEGORIES: &[(&str, &str)] = &[
    ("income tax", "Income Tax"),
    ("income-tax", "Income Tax"),
    ("cbdt", "Income Tax"),
    ("gst", "GST"),
    ("cgst", "GST"),
    ("igst", "GST"),
    ("gstn", "GST"),
    ("customs", "Customs"),
    ("rbi", "RBI / FEMA"),
    ("fema", "RBI / FEMA"),
    ("sebi", "SEBI"),
    ("mca", "Corporate Laws"),
    ("companies act", "Corporate Laws"),
    ("corporate law", "Corporate Laws"),
    ("icai", "ICAI"),
];

static STOP: &[&str] = &[
    "a", "an", "the", "of", "on", "in", "for", "to", "and", "or", "is", "are", "was", "any", "all", "about", "me", "show", "find",
    "list", "give", "get", "search", "with", "from", "by", "what", "which", "there", "new", "latest", "recent", "updates", "update",
    "items", "item", "did", "do", "we", "have", "has", "were", "this", "that", "these", "those", "since", "after", "before", "week",
    "weeks", "month", "months", "days", "day", "today", "yesterday", "last", "past", "issued", "released", "published", "please",
    "regarding", "related", "relating", "under", "i", "my", "our", "it", "be", "out", "come", "came", "how", "can", "does", "why",
    "when", "where", "who", "should", "will",
];

/// Document-type words. They match the title, the reference or the source's name
/// ("SEBI Circulars"), because many listings do not repeat the type in each title.
static DOC_TYPES: &[(&str, &str)] = &[
    ("notification", "notification"),
    ("notifications", "notification"),
    ("circular", "circular"),
    ("circulars", "circular"),
    ("instruction", "instruction"),
    ("instructions", "instruction"),
    ("advisory", "advis"),
    ("advisories", "advis"),
    ("press", "press"),
    ("order", "order"),
    ("orders", "order"),
    ("direction", "direction"),
    ("directions", "direction"),
];

static REF_NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(\d{1,4}/\d{4}(?:-[a-z() ]+)?)").expect("ref"));
static LAST_N_DAYS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:last|past)\s+(\d{1,3})\s+days?\b").expect("ndays"));
static SINCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(since|after|from)\s+([0-9a-z ,/.-]{6,20})").expect("since"));
static MONTH_IN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:in|during)\s+(jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sep(?:t(?:ember)?)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)(?:\s+(\d{4}))?\b")
        .expect("month")
});

#[derive(Debug, Default, PartialEq)]
struct Parsed {
    category: Option<String>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    reference: Option<String>,
    doc_type: Option<String>,
    terms: Vec<String>,
    understood: Vec<String>,
}

fn month_index(m: &str) -> Option<u32> {
    let m = m.to_lowercase();
    ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"]
        .iter()
        .position(|p| m.starts_with(p))
        .map(|i| i as u32 + 1)
}

/// `names`: the office's categories. A word for a regulator counts only while its category exists.
fn parse(q: &str, today: NaiveDate, names: &[String]) -> Parsed {
    let mut p = Parsed::default();
    let mut rest = format!(" {} ", q.to_lowercase());

    let own = names.iter().map(|n| (n.to_lowercase(), n.as_str()));
    let known = CATEGORIES.iter().filter(|(_, c)| names.iter().any(|n| n == c)).map(|(k, c)| (k.to_string(), *c));
    for (k, cat) in own.chain(known) {
        if contains_phrase(&rest, &k) {
            p.category = Some(cat.to_string());
            p.understood.push(cat.to_string());
            rest = rest.replace(&k, " ");
            break;
        }
    }

    if let Some(c) = REF_NUM.captures(&rest.clone()) {
        let r = c[1].trim().to_string();
        p.understood.push(format!("ref {r}"));
        rest = rest.replace(&c[0], " ");
        p.reference = Some(r);
    }

    let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let period: Option<(NaiveDate, NaiveDate, String)> = if let Some(c) = LAST_N_DAYS.captures(&rest) {
        let n: i64 = c[1].parse().unwrap_or(7);
        Some((today - Duration::days(n), today, format!("last {n} days")))
    } else if rest.contains("this week") {
        Some((monday, today, "this week".into()))
    } else if rest.contains("last week") || rest.contains("previous week") {
        Some((monday - Duration::days(7), monday - Duration::days(1), "last week".into()))
    } else if rest.contains("this month") {
        Some((today.with_day(1).unwrap_or(today), today, "this month".into()))
    } else if rest.contains("last month") || rest.contains("previous month") {
        let first = today.with_day(1).unwrap_or(today);
        let prev_end = first - Duration::days(1);
        Some((prev_end.with_day(1).unwrap_or(prev_end), prev_end, "last month".into()))
    } else if rest.contains("today") {
        Some((today, today, "today".into()))
    } else if rest.contains("yesterday") {
        Some((today - Duration::days(1), today - Duration::days(1), "yesterday".into()))
    } else if let Some(c) = MONTH_IN.captures(&rest) {
        let m = month_index(&c[1]).unwrap_or(1);
        let mut y = c.get(2).and_then(|y| y.as_str().parse().ok()).unwrap_or(today.year());
        if c.get(2).is_none() && m > today.month() {
            y -= 1;
        }
        let start = NaiveDate::from_ymd_opt(y, m, 1);
        let end = start.and_then(|_| if m == 12 { NaiveDate::from_ymd_opt(y + 1, 1, 1) } else { NaiveDate::from_ymd_opt(y, m + 1, 1) });
        match (start, end) {
            (Some(s), Some(e)) => Some((s, e - Duration::days(1), s.format("%B %Y").to_string())),
            _ => None,
        }
    } else if let Some(c) = SINCE.captures(&rest) {
        crate::extract::find_date(&c[2]).map(|d| (d, today, format!("since {d}")))
    } else {
        None
    };
    if let Some((f, t, label)) = period {
        p.from = Some(f);
        p.to = Some(t);
        p.understood.push(label);
        // Drop the date words so they do not become search terms.
        for c in [&*LAST_N_DAYS, &*MONTH_IN, &*SINCE] {
            rest = c.replace_all(&rest, " ").into_owned();
        }
    }

    for tok in rest.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()) {
        if tok.len() < 2 && !tok.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if STOP.contains(&tok) || p.terms.iter().any(|t| t == tok) {
            continue;
        }
        if p.doc_type.is_none() {
            if let Some((_, stem)) = DOC_TYPES.iter().find(|(w, _)| *w == tok) {
                p.doc_type = Some((*stem).to_string());
                p.understood.push(tok.to_string());
                continue;
            }
        }
        p.terms.push(tok.to_string());
    }
    if !p.terms.is_empty() {
        p.understood.push(format!("words: {}", p.terms.join(" ")));
    }
    p
}

pub(crate) fn fts_query(terms: &[String], any: bool) -> String {
    terms.iter().map(|t| format!("\"{t}\"*")).collect::<Vec<_>>().join(if any { " OR " } else { " " })
}

fn search(app: &AppRef, p: &Parsed, any: bool) -> AppResult<Vec<Hit>> {
    let mut sql = String::from(
        "SELECT i.id, i.title, i.url, i.reference, i.published, i.first_seen_at, coalesce(i.category, s.category), s.name, i.baseline, i.claimed_by
         FROM items i JOIN sources s ON s.id = i.source_id",
    );
    let mut wh: Vec<String> = Vec::new();
    let mut args: Vec<String> = Vec::new();
    if !p.terms.is_empty() {
        sql.push_str(" JOIN items_fts f ON f.rowid = i.id");
        wh.push("items_fts MATCH ?".into());
        args.push(fts_query(&p.terms, any));
    }
    if let Some(c) = &p.category {
        wh.push("coalesce(i.category, s.category) = ? COLLATE NOCASE".into());
        args.push(c.clone());
    }
    if let Some(dt) = &p.doc_type {
        wh.push("lower(i.title || ' ' || coalesce(i.reference,'') || ' ' || s.name) LIKE ?".into());
        args.push(format!("%{dt}%"));
    }
    if let Some(r) = &p.reference {
        wh.push("(lower(coalesce(i.reference,'')) LIKE ? OR lower(i.title) LIKE ?)".into());
        args.push(format!("%{r}%"));
        args.push(format!("%{r}%"));
    }
    if let Some(f) = p.from {
        wh.push("coalesce(i.published, substr(i.first_seen_at,1,10)) >= ?".into());
        args.push(f.to_string());
    }
    if let Some(t) = p.to {
        wh.push("coalesce(i.published, substr(i.first_seen_at,1,10)) <= ?".into());
        args.push(t.to_string());
    }
    if !wh.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&wh.join(" AND "));
    }
    sql.push_str(if p.terms.is_empty() {
        " ORDER BY coalesce(i.published, substr(i.first_seen_at,1,10)) DESC, i.id DESC LIMIT 20"
    } else {
        " ORDER BY bm25(items_fts), coalesce(i.published, substr(i.first_seen_at,1,10)) DESC LIMIT 20"
    });
    Ok(app.db.with(|c| {
        let mut st = c.prepare(&sql)?;
        let rows = st
            .query_map(params_from_iter(args.iter()), |r| {
                let baseline: bool = r.get(8)?;
                let claimed: Option<String> = r.get(9)?;
                Ok(Hit {
                    item_id: r.get(0)?,
                    title: r.get(1)?,
                    url: r.get(2)?,
                    reference: r.get(3)?,
                    published: r.get(4)?,
                    first_seen: r.get(5)?,
                    category: r.get(6)?,
                    source_name: r.get(7)?,
                    state: if claimed.is_some() { "approved" } else if baseline { "history" } else { "new" }.into(),
                    digest_id: claimed,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })?)
}

fn status(app: &AppRef) -> AppResult<(String, serde_json::Value)> {
    let v = app.db.with(|c| {
        let mut st = c.prepare("SELECT status, COUNT(*) FROM digests GROUP BY status")?;
        let by_status: serde_json::Map<String, serde_json::Value> = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .filter_map(Result::ok)
            .map(|(k, n)| (k, serde_json::json!(n)))
            .collect();
        let last_run: Option<(String, String)> = c
            .query_row("SELECT started_at, status FROM runs ORDER BY started_at DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .ok();
        let mut st = c.prepare(
            "SELECT name, last_status FROM sources WHERE enabled = 1 AND kind != 'manual'
               AND last_status IS NOT NULL AND last_status NOT IN ('ok', 'checked') ORDER BY name",
        )?;
        let problems: Vec<(String, String)> =
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.filter_map(Result::ok).collect();
        Ok(serde_json::json!({"digests": by_status, "last_run": last_run, "problems": problems}))
    })?;
    let mut lines = Vec::new();
    let count = |k: &str| v["digests"][k].as_i64().unwrap_or(0);
    if count("PendingReview") > 0 {
        lines.push(format!("{} digest(s) waiting for a senior's decision.", count("PendingReview")));
    }
    if count("Draft") > 0 {
        lines.push(format!("{} draft(s) not yet sent for review.", count("Draft")));
    }
    if count("Approved") > 0 {
        lines.push(format!("{} approved digest(s) not yet released to clients.", count("Approved")));
    }
    if lines.is_empty() {
        lines.push("Nothing is waiting on anyone.".into());
    }
    match v["last_run"].as_array() {
        Some(a) if a.len() == 2 => {
            let at = a[0].as_str().unwrap_or("");
            let local = chrono::DateTime::parse_from_rfc3339(at)
                .map(|t| t.with_timezone(&app.tz).format("%d-%m-%Y %H:%M").to_string())
                .unwrap_or_else(|_| at.to_string());
            lines.push(format!("Last run {local} ({}).", a[1].as_str().unwrap_or("")));
        }
        _ => lines.push("No run yet.".into()),
    }
    if let Some(p) = v["problems"].as_array().filter(|p| !p.is_empty()) {
        let names: Vec<String> = p
            .iter()
            .filter_map(|x| Some(format!("{} ({})", x[0].as_str()?, x[1].as_str()?)))
            .collect();
        lines.push(format!("Not read cleanly last time: {}.", names.join(", ")));
    }
    Ok((lines.join(" "), v))
}

pub fn ask(app: &AppRef, question: &str, actor: &str) -> AppResult<Answer> {
    let q = question.trim();
    let q: String = q.chars().take(300).collect();
    let mut a = Answer {
        question: q.clone(),
        intent: "search".into(),
        understood: vec![],
        text: String::new(),
        explanation: None,
        results: vec![],
        status: None,
    };
    if q.is_empty() {
        a.text = "Type a question, for example: GST notifications last week, what is G.S.R., or what is pending.".into();
        return Ok(a);
    }

    if STATUS.is_match(&q) {
        let (text, v) = status(app)?;
        a.intent = "status".into();
        a.text = text;
        a.status = Some(v);
        log(app, actor, &a, 1);
        return Ok(a);
    }

    let entries = knowledge(app);
    let best = best_entry(&entries, &q);
    let is_learn = LEARN.is_match(&q);
    if is_learn {
        a.intent = "learn".into();
        if let Some((_, e)) = best.clone() {
            a.text = e.title.clone();
            a.explanation = Some(e);
            log(app, actor, &a, 1);
            return Ok(a);
        }
    }

    let today = chrono::Utc::now().with_timezone(&app.tz).date_naive();
    let p = parse(&q, today, &crate::categories::names(&app.db)?);
    a.understood = p.understood.clone();
    let mut hits = search(app, &p, false)?;
    if hits.is_empty() && p.terms.len() > 1 && !is_learn {
        hits = search(app, &p, true)?;
        if !hits.is_empty() {
            a.understood.push("any of the words".into());
        }
    }
    // A strong keyword match adds the explanation beside search results ("G.S.R. 812").
    if let Some((score, e)) = best {
        if score >= 4 {
            a.explanation = Some(e);
        }
    }
    if is_learn && a.explanation.is_none() {
        a.intent = "learn-miss".into();
        a.results = hits;
        a.text = if a.results.is_empty() {
            "No note covers this yet, and no item matched.".into()
        } else {
            "No note covers this yet. Items that contain all the words:".into()
        };
        log(app, actor, &a, 0);
        return Ok(a);
    }
    a.text = match hits.len() {
        0 if a.explanation.is_some() => "No matching items; here is the explanation.".into(),
        0 => "Nothing matched. Try fewer words, a regulator (GST, RBI, SEBI), or a period such as \"last month\".".into(),
        1 => "1 item.".into(),
        20 => "The 20 most relevant items. Add a regulator or a period to narrow it.".into(),
        n => format!("{n} items."),
    };
    let found = hits.len() + usize::from(a.explanation.is_some());
    a.results = hits;
    log(app, actor, &a, found);
    Ok(a)
}

fn log(app: &AppRef, actor: &str, a: &Answer, results: usize) {
    let r = app.db.with(|c| {
        c.execute(
            "INSERT INTO bot_log (at, actor, question, intent, results) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![now_utc(), actor, a.question, a.intent, results as i64],
        )?;
        Ok(())
    });
    if let Err(e) = r {
        tracing::warn!("bot_log: {e:#}");
    }
}

#[derive(Debug, Serialize)]
pub struct LogRow {
    pub at: String,
    pub actor: String,
    pub question: String,
    pub intent: String,
    pub results: i64,
}

pub fn unanswered(app: &AppRef) -> AppResult<Vec<LogRow>> {
    Ok(app.db.with(|c| {
        let mut st = c.prepare(
            "SELECT at, actor, question, intent, results FROM bot_log
             WHERE results = 0 OR intent = 'learn-miss' ORDER BY id DESC LIMIT 50",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok(LogRow { at: r.get(0)?, actor: r.get(1)?, question: r.get(2)?, intent: r.get(3)?, results: r.get(4)? })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, dd: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, dd).unwrap()
    }

    #[test]
    fn builtin_knowledge_parses() {
        let k: KnowledgeFile = toml::from_str(BUILTIN_KNOWLEDGE).unwrap();
        assert!(k.entry.len() >= 10);
        let ids: std::collections::HashSet<_> = k.entry.iter().map(|e| &e.id).collect();
        assert_eq!(ids.len(), k.entry.len(), "duplicate ids");
    }

    #[test]
    fn parses_regulator_period_and_words() {
        let today = d(2026, 12, 19); // Saturday
        let names: Vec<String> = ["GST", "Income Tax", "RBI / FEMA", "Data Protection"].map(String::from).into();
        let p = parse("GST notifications on e-invoice last week", today, &names);
        assert_eq!(p.category.as_deref(), Some("GST"));
        assert_eq!((p.from, p.to), (Some(d(2026, 12, 7)), Some(d(2026, 12, 13))));
        assert_eq!(p.doc_type.as_deref(), Some("notification"));
        assert_eq!(p.terms, vec!["invoice"]);

        let p = parse("income tax circulars in november", today, &names);
        assert_eq!(p.category.as_deref(), Some("Income Tax"));
        assert_eq!((p.from, p.to), (Some(d(2026, 11, 1)), Some(d(2026, 11, 30))));

        let p = parse("data protection rules this month", today, &names);
        assert_eq!((p.category.as_deref(), p.terms.as_slice()), (Some("Data Protection"), ["rules".to_string()].as_slice()));
        assert_eq!(parse("sebi circulars", today, &names).category, None, "that category was removed");

        let p = parse("notification 21/2026-central tax", today, &names);
        assert_eq!(p.reference.as_deref(), Some("21/2026-central tax"));

        let p = parse("rbi since 1 dec 2026", today, &names);
        assert_eq!(p.from, Some(d(2026, 12, 1)));
        assert!(p.terms.is_empty());
    }

    #[test]
    fn knowledge_matching_prefers_longer_phrases() {
        let k: KnowledgeFile = toml::from_str(BUILTIN_KNOWLEDGE).unwrap();
        let (_, e) = best_entry(&k.entry, "what is the difference between notification and circular").unwrap();
        assert_eq!(e.id, "notification-vs-circular");
        let (_, e) = best_entry(&k.entry, "what does G.S.R. 812(E) mean").unwrap();
        assert_eq!(e.id, "gsr-so");
        assert!(best_entry(&k.entry, "tea break").is_none());
        assert!(LEARN.is_match("Why is MCA blocked?"));
        assert!(STATUS.is_match("what's pending"));
    }
}
