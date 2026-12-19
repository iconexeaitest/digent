//! Power Automate bridge (outbound).
//!
//! Each lifecycle event is POSTed as JSON to the flow's "When an HTTP request is
//! received" URL, and/or written as a JSON file into a watched folder. Inbound
//! calls from a flow use the normal /api endpoints with the API key.

use crate::config::Config;
use anyhow::{bail, Result};
use serde_json::Value;
use std::path::PathBuf;

pub fn enabled(cfg: &Config) -> bool {
    cfg.webhook_url().is_some() || !cfg.automation.outbox_dir.trim().is_empty()
}

/// Delivers `event` to every configured channel. Returns (channel, result) pairs.
pub async fn emit(cfg: &Config, client: &reqwest::Client, event: &str, digest_id: &str, body: &Value) -> Vec<(String, Result<String>)> {
    let mut results = Vec::new();
    let mut payload = body.clone();
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("event".into(), Value::String(event.into()));
        obj.insert("emitted_at".into(), Value::String(crate::db::now_utc()));
        obj.insert("app".into(), Value::String(format!("digent/{}", env!("CARGO_PKG_VERSION"))));
    }

    if let Some(url) = cfg.webhook_url() {
        let r = async {
            let resp = client.post(&url).json(&payload).timeout(std::time::Duration::from_secs(30)).send().await?;
            let code = resp.status();
            if !code.is_success() {
                let text = resp.text().await.unwrap_or_default();
                bail!("webhook returned HTTP {}: {}", code.as_u16(), text.chars().take(300).collect::<String>());
            }
            Ok(format!("webhook HTTP {}", code.as_u16()))
        }
        .await;
        results.push(("power_automate_webhook".to_string(), r));
    }

    let dir = cfg.automation.outbox_dir.trim();
    if !dir.is_empty() {
        let r = async {
            let dir = PathBuf::from(dir);
            tokio::fs::create_dir_all(&dir).await?;
            let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
            let path = dir.join(format!("{stamp}_{}_{}.json", event.replace('.', "-"), &digest_id[..8.min(digest_id.len())]));
            tokio::fs::write(&path, serde_json::to_vec_pretty(&payload)?).await?;
            Ok(format!("file {}", path.display()))
        }
        .await;
        results.push(("power_automate_folder".to_string(), r));
    }
    results
}
