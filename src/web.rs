//! HTTP layer: the operator UI, the senior's review page, and the JSON API that
//! the UI and Power Automate both use.

use crate::app::{AppError, AppRef};
use crate::compiler::{esc, render_html, render_text, Audience};
use crate::hitl::{self, Decision};
use crate::sources::SourceInput;
use crate::auth::{self, Identity, Role};
use crate::{fetch, intake, mailer, pipeline, recipients, scheduler, sources};
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Form, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

const INDEX_HTML: &str = include_str!("../ui/index.html");
const APP_JS: &str = include_str!("../ui/app.js");
const BOOT_JS: &str = include_str!("../ui/boot.js");
const CHARTS_JS: &str = include_str!("../ui/charts.js");
const HELP_JS: &str = include_str!("../ui/help.js");
const FAVICON: &str = include_str!("../ui/favicon.svg");
const APP_CSS: &str = include_str!("../ui/app.css");
const FONT_OPEN_SANS: &[u8] = include_bytes!("../ui/fonts/open-sans-latin-wght-normal.woff2");
const FONT_MONTSERRAT: &[u8] = include_bytes!("../ui/fonts/montserrat-latin-wght-normal.woff2");
const FONT_ROBOTO: &[u8] = include_bytes!("../ui/fonts/roboto-latin-wght-normal.woff2");

fn font(bytes: &'static [u8]) -> impl axum::response::IntoResponse {
    ([(header::CONTENT_TYPE, "font/woff2"), (header::CACHE_CONTROL, "public, max-age=31536000, immutable")], bytes)
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (code, msg) = match &self {
            AppError::NotFound(m) => (StatusCode::NOT_FOUND, m.clone()),
            AppError::Conflict(m) => (StatusCode::CONFLICT, m.clone()),
            AppError::Forbidden(m) => (StatusCode::FORBIDDEN, m.clone()),
            AppError::BadRequest(m) => (StatusCode::BAD_REQUEST, m.clone()),
            AppError::Unauthorized(m) => (StatusCode::UNAUTHORIZED, m.clone()),
            AppError::TooMany(m) => (StatusCode::TOO_MANY_REQUESTS, m.clone()),
            AppError::Internal(e) => {
                // The page gets a reference; the detail stays in the log.
                let id = &uuid::Uuid::new_v4().to_string()[..8];
                tracing::error!("internal error {id}: {e:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, format!("Something went wrong in Digent. Look for {id} in its log."))
            }
        };
        (code, Json(json!({ "error": msg }))).into_response()
    }
}

type R<T> = Result<T, AppError>;

fn ise(e: anyhow::Error) -> AppError {
    hitl::lift(e)
}

pub fn router(app: AppRef) -> Router {
    let api = Router::new()
        .route("/status", get(status))
        .route("/dashboard", get(dashboard))
        .route("/users", get(list_users).post(add_user))
        .route("/users/{id}", post(edit_user))
        .route("/users/{id}/password", post(admin_set_password))
        .route("/settings/security", post(security_settings))
        .route("/notices", get(find_notices))
        .route("/notices/{id}/category", post(move_notice))
        .route("/notices/{id}/transcript", get(get_transcript).post(set_transcript))
        .route("/categories", get(list_categories).post(add_category))
        .route("/categories/rename", post(rename_category))
        .route("/categories/order", post(order_categories))
        .route("/categories/remove", post(remove_category))
        .route("/sources/channels", post(find_channels))
        .route("/intake/parse", post(intake_parse))
        .route("/intake/check", post(intake_check))
        .route("/audit/verify", get(audit_verify))
        .route("/runs", get(list_runs).post(start_run))
        .route("/sources", get(list_sources).post(save_source))
        .route("/sources/test", post(test_source))
        .route("/sources/detect", post(detect_source))
        .route("/sources/export", get(export_sources))
        .route("/sources/import", post(import_sources))
        .route("/sources/{id}", axum::routing::delete(delete_source))
        .route("/digests", get(list_digests))
        .route("/digests/compile", post(compile_now))
        .route("/digests/{id}", get(get_digest))
        .route("/digests/{id}/preview", get(preview_digest))
        .route("/ask", post(ask))
        .route("/ask/unanswered", get(ask_unanswered))
        .route("/ask/knowledge", get(ask_knowledge))
        .route("/digests/{id}/items", post(add_item))
        .route("/digests/{id}/items/{item_id}", post(toggle_item))
        .route("/digests/{id}/note", post(set_note))
        .route("/digests/{id}/submit", post(submit))
        .route("/digests/{id}/recall", post(recall))
        .route("/digests/{id}/resend-review", post(resend_review))
        .route("/digests/{id}/decision", post(decide))
        .route("/digests/{id}/release", post(release))
        .route("/digests/{id}/mark-forwarded", post(mark_forwarded))
        .route("/digests/{id}/revise", post(revise))
        .route("/recipients", get(list_recipients).post(add_recipients))
        .route("/recipients/{id}", post(update_recipient).delete(delete_recipient))
        .route("/mail/test", post(test_mail))
        .route("/audit", get(audit_log))
        .layer(DefaultBodyLimit::max(6 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(app.clone(), authorise));

    // Signing in happens before there is an identity.
    let sign_in = Router::new()
        .route("/state", get(auth_state))
        .route("/setup", post(auth_setup))
        .route("/login", post(auth_login))
        .route("/logout", post(auth_logout))
        .route("/password", post(auth_password))
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(middleware::from_fn_with_state(app.clone(), same_origin));

    let js = |t: &'static str| get(move || async move { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], t) });
    Router::new()
        .route("/", get(|| async { Html(INDEX_HTML) }))
        .route("/app.js", js(APP_JS))
        .route("/boot.js", js(BOOT_JS))
        .route("/charts.js", js(CHARTS_JS))
        .route("/help.js", js(HELP_JS))
        .route("/favicon.svg", get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml")], FAVICON) }))
        .route("/help/{name}", get(help_image))
        .route("/app.css", get(|| async { ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], APP_CSS) }))
        .route("/fonts/open-sans.woff2", get(|| async { font(FONT_OPEN_SANS) }))
        .route("/fonts/montserrat.woff2", get(|| async { font(FONT_MONTSERRAT) }))
        .route("/fonts/roboto.woff2", get(|| async { font(FONT_ROBOTO) }))
        .route("/healthz", get(|| async { Json(json!({"ok": true, "app": "digent", "version": env!("CARGO_PKG_VERSION")})) }))
        .route("/review/{token}", get(review_page).post(review_submit))
        .route("/review/{token}/preview", get(review_preview))
        .route("/mcp", post(crate::mcp::http).layer(DefaultBodyLimit::max(256 * 1024)))
        .nest("/api/auth", sign_in)
        .nest("/api", api)
        .layer(middleware::from_fn_with_state(app.clone(), security_headers))
        .layer(middleware::from_fn_with_state(app.clone(), check_host))
        .with_state(app)
}

/// Scripts, styles and fonts come from Digent itself; nothing inline runs.
const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; img-src 'self' data:; \
    connect-src 'self'; frame-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";
/// The email preview needs the inline styles that mail clients use, and nothing else.
const CSP_PREVIEW: &str = "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'self'; \
    sandbox allow-popups allow-popups-to-escape-sandbox";

async fn security_headers(State(app): State<AppRef>, req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let mut res = next.run(req).await;
    let https = app.cfg.public_url().starts_with("https://");
    let h = res.headers_mut();
    let preview = path.ends_with("/preview");
    let mut set = |k: &'static str, v: &'static str| {
        h.insert(k, header::HeaderValue::from_static(v));
    };
    set("x-content-type-options", "nosniff");
    set("referrer-policy", "no-referrer");
    set("x-frame-options", if preview { "SAMEORIGIN" } else { "DENY" });
    set("content-security-policy", if preview { CSP_PREVIEW } else { CSP });
    set("cross-origin-opener-policy", "same-origin");
    set("cross-origin-resource-policy", "same-origin");
    set("permissions-policy", "camera=(), microphone=(), geolocation=(), payment=(), usb=()");
    if path.starts_with("/api") || path.starts_with("/review") || path == "/mcp" {
        set("cache-control", "no-store");
    } else if !path.starts_with("/fonts") {
        set("cache-control", "no-cache");
    }
    if https {
        set("strict-transport-security", "max-age=31536000");
    }
    res
}

fn host_only(h: &str) -> String {
    let h = h.trim().to_lowercase();
    match h.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or("").to_string(),
        None => h.split(':').next().unwrap_or("").to_string(),
    }
}

/// When Digent listens only on this PC, a request must name this PC. Stops a web
/// page elsewhere from reaching it by pointing its own domain at 127.0.0.1.
async fn check_host(State(app): State<AppRef>, req: Request, next: Next) -> Response {
    if crate::is_loopback(&app.cfg.server.bind) {
        let host = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()).map(host_only).unwrap_or_default();
        let public = url::Url::parse(&app.cfg.public_url()).ok().and_then(|u| u.host_str().map(host_only)).unwrap_or_default();
        if !["localhost", "127.0.0.1", "::1"].contains(&host.as_str()) && (public.is_empty() || host != public) {
            return (StatusCode::MISDIRECTED_REQUEST, "Digent answers only to its own address.").into_response();
        }
    }
    next.run(req).await
}

fn cookie(h: &HeaderMap) -> Option<String> {
    h.get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == auth::COOKIE)
        .map(|(_, v)| v.to_string())
}

pub(crate) fn same_bytes(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A browser names the page a request came from. If it names another site, refuse.
pub(crate) fn foreign_origin(h: &HeaderMap) -> bool {
    if h.get("sec-fetch-site").and_then(|v| v.to_str().ok()).is_some_and(|v| v == "cross-site") {
        return true;
    }
    let Some(origin) = h.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return false };
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    match url::Url::parse(origin) {
        Ok(u) => {
            let o = match u.port() {
                Some(p) => format!("{}:{p}", u.host_str().unwrap_or("")),
                None => u.host_str().unwrap_or("").to_string(),
            };
            o.to_lowercase() != host
        }
        Err(_) => true,
    }
}

async fn same_origin(State(_): State<AppRef>, req: Request, next: Next) -> Response {
    if req.method() != axum::http::Method::GET && foreign_origin(req.headers()) {
        return AppError::Forbidden("this request came from another site".into()).into_response();
    }
    next.run(req).await
}

/// Every /api call: a signed-in person (cookie) or the automation key, checked
/// against the access table in auth.rs.
async fn authorise(State(app): State<AppRef>, mut req: Request, next: Next) -> Response {
    let h = req.headers();
    let get = req.method() == axum::http::Method::GET;
    let given_key = h
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .or_else(|| h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")));

    let who = if let Some(given) = given_key {
        match app.cfg.api_key() {
            Some(key) if same_bytes(given, &key) => {
                Identity { username: "api".into(), name: "Automation key".into(), role: Role::Automation, user_id: None, must_change_password: false }
            }
            _ => return AppError::Unauthorized("that API key is not right".into()).into_response(),
        }
    } else {
        let Some(token) = cookie(h) else {
            return AppError::Unauthorized("sign in first".into()).into_response();
        };
        let background = h.contains_key("x-background");
        let who = match auth::resolve(&app, &token, !background) {
            Ok(Some(w)) => w,
            Ok(None) => return AppError::Unauthorized("your session has ended; sign in again".into()).into_response(),
            Err(e) => return e.into_response(),
        };
        if !get {
            let sent = h.get("x-csrf-token").and_then(|v| v.to_str().ok()).unwrap_or("");
            if foreign_origin(h) || !same_bytes(sent, &auth::csrf_for(&token)) {
                return AppError::Forbidden("the security token is missing or wrong; reload the page".into()).into_response();
            }
        }
        if who.must_change_password {
            return AppError::Forbidden("set your own password first".into()).into_response();
        }
        who
    };
    let path = req.uri().path().trim_start_matches("/api").to_string();
    if !auth::allowed(who.role, req.method(), &path) {
        let msg = format!("your role ({}) does not allow this", who.role.as_str());
        if !get {
            let _ = app.db.with(|c| crate::db::audit(c, &who.username, "access.refused", None, &format!("{} {path}", req.method())));
        }
        return AppError::Forbidden(msg).into_response();
    }
    req.extensions_mut().insert(who);
    next.run(req).await
}

// ----- signing in --------------------------------------------------------------

fn session_cookie(app: &AppRef, token: &str, max_age: i64) -> String {
    let secure = if app.cfg.public_url().starts_with("https://") { "; Secure" } else { "" };
    format!("{}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}", auth::COOKIE)
}

fn signed_in(app: &AppRef, token: &str) -> Response {
    ([(header::SET_COOKIE, session_cookie(app, token, app.cfg.security.session_hours * 3600))], Json(json!({"ok": true}))).into_response()
}

async fn auth_state(State(app): State<AppRef>, headers: HeaderMap) -> R<Json<Value>> {
    let network = !crate::is_loopback(&app.cfg.server.bind);
    if auth::setup_required(&app.db).map_err(ise)? {
        return Ok(Json(json!({"setup_required": true, "setup_needs_key": network, "version": env!("CARGO_PKG_VERSION")})));
    }
    let token = cookie(&headers);
    let who = match &token {
        Some(t) => auth::resolve(&app, t, false)?,
        None => None,
    };
    Ok(Json(json!({
        "setup_required": false,
        "version": env!("CARGO_PKG_VERSION"),
        "firm": app.cfg.digest.firm_name,
        "user": who.as_ref().map(|w| json!({"username": w.username, "name": w.name, "role": w.role, "must_change_password": w.must_change_password})),
        "csrf": who.as_ref().and(token.as_deref()).map(auth::csrf_for),
    })))
}

#[derive(Deserialize)]
struct SetupReq {
    #[serde(flatten)]
    user: auth::NewUser,
    #[serde(default)]
    key: String,
}

/// First start: makes the admin. On a network address the caller must also know
/// the API key, so a stranger cannot claim a fresh install.
async fn auth_setup(State(app): State<AppRef>, Json(b): Json<SetupReq>) -> R<Response> {
    if !crate::is_loopback(&app.cfg.server.bind) && !app.cfg.api_key().is_some_and(|k| same_bytes(&k, b.key.trim())) {
        return Err(AppError::Forbidden("enter the DIGENT_API_KEY of this server to create the first admin".into()));
    }
    let (name, pw) = (b.user.username.clone(), b.user.password.clone());
    auth::create_user(&app, b.user, "setup", true).await?;
    let t = auth::login(&app, &name, pw).await?;
    Ok(signed_in(&app, &t))
}

#[derive(Deserialize)]
struct LoginReq {
    username: String,
    password: String,
}

async fn auth_login(State(app): State<AppRef>, Json(b): Json<LoginReq>) -> R<Response> {
    let t = auth::login(&app, &b.username, b.password).await?;
    Ok(signed_in(&app, &t))
}

async fn auth_logout(State(app): State<AppRef>, headers: HeaderMap) -> R<Response> {
    if let Some(t) = cookie(&headers) {
        auth::logout(&app, &t)?;
    }
    Ok(([(header::SET_COOKIE, session_cookie(&app, "", 0))], Json(json!({"ok": true}))).into_response())
}

#[derive(Deserialize)]
struct PasswordReq {
    current: String,
    new: String,
}

async fn auth_password(State(app): State<AppRef>, headers: HeaderMap, Json(b): Json<PasswordReq>) -> R<Response> {
    let token = cookie(&headers).ok_or_else(|| AppError::Unauthorized("sign in first".into()))?;
    let who = auth::resolve(&app, &token, true)?.ok_or_else(|| AppError::Unauthorized("your session has ended; sign in again".into()))?;
    let sent = headers.get("x-csrf-token").and_then(|v| v.to_str().ok()).unwrap_or("");
    if !same_bytes(sent, &auth::csrf_for(&token)) {
        return Err(AppError::Forbidden("the security token is missing or wrong; reload the page".into()));
    }
    let t = auth::change_own_password(&app, &who, b.current, b.new).await?;
    Ok(signed_in(&app, &t))
}

// ----- users and settings (admin) -----------------------------------------------

async fn list_users(State(app): State<AppRef>) -> R<Json<Value>> {
    Ok(Json(json!(auth::list_users(&app.db).map_err(ise)?)))
}

async fn add_user(State(app): State<AppRef>, Extension(who): Extension<Identity>, Json(b): Json<auth::NewUser>) -> R<Json<Value>> {
    Ok(Json(json!(auth::create_user(&app, b, &who.username, false).await?)))
}

async fn edit_user(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<i64>, Json(b): Json<auth::EditUser>) -> R<Json<Value>> {
    Ok(Json(json!(auth::edit_user(&app, id, &b, &who.username)?)))
}

#[derive(Deserialize)]
struct AdminPassword {
    password: String,
}

async fn admin_set_password(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<i64>, Json(b): Json<AdminPassword>) -> R<Json<Value>> {
    auth::set_password(&app, id, b.password, true, &who.username).await?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct SecuritySettings {
    second_person: bool,
}

async fn security_settings(State(app): State<AppRef>, Extension(who): Extension<Identity>, Json(b): Json<SecuritySettings>) -> R<Json<Value>> {
    let v = if b.second_person { "on" } else { "off" };
    app.db
        .tx(|c| {
            crate::db::meta_set(c, "second_person", v)?;
            crate::db::audit(c, &who.username, "settings.second_person", None, v)
        })
        .map_err(ise)?;
    Ok(Json(json!({"second_person": b.second_person})))
}

// ----- hand checks ----------------------------------------------------------------

async fn intake_parse(State(app): State<AppRef>, Json(b): Json<intake::ParseReq>) -> R<Json<Value>> {
    Ok(Json(json!({"rows": intake::parse(&app, &b)?})))
}

async fn intake_check(State(app): State<AppRef>, Extension(who): Extension<Identity>, Json(b): Json<intake::CheckReq>) -> R<Json<Value>> {
    Ok(Json(json!(intake::check(&app, &b, &who.username)?)))
}

async fn dashboard(State(app): State<AppRef>, Extension(who): Extension<Identity>) -> R<Json<Value>> {
    Ok(Json(crate::dashboard::build(&app, who.role)?))
}

async fn audit_verify(State(app): State<AppRef>) -> R<Json<Value>> {
    Ok(Json(json!(app.db.with(crate::db::verify_audit).map_err(ise)?)))
}

/// Screenshots for the help pages, built into the program.
async fn help_image(Path(name): Path<String>) -> Response {
    match crate::help_images::get(&name) {
        Some(b) => ([(header::CONTENT_TYPE, "image/webp")], b).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

// ----- status & runs --------------------------------------------------------

async fn status(State(app): State<AppRef>, Extension(who): Extension<Identity>) -> R<Json<Value>> {
    let (last_run, counts): (Option<Value>, Value) = app
        .db
        .with(|c| {
            let last = c
                .query_row(
                    "SELECT id, trigger, started_at, finished_at, status, sources_ok, sources_failed, new_items, digest_id, error
                     FROM runs ORDER BY started_at DESC LIMIT 1",
                    [],
                    |r| {
                        Ok(json!({"id": r.get::<_, String>(0)?, "trigger": r.get::<_, String>(1)?, "started_at": r.get::<_, String>(2)?,
                            "finished_at": r.get::<_, Option<String>>(3)?, "status": r.get::<_, String>(4)?,
                            "sources_ok": r.get::<_, i64>(5)?, "sources_failed": r.get::<_, i64>(6)?, "new_items": r.get::<_, i64>(7)?,
                            "digest_id": r.get::<_, Option<String>>(8)?, "error": r.get::<_, Option<String>>(9)?}))
                    },
                )
                .ok();
            let n = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
            let counts = json!({
                "sources": n("SELECT COUNT(*) FROM sources WHERE enabled = 1 AND kind != 'manual'"),
                "items": n("SELECT COUNT(*) FROM items WHERE baseline = 0"),
                "seniors": n("SELECT COUNT(*) FROM recipients WHERE role = 'senior' AND active = 1"),
                "clients": n("SELECT COUNT(*) FROM recipients WHERE role = 'client' AND active = 1"),
                "pending_review": n("SELECT COUNT(*) FROM digests WHERE status = 'PendingReview'"),
            });
            Ok((last, counts))
        })
        .map_err(ise)?;
    let current = hitl::list(&app, 10)?
        .into_iter()
        .find(|d| d.status != "Superseded")
        .map(|d| json!({"id": d.id, "status": d.status, "subject": d.subject, "included": d.included, "total": d.total,
                        "created_at": d.created_at, "decided_by": d.decided_by, "sent_at": d.sent_at}));
    let cfg = &app.cfg;
    let second_person = app.db.with(|c| Ok(hitl::second_person_required(c))).map_err(ise)?;
    // Mail, folder and integration details are for the admin.
    if who.role != Role::Admin {
        return Ok(Json(json!({
            "version": env!("CARGO_PKG_VERSION"), "running": app.run_lock.try_lock().is_err(), "last_run": last_run,
            "current_digest": current, "counts": counts,
            "next_run": scheduler::next_run(&app).map(|d| d.with_timezone(&app.tz).format("%a %d %b %Y, %H:%M %Z").to_string()),
        })));
    }
    Ok(Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "running": app.run_lock.try_lock().is_err(),
        "last_run": last_run,
        "current_digest": current,
        "counts": counts,
        "next_run": scheduler::next_run(&app).map(|d| d.with_timezone(&app.tz).format("%a %d %b %Y, %H:%M %Z").to_string()),
        "config": {
            "public_url": cfg.public_url(),
            "schedule": {"enabled": cfg.schedule.enabled, "cron": cfg.schedule.cron, "timezone": cfg.schedule.timezone, "auto_submit": cfg.schedule.auto_submit},
            "on_approval": cfg.digest.on_approval,
            "client_channel": cfg.digest.client_channel,
            "mail": mailer::transport_label(cfg),
            "mail_from": cfg.smtp.from,
            "smtp_password_set": cfg.smtp_password().is_some(),
            "power_automate_webhook": cfg.webhook_url().is_some(),
            "power_automate_folder": cfg.automation.outbox_dir,
            "api_key_required": cfg.api_key().is_some(),
            "youtube_key_set": cfg.youtube().key.is_some(),
            "mcp_on": cfg.mcp_key().is_some(),
            "mcp_may_start_reading": cfg.automation.mcp_may_start_reading,
            "drive_url_set": cfg.apps_script_url().is_some(),
            "drive_secret_set": cfg.apps_script_secret().is_some(),
            "extra_ca_file": cfg.fetch.extra_ca_file,
            "allow_private_hosts": cfg.fetch.allow_private_hosts,
            "second_person": second_person,
            "session_idle_minutes": cfg.security.session_idle_minutes,
            "session_hours": cfg.security.session_hours,
            "bind": cfg.server.bind,
            "https": cfg.public_url().starts_with("https://"),
            "review_link_valid_hours": cfg.digest.review_link_valid_hours,
            "lookback_days": cfg.digest.lookback_days,
            "data_dir": app.data_dir.display().to_string(),
        }
    })))
}

async fn list_runs(State(app): State<AppRef>) -> R<Json<Value>> {
    let rows = app
        .db
        .with(|c| {
            let mut st = c.prepare(
                "SELECT id, trigger, started_at, finished_at, status, sources_ok, sources_failed, new_items, digest_id, error
                 FROM runs ORDER BY started_at DESC LIMIT 30",
            )?;
            let v = st
                .query_map([], |r| {
                    Ok(json!({"id": r.get::<_, String>(0)?, "trigger": r.get::<_, String>(1)?, "started_at": r.get::<_, String>(2)?,
                        "finished_at": r.get::<_, Option<String>>(3)?, "status": r.get::<_, String>(4)?,
                        "sources_ok": r.get::<_, i64>(5)?, "sources_failed": r.get::<_, i64>(6)?, "new_items": r.get::<_, i64>(7)?,
                        "digest_id": r.get::<_, Option<String>>(8)?, "error": r.get::<_, Option<String>>(9)?}))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(v)
        })
        .map_err(ise)?;
    Ok(Json(json!(rows)))
}

#[derive(Deserialize)]
struct RunReq {
    #[serde(default)]
    submit: bool,
    #[serde(default)]
    wait: bool,
}

/// Starts a fetch-and-compile run. `wait: true` blocks until it finishes
/// (handy for Power Automate); otherwise it returns at once.
async fn start_run(State(app): State<AppRef>, Extension(who): Extension<Identity>, body: Option<Json<RunReq>>) -> R<Response> {
    let req = body.map(|b| b.0).unwrap_or(RunReq { submit: false, wait: false });
    let trigger = format!("manual:{}", who.username);
    if req.wait {
        let s = pipeline::run(&app, &trigger, req.submit).await?;
        return Ok(Json(json!(s)).into_response());
    }
    if app.run_lock.try_lock().is_err() {
        return Err(AppError::Conflict("a run is already in progress".into()));
    }
    let app2 = app.clone();
    tokio::spawn(async move {
        if let Err(e) = pipeline::run(&app2, &trigger, req.submit).await {
            tracing::error!("run failed: {e}");
        }
    });
    Ok((StatusCode::ACCEPTED, Json(json!({"started": true}))).into_response())
}

// ----- sources ---------------------------------------------------------------

async fn list_sources(State(app): State<AppRef>) -> R<Json<Value>> {
    Ok(Json(json!(sources::list(&app.db).map_err(ise)?)))
}

async fn save_source(State(app): State<AppRef>, Extension(who): Extension<Identity>, Json(s): Json<SourceInput>) -> R<Json<Value>> {
    s.validate().map_err(|e| AppError::BadRequest(format!("{e:#}")))?;
    sources::upsert(&app.db, &s, &who.username).map_err(ise)?;
    Ok(Json(json!(sources::get(&app.db, &s.id).map_err(ise)?)))
}

async fn delete_source(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<String>) -> R<Json<Value>> {
    sources::delete(&app.db, &id, &who.username).map_err(|e| AppError::NotFound(format!("{e:#}")))?;
    Ok(Json(json!({"deleted": id})))
}

async fn test_source(State(app): State<AppRef>, Json(s): Json<SourceInput>) -> R<Json<Value>> {
    s.validate().map_err(|e| AppError::BadRequest(format!("{e:#}")))?;
    let out = fetch::preview(&app.http, &s).await;
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
struct DetectReq {
    url: String,
}

/// Looks at one address and proposes how to read it. Saves nothing.
async fn detect_source(State(app): State<AppRef>, Json(b): Json<DetectReq>) -> R<Json<Value>> {
    let url = url::Url::parse(b.url.trim())
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        .ok_or_else(|| AppError::BadRequest("enter the full address, starting with https://".into()))?;
    let probe = SourceInput {
        id: "probe".into(),
        name: "probe".into(),
        category: "Other".into(),
        url: url.to_string(),
        page_url: String::new(),
        kind: "html".into(),
        item_selector: String::new(),
        link_selector: String::new(),
        include_pattern: String::new(),
        exclude_pattern: String::new(),
        enabled: true,
        notes: String::new(),
        json: Default::default(),
    };
    let out = fetch::fetch_source(&app.http, &probe).await;
    let base = out.final_url.as_deref().and_then(|u| url::Url::parse(u).ok()).unwrap_or_else(|| url.clone());
    let blocked = matches!(out.status, fetch::FetchStatus::Blocked);
    let mut analysis = match (&out.body, blocked) {
        (Some(body), false) if out.http_status.is_some_and(|c| (200..300).contains(&c)) => crate::detect::analyse(body, &base),
        _ => crate::detect::Analysis::default(),
    };
    // A feed the page advertises beats anything scraped from it: check it and put it first.
    for feed in analysis.feed_links.clone().into_iter().take(2) {
        let mut f = probe.clone();
        f.url = feed.clone();
        f.kind = "rss".into();
        let fo = fetch::fetch_source(&app.http, &f).await;
        if !fo.items.is_empty() {
            let n = fo.items.len();
            let dated = fo.items.iter().filter(|i| i.published.is_some()).count();
            analysis.suggestions.insert(
                0,
                crate::detect::Suggestion {
                    kind: "rss".into(),
                    url: feed,
                    item_selector: String::new(),
                    json: Default::default(),
                    found: n,
                    dated,
                    note: format!("The page advertises a feed with {n} entries. Feeds rarely break when a site is redesigned."),
                    items: fo.items,
                },
            );
        }
    }
    let advice = if blocked {
        Some("The portal refused automated requests. Digent does not get around that. Use Add a hand check instead: Digent reminds you each week, and reads the list you copy from your browser.".to_string())
    } else if out.http_status.is_none() || !out.http_status.is_some_and(|c| (200..300).contains(&c)) {
        Some(format!("Could not load the page: {}", out.error.clone().unwrap_or_default()))
    } else if analysis.suggestions.is_empty() {
        let text = out.body.as_deref().map(String::from_utf8_lossy).unwrap_or_default();
        Some(if fetch::looks_js_only(&text) {
            "This page is drawn by JavaScript, so its list is not in the page itself. Open it in Chrome or Edge, press F12, choose Network and then Fetch/XHR, reload, and click the request that holds the list. Paste that request's address here.".into()
        } else {
            "No list of notices was found on this page. Try the page that lists the notifications or circulars themselves.".into()
        })
    } else {
        None
    };
    for s in &mut analysis.suggestions {
        s.items.truncate(15);
    }
    Ok(Json(json!({
        "status": out.status,
        "http_status": out.http_status,
        "advice": advice,
        "page_title": analysis.page_title,
        "suggestions": analysis.suggestions,
        "proposed": {
            "id": crate::detect::guess_id(&base),
            "name": analysis.page_title.split(" | ").next().and_then(|t| t.split(" - ").next()).and_then(|t| t.split(" : ").next()).unwrap_or("").trim().chars().take(80).collect::<String>(),
            "category": crate::detect::guess_category(&base),
        }
    })))
}

#[derive(Deserialize)]
struct ChannelReq {
    q: String,
}

/// YouTube channels for an address, an @handle or a name.
async fn find_channels(State(app): State<AppRef>, Json(b): Json<ChannelReq>) -> R<Json<Value>> {
    let q = b.q.trim();
    if q.len() < 2 || q.len() > 200 {
        return Err(AppError::BadRequest("type the channel's name, @handle or address".into()));
    }
    let found = crate::youtube::lookup(&app.http, q).await.map_err(|e| AppError::BadRequest(format!("{e:#}")))?;
    Ok(Json(json!(found)))
}

// ----- notices and categories --------------------------------------------------

async fn find_notices(State(app): State<AppRef>, Query(f): Query<crate::notices::Filter>) -> R<Json<Value>> {
    Ok(Json(crate::notices::find(&app, &f)?))
}

#[derive(Deserialize)]
struct NameReq {
    name: String,
}

async fn move_notice(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<i64>, Json(b): Json<NameReq>) -> R<Json<Value>> {
    Ok(Json(json!({"category": crate::notices::classify(&app, id, &b.name, &who.username)?})))
}

async fn get_transcript(State(app): State<AppRef>, Path(id): Path<i64>) -> R<Json<Value>> {
    Ok(Json(crate::notices::transcript(&app, id)?))
}

#[derive(Deserialize)]
struct TextReq {
    text: String,
}

async fn set_transcript(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<i64>, Json(b): Json<TextReq>) -> R<Json<Value>> {
    crate::notices::set_transcript(&app, id, &b.text, &who.username)?;
    Ok(Json(crate::notices::transcript(&app, id)?))
}

async fn list_categories(State(app): State<AppRef>) -> R<Json<Value>> {
    Ok(Json(json!(crate::categories::list(&app.db).map_err(ise)?)))
}

async fn add_category(State(app): State<AppRef>, Extension(who): Extension<Identity>, Json(b): Json<NameReq>) -> R<Json<Value>> {
    Ok(Json(json!({"name": crate::categories::add(&app, &b.name, &who.username)?})))
}

#[derive(Deserialize)]
struct RenameReq {
    from: String,
    to: String,
}

async fn rename_category(State(app): State<AppRef>, Extension(who): Extension<Identity>, Json(b): Json<RenameReq>) -> R<Json<Value>> {
    crate::categories::rename(&app, &b.from, &b.to, &who.username)?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct OrderReq {
    names: Vec<String>,
}

async fn order_categories(State(app): State<AppRef>, Extension(who): Extension<Identity>, Json(b): Json<OrderReq>) -> R<Json<Value>> {
    crate::categories::reorder(&app, &b.names, &who.username)?;
    Ok(Json(json!({"ok": true})))
}

async fn remove_category(State(app): State<AppRef>, Extension(who): Extension<Identity>, Json(b): Json<NameReq>) -> R<Json<Value>> {
    crate::categories::remove(&app, &b.name, &who.username)?;
    Ok(Json(json!({"ok": true})))
}

async fn export_sources(State(app): State<AppRef>) -> R<Response> {
    let text = sources::export_toml(&app.db).map_err(ise)?;
    Ok((
        [(header::CONTENT_TYPE, "application/toml; charset=utf-8"), (header::CONTENT_DISPOSITION, "attachment; filename=\"digent-sources.toml\"")],
        text,
    )
        .into_response())
}

#[derive(Deserialize)]
struct ImportReq {
    text: String,
}

async fn import_sources(State(app): State<AppRef>, Extension(who): Extension<Identity>, Json(b): Json<ImportReq>) -> R<Json<Value>> {
    let names = sources::import_toml(&app.db, &b.text, &who.username).map_err(|e| AppError::BadRequest(format!("{e:#}")))?;
    Ok(Json(json!({"imported": names})))
}

// ----- digests -----------------------------------------------------------------

async fn list_digests(State(app): State<AppRef>) -> R<Json<Value>> {
    let list: Vec<Value> = hitl::list(&app, 60)?
        .into_iter()
        .map(|d| {
            json!({"id": d.id, "revision": d.revision, "status": d.status, "subject": d.subject, "included": d.included,
                   "total": d.total, "created_at": d.created_at, "decided_by": d.decided_by, "sent_at": d.sent_at,
                   "digest_sha256": d.digest_sha256})
        })
        .collect();
    Ok(Json(json!(list)))
}

async fn compile_now(State(app): State<AppRef>, Extension(who): Extension<Identity>) -> R<Json<Value>> {
    let id = pipeline::compile(&app, None, &who.username)?;
    Ok(Json(json!(hitl::get(&app, &id)?)))
}

async fn get_digest(State(app): State<AppRef>, Path(id): Path<String>) -> R<Json<Value>> {
    let d = hitl::get(&app, &id)?;
    let (dispatches, audit) = app
        .db
        .with(|c| {
            let mut st = c.prepare("SELECT stage, channel, recipients, status, detail, at FROM dispatches WHERE digest_id = ?1 ORDER BY at")?;
            let disp = st
                .query_map([&id], |r| {
                    Ok(json!({"stage": r.get::<_, String>(0)?, "channel": r.get::<_, String>(1)?, "recipients": r.get::<_, i64>(2)?,
                              "status": r.get::<_, String>(3)?, "detail": r.get::<_, String>(4)?, "at": r.get::<_, String>(5)?}))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut st = c.prepare("SELECT at, actor, action, detail FROM audit_log WHERE digest_id = ?1 ORDER BY id")?;
            let aud = st
                .query_map([&id], |r| {
                    Ok(json!({"at": r.get::<_, String>(0)?, "actor": r.get::<_, String>(1)?, "action": r.get::<_, String>(2)?, "detail": r.get::<_, String>(3)?}))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok((disp, aud))
        })
        .map_err(ise)?;
    // Which of the items are videos with a transcript on record.
    let ids: Vec<i64> = d.payload.sections.iter().flat_map(|s| &s.items).map(|i| i.item_id).collect();
    let with_text: Vec<i64> = app
        .db
        .with(|c| {
            let mut st = c.prepare("SELECT 1 FROM transcripts WHERE item_id = ?1")?;
            ids.into_iter().filter_map(|i| st.exists([i]).map(|y| y.then_some(i)).transpose()).collect::<rusqlite::Result<_>>().map_err(Into::into)
        })
        .map_err(ise)?;
    let mut v = json!(d);
    v["transcripts"] = json!(with_text);
    v["dispatches"] = json!(dispatches);
    v["audit"] = json!(audit);
    Ok(Json(v))
}

#[derive(Deserialize)]
struct PreviewQ {
    audience: Option<String>,
    format: Option<String>,
}

async fn preview_digest(State(app): State<AppRef>, Path(id): Path<String>, Query(q): Query<PreviewQ>) -> R<Response> {
    let d = hitl::get(&app, &id)?;
    let aud = if q.audience.as_deref() == Some("review") { Audience::Review } else { Audience::Client };
    if q.format.as_deref() == Some("text") {
        return Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], render_text(&d.payload, aud, None)).into_response());
    }
    Ok(Html(new_tab(&render_html(&d.payload, aud, None))).into_response())
}

/// Links in a preview open in a new tab, not inside the frame.
fn new_tab(html: &str) -> String {
    html.replace("<a href=", "<a target=\"_blank\" rel=\"noopener noreferrer\" href=")
}

async fn review_preview(State(app): State<AppRef>, Path(token): Path<String>) -> R<Response> {
    let info = hitl::inspect_token(&app, &token)?;
    if let Some(problem) = info.problem {
        return Err(AppError::Forbidden(problem));
    }
    let d = hitl::get(&app, &info.digest_id)?;
    Ok(Html(new_tab(&render_html(&d.payload, Audience::Review, None))).into_response())
}

#[derive(Deserialize)]
struct ToggleReq {
    included: Option<bool>,
    /// A passage from the video's transcript; empty takes it off.
    quote: Option<String>,
}

async fn toggle_item(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path((id, item_id)): Path<(String, i64)>, Json(b): Json<ToggleReq>) -> R<Json<Value>> {
    let d = match (b.included, b.quote) {
        (Some(on), None) => hitl::set_item_included(&app, &id, item_id, on, &who.username)?,
        (None, Some(q)) => hitl::set_quote(&app, &id, item_id, &q, &who.username)?,
        _ => return Err(AppError::BadRequest("send either included or quote".into())),
    };
    Ok(Json(json!(d)))
}

#[derive(Deserialize)]
struct AskReq {
    q: String,
}

async fn ask(State(app): State<AppRef>, Extension(who): Extension<Identity>, Json(b): Json<AskReq>) -> R<Json<Value>> {
    Ok(Json(json!(crate::bot::ask(&app, &b.q, &who.username)?)))
}

async fn ask_unanswered(State(app): State<AppRef>) -> R<Json<Value>> {
    Ok(Json(json!(crate::bot::unanswered(&app)?)))
}

async fn ask_knowledge(State(app): State<AppRef>) -> R<Json<Value>> {
    Ok(Json(json!(crate::bot::knowledge(&app))))
}

async fn add_item(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<String>, Json(b): Json<hitl::ManualItem>) -> R<Json<Value>> {
    Ok(Json(json!(hitl::add_manual_item(&app, &id, &b, &who.username)?)))
}

#[derive(Deserialize)]
struct NoteReq {
    note: String,
}

async fn set_note(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<String>, Json(b): Json<NoteReq>) -> R<Json<Value>> {
    Ok(Json(json!(hitl::set_note(&app, &id, &b.note, &who.username)?)))
}

async fn submit(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(hitl::submit(&app, &id, &who.username).await?)))
}

async fn recall(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(hitl::recall(&app, &id, &who.username)?)))
}

async fn resend_review(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(hitl::send_review_requests(&app, &id, &who.username).await?)))
}

#[derive(Deserialize)]
struct DecisionReq {
    decision: String,
    digest_sha256: String,
    #[serde(default)]
    reviewer: String,
    #[serde(default)]
    note: String,
}

/// Decision made in the app by the signed-in reviewer, or by Power Automate with
/// the API key. The caller must echo the hash it reviewed. A signed-in person
/// always decides as themselves; the key must name a known reviewer.
async fn decide(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<String>, Json(b): Json<DecisionReq>) -> R<Json<Value>> {
    let dec = Decision::parse(&b.decision).ok_or_else(|| AppError::BadRequest("decision must be 'approve' or 'reject'".into()))?;
    let (key, label, via) = if who.role == Role::Automation {
        let r = b.reviewer.trim().to_lowercase();
        if !auth::is_known_reviewer(&app, &r)? {
            return Err(AppError::Forbidden(format!("'{r}' is not an active senior reviewer in Digent")));
        }
        (r.clone(), r, "api key")
    } else {
        (who.username.clone(), format!("{} ({})", who.name, who.username), "signed in")
    };
    Ok(Json(json!(hitl::decide(&app, &id, &b.digest_sha256, dec, &key, &label, &b.note, via, None).await?)))
}

async fn release(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(hitl::release(&app, &id, &who.username).await?)))
}

async fn mark_forwarded(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(hitl::mark_forwarded(&app, &id, &who.username)?)))
}

async fn revise(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<String>) -> R<Json<Value>> {
    let new_id = hitl::revise(&app, &id, &who.username)?;
    Ok(Json(json!(hitl::get(&app, &new_id)?)))
}

// ----- recipients ------------------------------------------------------------

async fn list_recipients(State(app): State<AppRef>) -> R<Json<Value>> {
    Ok(Json(json!(recipients::list(&app.db).map_err(ise)?)))
}

#[derive(Deserialize)]
struct AddRecipients {
    role: String,
    text: String,
}

async fn add_recipients(State(app): State<AppRef>, Extension(who): Extension<Identity>, Json(b): Json<AddRecipients>) -> R<Json<Value>> {
    if b.role != "client" {
        admin_for_seniors(&who)?;
    }
    let r = recipients::add_bulk(&app.db, &b.role, &b.text, &who.username).map_err(|e| AppError::BadRequest(format!("{e:#}")))?;
    Ok(Json(json!(r)))
}

#[derive(Deserialize)]
struct UpdateRecipient {
    active: bool,
}

/// Otherwise a worker could name their own address as a reviewer and approve.
fn admin_for_seniors(who: &Identity) -> R<()> {
    if who.role == Role::Admin {
        return Ok(());
    }
    Err(AppError::Forbidden("only an admin can change senior reviewers".into()))
}

fn guard_recipient(app: &AppRef, who: &Identity, id: i64) -> R<()> {
    let senior = app
        .db
        .with(|c| Ok(c.query_row("SELECT role = 'senior' FROM recipients WHERE id = ?1", [id], |r| r.get::<_, bool>(0)).unwrap_or(false)))
        .map_err(ise)?;
    if senior { admin_for_seniors(who) } else { Ok(()) }
}

async fn update_recipient(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<i64>, Json(b): Json<UpdateRecipient>) -> R<Json<Value>> {
    guard_recipient(&app, &who, id)?;
    recipients::set_active(&app.db, id, b.active, &who.username).map_err(|e| AppError::NotFound(format!("{e:#}")))?;
    Ok(Json(json!({"ok": true})))
}

async fn delete_recipient(State(app): State<AppRef>, Extension(who): Extension<Identity>, Path(id): Path<i64>) -> R<Json<Value>> {
    guard_recipient(&app, &who, id)?;
    recipients::delete(&app.db, id, &who.username).map_err(|e| AppError::NotFound(format!("{e:#}")))?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct TestMail {
    to: String,
}

async fn test_mail(State(app): State<AppRef>, Json(b): Json<TestMail>) -> R<Json<Value>> {
    let to = vec![b.to.trim().to_string()];
    let html = "<p style=\"font-family:Arial\">This is a test message from Digent. Mail settings work.</p>";
    let r = mailer::send(
        &app.cfg,
        &app.data_dir,
        &mailer::Outgoing { to: &to, bcc: &[], subject: "Digent test message", html, text: "This is a test message from Digent. Mail settings work." },
    )
    .await
    .map_err(|e| AppError::BadRequest(format!("{e:#}")))?;
    Ok(Json(json!({"result": r})))
}

async fn audit_log(State(app): State<AppRef>) -> R<Json<Value>> {
    let rows = app
        .db
        .with(|c| {
            let mut st = c.prepare("SELECT at, actor, action, digest_id, detail FROM audit_log ORDER BY id DESC LIMIT 300")?;
            let v = st
                .query_map([], |r| {
                    Ok(json!({"at": r.get::<_, String>(0)?, "actor": r.get::<_, String>(1)?, "action": r.get::<_, String>(2)?,
                              "digest_id": r.get::<_, Option<String>>(3)?, "detail": r.get::<_, String>(4)?}))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(v)
        })
        .map_err(ise)?;
    Ok(Json(json!(rows)))
}

// ----- senior review page (token in the URL is the credential) ---------------

#[derive(Deserialize)]
struct ReviewQ {
    decision: Option<String>,
}

fn page(title: &str, body: &str) -> Html<String> {
    Html(format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{}</title><link rel=\"icon\" href=\"/favicon.svg\"><link rel=\"stylesheet\" href=\"/app.css\"></head><body class=\"review-body\"><main class=\"review\">{}</main></body></html>",
        esc(title),
        body
    ))
}

async fn review_page(State(app): State<AppRef>, Path(token): Path<String>, Query(q): Query<ReviewQ>) -> Response {
    let info = match hitl::inspect_token(&app, &token) {
        Ok(i) => i,
        Err(e) => return (StatusCode::NOT_FOUND, page("Review link", &format!("<h1>Review link</h1><p class=\"notice bad\">{}</p>", esc(&e.to_string())))).into_response(),
    };
    let d = match hitl::get(&app, &info.digest_id) {
        Ok(d) => d,
        Err(e) => return e.into_response(),
    };
    // A used or expired link shows neither the form nor the digest.
    if let Some(problem) = &info.problem {
        let body = format!("<h1>Review link</h1><p class=\"notice bad\">{}</p><p>To read this digest again, sign in to Digent.</p>", esc(problem));
        return (StatusCode::GONE, page("Review link", &body)).into_response();
    }
    let pre = q.decision.as_deref().and_then(Decision::parse);
    let form = format!(
            "<form method=\"post\" class=\"decision\">\
               <input type=\"hidden\" name=\"digest_sha256\" value=\"{sha}\">\
               <fieldset><legend>Your decision</legend>\
                 <label class=\"choice\"><input type=\"radio\" name=\"decision\" value=\"approve\" {a}> Approve and release to clients</label>\
                 <label class=\"choice\"><input type=\"radio\" name=\"decision\" value=\"reject\" {r}> Reject and return to the office</label>\
                 <label for=\"note\">Comments <span class=\"muted\">(required when rejecting)</span></label>\
                 <textarea id=\"note\" name=\"note\" rows=\"4\" maxlength=\"4000\"></textarea>\
                 <button type=\"submit\" class=\"btn primary\">Record decision</button>\
               </fieldset>\
               <p class=\"muted small\">Signed in by link as {who}. Version {short}. The link works once and expires {exp}.</p>\
             </form>",
            sha = esc(&d.digest_sha256),
            a = if pre == Some(Decision::Approve) { "checked" } else { "" },
            r = if pre == Some(Decision::Reject) { "checked" } else { "" },
            who = esc(&info.reviewer),
            short = &d.digest_sha256[..12],
            exp = esc(&crate::compiler::fmt_date(&info.expires_at)),
        );
    page(
        "Review digest",
        &format!(
            "<header class=\"review-head\"><div class=\"brand\">Digent</div><h1>{}</h1>\
             <p class=\"muted\">{} item(s) will go to clients. Held-back items and portals that could not be read are listed in the draft below.</p></header>\
             {form}<section class=\"preview-frame\"><iframe title=\"Digest preview\" sandbox=\"allow-popups allow-popups-to-escape-sandbox\" src=\"/review/{}/preview\"></iframe></section>",
            esc(&d.subject),
            d.included,
            esc(&token)
        ),
    )
    .into_response()
}

#[derive(Deserialize)]
struct ReviewForm {
    decision: Option<String>,
    digest_sha256: String,
    #[serde(default)]
    note: String,
}

async fn review_submit(State(app): State<AppRef>, Path(token): Path<String>, Form(f): Form<ReviewForm>) -> Response {
    let back = format!("<p><a href=\"/review/{}\">Back to the draft</a></p>", esc(&token));
    let Some(dec) = f.decision.as_deref().and_then(Decision::parse) else {
        return (StatusCode::BAD_REQUEST, page("Review", &format!("<h1>Choose approve or reject</h1>{back}"))).into_response();
    };
    let info = match hitl::inspect_token(&app, &token) {
        Ok(i) if i.usable => i,
        Ok(i) => return (StatusCode::CONFLICT, page("Review", &format!("<h1>Not recorded</h1><p class=\"notice bad\">{}</p>", esc(i.problem.as_deref().unwrap_or(""))))).into_response(),
        Err(e) => return (StatusCode::NOT_FOUND, page("Review", &format!("<h1>Not recorded</h1><p class=\"notice bad\">{}</p>", esc(&e.to_string())))).into_response(),
    };
    match hitl::decide(&app, &info.digest_id, &f.digest_sha256, dec, &info.reviewer, &info.reviewer, &f.note, "email link", Some(&token)).await {
        Ok(out) => {
            let mut extra = String::new();
            if let Some(rep) = &out.release {
                if !rep.failed.is_empty() {
                    extra = format!("<p class=\"notice bad\">Some deliveries failed: {}</p>", esc(&rep.failed.join("; ")));
                }
            }
            page(
                "Decision recorded",
                &format!(
                    "<h1>{}</h1><p class=\"notice good\">{}</p>{extra}<p class=\"muted\">Recorded for {} at {} (UTC). You can close this page.</p>",
                    if dec == Decision::Approve { "Approved" } else { "Rejected" },
                    esc(&out.next_step),
                    esc(&info.reviewer),
                    crate::db::now_utc()
                ),
            )
            .into_response()
        }
        Err(e) => {
            let code = match e {
                AppError::BadRequest(_) => StatusCode::BAD_REQUEST,
                AppError::Forbidden(_) => StatusCode::FORBIDDEN,
                AppError::NotFound(_) => StatusCode::NOT_FOUND,
                AppError::Conflict(_) => StatusCode::CONFLICT,
                AppError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
                AppError::TooMany(_) => StatusCode::TOO_MANY_REQUESTS,
                AppError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
            };
            (code, page("Review", &format!("<h1>Not recorded</h1><p class=\"notice bad\">{}</p>{back}", esc(&e.to_string())))).into_response()
        }
    }
}
