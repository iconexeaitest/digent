//! YouTube channels, through Google's own YouTube Data API.
//!
//! youtube.com asks programs to stay away from its feeds and captions, so Digent
//! reads neither. The API needs a free key from the office's Google account
//! (environment variable DIGENT_YOUTUBE_KEY). It gives title, date and link of
//! each upload. It gives captions only to the owner of a video, which is why a
//! transcript is pasted in by a person.

use crate::extract::{collapse, ExtractedItem};
use crate::fetch::{describe_reqwest_error, read_limited, PortalClient};
use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::Value;
use url::Url;

#[derive(Clone)]
pub struct Access {
    pub api: String,
    pub key: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Channel {
    pub id: String,
    pub title: String,
    pub handle: String,
    pub about: String,
    pub url: String,
}

pub const NO_KEY: &str = "Reading YouTube needs a free API key from Google. Set the environment variable DIGENT_YOUTUBE_KEY and restart Digent; Help, YouTube channels, shows how.";

#[derive(Debug, PartialEq)]
enum Ask {
    Id(String),
    Handle(String),
    Words(String),
}

fn is_channel_id(s: &str) -> bool {
    s.len() == 24 && s.starts_with("UC") && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The channel id in an address as Digent stores it.
pub fn channel_id(url: &str) -> Option<String> {
    let u = Url::parse(url).ok()?;
    if !matches!(u.host_str()?, "www.youtube.com" | "youtube.com" | "m.youtube.com") {
        return None;
    }
    let mut p = u.path_segments()?;
    (p.next()? == "channel").then(|| p.next().map(str::to_string)).flatten().filter(|i| is_channel_id(i))
}

fn read_question(q: &str) -> Ask {
    let q = q.trim();
    if let Some(id) = channel_id(q) {
        return Ask::Id(id);
    }
    if is_channel_id(q) {
        return Ask::Id(q.into());
    }
    let last = match Url::parse(q) {
        Ok(u) if u.host_str().is_some_and(|h| h.ends_with("youtube.com")) => u.path_segments().and_then(|mut p| p.next().map(str::to_string)).unwrap_or_default(),
        _ => q.to_string(),
    };
    match last.strip_prefix('@') {
        Some(h) if !h.contains(char::is_whitespace) && !h.is_empty() => Ask::Handle(h.into()),
        _ => Ask::Words(last),
    }
}

async fn call(portal: &PortalClient, method: &str, query: &[(&str, &str)]) -> Result<Value> {
    let key = portal.youtube.key.as_deref().context(NO_KEY)?;
    let url = Url::parse_with_params(&format!("{}/{method}", portal.youtube.api.trim_end_matches('/')), query)?;
    // In a header, so the key never appears in an address or a log.
    let resp = portal.http.get(url).header("x-goog-api-key", key).send().await.map_err(|e| anyhow::anyhow!("YouTube API: {}", describe_reqwest_error(&e)))?;
    let code = resp.status();
    let v: Value = serde_json::from_slice(&read_limited(resp).await?).unwrap_or(Value::Null);
    if !code.is_success() {
        let reason = v["error"]["errors"][0]["reason"].as_str().unwrap_or("");
        let detail = v["error"]["details"][0]["reason"].as_str().unwrap_or("");
        if detail == "API_KEY_INVALID" {
            bail!("Google did not accept the YouTube key. Check DIGENT_YOUTUBE_KEY.");
        }
        if matches!(reason, "quotaExceeded" | "rateLimitExceeded" | "dailyLimitExceeded") {
            bail!("The YouTube key has used up its allowance for today. It starts again at midnight Pacific time.");
        }
        bail!("YouTube API answered HTTP {}: {}", code.as_u16(), v["error"]["message"].as_str().unwrap_or("no reason given").chars().take(200).collect::<String>());
    }
    Ok(v)
}

fn channel(id: &str, s: &Value) -> Option<Channel> {
    is_channel_id(id).then(|| Channel {
        id: id.into(),
        title: collapse(s["title"].as_str().unwrap_or("")),
        handle: s["customUrl"].as_str().unwrap_or("").into(),
        about: collapse(s["description"].as_str().unwrap_or("")).chars().take(200).collect(),
        url: format!("https://www.youtube.com/channel/{id}"),
    })
}

/// Channels for what the person typed: an address, an @handle or a name.
pub async fn lookup(portal: &PortalClient, q: &str) -> Result<Vec<Channel>> {
    let list = |v: Value| v["items"].as_array().cloned().unwrap_or_default();
    let direct = |k: &'static str, v: String| async move { call(portal, "channels", &[("part", "snippet"), (k, &v)]).await };
    Ok(match read_question(q) {
        Ask::Id(id) => list(direct("id", id).await?).iter().filter_map(|c| channel(c["id"].as_str()?, &c["snippet"])).collect(),
        Ask::Handle(h) => list(direct("forHandle", h).await?).iter().filter_map(|c| channel(c["id"].as_str()?, &c["snippet"])).collect(),
        Ask::Words(w) => {
            let v = call(portal, "search", &[("part", "snippet"), ("type", "channel"), ("maxResults", "6"), ("q", &w)]).await?;
            list(v).iter().filter_map(|c| channel(c["id"]["channelId"].as_str()?, &c["snippet"])).collect()
        }
    })
}

/// The channel's latest uploads (up to 50), and the raw answer for the record.
pub async fn read(portal: &PortalClient, url: &str) -> Result<(Vec<ExtractedItem>, Vec<u8>)> {
    let id = channel_id(url).context("the address must be a channel's, like https://www.youtube.com/channel/UC…")?;
    let c = call(portal, "channels", &[("part", "contentDetails"), ("id", &id)]).await?;
    let uploads = c["items"][0]["contentDetails"]["relatedPlaylists"]["uploads"].as_str().context("YouTube no longer lists this channel")?;
    let v = call(portal, "playlistItems", &[("part", "snippet,contentDetails"), ("playlistId", uploads), ("maxResults", "50")]).await?;
    Ok((uploads_of(&v), serde_json::to_vec(&v)?))
}

fn uploads_of(v: &Value) -> Vec<ExtractedItem> {
    let ist = chrono::FixedOffset::east_opt(19_800).expect("offset");
    v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let video = i["contentDetails"]["videoId"].as_str()?;
            // Private and deleted videos stay in the list without a date.
            let at = chrono::DateTime::parse_from_rfc3339(i["contentDetails"]["videoPublishedAt"].as_str()?).ok()?;
            Some(ExtractedItem {
                title: collapse(i["snippet"]["title"].as_str()?),
                url: Url::parse_with_params("https://www.youtube.com/watch", [("v", video)]).ok()?.into(),
                published: Some(at.with_timezone(&ist).date_naive()),
                reference: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "UC0123456789abcdefghij_-";

    #[test]
    fn reads_every_way_to_name_a_channel() {
        assert_eq!(read_question(&format!("https://www.youtube.com/channel/{ID}/videos")), Ask::Id(ID.into()));
        assert_eq!(read_question("https://www.youtube.com/@ReserveBankOfIndia/videos"), Ask::Handle("ReserveBankOfIndia".into()));
        assert_eq!(read_question(" @ReserveBankOfIndia "), Ask::Handle("ReserveBankOfIndia".into()));
        assert_eq!(read_question("Reserve Bank of India"), Ask::Words("Reserve Bank of India".into()));
        assert_eq!(channel_id(&format!("https://youtube.com.example.org/channel/{ID}")), None);
        assert_eq!(channel_id("https://www.youtube.com/channel/short"), None);
    }

    #[test]
    fn uploads_get_indian_dates_and_private_videos_are_left_out() {
        let v = json!({"items": [
            {"snippet": {"title": "Monetary  policy\nstatement"}, "contentDetails": {"videoId": "a-b_c&d", "videoPublishedAt": "2026-12-18T20:00:00Z"}},
            {"snippet": {"title": "Private video"}, "contentDetails": {"videoId": "x"}}]});
        let u = uploads_of(&v);
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].title, "Monetary policy statement");
        assert_eq!(u[0].url, "https://www.youtube.com/watch?v=a-b_c%26d");
        assert_eq!(u[0].published.unwrap().to_string(), "2026-12-19");
    }
}
