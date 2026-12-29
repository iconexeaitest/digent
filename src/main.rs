//! Digent: Digest Agent.
//!
//! Watches official portals, compiles a weekly digest without generated text,
//! and holds it until a senior approves it for clients.

mod app;
mod automation;
mod bot;
mod compiler;
mod config;
mod db;
mod detect;
mod extract;
mod fetch;
mod hitl;
mod mailer;
mod pipeline;
mod recipients;
mod scheduler;
mod sources;
mod web;

use anyhow::{bail, Context, Result};
use app::App;
use clap::{Parser, Subcommand};
use config::Config;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const EXAMPLE_CONFIG: &str = include_str!("../digent.example.toml");
const DEFAULT_SOURCES: &str = include_str!("../sources.toml");

#[derive(Parser)]
#[command(name = "digent", version, about = "Digest Agent: weekly regulatory digest with senior approval")]
struct Cli {
    /// Path to the configuration file.
    #[arg(short, long, global = true, default_value = "digent.toml", env = "DIGENT_CONFIG")]
    config: PathBuf,
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Start the web app and the weekly scheduler (default).
    Serve,
    /// Fetch all sources, compile a draft, optionally send it for review, then exit.
    /// For Windows Task Scheduler, cron, or a Power Automate Desktop flow.
    Run {
        /// Email the draft to the senior reviewers after compiling.
        #[arg(long)]
        submit: bool,
    },
    /// Write digent.toml and sources.toml next to the config path if they are missing.
    Init,
    /// Validate configuration and sources, then exit.
    Check,
}

fn init_files(cfg_path: &Path) -> Result<Vec<PathBuf>> {
    let dir = cfg_path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let mut written = Vec::new();
    if !cfg_path.exists() {
        std::fs::write(cfg_path, EXAMPLE_CONFIG)?;
        written.push(cfg_path.to_path_buf());
    }
    let src = dir.join("sources.toml");
    if !src.exists() {
        std::fs::write(&src, DEFAULT_SOURCES)?;
        written.push(src);
    }
    Ok(written)
}

fn is_loopback(bind: &str) -> bool {
    bind.parse::<SocketAddr>().map(|a| a.ip().is_loopback()).unwrap_or(false)
}

fn build_app(cfg_path: &Path) -> Result<Arc<App>> {
    let (cfg, base) = Config::load(cfg_path)?;
    let data_dir = {
        let d = PathBuf::from(&cfg.data.dir);
        if d.is_absolute() { d } else { base.join(d) }
    };
    std::fs::create_dir_all(&data_dir).with_context(|| format!("creating {}", data_dir.display()))?;
    let db = db::Db::open(&data_dir.join("digent.db"))?;

    let sources_path = {
        let p = PathBuf::from(&cfg.sources_file);
        if p.is_absolute() { p } else { base.join(p) }
    };
    let n = sources::seed_from_file(&db, &sources_path)?;
    if n > 0 {
        tracing::info!("seeded {n} sources from {}", sources_path.display());
    }
    let added = sources::add_new_defaults(&db, DEFAULT_SOURCES, n > 0)?;
    if !added.is_empty() {
        tracing::info!("added {} new default source(s): {}", added.len(), added.join(", "));
    }
    recipients::seed(&db, &cfg.recipients.seniors, &cfg.recipients.clients)?;

    let tz = cfg.timezone()?;
    let extra_ca = (!cfg.fetch.extra_ca_file.trim().is_empty()).then(|| {
        let p = PathBuf::from(cfg.fetch.extra_ca_file.trim());
        if p.is_absolute() { p } else { base.join(p) }
    });
    Ok(Arc::new(App {
        http: fetch::http_client(extra_ca.as_deref())?,
        run_lock: tokio::sync::Mutex::new(()),
        cfg,
        data_dir,
        db,
        tz,
    }))
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "digent=info,tower_http=warn".into()),
        )
        .init();

    let cli = Cli::parse();
    match cli.command.unwrap_or(Cmd::Serve) {
        Cmd::Init => {
            let w = init_files(&cli.config)?;
            if w.is_empty() {
                println!("Nothing to do: files already exist.");
            }
            for p in w {
                println!("wrote {}", p.display());
            }
            Ok(())
        }
        Cmd::Check => {
            let app = build_app(&cli.config)?;
            let srcs = sources::list(&app.db)?;
            println!("config OK: {}", cli.config.display());
            println!("data dir: {}", app.data_dir.display());
            println!("sources: {} ({} enabled)", srcs.len(), srcs.iter().filter(|s| s.input.enabled).count());
            println!("mail: {}", mailer::transport_label(&app.cfg));
            println!("next scheduled run: {:?}", scheduler::next_run(&app));
            Ok(())
        }
        Cmd::Run { submit } => {
            let app = build_app(&cli.config)?;
            let s = pipeline::run(&app, "cli", submit).await.map_err(|e| anyhow::anyhow!("{e}"))?;
            println!("{}", serde_json::to_string_pretty(&s)?);
            Ok(())
        }
        Cmd::Serve => serve(&cli.config).await,
    }
}

async fn serve(cfg_path: &Path) -> Result<()> {
    for p in init_files(cfg_path)? {
        tracing::info!("first start: created {}", p.display());
    }
    let app = build_app(cfg_path)?;
    let bind = app.cfg.server.bind.clone();
    if !is_loopback(&bind) && app.cfg.api_key().is_none() {
        bail!(
            "server.bind = {bind} exposes Digent to the network. Set the {} environment variable to an API key first.",
            app.cfg.automation.api_key_env
        );
    }

    if app.cfg.schedule.enabled {
        tokio::spawn(scheduler::run_forever(app.clone()));
    }

    let listener = tokio::net::TcpListener::bind(&bind).await.with_context(|| format!("binding {bind}"))?;
    let local_url = format!("http://{}", listener.local_addr()?).replace("0.0.0.0", "localhost");
    println!();
    println!("  Digent {} is running.", env!("CARGO_PKG_VERSION"));
    println!("  Open {local_url} in your browser. Press Ctrl+C to stop.");
    println!("  Data: {}", app.data_dir.display());
    println!();
    if app.cfg.server.open_browser && is_loopback(&bind) && std::env::var_os("DIGENT_NO_BROWSER").is_none() {
        let _ = open::that_detached(&local_url);
    }

    axum::serve(listener, web::router(app))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
