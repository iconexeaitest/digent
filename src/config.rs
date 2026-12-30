//! Configuration: one `digent.toml` file plus secrets read from environment variables.
//!
//! Secrets (SMTP password, Power Automate webhook URL, API key) are never read
//! from the file. The file only names the environment variable that holds them.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub server: ServerConfig,
    pub data: DataConfig,
    pub schedule: ScheduleConfig,
    pub digest: DigestConfig,
    pub smtp: SmtpConfig,
    pub automation: AutomationConfig,
    pub fetch: FetchConfig,
    pub recipients: SeedRecipients,
    pub security: SecurityConfig,
    /// Path of the sources file used to seed the database on first run.
    pub sources_file: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            server: ServerConfig::default(),
            data: DataConfig::default(),
            schedule: ScheduleConfig::default(),
            digest: DigestConfig::default(),
            smtp: SmtpConfig::default(),
            automation: AutomationConfig::default(),
            fetch: FetchConfig::default(),
            recipients: SeedRecipients::default(),
            security: SecurityConfig::default(),
            sources_file: "sources.toml".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub bind: String,
    /// Base URL written into review emails. Must be reachable from the senior's machine.
    pub public_url: String,
    pub open_browser: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:8080".into(),
            public_url: "http://localhost:8080".into(),
            open_browser: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DataConfig {
    pub dir: String,
    /// Keep the raw page body of every fetch for audit (data/snapshots/<sha256>.html).
    pub keep_snapshots: bool,
}

impl Default for DataConfig {
    fn default() -> Self {
        Self { dir: "data".into(), keep_snapshots: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScheduleConfig {
    pub enabled: bool,
    /// Six-field cron: sec min hour day-of-month month day-of-week.
    pub cron: String,
    pub timezone: String,
    /// After the scheduled compile, send the draft to seniors straight away.
    pub auto_submit: bool,
}

impl Default for ScheduleConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            cron: "0 30 7 * * Mon".into(),
            timezone: "Asia/Kolkata".into(),
            auto_submit: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnApproval {
    /// Approval immediately releases the digest to clients.
    Send,
    /// Approval is recorded; an operator presses "Send to clients" afterwards.
    Hold,
    /// Approval is recorded only; the senior forwards the email personally.
    RecordOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientChannel {
    /// Digent emails every active client itself (SMTP or file outbox).
    Email,
    /// Digent hands the approved digest to the Power Automate flow, which sends it.
    PowerAutomate,
    Both,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DigestConfig {
    pub title: String,
    pub firm_name: String,
    pub lookback_days: i64,
    pub max_items_per_section: usize,
    pub review_link_valid_hours: i64,
    pub on_approval: OnApproval,
    pub client_channel: ClientChannel,
    /// Section order in the email. Categories not listed go last, alphabetically.
    pub section_order: Vec<String>,
    pub disclaimer: String,
}

impl Default for DigestConfig {
    fn default() -> Self {
        Self {
            title: "Weekly Regulatory Update".into(),
            firm_name: "Your Firm".into(),
            lookback_days: 7,
            max_items_per_section: 40,
            review_link_valid_hours: 168,
            on_approval: OnApproval::Send,
            client_channel: ClientChannel::Email,
            section_order: vec![
                "GST".into(),
                "Income Tax".into(),
                "Customs".into(),
                "Corporate Laws".into(),
                "RBI / FEMA".into(),
                "SEBI".into(),
                "ICAI".into(),
            ],
            disclaimer: "Titles and links are reproduced as published on the official portals. \
                Read the source document before acting on any item."
                .into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MailTransport {
    /// Write .eml files to data/mail-outbox (safe default for first runs).
    File,
    Smtp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmtpSecurity {
    Starttls,
    Tls,
    /// Plain connection; only for a local relay or a test catcher.
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SmtpConfig {
    pub transport: MailTransport,
    pub host: String,
    pub port: u16,
    pub security: SmtpSecurity,
    pub username: String,
    pub password_env: String,
    pub from: String,
    pub reply_to: String,
    /// 1 sends one email per client. Above 1, clients go in BCC batches of this size.
    pub client_batch_size: usize,
}

impl Default for SmtpConfig {
    fn default() -> Self {
        Self {
            transport: MailTransport::File,
            host: "smtp.gmail.com".into(),
            port: 587,
            security: SmtpSecurity::Starttls,
            username: String::new(),
            password_env: "DIGENT_SMTP_PASSWORD".into(),
            from: "Digent <digest@example.com>".into(),
            reply_to: String::new(),
            client_batch_size: 1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationConfig {
    /// Env var holding the Power Automate "When an HTTP request is received" URL.
    pub webhook_url_env: String,
    /// Optional folder (for example a OneDrive-synced folder) that receives one JSON file per event.
    pub outbox_dir: String,
    /// Env var holding the API key for /api/*. Required when binding to a non-loopback address.
    pub api_key_env: String,
    /// Env var holding the Google Apps Script web app URL (ends in /exec) that files
    /// each digest into Google Drive and logs it in a Sheet.
    pub apps_script_url_env: String,
    /// Env var holding the shared secret the Apps Script checks on every call.
    pub apps_script_secret_env: String,
    /// Env var holding the key an AI assistant uses at /mcp. No key, no access.
    pub mcp_key_env: String,
    /// Lets an assistant start a reading. Off: it can only look.
    pub mcp_may_start_reading: bool,
}

impl Default for AutomationConfig {
    fn default() -> Self {
        Self {
            webhook_url_env: "DIGENT_PA_WEBHOOK_URL".into(),
            outbox_dir: String::new(),
            api_key_env: "DIGENT_API_KEY".into(),
            apps_script_url_env: "DIGENT_GAS_URL".into(),
            apps_script_secret_env: "DIGENT_GAS_SECRET".into(),
            mcp_key_env: "DIGENT_MCP_KEY".into(),
            mcp_may_start_reading: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FetchConfig {
    /// PEM file with extra CA or intermediate certificates to trust when fetching
    /// portals. Needed on Linux/Docker for portals that serve an incomplete chain
    /// (CBIC, Dec 2026). Relative paths are read from the config folder.
    pub extra_ca_file: String,
    /// Allow portal addresses on the office network (private or loopback). Off by
    /// default so nobody can use Digent to reach internal machines.
    pub allow_private_hosts: bool,
    /// Env var holding the office's key for the YouTube Data API.
    pub youtube_key_env: String,
    pub youtube_api: String,
}

impl Default for FetchConfig {
    fn default() -> Self {
        Self {
            extra_ca_file: String::new(),
            allow_private_hosts: false,
            youtube_key_env: "DIGENT_YOUTUBE_KEY".into(),
            youtube_api: "https://www.googleapis.com/youtube/v3".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SecurityConfig {
    /// Signed out after this many minutes without activity.
    pub session_idle_minutes: i64,
    /// Signed out after this many hours in any case.
    pub session_hours: i64,
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self { session_idle_minutes: 60, session_hours: 12 }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SeedRecipients {
    pub seniors: Vec<String>,
    pub clients: Vec<String>,
}

impl Config {
    /// Loads the file, then applies DIGENT_BIND and DIGENT_PUBLIC_URL if set
    /// (handy in Docker, where the listener must be 0.0.0.0 from the first start).
    pub fn load(path: &Path) -> Result<(Self, PathBuf)> {
        let (mut cfg, base) = Self::load_file(path)?;
        if let Some(b) = env_nonempty("DIGENT_BIND") {
            cfg.server.bind = b;
        }
        if let Some(u) = env_nonempty("DIGENT_PUBLIC_URL") {
            cfg.server.public_url = u;
        }
        Ok((cfg, base))
    }

    fn load_file(path: &Path) -> Result<(Self, PathBuf)> {
        let base = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        if !path.exists() {
            tracing::warn!("{} not found; using built-in defaults", path.display());
            return Ok((Self::default(), base));
        }
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("reading {}", path.display()))?;
        let cfg: Self = toml::from_str(&raw).with_context(|| format!("parsing {}", path.display()))?;
        cfg.validate()?;
        Ok((cfg, base))
    }

    pub fn validate(&self) -> Result<()> {
        if self.digest.lookback_days < 1 || self.digest.lookback_days > 92 {
            bail!("digest.lookback_days must be between 1 and 92");
        }
        if self.digest.review_link_valid_hours < 1 {
            bail!("digest.review_link_valid_hours must be at least 1");
        }
        if self.smtp.client_batch_size == 0 {
            bail!("smtp.client_batch_size must be at least 1");
        }
        if self.security.session_idle_minutes < 1 || self.security.session_hours < 1 {
            bail!("security.session_idle_minutes and security.session_hours must be at least 1");
        }
        self.timezone()?;
        crate::scheduler::parse_cron(&self.schedule.cron)?;
        Ok(())
    }

    pub fn timezone(&self) -> Result<chrono_tz::Tz> {
        self.schedule
            .timezone
            .parse::<chrono_tz::Tz>()
            .map_err(|e| anyhow::anyhow!("schedule.timezone '{}': {e}", self.schedule.timezone))
    }

    pub fn public_url(&self) -> String {
        self.server.public_url.trim_end_matches('/').to_string()
    }

    pub fn api_key(&self) -> Option<String> {
        env_nonempty(&self.automation.api_key_env)
    }

    pub fn mcp_key(&self) -> Option<String> {
        env_nonempty(&self.automation.mcp_key_env)
    }

    pub fn youtube(&self) -> crate::youtube::Access {
        crate::youtube::Access { api: self.fetch.youtube_api.clone(), key: env_nonempty(&self.fetch.youtube_key_env).map(|k| k.trim().to_string()) }
    }

    pub fn webhook_url(&self) -> Option<String> {
        env_nonempty(&self.automation.webhook_url_env)
    }

    pub fn apps_script_url(&self) -> Option<String> {
        env_nonempty(&self.automation.apps_script_url_env)
    }

    pub fn apps_script_secret(&self) -> Option<String> {
        env_nonempty(&self.automation.apps_script_secret_env)
    }

    pub fn smtp_password(&self) -> Option<String> {
        env_nonempty(&self.smtp.password_env)
    }
}

fn env_nonempty(name: &str) -> Option<String> {
    if name.trim().is_empty() {
        return None;
    }
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}
