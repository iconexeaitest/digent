//! Email delivery: SMTP (STARTTLS / TLS / plain relay) or .eml files on disk.

use crate::config::{Config, MailTransport, SmtpSecurity};
use anyhow::{bail, Context, Result};
use lettre::message::{header::ContentType, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncFileTransport, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use std::path::{Path, PathBuf};

pub struct Outgoing<'a> {
    pub to: &'a [String],
    pub bcc: &'a [String],
    pub subject: &'a str,
    pub html: &'a str,
    pub text: &'a str,
}

fn mailbox(s: &str) -> Result<Mailbox> {
    s.trim().parse::<Mailbox>().with_context(|| format!("invalid email address '{s}'"))
}

fn build(cfg: &Config, m: &Outgoing) -> Result<Message> {
    let mut b = Message::builder().from(mailbox(&cfg.smtp.from)?).subject(m.subject);
    if !cfg.smtp.reply_to.trim().is_empty() {
        b = b.reply_to(mailbox(&cfg.smtp.reply_to)?);
    }
    if m.to.is_empty() && m.bcc.is_empty() {
        bail!("no recipients");
    }
    if m.to.is_empty() {
        // BCC-only batch: address it to the sender so clients do not see each other.
        b = b.to(mailbox(&cfg.smtp.from)?);
    }
    for t in m.to {
        b = b.to(mailbox(t)?);
    }
    for t in m.bcc {
        b = b.bcc(mailbox(t)?);
    }
    Ok(b.multipart(
        MultiPart::alternative()
            .singlepart(SinglePart::builder().header(ContentType::TEXT_PLAIN).body(m.text.to_string()))
            .singlepart(SinglePart::builder().header(ContentType::TEXT_HTML).body(m.html.to_string())),
    )?)
}

pub fn outbox_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("mail-outbox")
}

pub async fn send(cfg: &Config, data_dir: &Path, m: &Outgoing<'_>) -> Result<String> {
    let msg = build(cfg, m)?;
    match cfg.smtp.transport {
        MailTransport::File => {
            let dir = outbox_dir(data_dir);
            tokio::fs::create_dir_all(&dir).await?;
            let id = AsyncFileTransport::<Tokio1Executor>::new(&dir).send(msg).await?;
            Ok(format!("written to {}", dir.join(format!("{id}.eml")).display()))
        }
        MailTransport::Smtp => {
            let host = cfg.smtp.host.trim();
            let mut builder = match cfg.smtp.security {
                SmtpSecurity::Starttls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host)?,
                SmtpSecurity::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(host)?,
                SmtpSecurity::None => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host),
            }
            .port(cfg.smtp.port)
            .timeout(Some(std::time::Duration::from_secs(60)));
            if !cfg.smtp.username.trim().is_empty() {
                let pw = cfg.smtp_password().with_context(|| {
                    format!("SMTP password not set: put it in the {} environment variable", cfg.smtp.password_env)
                })?;
                builder = builder.credentials(Credentials::new(cfg.smtp.username.trim().to_string(), pw));
            }
            let resp = builder.build().send(msg).await.context("SMTP send failed")?;
            Ok(format!("SMTP {} {}", resp.code(), resp.message().collect::<Vec<_>>().join(" ")))
        }
    }
}

pub fn transport_label(cfg: &Config) -> String {
    match cfg.smtp.transport {
        MailTransport::File => "email (file outbox)".into(),
        MailTransport::Smtp => format!("email (SMTP {})", cfg.smtp.host),
    }
}
