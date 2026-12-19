//! Outbound automation: Power Automate and Google Apps Script.
//!
//! Each lifecycle event is POSTed as JSON to the flow's "When an HTTP request is
//! received" URL, and/or written as a JSON file into a watched folder. Inbound
//! calls from a flow use the normal /api endpoints with the API key.
//!
//! The Apps Script channel files the same events into Google Drive (see
//! integrations/google-apps-script). It is a record, never a client channel, so
//! its failures are logged but never block a release.

use crate::config::Config;
use anyhow::{bail, Result};
use serde_json::Value;
use std::path::PathBuf;

/// Power Automate (webhook or folder) is configured.
pub fn enabled(cfg: &Config) -> bool {
    cfg.webhook_url().is_some() || !cfg.automation.outbox_dir.trim().is_empty()
}

/// Google Apps Script (Drive archive) is configured.
pub fn drive_enabled(cfg: &Config) -> bool {
    cfg.apps_script_url().is_some()
}

/// Sends `event` to the Apps Script web app. The shared secret travels in the
/// body because Apps Script web apps cannot read request headers.
pub async fn emit_drive(cfg: &Config, client: &reqwest::Client, event: &str, body: &Value) -> Option<Result<String>> {
    let url = cfg.apps_script_url()?;
    let mut payload = body.clone();
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("event".into(), Value::String(event.into()));
        obj.insert("emitted_at".into(), Value::String(crate::db::now_utc()));
        obj.insert("app".into(), Value::String(format!("digent/{}", env!("CARGO_PKG_VERSION"))));
        obj.insert("secret".into(), Value::String(cfg.apps_script_secret().unwrap_or_default()));
    }
    let r = async {
        // Apps Script answers a POST with a 302 to script.googleusercontent.com;
        // reqwest follows it with a GET, which returns the script's output.
        let resp = client.post(&url).json(&payload).timeout(std::time::Duration::from_secs(60)).send().await?;
        let code = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !code.is_success() {
            bail!("Apps Script returned HTTP {}: {}", code.as_u16(), text.chars().take(300).collect::<String>());
        }
        let v: Value = serde_json::from_str(&text)
            .map_err(|_| anyhow::anyhow!("Apps Script did not return JSON (is the deployment set to 'Anyone'?): {}", text.chars().take(200).collect::<String>()))?;
        if v.get("ok").and_then(Value::as_bool) != Some(true) {
            bail!("Apps Script refused: {}", v.get("error").and_then(Value::as_str).unwrap_or("no reason given"));
        }
        Ok(format!("drive {}", v.get("file").and_then(Value::as_str).unwrap_or("logged")))
    }
    .await;
    Some(r)
}

/// Delivers `event` to every configured Power Automate channel. Returns (channel, result) pairs.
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
