//! Reader for the Gazette of India (egazette.gov.in), search by ministry.
//!
//! Rules and notifications made by a ministry take legal effect through the
//! Gazette, so this is the primary source for MCA notifications, whose own
//! portal refuses automated readers. The site is a plain ASP.NET form: open the
//! home page, open the search menu, choose "Search by Ministry", pick ministry,
//! month and year. This does the same steps with the same fields, says who it
//! is, and waits between requests.
//!
//! General Circulars are not published in the Gazette. Those stay a hand check.

use crate::extract::{clean_title, collapse, find_date, ExtractedItem};
use crate::fetch::{detect_block, read_limited};
use anyhow::{bail, Context, Result};
use chrono::{Datelike, NaiveDate};
use reqwest::header::{COOKIE, REFERER, SET_COOKIE};
use scraper::{Html, Selector};
use std::collections::BTreeMap;
use std::time::Duration;
use url::Url;

const MAX_PAGES: usize = 8;
const PAUSE: Duration = Duration::from_millis(600);

pub struct GazetteRead {
    pub items: Vec<ExtractedItem>,
    pub body: Vec<u8>,
    /// Set when the site listed more rows than could be read.
    pub shortfall: Option<String>,
}

/// The portal refused; reported as Blocked, never retried around.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Refused(pub String);

struct Session<'a> {
    client: &'a reqwest::Client,
    cookies: BTreeMap<String, String>,
    at: Url,
}

impl Session<'_> {
    async fn go(&mut self, url: Url, form: Option<&BTreeMap<String, String>>) -> Result<String> {
        let mut req = match form {
            Some(f) => self.client.post(url).form(f),
            None => self.client.get(url),
        };
        if !self.cookies.is_empty() {
            let c: Vec<String> = self.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
            req = req.header(COOKIE, c.join("; "));
            req = req.header(REFERER, self.at.as_str());
        }
        let resp = req.send().await.map_err(|e| anyhow::anyhow!(crate::fetch::describe_reqwest_error(&e)))?;
        for c in resp.headers().get_all(SET_COOKIE) {
            if let Some((k, v)) = c.to_str().ok().and_then(|s| s.split(';').next()).and_then(|kv| kv.split_once('=')) {
                self.cookies.insert(k.trim().into(), v.trim().into());
            }
        }
        let code = resp.status().as_u16();
        self.at = resp.url().clone();
        let text = String::from_utf8_lossy(&read_limited(resp).await?).to_string();
        if let Some(reason) = detect_block(code, &text) {
            return Err(Refused(reason).into());
        }
        if !(200..300).contains(&code) {
            bail!("HTTP {code} from the Gazette site");
        }
        if self.at.path().to_lowercase().ends_with("error.aspx") {
            bail!("the Gazette site answered with its error page; try again later");
        }
        tokio::time::sleep(PAUSE).await;
        Ok(text)
    }
}

/// Hidden and text fields of the page's form, as a browser would post them back.
fn form_fields(html: &str) -> BTreeMap<String, String> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("input").expect("selector");
    doc.select(&sel)
        .filter(|e| matches!(e.value().attr("type").unwrap_or("text"), "hidden" | "text"))
        .filter_map(|e| Some((e.value().attr("name")?.to_string(), e.value().attr("value").unwrap_or("").to_string())))
        .collect()
}

fn ministry_code(html: &str, ministry: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("select[name=ddlMinistry] option").expect("selector");
    let want = collapse(ministry).to_lowercase();
    let found = doc
        .select(&sel)
        .find(|o| collapse(&o.text().collect::<String>()).to_lowercase() == want)
        .and_then(|o| o.value().attr("value").map(str::to_string));
    found
}

#[derive(Debug, Default)]
pub struct Page {
    pub items: Vec<ExtractedItem>,
    pub rows: usize,
    pub total: usize,
}

/// Reads one result page. `office` keeps only rows whose ministry, department or
/// office column contains that text.
pub fn parse_results(html: &str, base: &Url, office: &str) -> Page {
    let doc = Html::parse_document(html);
    let sel = |s: &str| Selector::parse(s).expect("selector");
    let mut page = Page::default();
    if let Some(t) = doc.select(&sel("#lbl_Result")).next() {
        let digits: String = t.text().collect::<String>().chars().filter(char::is_ascii_digit).collect();
        page.total = digits.parse().unwrap_or(0);
    }
    let want = office.trim().to_lowercase();
    for row in doc.select(&sel("#gvGazetteList tr")) {
        let cell = |name: &str| {
            row.select(&sel(&format!("span[id*=\"_lbl_{name}_\"]")))
                .next()
                .map(|e| collapse(&e.text().collect::<String>()))
                .unwrap_or_default()
        };
        let gazette_id = cell("UGID");
        let subject = cell("Subject");
        if gazette_id.is_empty() || subject.is_empty() {
            continue;
        }
        page.rows += 1;
        let owner = format!("{} | {} | {}", cell("Ministry"), cell("Department"), cell("Office")).to_lowercase();
        if !want.is_empty() && !owner.contains(&want) {
            continue;
        }
        let published = find_date(&cell("PublishDate")).or_else(|| find_date(&cell("IssueDate")));
        page.items.push(ExtractedItem {
            title: clean_title(&subject),
            url: pdf_url(base, &gazette_id),
            published,
            reference: Some(gazette_id),
        });
    }
    page
}

/// CG-DL-E-19122026-278961 is served at /WriteReadData/2026/278961.pdf.
fn pdf_url(base: &Url, gazette_id: &str) -> String {
    let mut parts = gazette_id.rsplit('-');
    let (num, date) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let ok = !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) && date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit());
    if ok {
        if let Ok(u) = base.join(&format!("/WriteReadData/{}/{num}.pdf", &date[4..])) {
            return u.to_string();
        }
    }
    base.to_string()
}

fn months(today: NaiveDate) -> [(i32, u32); 2] {
    let (y, m) = (today.year(), today.month());
    [(y, m), if m == 1 { (y - 1, 12) } else { (y, m - 1) }]
}

/// This month's and last month's notifications of one ministry.
pub async fn read(client: &reqwest::Client, base: &Url, ministry: &str, office: &str, today: NaiveDate) -> Result<GazetteRead> {
    let mut s = Session { client, cookies: BTreeMap::new(), at: base.clone() };
    s.go(base.clone(), None).await?;
    let menu = s.go(base.join("SearchMenu.aspx")?, None).await?;
    let mut f = form_fields(&menu);
    f.insert("btnMinistry".into(), "Search by Ministry".into());
    let search = s.go(s.at.clone(), Some(&f)).await?;
    let code = ministry_code(&search, ministry)
        .with_context(|| format!("the Gazette site lists no ministry called '{ministry}'; use its exact name"))?;
    let blank = form_fields(&search);

    let mut out = GazetteRead { items: Vec::new(), body: Vec::new(), shortfall: None };
    for (year, month) in months(today) {
        let pick = |f: &mut BTreeMap<String, String>| {
            f.insert("ddlMinistry".into(), code.clone());
            f.insert("rdb_Option".into(), "0".into());
            f.insert("ddlmonth".into(), month.to_string());
            f.insert("ddlyear".into(), year.to_string());
        };
        let mut f = blank.clone();
        pick(&mut f);
        f.insert("ImgSubmitDetails.x".into(), "10".into());
        f.insert("ImgSubmitDetails.y".into(), "10".into());
        let mut html = s.go(s.at.clone(), Some(&f)).await?;
        let mut read = 0;
        let mut total = 0;
        for n in 1..=MAX_PAGES {
            let page = parse_results(&html, base, office);
            out.body.extend_from_slice(html.as_bytes());
            read += page.rows;
            total = total.max(page.total);
            out.items.extend(page.items);
            if page.rows == 0 || read >= total || n == MAX_PAGES {
                break;
            }
            let mut f = form_fields(&html);
            pick(&mut f);
            f.insert("__EVENTTARGET".into(), "gvGazetteList".into());
            f.insert("__EVENTARGUMENT".into(), format!("Page${}", n + 1));
            html = s.go(s.at.clone(), Some(&f)).await?;
        }
        if read < total {
            out.shortfall = Some(format!("{month:02}/{year}: the Gazette lists {total} notifications but only {read} could be read"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.items.retain(|i| seen.insert(i.reference.clone()));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = include_str!("../tests/fixtures/egazette-mca-2026-12.html");

    #[test]
    fn reads_the_live_result_page() {
        let base = Url::parse("https://egazette.gov.in/").unwrap();
        let p = parse_results(PAGE, &base, "");
        assert_eq!((p.total, p.rows, p.items.len()), (3, 3, 3));
        let i = &p.items[0];
        assert_eq!(i.title, "the Companies (Indian Accounting Standards) Second Amendment Rules, 2026");
        assert_eq!(i.published, NaiveDate::from_ymd_opt(2026, 12, 19));
        assert_eq!(i.reference.as_deref(), Some("CG-DL-E-19122026-278961"));
        assert_eq!(i.url, "https://egazette.gov.in/WriteReadData/2026/278961.pdf");
        assert_eq!(parse_results(PAGE, &base, "Central Board of Direct Taxes").items.len(), 0);
    }

    #[test]
    fn form_and_months() {
        assert!(form_fields(PAGE).contains_key("__VIEWSTATE"));
        assert_eq!(ministry_code(PAGE, "ministry of corporate affairs").as_deref(), Some("19"));
        assert_eq!(months(NaiveDate::from_ymd_opt(2027, 1, 4).unwrap()), [(2027, 1), (2026, 12)]);
    }
}
