use crate::backup;
use crate::config::{normalize_email, Config};
use crate::db;
use crate::inventory::{Inventory, InventorySummary};
use crate::models::User;
use crate::probe::Authority;
use crate::ssh_config::validate_inventory;
use crate::ssh_import;
use crate::topology::{export_plantuml, TopologyEdge, TopologyNode, TopologyResponse};
use anyhow::{anyhow, Result};
use axum::{
    extract::{Path as AxumPath, Query, Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::IntoResponse,
    routing::{get, post, put},
    Extension, Json, Router,
};
use lettre::{
    message::Mailbox, transport::smtp::authentication::Credentials, AsyncSmtpTransport,
    AsyncTransport, Message, Tokio1Executor,
};
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::process::Command;
use tokio::sync::RwLock;
use tower_http::services::{ServeDir, ServeFile};

#[derive(Clone)]
struct AppState {
    repo: PathBuf,
    pool: SqlitePool,
    config: Config,
    authority: Authority,
    #[cfg(test)]
    test_mailbox: Option<Arc<RwLock<Vec<(String, String)>>>>,
    probe_jobs: Arc<RwLock<BTreeMap<String, ProbeJob>>>,
    import_jobs: Arc<RwLock<BTreeMap<String, ImportJob>>>,
}

#[derive(Clone)]
struct Principal(Option<User>);

#[derive(Deserialize)]
struct UpdateSettingRequest {
    key: String,
    value: String,
}

#[derive(Deserialize)]
struct HostActionRequest {
    ids: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct ArchiveHostsRequest {
    ids: Vec<String>,
    archived: bool,
}

#[derive(Deserialize)]
struct ArchiveKeysRequest {
    keys: Vec<ArchiveKeyRef>,
    archived: bool,
}

#[derive(Deserialize)]
struct ArchiveKeyRef {
    id: String,
    source_type: String,
}

#[derive(Deserialize)]
struct ProbeStatusQuery {
    job_id: String,
}

#[derive(Deserialize)]
struct MergeHostsRequest {
    ids: Vec<String>,
    merged: MergeHostValues,
}

#[derive(Deserialize)]
struct MergeHostValues {
    alias: String,
    host_name: Option<String>,
    ssh_user: Option<String>,
    ssh_port: Option<u16>,
    identity_file: Option<String>,
    proxy_jump: Option<String>,
}

#[derive(Deserialize)]
struct CreateHostRequest {
    alias: String,
    host_name: String,
    ssh_user: Option<String>,
    ssh_port: Option<u16>,
    identity_file: Option<String>,
    proxy_jump: Option<String>,
    source_label: Option<String>,
}

#[derive(Deserialize)]
struct ProblemReportRequest {
    category: String,
    subject: String,
    details: String,
}

#[derive(Deserialize)]
struct UpdateProblemReportRequest {
    status: Option<String>,
    admin_reply: Option<String>,
    mark_read: Option<bool>,
    mark_handled: Option<bool>,
}

#[derive(Deserialize)]
struct AssistantChatRequest {
    message: String,
}

#[derive(Deserialize)]
struct AssistantFeedbackRequest {
    rating: String,
}

#[derive(Deserialize)]
struct UpsertUserKeyRequest {
    name: String,
    private_key_path: Option<String>,
    public_key: String,
}

#[derive(Deserialize)]
struct GenerateUserKeyRequest {
    name: String,
    key_type: Option<String>,
}

#[derive(Deserialize)]
struct MagicLinkRequest {
    email: String,
}

#[derive(Deserialize)]
struct VerifyRequest {
    token: String,
}

#[derive(Serialize)]
struct ApiError {
    error: String,
}

#[derive(Serialize)]
struct ConfigPreview {
    config: String,
    version: String,
    source: &'static str,
    target: &'static str,
    omitted: usize,
}

#[derive(Deserialize)]
struct DiffRequest {
    baseline: String,
    version: String,
}

#[derive(Serialize)]
struct HostGroup {
    key: String,
    label: String,
    host_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
struct NetworkInventoryResponse {
    snapshot_version: String,
    hosts: Vec<serde_json::Value>,
    interfaces: Vec<NetworkHost>,
    networks: Vec<DiscoveredNetwork>,
    routes: Vec<DiscoveredRoute>,
    vpns: Vec<DiscoveredOpenVpn>,
    router_clients: Vec<RouterClient>,
    router_topology: Vec<RouterTopologyObservation>,
}

#[derive(Debug, Clone, Serialize)]
struct DiscoveredNetwork {
    key: String,
    network_cidr: String,
    ip_family: String,
    gateway_ip: Option<String>,
    gateway_mac: Option<String>,
    host_count: usize,
    interface_count: usize,
    hosts: Vec<NetworkHost>,
    interface_kinds: Vec<String>,
    address_sources: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
struct NetworkHost {
    captured_at: String,
    network_cidr: Option<String>,
    host_id: String,
    host_alias: String,
    interface_name: String,
    ip_cidr: Option<String>,
    mac_address: Option<String>,
    address_source: Option<String>,
    interface_kind: Option<String>,
    admin_up: Option<bool>,
    link_state: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct DiscoveredRoute {
    host_id: String,
    captured_at: String,
    route_scope: Option<String>,
    table_name: Option<String>,
    metric: Option<u32>,
    host_alias: String,
    interface_name: Option<String>,
    ip_family: String,
    destination: String,
    gateway_ip: Option<String>,
    gateway_mac: Option<String>,
    route_kind: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct DiscoveredOpenVpn {
    host_id: String,
    captured_at: String,
    config_present: bool,
    tunnel_status: &'static str,
    peer_status: &'static str,
    route_status: &'static str,
    host_alias: String,
    config_path: String,
    mode: Option<String>,
    status: Option<String>,
    proto: Option<String>,
    dev: Option<String>,
    local_port: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct RouterClient {
    router_id: String,
    captured_at: String,
    device_key: Option<String>,
    router_alias: String,
    source: String,
    ip_address: Option<String>,
    mac_address: Option<String>,
    hostname: Option<String>,
    interface_name: Option<String>,
    expires_at: Option<String>,
    raw_line: String,
}

#[derive(Debug, Clone, Serialize)]
struct RouterTopologyObservation {
    router_id: String,
    captured_at: String,
    router_alias: String,
    source: String,
    local_interface: Option<String>,
    remote_chassis: Option<String>,
    remote_port: Option<String>,
    mac_address: Option<String>,
    vlan_id: Option<String>,
    raw_line: String,
}

#[derive(Debug, Clone)]
struct ParsedInterface {
    interface_name: String,
    ip_cidr: Option<String>,
    mac_address: Option<String>,
    ip_family: Option<String>,
    network_cidr: Option<String>,
    address_source: Option<String>,
    interface_kind: Option<String>,
    admin_up: Option<bool>,
    link_state: Option<String>,
}

#[derive(Debug, Clone)]
struct ParsedRoute {
    route_scope: Option<String>,
    table_name: Option<String>,
    metric: Option<u32>,
    interface_name: Option<String>,
    ip_family: String,
    destination: String,
    gateway_ip: Option<String>,
    gateway_mac: Option<String>,
    route_kind: Option<String>,
    raw_line: String,
}

#[derive(Debug, Clone)]
struct ParsedOpenVpn {
    config_path: String,
    mode: Option<String>,
    status: Option<String>,
    proto: Option<String>,
    dev: Option<String>,
    local_port: Option<String>,
}

#[derive(Debug, Clone)]
struct ParsedRouterClient {
    source: String,
    ip_address: Option<String>,
    mac_address: Option<String>,
    hostname: Option<String>,
    interface_name: Option<String>,
    expires_at: Option<String>,
    raw_line: String,
}

#[derive(Debug, Clone)]
struct ParsedRouterTopologyObservation {
    source: String,
    local_interface: Option<String>,
    remote_chassis: Option<String>,
    remote_port: Option<String>,
    mac_address: Option<String>,
    vlan_id: Option<String>,
    raw_line: String,
}

#[derive(Debug, Clone, Serialize)]
struct ProbeJob {
    id: String,
    owner_email: String,
    total: usize,
    completed: usize,
    success: usize,
    failed: usize,
    partial: usize,
    status: String,
    message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct ImportJob {
    id: String,
    owner_email: String,
    total: usize,
    completed: usize,
    imported: usize,
    failed: usize,
    missing: usize,
    outcomes: BTreeMap<String, String>,
    status: String,
    message: Option<String>,
}

#[derive(Serialize)]
struct AboutResponse {
    name: &'static str,
    chinese_name: &'static str,
    version: &'static str,
    mvp_scope: &'static str,
    auth: &'static str,
    database: &'static str,
    assistant_name: &'static str,
    assistant_scope: &'static str,
    feedback: &'static str,
}

#[derive(Serialize)]
struct SettingsResponse {
    settings: Vec<crate::models::AppSetting>,
    backup_runs: Vec<crate::models::BackupRun>,
    database_url: String,
    postgres_backup_configured: bool,
    postgres_backup_interval_seconds: u64,
    smtp_configured: bool,
    admin_email: Option<String>,
}

pub async fn serve(repo: PathBuf, bind: &str) -> Result<()> {
    let config = Config::from_env(bind);
    let pool = db::connect(&config.database_url).await?;
    if let Err(_err) = ssh_import::import_from_config(&pool, &config).await {
        tracing::warn!("startup SSH import failed");
    }
    backup::spawn_periodic_backup(pool.clone(), config.clone());

    let state = AppState {
        repo,
        pool,
        authority: Authority::load().await?,
        config,
        #[cfg(test)]
        test_mailbox: None,
        probe_jobs: Arc::new(RwLock::new(BTreeMap::new())),
        import_jobs: Arc::new(RwLock::new(BTreeMap::new())),
    };
    let app = app_router(state);

    let addr: SocketAddr = bind.parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

fn app_router(state: AppState) -> Router {
    Router::new()
        .route("/api/about", get(about))
        .route("/api/problem-reports", get(problem_reports))
        .route("/api/problem-reports", post(post_problem_report))
        .route("/api/problem-reports/:id", put(update_problem_report))
        .route("/api/assistant/chat", post(post_assistant_chat))
        .route("/api/assistant/feedback", post(post_assistant_feedback))
        .route("/api/me", get(get_me))
        .route("/api/auth/magic-link", post(post_magic_link))
        .route("/api/auth/verify", post(post_verify))
        .route("/api/auth/logout", post(logout))
        .route("/api/inventory", get(get_inventory))
        .route("/api/networks", get(networks))
        .route("/api/topology", get(get_topology))
        .route(
            "/api/topology/export/plantuml",
            get(export_topology_plantuml),
        )
        .route("/api/summary", get(summary))
        .route("/api/validate", get(validate))
        .route("/api/config/preview", get(config_preview))
        .route("/api/config/diff", post(config_diff))
        .route("/api/config/backups", get(retired_config_operation))
        .route("/api/config/backup-now", post(retired_config_operation))
        .route("/api/config/apply", post(retired_config_operation))
        .route("/api/config/restore", post(retired_config_operation))
        .route("/api/settings", get(settings))
        .route("/api/settings", put(update_setting))
        .route("/api/user-settings", get(user_settings))
        .route("/api/user-settings", put(update_user_setting))
        .route("/api/ssh/import", post(run_ssh_import))
        .route("/api/ssh-hosts/groups", get(ssh_host_groups))
        .route("/api/ssh-hosts", post(create_ssh_host))
        .route("/api/ssh-hosts/archive", post(archive_ssh_hosts))
        .route("/api/ssh-hosts/merge", post(merge_ssh_hosts))
        .route("/api/ssh-hosts/probe", post(probe_ssh_hosts))
        .route("/api/ssh-hosts/probe-status", get(probe_status))
        .route(
            "/api/ssh-hosts/import-reachable",
            post(import_from_reachable_hosts),
        )
        .route(
            "/api/ssh-hosts/import-reachable-status",
            get(import_reachable_status),
        )
        .route("/api/ssh-keys", get(user_ssh_keys))
        .route("/api/ssh-keys", post(upsert_user_ssh_key))
        .route("/api/ssh-keys/archive", post(archive_ssh_keys))
        .route("/api/ssh-keys/generate", post(generate_user_ssh_key))
        .route("/api/authorized-keys", get(authorized_keys_report))
        .route("/api/backup/run", post(run_backup))
        .route("/api/init", post(init_inventory))
        .route("/dashboard", get(spa_index))
        .route("/networks", get(spa_index))
        .route("/assistant", get(spa_index))
        .route("/inventory", get(spa_index))
        .route("/topology", get(spa_index))
        .route("/config", get(spa_index))
        .route("/validation", get(spa_index))
        .route("/settings", get(spa_index))
        .route("/about", get(spa_index))
        .route("/login", get(spa_index))
        .fallback_service(
            ServeDir::new("frontend/dist")
                .not_found_service(ServeFile::new("frontend/dist/index.html")),
        )
        .layer(middleware::from_fn_with_state(state.clone(), api_boundary))
        .with_state(state)
}

async fn about() -> Json<AboutResponse> {
    Json(AboutResponse {
        name: "Netward Manager",
        chinese_name: "網境管家",
        version: env!("CARGO_PKG_VERSION"),
        mvp_scope: "local inventory and SSH config generation",
        auth: "email magic link",
        database: "SQLite primary, optional PostgreSQL backup",
        assistant_name: "Netward Assistant",
        assistant_scope: "SSH inventory, OpenWrt/router discovery, VPN visibility, key audit, config backup and validation guidance",
        feedback: "Users can report problems from the About page; reports are stored locally in SQLite.",
    })
}

async fn spa_index() -> impl IntoResponse {
    match tokio::fs::read_to_string("frontend/dist/index.html").await {
        Ok(html) => (StatusCode::OK, [("content-type", "text/html")], html).into_response(),
        Err(err) => error(StatusCode::NOT_FOUND, err.into()),
    }
}

const SESSION: &str = "netward_session";
const SESSION_AGE: u64 = 8 * 60 * 60;

#[derive(Serialize)]
struct UserView {
    id: String,
    email: String,
    role: String,
    display_name: Option<String>,
    preferred_language: String,
}

impl From<User> for UserView {
    fn from(user: User) -> Self {
        Self {
            id: user.id,
            email: user.email,
            role: user.role,
            display_name: user.display_name,
            preferred_language: user.preferred_language,
        }
    }
}

fn read_session(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .find_map(|part| {
            let (name, value) = part.trim().split_once('=')?;
            (name == SESSION && uuid::Uuid::parse_str(value).is_ok()).then_some(value)
        })
}

fn session_cookie(config: &Config, token: &str, age: u64) -> String {
    let secure = if config.public_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    format!("{SESSION}={token}; Path=/api; HttpOnly; SameSite=Strict; Max-Age={age}{secure}")
}

async fn api_boundary(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> axum::response::Response {
    let path = request.uri().path();
    if !path.starts_with("/api/") {
        let mut response = next.run(request).await;
        response.headers_mut().insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        );
        return response;
    }
    let method = request.method();
    if !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        let origin = request.headers().get(header::ORIGIN);
        let expected = url::Url::parse(&state.config.public_url)
            .ok()
            .map(|url| url.origin().ascii_serialization());
        let origin_ok = origin.is_none_or(|value| value.to_str().ok() == expected.as_deref());
        let fetch_ok = request
            .headers()
            .get("sec-fetch-site")
            .is_none_or(|value| value == "same-origin" || value == "none");
        if !origin_ok || !fetch_ok {
            return error(
                StatusCode::FORBIDDEN,
                anyhow!("same-origin request required"),
            );
        }
    }
    let public = matches!(
        (method, path),
        (&Method::GET, "/api/about" | "/api/me" | "/api/summary")
            | (
                &Method::POST,
                "/api/auth/magic-link"
                    | "/api/auth/verify"
                    | "/api/auth/logout"
                    | "/api/assistant/chat"
                    | "/api/problem-reports"
            )
    );
    let token = read_session(request.headers());
    let mut principal = match token {
        Some(token) => match db::session_user(&state.pool, token).await {
            Ok(user) => user,
            Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
        },
        None => None,
    };
    if let Some(user) = principal.as_mut() {
        user.role = role_for_email(&state, &user.email);
    } else if !public {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    }
    request.extensions_mut().insert(Principal(principal));
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn get_me(Extension(Principal(principal)): Extension<Principal>) -> Json<Option<UserView>> {
    Json(principal.map(UserView::from))
}

async fn post_magic_link(
    State(state): State<AppState>,
    Json(payload): Json<MagicLinkRequest>,
) -> impl IntoResponse {
    let email = normalize_email(payload.email);
    if email.len() > 254 || email.parse::<lettre::Address>().is_err() {
        return error(StatusCode::BAD_REQUEST, anyhow!("valid email is required"));
    }
    let Ok(url) = url::Url::parse(&state.config.public_url) else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            anyhow!("login unavailable"),
        );
    };
    if url.scheme() != "https"
        && !matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
    {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            anyhow!("login requires an HTTPS public URL"),
        );
    }
    let delivery_configured = state.config.smtp_relay_host.is_some();
    #[cfg(test)]
    let delivery_configured = delivery_configured || state.test_mailbox.is_some();
    if !delivery_configured {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            anyhow!("login email delivery unavailable"),
        );
    }
    let token = uuid::Uuid::new_v4().to_string();
    match db::issue_magic_token(&state.pool, &email, &token).await {
        Ok(true) => {}
        Ok(false) => {
            return error(
                StatusCode::TOO_MANY_REQUESTS,
                anyhow!("wait before requesting another link"),
            )
        }
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
    let login_url = format!(
        "{}/login#token={token}",
        state.config.public_url.trim_end_matches('/')
    );
    if deliver_magic_link(&state, &email, &login_url)
        .await
        .is_err()
    {
        let _ = db::discard_magic_token(&state.pool, &token).await;
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            anyhow!("login email delivery unavailable"),
        );
    }
    (
        StatusCode::ACCEPTED,
        Json(serde_json::json!({ "status": "accepted" })),
    )
        .into_response()
}

async fn post_verify(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<VerifyRequest>,
) -> impl IntoResponse {
    if uuid::Uuid::parse_str(&payload.token).is_err() {
        return error(
            StatusCode::UNAUTHORIZED,
            anyhow!("invalid or expired login link"),
        );
    }
    let session = uuid::Uuid::new_v4().to_string();
    match db::redeem_magic_token(
        &state.pool,
        &payload.token,
        &session,
        SESSION_AGE as i64,
        read_session(&headers),
    )
    .await
    {
        Ok(Some(mut user)) => {
            user.role = role_for_email(&state, &user.email);
            (
                [(
                    header::SET_COOKIE,
                    session_cookie(&state.config, &session, SESSION_AGE),
                )],
                Json(UserView::from(user)),
            )
                .into_response()
        }
        Ok(None) => error(
            StatusCode::UNAUTHORIZED,
            anyhow!("invalid or expired login link"),
        ),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if let Some(token) = read_session(&headers) {
        if let Err(err) = db::delete_session(&state.pool, token).await {
            return error(StatusCode::INTERNAL_SERVER_ERROR, err);
        }
    }
    (
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, session_cookie(&state.config, "", 0))],
    )
        .into_response()
}

async fn post_problem_report(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Json(payload): Json<ProblemReportRequest>,
) -> impl IntoResponse {
    let email = principal.map(|user| user.email);
    if payload.subject.trim().is_empty() || payload.details.trim().is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            anyhow!("subject and details are required"),
        );
    }
    match sqlx::query(
        "INSERT INTO user_problem_reports (id, owner_email, category, subject, details)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(email)
    .bind(payload.category.trim())
    .bind(payload.subject.trim())
    .bind(payload.details.trim())
    .execute(&state.pool)
    .await
    {
        Ok(_) => Json(serde_json::json!({ "status": "success" })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err.into()),
    }
}

async fn problem_reports(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    let sql = if user.role == "admin" {
        "SELECT id, owner_email, category, subject, details, status, read_at, handled_at, admin_reply, created_at
         FROM user_problem_reports ORDER BY created_at DESC LIMIT 200"
    } else {
        "SELECT id, owner_email, category, subject, details, status, read_at, handled_at, admin_reply, created_at
         FROM user_problem_reports WHERE owner_email = ? ORDER BY created_at DESC LIMIT 200"
    };
    let mut query_builder = sqlx::query(sql);
    if user.role != "admin" {
        query_builder = query_builder.bind(&user.email);
    }
    match query_builder.fetch_all(&state.pool).await {
        Ok(rows) => Json(serde_json::json!({
            "reports": rows.into_iter().map(|row| serde_json::json!({
                "id": row.get::<String, _>("id"),
                "owner_email": row.get::<Option<String>, _>("owner_email"),
                "category": row.get::<String, _>("category"),
                "subject": row.get::<String, _>("subject"),
                "details": row.get::<String, _>("details"),
                "status": row.get::<String, _>("status"),
                "read_at": row.get::<Option<String>, _>("read_at"),
                "handled_at": row.get::<Option<String>, _>("handled_at"),
                "admin_reply": row.get::<Option<String>, _>("admin_reply"),
                "created_at": row.get::<String, _>("created_at"),
            })).collect::<Vec<_>>()
        }))
        .into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err.into()),
    }
}

async fn update_problem_report(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<UpdateProblemReportRequest>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    if user.role != "admin" {
        return error(StatusCode::FORBIDDEN, anyhow!("admin role required"));
    }
    let status = payload.status.unwrap_or_else(|| "open".to_string());
    if !matches!(status.as_str(), "open" | "read" | "handled" | "closed") {
        return error(
            StatusCode::BAD_REQUEST,
            anyhow!("unsupported report status"),
        );
    }
    let mark_read = payload
        .mark_read
        .unwrap_or(matches!(status.as_str(), "read" | "handled" | "closed"));
    let mark_handled = payload
        .mark_handled
        .unwrap_or(matches!(status.as_str(), "handled" | "closed"));
    match sqlx::query(
        "UPDATE user_problem_reports
         SET status = ?,
             admin_reply = COALESCE(?, admin_reply),
             read_at = CASE WHEN ? THEN COALESCE(read_at, CURRENT_TIMESTAMP) ELSE read_at END,
             handled_at = CASE WHEN ? THEN COALESCE(handled_at, CURRENT_TIMESTAMP) ELSE handled_at END
         WHERE id = ?",
    )
    .bind(status)
    .bind(payload.admin_reply.map(|value| value.trim().to_string()).filter(|value| !value.is_empty()))
    .bind(mark_read)
    .bind(mark_handled)
    .bind(id)
    .execute(&state.pool)
    .await
    {
        Ok(_) => Json(serde_json::json!({ "status": "success" })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err.into()),
    }
}

async fn post_assistant_chat(Json(payload): Json<AssistantChatRequest>) -> impl IntoResponse {
    let message = payload.message.trim();
    if message.is_empty() {
        return error(StatusCode::BAD_REQUEST, anyhow!("message is required"));
    }
    let response = AssistantResponse {
        reply: deterministic_assistant_reply(
            None,
            message,
            "No private inventory is accessed by the assistant.",
        ),
        total_tokens: 0,
        duration_ms: 0,
        finish_reason: Some("local".to_string()),
        source: "local",
    };
    Json(serde_json::json!({
        "reply": response.reply,
        "total_tokens": response.total_tokens,
        "duration_ms": response.duration_ms,
        "finish_reason": response.finish_reason,
        "source": response.source,
        "timestamp": chrono::Utc::now().to_rfc3339(),
        "assistant": "Netward Assistant"
    }))
    .into_response()
}

async fn post_assistant_feedback(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Json(payload): Json<AssistantFeedbackRequest>,
) -> impl IntoResponse {
    let email = principal.map(|user| user.email);
    if !matches!(payload.rating.as_str(), "up" | "down") {
        return error(
            StatusCode::BAD_REQUEST,
            anyhow!("rating must be up or down"),
        );
    }
    let subject = format!("Assistant feedback: {}", payload.rating);
    match sqlx::query(
        "INSERT INTO user_problem_reports (id, owner_email, category, subject, details)
         VALUES (?, ?, 'assistant-feedback', ?, ?)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(email)
    .bind(subject)
    .bind("")
    .execute(&state.pool)
    .await
    {
        Ok(_) => Json(serde_json::json!({ "status": "success" })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err.into()),
    }
}

async fn get_inventory(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_user_inventory(&state, &user.email, true).await {
        Ok(inventory) => Json(inventory).into_response(),
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn networks(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_network_inventory(&state.pool, &user.email).await {
        Ok(report) => Json(report).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn get_topology(
    State(state): State<AppState>,
    Extension(Principal(user)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(user) = user else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_network_inventory(&state.pool, &user.email).await {
        Ok(report) => Json(observed_topology(&report)).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn export_topology_plantuml(
    State(state): State<AppState>,
    Extension(Principal(user)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(user) = user else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_network_inventory(&state.pool, &user.email).await {
        Ok(report) => (
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            export_plantuml(&observed_topology(&report)),
        )
            .into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

fn observed_topology(report: &NetworkInventoryResponse) -> TopologyResponse {
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let mut seen = BTreeSet::new();
    for host in &report.hosts {
        let id = host["id"].as_str().unwrap_or_default();
        let login = host["sections"]["login"]["status"]
            .as_str()
            .unwrap_or("unknown");
        let label = host["alias"].as_str().unwrap_or(id);
        nodes.push(TopologyNode {
            id: format!("host:{id}"),
            node_type: "host".into(),
            label: label.into(),
            status: Some(login.into()),
            metadata: host.clone(),
        });
    }
    // Equal private prefixes on unrelated stations do not prove a shared segment.
    for iface in &report.interfaces {
        let Some(cidr) = &iface.network_cidr else {
            continue;
        };
        let id = format!("subnet:{}:{}:{}", iface.host_id, iface.interface_name, cidr);
        if !seen.insert(id.clone()) {
            continue;
        }
        let host = report.hosts.iter().find(|host| host["id"] == iface.host_id);
        let network = host.map(|h| &h["sections"]["network"]);
        let latest_login_ok =
            host.and_then(|h| h["sections"]["login"]["status"].as_str()) == Some("ok");
        let freshness =
            if latest_login_ok && network.and_then(|v| v["status"].as_str()) == Some("ok") {
                "observed"
            } else {
                "historical"
            };
        nodes.push(TopologyNode {
            id: id.clone(),
            node_type: "subnet".into(),
            label: cidr.clone(),
            status: Some(freshness.into()),
            metadata: serde_json::json!({"capture": iface, "source": network}),
        });
        edges.push(TopologyEdge {
            id: format!("link:{id}"),
            source: format!("host:{}", iface.host_id),
            target: id,
            edge_type: "belongs_to".into(),
            label: Some(format!("{} ({freshness})", iface.interface_name)),
            metadata: serde_json::json!({"capture": iface, "source": network}),
        });
    }
    TopologyResponse {
        snapshot_version: report.snapshot_version.clone(),
        nodes,
        edges,
    }
}

async fn summary(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
) -> impl IntoResponse {
    let user = principal;
    let inventory_result = if let Some(user) = user.as_ref() {
        load_user_inventory(&state, &user.email, false).await
    } else {
        Ok(Inventory::default())
    };
    match inventory_result {
        Ok(inventory) => {
            let validation = validate_inventory(&inventory);
            let mut value =
                serde_json::to_value(InventorySummary::from_inventory(&inventory, validation))
                    .unwrap_or_else(|_| serde_json::json!({}));
            let extra = if let Some(user) = user.as_ref() {
                summary_extra(&state.pool, Some(&user.email)).await
            } else {
                Ok((0, 0, 0))
            };
            if let Ok(extra) = extra {
                if let Some(obj) = value.as_object_mut() {
                    obj.insert("archived_hosts".to_string(), serde_json::json!(extra.0));
                    obj.insert("duplicate_hosts".to_string(), serde_json::json!(extra.1));
                    obj.insert("merge_suggestions".to_string(), serde_json::json!(extra.2));
                    if let Some(user) = user.as_ref() {
                        let completed = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM host_probe_sections p WHERE p.owner_email=? AND p.section='network' AND p.good_at IS NOT NULL AND EXISTS (SELECT 1 FROM ssh_host_entries h WHERE h.id=p.host_entry_id AND h.owner_email=p.owner_email AND h.archived_at IS NULL)").bind(&user.email).fetch_one(&state.pool).await;
                        let observed = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM (SELECT DISTINCT i.host_entry_id,i.network_cidr FROM host_network_interfaces i WHERE i.owner_email=? AND i.network_cidr IS NOT NULL AND EXISTS (SELECT 1 FROM ssh_host_entries h WHERE h.id=i.host_entry_id AND h.owner_email=i.owner_email AND h.archived_at IS NULL))").bind(&user.email).fetch_one(&state.pool).await;
                        if let (Ok(completed), Ok(observed)) = (completed, observed) {
                            obj.insert("networks".into(), serde_json::json!(observed));
                            obj.insert(
                                "network_status".into(),
                                serde_json::json!(if completed > 0 {
                                    "observed"
                                } else {
                                    "unknown"
                                }),
                            );
                        }
                    }
                }
            }
            Json(value).into_response()
        }
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn validate(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_user_inventory(&state, &user.email, false).await {
        Ok(inventory) => Json(validate_inventory(&inventory)).into_response(),
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn config_preview(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_host_rows(&state.pool, &user.email, None).await {
        Ok(rows) => Json(tenant_preview(&rows)).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn config_diff(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Json(payload): Json<DiffRequest>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    if payload.baseline.len() > 256 * 1024 {
        return error(
            StatusCode::PAYLOAD_TOO_LARGE,
            anyhow!("baseline exceeds 256 KiB"),
        );
    }
    let rows = match load_host_rows(&state.pool, &user.email, None).await {
        Ok(rows) => rows,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let preview = tenant_preview(&rows);
    if preview.version != payload.version {
        return error(
            StatusCode::CONFLICT,
            anyhow!("inventory changed, reload preview before comparing"),
        );
    }
    Json(serde_json::json!({
        "diff": unified_diff(&payload.baseline, &preview.config),
        "baseline_version": content_version(&payload.baseline),
        "version": preview.version, "source": preview.source, "target": preview.target,
    }))
    .into_response()
}

fn unified_diff(baseline: &str, desired: &str) -> String {
    similar::TextDiff::from_lines(baseline, desired)
        .unified_diff()
        .context_radius(3)
        .header("user-supplied baseline", "tenant SQLite preview")
        .to_string()
}

fn content_version(content: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(content.as_bytes()))
}

fn tenant_preview(rows: &[sqlx::sqlite::SqliteRow]) -> ConfigPreview {
    let mut alias_counts = BTreeMap::new();
    for row in rows {
        *alias_counts
            .entry(row.get::<String, _>("alias").to_ascii_lowercase())
            .or_insert(0) += 1;
    }
    let mut config = String::from("# Netward tenant inventory. Download only. Review before using with your own SSH client.\n");
    let mut omitted = 0;
    for row in rows {
        let alias: String = row.get("alias");
        let host = row
            .get::<Option<String>, _>("host_name")
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| alias.clone());
        let user: Option<String> = row.get("ssh_user");
        let port = row
            .get::<Option<i64>, _>("ssh_port")
            .and_then(|p| u16::try_from(p).ok());
        let identity: Option<String> = row.get("identity_file");
        let jump: Option<String> = row.get("proxy_jump");
        if alias_counts[&alias.to_ascii_lowercase()] > 1
            || !valid_connection(
                &alias,
                &host,
                user.as_deref(),
                port,
                identity.as_deref(),
                jump.as_deref(),
            )
        {
            omitted += 1;
            continue;
        }
        let host = crate::probe::endpoint(&host).unwrap_or(host);
        config.push_str(&format!("\nHost {alias}\n  HostName {host}\n"));
        if let Some(user) = user {
            config.push_str(&format!("  User {user}\n"));
        }
        if let Some(port) = port {
            config.push_str(&format!("  Port {port}\n"));
        }
        if let Some(identity) = identity {
            config.push_str(&format!("  IdentityFile {identity}\n"));
        }
        if let Some(jump) = jump {
            config.push_str(&format!("  ProxyJump {jump}\n"));
        }
    }
    if omitted > 0 {
        config.push_str(&format!(
            "\n# {omitted} conflicting or unsupported entries omitted.\n"
        ));
    }
    ConfigPreview {
        version: content_version(&config),
        config,
        source: "active tenant SQLite inventory",
        target: "download only",
        omitted,
    }
}

async fn retired_config_operation() -> impl IntoResponse {
    error(
        StatusCode::GONE,
        anyhow!("shared SSH config operations are disabled; download the tenant preview"),
    )
}

async fn settings(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    if user.role != "admin" {
        return error(StatusCode::FORBIDDEN, anyhow!("admin role required"));
    }
    let settings = db::settings(&state.pool).await.unwrap_or_default();
    let backup_runs = db::backup_runs(&state.pool).await.unwrap_or_default();
    Json(SettingsResponse {
        settings,
        backup_runs,
        database_url: "SQLite".into(),
        postgres_backup_configured: state.config.postgres_backup_url.is_some(),
        postgres_backup_interval_seconds: state.config.postgres_backup_interval_seconds,
        smtp_configured: state.config.smtp_relay_host.is_some(),
        admin_email: state.config.admin_email.clone(),
    })
    .into_response()
}

async fn update_setting(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Json(payload): Json<UpdateSettingRequest>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    if user.role != "admin" {
        return error(StatusCode::FORBIDDEN, anyhow!("admin role required"));
    }
    match db::update_setting(&state.pool, &payload.key, &payload.value).await {
        Ok(()) => Json(serde_json::json!({ "status": "success" })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn user_settings(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match db::user_settings(&state.pool, &user.email).await {
        Ok(settings) => Json(serde_json::json!({ "settings": settings })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn user_ssh_keys(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match sqlx::query(
        "SELECT id, name, private_key_path, public_key, key_type, fingerprint, created_at FROM user_ssh_keys WHERE owner_email = ? ORDER BY name",
    )
    .bind(&user.email)
    .fetch_all(&state.pool)
    .await
    {
        Ok(rows) => Json(serde_json::json!({
            "keys": rows.into_iter().map(|row| serde_json::json!({
                "id": row.get::<String, _>("id"),
                "name": row.get::<String, _>("name"),
                "private_key_path": row.get::<Option<String>, _>("private_key_path"),
                "public_key": row.get::<String, _>("public_key"),
                "key_type": row.get::<Option<String>, _>("key_type"),
                "fingerprint": row.get::<Option<String>, _>("fingerprint"),
                "created_at": row.get::<String, _>("created_at"),
            })).collect::<Vec<_>>()
        })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err.into()),
    }
}

async fn archive_ssh_keys(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Json(payload): Json<ArchiveKeysRequest>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    if payload.keys.is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            anyhow!("at least one key is required"),
        );
    }
    for key in payload.keys {
        let sql = match (key.source_type.as_str(), payload.archived) {
            ("user", true) => {
                "UPDATE user_ssh_keys SET archived_at = CURRENT_TIMESTAMP WHERE owner_email = ? AND id = ?"
            }
            ("user", false) => {
                "UPDATE user_ssh_keys SET archived_at = NULL WHERE owner_email = ? AND id = ?"
            }
            (_, true) => {
                "UPDATE ssh_key_inventory SET archived_at = CURRENT_TIMESTAMP WHERE owner_email = ? AND id = ?"
            }
            (_, false) => {
                "UPDATE ssh_key_inventory SET archived_at = NULL WHERE owner_email = ? AND id = ?"
            }
        };
        if let Err(err) = sqlx::query(sql)
            .bind(&user.email)
            .bind(&key.id)
            .execute(&state.pool)
            .await
        {
            return error(StatusCode::INTERNAL_SERVER_ERROR, err.into());
        }
    }
    Json(serde_json::json!({ "status": "success" })).into_response()
}

async fn upsert_user_ssh_key(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Json(payload): Json<UpsertUserKeyRequest>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match save_user_key(&state.pool, &user.email, payload).await {
        Ok(_) => Json(serde_json::json!({ "status": "success" })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn generate_user_ssh_key(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Json(payload): Json<GenerateUserKeyRequest>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    let key_type = payload.key_type.unwrap_or_else(|| "ed25519".to_string());
    if !matches!(key_type.as_str(), "ed25519" | "rsa" | "ecdsa")
        || !crate::probe::safe_atom(&payload.name)
    {
        return error(StatusCode::BAD_REQUEST, anyhow!("invalid key name or type"));
    }
    let base_dir = state.repo.join("data/user_keys").join(&user.id);
    if let Err(err) = tokio::fs::create_dir_all(&base_dir).await {
        return error(StatusCode::INTERNAL_SERVER_ERROR, err.into());
    }
    let private_path = base_dir.join(uuid::Uuid::new_v4().to_string());
    let output = Command::new("/usr/bin/ssh-keygen")
        .env_clear()
        .args(["-t", &key_type, "-N", "", "-C", "netward", "-f"])
        .arg(&private_path)
        .stdin(std::process::Stdio::null())
        .output()
        .await;
    if !output.is_ok_and(|output| output.status.success()) {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            anyhow!("key generation failed"),
        );
    }
    let public_path = private_path.with_extension("pub");
    let public_key = match tokio::fs::read_to_string(&public_path).await {
        Ok(v) => v,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err.into()),
    };
    let req = UpsertUserKeyRequest {
        name: payload.name,
        private_key_path: Some(private_path.to_string_lossy().to_string()),
        public_key: public_key.trim().to_string(),
    };
    match save_user_key(&state.pool, &user.email, req).await {
        Ok(_) => Json(serde_json::json!({ "status": "success" })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn authorized_keys_report(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match sqlx::query(
        "SELECT k.host_alias, k.ssh_user, k.key_type, k.comment, k.fingerprint, k.public_key, k.revoked_at, k.imported_at, k.host_entry_id
         FROM host_authorized_keys k WHERE k.owner_email = ? AND EXISTS (SELECT 1 FROM ssh_host_entries h WHERE h.id = k.host_entry_id AND h.owner_email = k.owner_email AND h.archived_at IS NULL) ORDER BY fingerprint, host_alias",
    )
    .bind(&user.email)
    .fetch_all(&state.pool)
    .await
    {
        Ok(rows) => Json(serde_json::json!({
            "authorized_keys": rows.into_iter().map(|row| serde_json::json!({
                "host_alias": row.get::<String, _>("host_alias"),
                "host_id": row.get::<String, _>("host_entry_id"),
                "revoked_at": row.get::<Option<String>, _>("revoked_at"),
                "imported_at": row.get::<String, _>("imported_at"),
                "ssh_user": row.get::<Option<String>, _>("ssh_user"),
                "key_type": row.get::<Option<String>, _>("key_type"),
                "comment": row.get::<Option<String>, _>("comment"),
                "fingerprint": row.get::<Option<String>, _>("fingerprint"),
                "public_key": row.get::<String, _>("public_key"),
            })).collect::<Vec<_>>()
        })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err.into()),
    }
}

async fn update_user_setting(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Json(payload): Json<UpdateSettingRequest>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    if payload.key == "preferred_language" {
        if !matches!(payload.value.as_str(), "en" | "zh-TW") {
            return error(StatusCode::BAD_REQUEST, anyhow!("unsupported language"));
        }
        if let Err(err) =
            db::update_user_preferred_language(&state.pool, &user.email, &payload.value).await
        {
            return error(StatusCode::INTERNAL_SERVER_ERROR, err);
        }
    }
    match db::update_user_setting(&state.pool, &user.email, &payload.key, &payload.value).await {
        Ok(()) => Json(serde_json::json!({ "status": "success" })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn run_ssh_import(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    if user.role != "admin" {
        return error(StatusCode::FORBIDDEN, anyhow!("admin role required"));
    }
    let Some(owner_email) = state.config.initial_ssh_owner_email.as_deref() else {
        return error(
            StatusCode::FORBIDDEN,
            anyhow!("operator import is not configured"),
        );
    };
    if owner_email != user.email {
        return error(
            StatusCode::FORBIDDEN,
            anyhow!("operator import is scoped to its configured owner"),
        );
    }
    match ssh_import::import_initial_host(&state.pool, &state.config, owner_email).await {
        Ok(report) => Json(report).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn ssh_host_groups(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    let rows = match load_host_rows(&state.pool, &user.email, None).await {
        Ok(rows) => rows,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let mut endpoints = BTreeMap::<String, Vec<String>>::new();
    let mut clues = BTreeMap::<String, Vec<String>>::new();
    for row in rows {
        let id: String = row.get("id");
        let source: String = row.get("source_id");
        let alias: String = row.get("alias");
        if let Some(host) =
            crate::probe::endpoint(&row.get::<Option<String>, _>("host_name").unwrap_or(alias))
        {
            let signature = serde_json::json!([
                source,
                host,
                row.get::<Option<String>, _>("ssh_user"),
                row.get::<Option<i64>, _>("ssh_port").unwrap_or(22),
                row.get::<Option<String>, _>("identity_file"),
                row.get::<Option<String>, _>("proxy_jump"),
                row.get::<String, _>("options_json")
            ])
            .to_string();
            endpoints.entry(signature).or_default().push(id.clone());
        }
        if let Some(machine) = row
            .get::<Option<String>, _>("probed_machine_id")
            .filter(|value| value.starts_with("digest:"))
        {
            clues
                .entry(format!("{source}:{machine}"))
                .or_default()
                .push(id);
        }
    }
    let groups = [
        (
            "connection",
            "Same source and connection settings",
            endpoints,
        ),
        (
            "device-clue",
            "Possible same device, not a merge recommendation",
            clues,
        ),
    ]
    .into_iter()
    .flat_map(|(kind, label, items)| {
        items
            .into_values()
            .filter(|ids| ids.len() > 1)
            .map(move |ids| HostGroup {
                key: format!("{kind}:{}", ids[0]),
                label: label.into(),
                host_ids: ids,
            })
    })
    .collect::<Vec<_>>();
    Json(serde_json::json!({"groups": groups})).into_response()
}

fn valid_connection(
    alias: &str,
    host: &str,
    user: Option<&str>,
    port: Option<u16>,
    identity: Option<&str>,
    jump: Option<&str>,
) -> bool {
    crate::probe::safe_atom(alias)
        && crate::probe::endpoint(host).is_some()
        && user.is_none_or(crate::probe::safe_atom)
        && port != Some(0)
        && identity.is_none_or(ssh_import::safe_path)
        && jump.is_none_or(ssh_import::safe_jump)
}

async fn merge_ssh_hosts(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Json(payload): Json<MergeHostsRequest>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    let unique = payload.ids.iter().collect::<BTreeSet<_>>();
    let fields = payload.merged;
    let host = fields.host_name.as_deref().unwrap_or(&fields.alias);
    if !(2..=100).contains(&unique.len())
        || !valid_connection(
            &fields.alias,
            host,
            fields.ssh_user.as_deref(),
            fields.ssh_port,
            fields.identity_file.as_deref(),
            fields.proxy_jump.as_deref(),
        )
    {
        return error(
            StatusCode::BAD_REQUEST,
            anyhow!("select at least two active entries and supply valid connection fields"),
        );
    }
    let result = async {
        let mut tx = state.pool.begin().await?;
        let new_id = uuid::Uuid::new_v4().to_string();
        // First write obtains SQLite's writer lock, so state checks and archive are serialized.
        sqlx::query("INSERT INTO ssh_import_sources (id,owner_email,source_label,source_host,source_user,source_port,config_paths,key_dir)
                     VALUES (?,?,'merged',?,'operator',22,'[]','')")
            .bind(&new_id).bind(&user.email).bind(&new_id).execute(&mut *tx).await?;
        for original in unique {
            let changed = sqlx::query("UPDATE ssh_host_entries SET archived_at=CURRENT_TIMESTAMP WHERE id=? AND owner_email=? AND archived_at IS NULL")
                .bind(original).bind(&user.email).execute(&mut *tx).await?.rows_affected();
            if changed != 1 { return Ok::<_,anyhow::Error>(None); }
            sqlx::query("INSERT INTO ssh_merge_members (owner_email,merged_id,original_id) VALUES (?,?,?)").bind(&user.email)
                .bind(&new_id).bind(original).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO ssh_host_entries
            (id,owner_email,source_id,source_label,source_host,source_user,source_port,alias,host_name,ssh_user,ssh_port,identity_file,proxy_jump,options_json,tags_json)
            VALUES (?,?,?,'merged','operator','operator',22,?,?,?,?,?,?,'[]','[\"merged\"]')")
            .bind(&new_id).bind(&user.email).bind(&new_id).bind(&fields.alias).bind(host).bind(&fields.ssh_user)
            .bind(fields.ssh_port.map(i64::from)).bind(&fields.identity_file).bind(&fields.proxy_jump)
            .execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(Some(new_id))
    }.await;
    match result {
        Ok(Some(id)) => Json(serde_json::json!({"status":"success","id":id})).into_response(),
        Ok(None) => error(
            StatusCode::NOT_FOUND,
            anyhow!("selected entries must belong to the active inventory"),
        ),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn archive_ssh_hosts(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Json(payload): Json<ArchiveHostsRequest>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    if payload.ids.is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            anyhow!("at least one host id is required"),
        );
    }
    for id in payload.ids {
        let sql = if payload.archived {
            "UPDATE ssh_host_entries SET archived_at = CURRENT_TIMESTAMP WHERE owner_email = ? AND id = ?"
        } else {
            "UPDATE ssh_host_entries SET archived_at = NULL WHERE owner_email = ? AND id = ? AND EXISTS (SELECT 1 FROM ssh_import_sources s WHERE s.id = ssh_host_entries.source_id AND s.owner_email = ssh_host_entries.owner_email)"
        };
        if let Err(err) = sqlx::query(sql)
            .bind(&user.email)
            .bind(id)
            .execute(&state.pool)
            .await
        {
            return error(StatusCode::INTERNAL_SERVER_ERROR, err.into());
        }
    }
    Json(serde_json::json!({ "status": "success" })).into_response()
}

async fn create_ssh_host(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Json(payload): Json<CreateHostRequest>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    if !valid_connection(
        &payload.alias,
        &payload.host_name,
        payload.ssh_user.as_deref(),
        payload.ssh_port,
        payload.identity_file.as_deref(),
        payload.proxy_jump.as_deref(),
    ) {
        return error(
            StatusCode::BAD_REQUEST,
            anyhow!("invalid connection fields"),
        );
    }
    let source_label = payload.source_label.unwrap_or_else(|| "manual".to_string());
    if !crate::probe::safe_atom(&source_label) {
        return error(StatusCode::BAD_REQUEST, anyhow!("invalid source label"));
    }
    let source_id = serde_json::json!(["manual", user.id, source_label]).to_string();
    let tags_json = "[\"manual\"]";
    if let Err(err) = sqlx::query(
        "INSERT OR IGNORE INTO ssh_import_sources (id, owner_email, source_label, source_host, source_user, source_port, config_paths, key_dir)
         VALUES (?, ?, ?, 'manual', 'manual', 22, '[]', '')",
    )
    .bind(&source_id)
    .bind(&user.email)
    .bind(&source_label)
    .execute(&state.pool)
    .await
    {
        return error(StatusCode::INTERNAL_SERVER_ERROR, err.into());
    }
    match sqlx::query(
        "INSERT INTO ssh_host_entries
         (id, owner_email, source_id, source_label, source_host, source_user, source_port, alias, host_name, ssh_user, ssh_port, identity_file, proxy_jump, options_json, tags_json)
         VALUES (?, ?, ?, ?, 'manual', 'manual', 22, ?, ?, ?, ?, ?, ?, '{}', ?)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(&user.email)
    .bind(&source_id)
    .bind(&source_label)
    .bind(payload.alias)
    .bind(payload.host_name)
    .bind(payload.ssh_user)
    .bind(payload.ssh_port.map(i64::from))
    .bind(payload.identity_file)
    .bind(payload.proxy_jump)
    .bind(tags_json)
    .execute(&state.pool)
    .await
    {
        Ok(_) => Json(serde_json::json!({ "status": "success" })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err.into()),
    }
}

async fn probe_ssh_hosts(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Json(payload): Json<HostActionRequest>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    let Some(ids) = payload
        .ids
        .filter(|ids| !ids.is_empty() && ids.len() <= 100)
    else {
        return error(
            StatusCode::BAD_REQUEST,
            anyhow!("select 1–100 active inventory entries"),
        );
    };
    let rows = match load_host_rows(&state.pool, &user.email, Some(&ids)).await {
        Ok(rows) => rows,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    if rows.len() != ids.iter().collect::<BTreeSet<_>>().len() {
        return error(
            StatusCode::NOT_FOUND,
            anyhow!("selected entries must belong to the active inventory"),
        );
    }
    let job_id = uuid::Uuid::new_v4().to_string();
    let job = ProbeJob {
        id: job_id.clone(),
        owner_email: user.email.clone(),
        total: rows.len(),
        completed: 0,
        success: 0,
        failed: 0,
        partial: 0,
        status: "running".to_string(),
        message: None,
    };
    {
        let mut jobs = state.probe_jobs.write().await;
        if jobs
            .values()
            .any(|j| j.owner_email == user.email && j.status == "running")
            || jobs.values().filter(|j| j.status == "running").count() >= 8
        {
            return error(StatusCode::TOO_MANY_REQUESTS, anyhow!("probe/import busy"));
        }
        jobs.retain(|_, j| j.owner_email != user.email || j.status == "running");
        if jobs.len() >= 128 {
            jobs.retain(|_, j| j.status == "running");
        }
        jobs.insert(job_id.clone(), job);
    }
    let pool = state.pool.clone();
    let jobs = state.probe_jobs.clone();
    let owner_email = user.email.clone();
    let authority = state.authority.clone();
    let spawned_job_id = job_id.clone();
    tokio::spawn(async move {
        run_probe_job(pool, jobs, spawned_job_id, owner_email, rows, authority).await;
    });
    Json(serde_json::json!({ "status": "started", "job_id": job_id })).into_response()
}

async fn probe_status(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Query(query): Query<ProbeStatusQuery>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    let jobs = state.probe_jobs.read().await;
    match jobs.get(&query.job_id) {
        Some(job) if job.owner_email == user.email => Json(job).into_response(),
        Some(_) => error(
            StatusCode::FORBIDDEN,
            anyhow!("probe job belongs to another user"),
        ),
        None => error(StatusCode::NOT_FOUND, anyhow!("probe job not found")),
    }
}

async fn run_probe_job(
    pool: SqlitePool,
    jobs: Arc<RwLock<BTreeMap<String, ProbeJob>>>,
    job_id: String,
    owner_email: String,
    rows: Vec<sqlx::sqlite::SqliteRow>,
    authority: Authority,
) {
    for row in rows {
        let id: String = row.get("id");
        let login = authority
            .command(&row, "echo NETWARD_OK")
            .await
            .and_then(|output| {
                if output.lines().any(|line| line.trim() == "NETWARD_OK") {
                    Ok(())
                } else {
                    Err(anyhow!("connection_unverified"))
                }
            });
        let login_status = if login.is_ok() { "ok" } else { outcome(&login) };
        let mut persisted = record_section(&pool, &owner_email, &id, "login", login_status, "ssh")
            .await
            .is_ok();
        let mut tags = row_tags(&row);
        tags.retain(|tag| tag != "cannot-login" && tag != "can-login");
        if login.is_ok() {
            tags.insert("can-login".into());
        }
        let mut partial = false;
        if login.is_ok() {
            let (platform, distro) = detect_platform(&authority, &row).await;
            if platform == "openwrt" {
                tags.insert("openwrt".into());
                tags.insert("router".into());
            }
            let hostname = if platform != "windows" {
                authority
                    .command(&row, "hostname -s")
                    .await
                    .ok()
                    .map(|value| value.trim().to_owned())
                    .filter(|value| crate::probe::safe_atom(value))
            } else {
                None
            };
            let machine = if matches!(platform, "linux" | "openwrt") {
                authority
                    .command(&row, "cat /etc/machine-id")
                    .await
                    .ok()
                    .map(|value| value.trim().to_ascii_lowercase())
                    .filter(|value| {
                        value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
                    })
                    .map(|value| {
                        format!(
                            "digest:{}",
                            content_version(&format!("{owner_email}\0{value}"))
                        )
                    })
            } else {
                None
            };
            let result = sqlx::query("UPDATE ssh_host_entries SET tags_json = ?, last_success_at = CURRENT_TIMESTAMP, distro = COALESCE(?, distro),
                       probed_hostname = COALESCE(?,probed_hostname), probed_machine_id = COALESCE(?,probed_machine_id)
                       WHERE owner_email = ? AND id = ?")
                .bind(serde_json::to_string(&tags).unwrap_or_else(|_| "[]".into())).bind(distro.as_deref()).bind(hostname).bind(machine)
                .bind(&owner_email).bind(&id).execute(&pool).await;
            persisted &= result.is_ok();
            let mut sections = Vec::new();
            let network =
                collect_network_snapshot(&pool, &owner_email, &row, &authority, platform).await;
            sections.push(("network", outcome(&network), platform));
            if matches!(platform, "linux" | "openwrt") {
                let vpn = collect_openvpn_inventory(&pool, &owner_email, &row, &authority).await;
                sections.push(("vpn", outcome(&vpn), "openvpn_allowlist"));
            } else {
                sections.push(("vpn", "unsupported", platform));
            }
            if platform == "openwrt" {
                let clients = collect_openwrt_clients(&pool, &owner_email, &row, &authority).await;
                sections.push(("openwrt", outcome(&clients), "openwrt_leases_and_neighbors"));
            } else {
                sections.push(("openwrt", "not_applicable", platform));
            }
            if authority.profile(&row).is_some_and(|p| p.audit_keys) {
                let key_result = match authority.command(&row, "if [ -r \"$HOME/.ssh/authorized_keys\" ]; then cat \"$HOME/.ssh/authorized_keys\"; elif [ -d \"$HOME/.ssh\" ] && [ -x \"$HOME/.ssh\" ] && [ ! -e \"$HOME/.ssh/authorized_keys\" ]; then exit 0; else exit 77; fi").await {
                    Ok(content) => store_authorized_keys(&pool, &owner_email, &row, &content).await,
                    Err(err) => Err(err),
                };
                sections.push(("keys", outcome(&key_result), "authorized_keys"));
            } else {
                sections.push(("keys", "not_requested", "authorized_keys"));
            }
            for (section, status, source) in sections {
                partial |= !matches!(status, "ok" | "empty" | "not_requested" | "not_applicable");
                persisted &= record_section(&pool, &owner_email, &id, section, status, source)
                    .await
                    .is_ok();
            }
        } else {
            persisted &= sqlx::query("UPDATE ssh_host_entries SET tags_json = ?, last_failure_at = CURRENT_TIMESTAMP WHERE owner_email = ? AND id = ?")
                .bind(serde_json::to_string(&tags).unwrap_or_else(|_| "[]".into())).bind(&owner_email).bind(&id).execute(&pool).await.is_ok();
        }
        update_probe_job(&jobs, &job_id, login.is_ok() && persisted, partial).await;
    }
    if let Some(job) = jobs.write().await.get_mut(&job_id) {
        job.status = "finished".into();
    }
}

fn outcome<T>(result: &Result<T>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(err) => match err.to_string().as_str() {
            "empty" => "empty",
            "unsupported" => "unsupported",
            "denied" => "denied",
            "missing" => "missing",
            "not_authorized" => "not_authorized",
            "timeout" => "timeout",
            "connection_unverified" => "connection_unverified",
            "authentication_denied" => "authentication_denied",
            "host_key_unverified" => "host_key_unverified",
            "ssh_refused" => "ssh_refused",
            _ => "error",
        },
    }
}

async fn record_section(
    pool: &SqlitePool,
    owner: &str,
    host: &str,
    section: &str,
    status: &str,
    source: &str,
) -> Result<()> {
    sqlx::query("INSERT INTO host_probe_sections (owner_email, host_entry_id, section, status, source, good_at)
         VALUES (?,?,?,?,?,CASE WHEN ? IN ('ok','empty') THEN CURRENT_TIMESTAMP END)
         ON CONFLICT(owner_email, host_entry_id, section) DO UPDATE SET status = excluded.status, source = excluded.source,
         attempted_at = CURRENT_TIMESTAMP, good_at = COALESCE(excluded.good_at, host_probe_sections.good_at),
         good_source = CASE WHEN excluded.good_at IS NOT NULL THEN excluded.source ELSE host_probe_sections.good_source END")
        .bind(owner).bind(host).bind(section).bind(status).bind(source).bind(status).execute(pool).await?;
    Ok(())
}

async fn detect_platform(
    authority: &Authority,
    row: &sqlx::sqlite::SqliteRow,
) -> (&'static str, Option<String>) {
    if let Ok(output) = authority.command(row, "uname -s").await {
        match output.trim() {
            "Darwin" => return ("macos", Some("macos".into())),
            "Linux" => {
                let distro = authority
                    .command(row, "cat /etc/os-release")
                    .await
                    .ok()
                    .and_then(|v| parse_os_release_id(&v))
                    .filter(|distro| crate::probe::safe_atom(distro));
                return (
                    if distro.as_deref() == Some("openwrt") {
                        "openwrt"
                    } else {
                        "linux"
                    },
                    distro.or(Some("linux".into())),
                );
            }
            _ => {}
        }
    }
    if authority
        .command(row, "cmd.exe /d /c ver")
        .await
        .is_ok_and(|v| v.contains("Microsoft Windows"))
    {
        return ("windows", Some("windows".into()));
    }
    ("unknown", None)
}

async fn import_from_reachable_hosts(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Json(payload): Json<HostActionRequest>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    let Some(ids) = payload
        .ids
        .filter(|ids| !ids.is_empty() && ids.len() <= 100)
    else {
        return error(
            StatusCode::BAD_REQUEST,
            anyhow!("select 1–100 active inventory entries"),
        );
    };
    let rows = match load_host_rows(&state.pool, &user.email, Some(&ids)).await {
        Ok(rows) => rows,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    if rows.len() != ids.iter().collect::<BTreeSet<_>>().len() {
        return error(
            StatusCode::NOT_FOUND,
            anyhow!("selected entries must belong to the active inventory"),
        );
    }
    let job_id = uuid::Uuid::new_v4().to_string();
    let job = ImportJob {
        id: job_id.clone(),
        owner_email: user.email.clone(),
        total: rows.len(),
        completed: 0,
        imported: 0,
        failed: 0,
        missing: 0,
        outcomes: BTreeMap::new(),
        status: "running".to_string(),
        message: None,
    };
    {
        let mut jobs = state.import_jobs.write().await;
        if jobs
            .values()
            .any(|j| j.owner_email == user.email && j.status == "running")
            || jobs.values().filter(|j| j.status == "running").count() >= 8
        {
            return error(StatusCode::TOO_MANY_REQUESTS, anyhow!("probe/import busy"));
        }
        jobs.retain(|_, j| j.owner_email != user.email || j.status == "running");
        if jobs.len() >= 128 {
            jobs.retain(|_, j| j.status == "running");
        }
        jobs.insert(job_id.clone(), job);
    }
    let pool = state.pool.clone();
    let jobs = state.import_jobs.clone();
    let owner_email = user.email.clone();
    let authority = state.authority.clone();
    let spawned_job_id = job_id.clone();
    tokio::spawn(async move {
        run_import_reachable_job(pool, jobs, spawned_job_id, owner_email, rows, authority).await;
    });
    Json(serde_json::json!({ "status": "started", "job_id": job_id })).into_response()
}

async fn import_reachable_status(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
    Query(query): Query<ProbeStatusQuery>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    let jobs = state.import_jobs.read().await;
    match jobs.get(&query.job_id) {
        Some(job) if job.owner_email == user.email => Json(job).into_response(),
        Some(_) => error(
            StatusCode::FORBIDDEN,
            anyhow!("import job belongs to another user"),
        ),
        None => error(StatusCode::NOT_FOUND, anyhow!("import job not found")),
    }
}

async fn run_import_reachable_job(
    pool: SqlitePool,
    jobs: Arc<RwLock<BTreeMap<String, ImportJob>>>,
    job_id: String,
    owner_email: String,
    rows: Vec<sqlx::sqlite::SqliteRow>,
    authority: Authority,
) {
    for row in rows {
        let id: String = row.get("id");
        if !authority.profile(&row).is_some_and(|p| p.import_config) {
            update_import_job(&jobs, &job_id, &id, 0, "not_authorized").await;
            continue;
        }
        let config_text = match authority.command(&row, "if [ -r \"$HOME/.ssh/config\" ]; then cat \"$HOME/.ssh/config\"; elif [ -d \"$HOME/.ssh\" ] && [ -x \"$HOME/.ssh\" ] && [ ! -e \"$HOME/.ssh/config\" ]; then exit 44; else exit 77; fi").await
        {
            Ok(text) => text,
            Err(err) => {
                update_import_job(&jobs, &job_id, &id, 0, outcome::<String>(&Err(err))).await;
                continue;
            }
        };
        let profile = authority.profile(&row).expect("checked above");
        let label = format!("reachable:{id}");
        let result = async {
            let mut tx = pool.begin().await?;
            let legacy_label = format!("reachable:{}", row.get::<String,_>("alias"));
            sqlx::query("UPDATE ssh_import_sources SET source_label=? WHERE owner_email=? AND source_label=? AND source_host=? AND source_user=? AND source_port=?
                AND NOT EXISTS (SELECT 1 FROM ssh_import_sources active WHERE active.owner_email=? AND active.source_label=? AND active.source_host=? AND active.source_user=? AND active.source_port=?)")
                .bind(&label).bind(&owner_email).bind(&legacy_label).bind(&profile.endpoint).bind(&profile.user).bind(i64::from(profile.port))
                .bind(&owner_email).bind(&label).bind(&profile.endpoint).bind(&profile.user).bind(i64::from(profile.port))
                .execute(&mut *tx).await?;
            let source = ssh_import::Source {
                owner: &owner_email,
                label: &label,
                host: &profile.endpoint,
                user: &profile.user,
                port: i64::from(profile.port),
            };
            let (_, count, _) = ssh_import::persist_documents(
                &mut tx,
                &source,
                "remote",
                &[("~/.ssh/config", config_text)],
            )
            .await?;
            tx.commit().await?;
            Ok::<_, anyhow::Error>(count)
        }
        .await;
        update_import_job(
            &jobs,
            &job_id,
            &id,
            result.as_ref().copied().unwrap_or(0),
            outcome(&result),
        )
        .await;
    }
    let mut guard = jobs.write().await;
    if let Some(job) = guard.get_mut(&job_id) {
        job.status = "finished".to_string();
    }
}

async fn run_backup(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(user) = principal else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    if user.role != "admin" {
        return error(StatusCode::FORBIDDEN, anyhow!("admin role required"));
    }
    let Some(url) = state.config.postgres_backup_url.as_deref() else {
        return error(
            StatusCode::BAD_REQUEST,
            anyhow!("POSTGRES_BACKUP_URL is not configured"),
        );
    };
    match backup::run_once(&state.pool, url).await {
        Ok(()) => Json(serde_json::json!({ "status": "success" })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn init_inventory(
    State(state): State<AppState>,
    Extension(Principal(principal)): Extension<Principal>,
) -> impl IntoResponse {
    if !principal.is_some_and(|user| user.role == "admin") {
        return error(StatusCode::FORBIDDEN, anyhow!("admin role required"));
    }
    let path = state.repo.join("inventory/netward.yaml");
    if tokio::fs::try_exists(&path).await.unwrap_or(false) {
        return StatusCode::OK.into_response();
    }
    if let Some(parent) = path.parent() {
        if let Err(err) = tokio::fs::create_dir_all(parent).await {
            return error(StatusCode::INTERNAL_SERVER_ERROR, err.into());
        }
    }
    match tokio::fs::write(&path, Inventory::example_yaml()).await {
        Ok(_) => StatusCode::CREATED.into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err.into()),
    }
}

fn role_for_email(state: &AppState, email: &str) -> String {
    if Some(email) == state.config.admin_email.as_deref() {
        "admin".to_string()
    } else {
        "user".to_string()
    }
}

async fn summary_extra(pool: &SqlitePool, owner_email: Option<&str>) -> Result<(i64, i64, i64)> {
    let owner_clause = if owner_email.is_some() {
        "owner_email = ? AND "
    } else {
        ""
    };
    let archived_sql = format!(
        "SELECT COUNT(*) FROM ssh_host_entries WHERE {owner_clause}archived_at IS NOT NULL"
    );
    let mut archived_query = sqlx::query_scalar::<_, i64>(&archived_sql);
    if let Some(owner_email) = owner_email {
        archived_query = archived_query.bind(owner_email);
    }
    let archived_hosts = archived_query.fetch_one(pool).await?;

    let group_owner = "owner_email, ";
    let duplicate_sql = format!(
        "SELECT COALESCE(SUM(cnt - 1), 0) FROM (
            SELECT COUNT(*) AS cnt
            FROM ssh_host_entries
            WHERE {owner_clause}archived_at IS NULL
            GROUP BY {group_owner}source_id, LOWER(COALESCE(host_name, alias)), COALESCE(ssh_user, ''), COALESCE(ssh_port, 22), COALESCE(identity_file, ''), COALESCE(proxy_jump, ''), options_json
            HAVING COUNT(*) > 1
        )"
    );
    let suggestions_sql = format!(
        "SELECT COUNT(*) FROM (
            SELECT 1
            FROM ssh_host_entries
            WHERE {owner_clause}archived_at IS NULL
            GROUP BY {group_owner}source_id, LOWER(COALESCE(host_name, alias)), COALESCE(ssh_user, ''), COALESCE(ssh_port, 22), COALESCE(identity_file, ''), COALESCE(proxy_jump, ''), options_json
            HAVING COUNT(*) > 1
        )"
    );
    let mut duplicate_query = sqlx::query_scalar::<_, i64>(&duplicate_sql);
    let mut suggestions_query = sqlx::query_scalar::<_, i64>(&suggestions_sql);
    if let Some(owner_email) = owner_email {
        duplicate_query = duplicate_query.bind(owner_email);
        suggestions_query = suggestions_query.bind(owner_email);
    }
    let duplicate_hosts = duplicate_query.fetch_one(pool).await?;
    let merge_suggestions = suggestions_query.fetch_one(pool).await?;
    Ok((archived_hosts, duplicate_hosts, merge_suggestions))
}

#[derive(Debug)]

struct AssistantResponse {
    reply: String,
    total_tokens: u32,
    duration_ms: u64,
    finish_reason: Option<String>,
    source: &'static str,
}

fn deterministic_assistant_reply(email: Option<&str>, message: &str, context: &str) -> String {
    let lower = message.to_ascii_lowercase();
    let summary = if email.is_some() {
        context.to_string()
    } else {
        "You are in guest mode, so I can only discuss aggregate/project-level capabilities."
            .to_string()
    };

    let guidance = if lower.contains("missing_identity")
        || (lower.contains("missing") && lower.contains("identity"))
        || lower.contains("缺少")
        || lower.contains("身分")
    {
        "FAQ - missing_identity: an SSH Host entry references an IdentityFile/key name that is not present in the managed identity inventory. This usually happens when an imported ~/.ssh/config has IdentityFile win-amd, but the matching public/private key was not imported for that same user/source. Fix it by importing the missing key, correcting the host IdentityFile value, generating a user key in Settings, or merging/archive stale duplicate hosts after verification."
    } else if lower.contains("openwrt") || lower.contains("router") || lower.contains("路由") {
        "For OpenWrt routers, run Probe Login on reachable SSH Hosts. Netward will detect OpenWrt, router inventory, interfaces, clients, DHCP leases, ARP/neigh entries, OpenVPN, and network topology."
    } else if lower.contains("key") || lower.contains("金鑰") || lower.contains("identity") {
        "For key audit, open Inventory > Identities. It shows where each key is stored, how many SSH Hosts use it as IdentityFile, and how many hosts trust it through authorized_keys."
    } else if lower.contains("config") || lower.contains("ssh") || lower.contains("備份") {
        "For SSH config work, open SSH Config. You can preview generated config, inspect backups, back up now, and replace or restore ~/.ssh/config with confirmation."
    } else if lower.contains("vpn") || lower.contains("openvpn") {
        "For VPN visibility, run Probe Login on routers, then open Inventory > Networks > VPN to review OpenVPN server/client settings and status."
    } else if lower.contains("問題")
        || lower.contains("bug")
        || lower.contains("report")
        || lower.contains("feedback")
    {
        "To report a problem, open About and submit the problem report form. The report is stored in local SQLite for the admin to review."
    } else {
        "I can help you decide next steps for SSH inventory, OpenWrt discovery, VPN visibility, key audit, config backup/restore, and validation issues."
    };

    format!(
        "{summary}\n\n{guidance}\n\nI stay within Netward Manager operations: inventory, router/network probing, SSH config management, key trust audit, VPN visibility, and troubleshooting this system."
    )
}

async fn load_user_inventory(
    state: &AppState,
    owner_email: &str,
    include_archived: bool,
) -> Result<Inventory> {
    let mut inventory = Inventory::default();

    let archived_clause = if include_archived {
        ""
    } else {
        " AND archived_at IS NULL"
    };
    let host_rows = sqlx::query(&format!(
        "SELECT id, alias, host_name, ssh_user, ssh_port, identity_file, proxy_jump, source_label, source_host, source_user, source_port, options_json, tags_json, last_success_at, last_failure_at, distro, probed_hostname, probed_machine_id, archived_at
         FROM ssh_host_entries WHERE owner_email = ?{archived_clause} ORDER BY source_label, alias"
    ))
    .bind(owner_email)
    .fetch_all(&state.pool)
    .await?;

    for row in host_rows {
        let alias = row.get::<String, _>("alias");
        let ssh_user = row.get::<Option<String>, _>("ssh_user");
        let identity_file = row.get::<Option<String>, _>("identity_file");
        let identity_name = identity_file.as_deref().map(identity_name_from_path);
        let source_label = row.get::<String, _>("source_label");
        let probed_hostname = row.get::<Option<String>, _>("probed_hostname");
        let probed_machine_id = row.get::<Option<String>, _>("probed_machine_id");
        let options = crate::inventory::SshOptions::default();
        let mut tags = row_tags(&row).into_iter().collect::<Vec<_>>();
        if let Some(machine_id) = probed_machine_id.as_deref() {
            if machine_id.starts_with("digest:") {
                tags.push("device-clue-observed".into());
            }
        }
        if let Some(hostname) = probed_hostname.as_deref() {
            tags.push(format!("hostname:{hostname}"));
        }
        tags.extend([
            "imported".to_string(),
            format!("source:{source_label}"),
            format!("source-host:{}", row.get::<String, _>("source_host")),
            format!("source-user:{}", row.get::<String, _>("source_user")),
            format!("source-port:{}", row.get::<i64, _>("source_port")),
        ]);
        if row.get::<Option<String>, _>("archived_at").is_some() {
            tags.push("archived".to_string());
        }
        tags.sort();
        tags.dedup();
        let suggested_action = if tags.iter().any(|tag| tag == "cannot-login") {
            " Suggested action: verify SSH user, port, IdentityFile and ProxyJump; retry probe after editing, or archive the stale host if it has been decommissioned."
        } else {
            ""
        };
        let aliases = vec![alias.clone()];
        inventory.hosts.push(crate::inventory::Host {
            name: row.get::<String, _>("id"),
            aliases,
            host_name: Some(row.get::<Option<String>, _>("host_name").unwrap_or(alias)),
            network: None,
            users: ssh_user
                .map(|user| {
                    vec![crate::inventory::HostUser {
                        user,
                        alias_suffix: None,
                        identity: identity_name.clone(),
                    }]
                })
                .unwrap_or_default(),
            port: row
                .get::<Option<i64>, _>("ssh_port")
                .and_then(|v| u16::try_from(v).ok()),
            identity: identity_name,
            proxy_jump: row.get::<Option<String>, _>("proxy_jump"),
            tags,
            notes: Some(format!(
                "Imported from SSH config. Last success: {}. Last failure: {}. Distro: {}.{}{}",
                row.get::<Option<String>, _>("last_success_at")
                    .unwrap_or_else(|| "-".to_string()),
                row.get::<Option<String>, _>("last_failure_at")
                    .unwrap_or_else(|| "-".to_string()),
                row.get::<Option<String>, _>("distro")
                    .unwrap_or_else(|| "-".to_string()),
                format!(
                    " Probed hostname: {}.",
                    probed_hostname.as_deref().unwrap_or("-")
                ),
                suggested_action
            )),
            trust_status: "imported".to_string(),
            options,
        });
    }

    let key_archived_clause = if include_archived {
        ""
    } else {
        " AND archived_at IS NULL"
    };
    let key_rows = sqlx::query(&format!(
        "SELECT id, key_path, key_type, public_key, comment, fingerprint, source_label, source_host, source_user, source_port, archived_at
         FROM ssh_key_inventory WHERE owner_email = ?{key_archived_clause} ORDER BY source_label, key_path"
    ))
    .bind(owner_email)
    .fetch_all(&state.pool)
    .await?;

    for row in key_rows {
        let key_path = row.get::<String, _>("key_path");
        let source_label = row.get::<String, _>("source_label");
        let public_key = row.get::<String, _>("public_key");
        let source_port = row.get::<i64, _>("source_port");
        let mut tags = vec!["imported".to_string(), format!("source:{source_label}")];
        if row.get::<Option<String>, _>("archived_at").is_some() {
            tags.push("archived".to_string());
        }
        inventory.identities.push(crate::inventory::SshIdentity {
            key_id: Some(row.get::<String, _>("id")),
            source_type: Some("imported".to_string()),
            name: identity_name_from_path(&key_path),
            fingerprint: row.get::<Option<String>, _>("fingerprint"),
            public_key: Some(public_key.clone()),
            key_type: row.get::<Option<String>, _>("key_type"),
            owner: Some(owner_email.to_string()),
            identity_file: Some(key_path.clone()),
            usage: Some(format!(
                "Imported from {}/{}/{}:{}",
                source_label,
                row.get::<String, _>("source_host"),
                row.get::<String, _>("source_user"),
                source_port
            )),
            expires_at: row.get::<Option<String>, _>("comment"),
            tags,
            host_usage_count: identity_usage_count(&state.pool, owner_email, &key_path).await?,
            trusted_host_count: trusted_host_count(&state.pool, owner_email, &public_key).await?,
            source_host: Some(row.get::<String, _>("source_host")),
            source_user: Some(row.get::<String, _>("source_user")),
            source_port: u16::try_from(source_port).ok(),
        });
    }

    let user_key_rows = sqlx::query(&format!(
        "SELECT id, name, private_key_path, public_key, key_type, fingerprint, archived_at
         FROM user_ssh_keys WHERE owner_email = ?{key_archived_clause} ORDER BY name"
    ))
    .bind(owner_email)
    .fetch_all(&state.pool)
    .await?;

    for row in user_key_rows {
        let public_key = row.get::<String, _>("public_key");
        let private_path = row.get::<Option<String>, _>("private_key_path");
        let mut tags = vec!["user-key".to_string()];
        if row.get::<Option<String>, _>("archived_at").is_some() {
            tags.push("archived".to_string());
        }
        inventory.identities.push(crate::inventory::SshIdentity {
            key_id: Some(row.get::<String, _>("id")),
            source_type: Some("user".to_string()),
            name: row.get::<String, _>("name"),
            fingerprint: row.get::<Option<String>, _>("fingerprint"),
            public_key: Some(public_key.clone()),
            key_type: row.get::<Option<String>, _>("key_type"),
            owner: Some(owner_email.to_string()),
            identity_file: private_path.clone(),
            usage: Some("User-managed SSH key".to_string()),
            expires_at: None,
            tags,
            host_usage_count: match private_path.as_deref() {
                Some(path) => identity_usage_count(&state.pool, owner_email, path).await?,
                None => 0,
            },
            trusted_host_count: trusted_host_count(&state.pool, owner_email, &public_key).await?,
            source_host: Some("local-user-settings".to_string()),
            source_user: Some(owner_email.to_string()),
            source_port: None,
        });
    }

    for host in &inventory.hosts {
        if host.tags.iter().any(|tag| tag == "openwrt") {
            let mut router_tags = host.tags.clone();
            router_tags.push(format!("host-id:{}", host.name));
            router_tags.sort();
            router_tags.dedup();
            inventory.routers.push(crate::inventory::Router {
                name: host
                    .aliases
                    .first()
                    .cloned()
                    .unwrap_or_else(|| host.name.clone()),
                hostname: host
                    .host_name
                    .clone()
                    .unwrap_or_else(|| host.aliases.first().cloned().unwrap_or_default()),
                network: host.network.clone(),
                openwrt_version: host
                    .notes
                    .as_ref()
                    .and_then(|_| Some("detected".to_string())),
                model: Some("OpenWrt".to_string()),
                lan_interfaces: vec![],
                wan_interfaces: vec![],
                packages: vec![],
                tags: router_tags,
                notes: Some("Detected from /etc/os-release during SSH probe.".to_string()),
            });
        }
    }

    Ok(inventory)
}

async fn identity_usage_count(
    pool: &SqlitePool,
    owner_email: &str,
    identity_file: &str,
) -> Result<usize> {
    let count = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM ssh_host_entries WHERE owner_email = ? AND identity_file = ? AND archived_at IS NULL",
    )
    .bind(owner_email)
    .bind(identity_file)
    .fetch_one(pool)
    .await?;
    Ok(count.max(0) as usize)
}

async fn trusted_host_count(
    pool: &SqlitePool,
    owner_email: &str,
    public_key: &str,
) -> Result<usize> {
    let count = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(DISTINCT host_entry_id) FROM host_authorized_keys k WHERE k.owner_email = ? AND k.revoked_at IS NULL AND k.public_key = ?
         AND EXISTS (SELECT 1 FROM ssh_host_entries h WHERE h.id=k.host_entry_id AND h.owner_email=k.owner_email AND h.archived_at IS NULL)",
    )
    .bind(owner_email)
    .bind(public_key)
    .fetch_one(pool)
    .await?;
    Ok(count.max(0) as usize)
}

async fn load_network_inventory(
    pool: &SqlitePool,
    owner_email: &str,
) -> Result<NetworkInventoryResponse> {
    let mut tx = pool.begin().await?;
    let host_rows = sqlx::query("SELECT id,alias,host_name,source_label,ssh_user,ssh_port,proxy_jump,distro,last_success_at,last_failure_at FROM ssh_host_entries WHERE owner_email = ? AND archived_at IS NULL ORDER BY alias,id")
        .bind(owner_email).fetch_all(&mut *tx).await?;
    let section_rows = sqlx::query("SELECT host_entry_id, section, status, source, attempted_at, good_at, good_source FROM host_probe_sections WHERE owner_email = ?")
        .bind(owner_email).fetch_all(&mut *tx).await?;
    let mut sections = BTreeMap::<String, BTreeMap<String, serde_json::Value>>::new();
    for section in section_rows {
        sections.entry(section.get("host_entry_id")).or_default().insert(section.get("section"), serde_json::json!({
            "status": section.get::<String,_>("status"), "source": section.get::<String,_>("source"),
            "attempted_at": section.get::<String,_>("attempted_at"), "good_at": section.get::<Option<String>,_>("good_at"),
            "good_source": section.get::<Option<String>,_>("good_source"),
        }));
    }
    let hosts = host_rows.into_iter().map(|row| {
        let id: String = row.get("id");
        let section_map = sections.remove(&id).unwrap_or_default();
        let reachable = match section_map.get("login").and_then(|v| v["status"].as_str()) {
            Some("ok" | "authentication_denied" | "host_key_unverified") => "ssh_responded",
            Some("ssh_refused") => "connection_refused",
            _ => "unknown",
        };
        serde_json::json!({
            "id": id, "alias": row.get::<String,_>("alias"), "endpoint": row.get::<Option<String>,_>("host_name"),
            "source_label": row.get::<String,_>("source_label"), "ssh_user": row.get::<Option<String>,_>("ssh_user"),
            "ssh_port": row.get::<Option<i64>,_>("ssh_port"), "proxy_jump": row.get::<Option<String>,_>("proxy_jump"),
            "platform": row.get::<Option<String>,_>("distro"), "last_success_at": row.get::<Option<String>,_>("last_success_at"),
            "last_failure_at": row.get::<Option<String>,_>("last_failure_at"), "sections": section_map, "reachability": reachable,
        })
    }).collect();
    let rows = sqlx::query(
        "SELECT i.host_entry_id, h.alias AS host_alias, i.interface_name, i.ip_cidr, i.mac_address, i.ip_family, i.network_cidr,
         i.gateway_ip, i.gateway_mac, i.address_source, i.interface_kind, i.admin_up, i.link_state, i.captured_at
         FROM host_network_interfaces i JOIN ssh_host_entries h ON h.id = i.host_entry_id AND h.owner_email = i.owner_email
         WHERE i.owner_email = ? AND h.archived_at IS NULL ORDER BY h.alias, i.interface_name, i.ip_family, i.ip_cidr, i.id")
        .bind(owner_email).fetch_all(&mut *tx).await?;
    let mut interfaces = Vec::new();
    let mut networks: BTreeMap<String, DiscoveredNetwork> = BTreeMap::new();
    for row in rows {
        let host = NetworkHost {
            host_id: row.get("host_entry_id"),
            host_alias: row.get("host_alias"),
            captured_at: row.get("captured_at"),
            network_cidr: row.get("network_cidr"),
            interface_name: row.get("interface_name"),
            ip_cidr: row.get("ip_cidr"),
            mac_address: row.get("mac_address"),
            address_source: row.get("address_source"),
            interface_kind: row.get("interface_kind"),
            admin_up: row.get("admin_up"),
            link_state: row.get("link_state"),
        };
        interfaces.push(host.clone());
        let Some(network_cidr) = host.network_cidr.clone() else {
            continue;
        };
        let ip_family = row
            .get::<Option<String>, _>("ip_family")
            .unwrap_or_else(|| "unknown".to_string());
        let gateway_ip = row.get::<Option<String>, _>("gateway_ip");
        let gateway_mac = row.get::<Option<String>, _>("gateway_mac");
        let key = format!(
            "{}|{}|{}|{}|{}",
            host.host_id,
            ip_family,
            network_cidr,
            gateway_ip.as_deref().unwrap_or("-"),
            gateway_mac.as_deref().unwrap_or("-")
        );
        let entry = networks
            .entry(key.clone())
            .or_insert_with(|| DiscoveredNetwork {
                key,
                network_cidr: network_cidr.clone(),
                ip_family: ip_family.clone(),
                gateway_ip: gateway_ip.clone(),
                gateway_mac: gateway_mac.clone(),
                host_count: 0,
                interface_count: 0,
                hosts: Vec::new(),
                interface_kinds: Vec::new(),
                address_sources: Vec::new(),
            });
        if let Some(kind) = host.interface_kind.clone() {
            if !entry.interface_kinds.contains(&kind) {
                entry.interface_kinds.push(kind);
            }
        }
        if let Some(source) = host.address_source.clone() {
            if !entry.address_sources.contains(&source) {
                entry.address_sources.push(source);
            }
        }
        entry.hosts.push(host);
    }

    let mut networks = networks.into_values().collect::<Vec<_>>();
    for network in &mut networks {
        network.interface_count = network.hosts.len();
        network.host_count = network
            .hosts
            .iter()
            .map(|host| host.host_id.clone())
            .collect::<BTreeSet<_>>()
            .len();
    }

    let route_rows = sqlx::query(
        "SELECT r.host_entry_id, h.alias AS host_alias, r.interface_name, r.ip_family, r.destination, r.gateway_ip, r.gateway_mac, r.route_kind, r.route_scope, r.metric, r.captured_at, r.table_name
         FROM host_network_routes r JOIN ssh_host_entries h ON h.id = r.host_entry_id AND h.owner_email = r.owner_email
         WHERE r.owner_email = ? AND h.archived_at IS NULL
         ORDER BY host_alias, ip_family, destination, r.interface_name, r.gateway_ip, r.id",
    )
    .bind(owner_email)
    .fetch_all(&mut *tx)
    .await?;
    let routes = route_rows
        .into_iter()
        .map(|row| DiscoveredRoute {
            host_id: row.get("host_entry_id"),
            captured_at: row.get("captured_at"),
            route_scope: row.get("route_scope"),
            table_name: row.get("table_name"),
            metric: row
                .get::<Option<i64>, _>("metric")
                .and_then(|m| u32::try_from(m).ok()),
            host_alias: row.get::<String, _>("host_alias"),
            interface_name: row.get::<Option<String>, _>("interface_name"),
            ip_family: row.get::<String, _>("ip_family"),
            destination: row.get::<String, _>("destination"),
            gateway_ip: row.get::<Option<String>, _>("gateway_ip"),
            gateway_mac: row.get::<Option<String>, _>("gateway_mac"),
            route_kind: row.get::<Option<String>, _>("route_kind"),
        })
        .collect();

    let vpn_rows = sqlx::query(
        "SELECT host_entry_id, captured_at, host_alias, config_path, mode, status, proto, dev, local_port
         FROM host_openvpn_configs o
         WHERE owner_email = ? AND EXISTS (SELECT 1 FROM ssh_host_entries h WHERE h.id = o.host_entry_id AND h.owner_email = o.owner_email AND h.archived_at IS NULL)
         ORDER BY host_alias, mode, config_path",
    )
    .bind(owner_email)
    .fetch_all(&mut *tx)
    .await?;
    let vpns = vpn_rows
        .into_iter()
        .map(|row| DiscoveredOpenVpn {
            host_id: row.get("host_entry_id"),
            captured_at: row.get("captured_at"),
            config_present: true,
            tunnel_status: "unknown",
            peer_status: "unknown",
            route_status: "unknown",
            host_alias: row.get::<String, _>("host_alias"),
            config_path: row.get::<String, _>("config_path"),
            mode: row.get::<Option<String>, _>("mode"),
            status: row.get::<Option<String>, _>("status"),
            proto: row.get::<Option<String>, _>("proto"),
            dev: row.get::<Option<String>, _>("dev"),
            local_port: row.get::<Option<String>, _>("local_port"),
        })
        .collect();

    let client_rows = sqlx::query(
        "SELECT router_entry_id, captured_at, router_alias, source, ip_address, mac_address, hostname, interface_name, expires_at, raw_line
         FROM router_clients o
         WHERE owner_email = ? AND EXISTS (SELECT 1 FROM ssh_host_entries h WHERE h.id = o.router_entry_id AND h.owner_email = o.owner_email AND h.archived_at IS NULL)
         ORDER BY router_alias, source, hostname, ip_address, mac_address",
    )
    .bind(owner_email)
    .fetch_all(&mut *tx)
    .await?;
    let router_clients = client_rows
        .into_iter()
        .map(|row| RouterClient {
            router_id: row.get("router_entry_id"),
            captured_at: row.get("captured_at"),
            device_key: row
                .get::<Option<String>, _>("mac_address")
                .map(|mac| format!("{}:{mac}", row.get::<String, _>("router_entry_id"))),
            router_alias: row.get::<String, _>("router_alias"),
            source: row.get::<String, _>("source"),
            ip_address: row.get::<Option<String>, _>("ip_address"),
            mac_address: row.get::<Option<String>, _>("mac_address"),
            hostname: row.get::<Option<String>, _>("hostname"),
            interface_name: row.get::<Option<String>, _>("interface_name"),
            expires_at: row.get::<Option<String>, _>("expires_at"),
            raw_line: row.get::<String, _>("raw_line"),
        })
        .collect();

    let topology_rows = sqlx::query(
        "SELECT router_entry_id, captured_at, router_alias, source, local_interface, remote_chassis, remote_port, mac_address, vlan_id, raw_line
         FROM router_topology_observations o
         WHERE owner_email = ? AND EXISTS (SELECT 1 FROM ssh_host_entries h WHERE h.id = o.router_entry_id AND h.owner_email = o.owner_email AND h.archived_at IS NULL)
         ORDER BY router_alias, source, local_interface, remote_chassis, remote_port",
    )
    .bind(owner_email)
    .fetch_all(&mut *tx)
    .await?;
    let router_topology = topology_rows
        .into_iter()
        .map(|row| RouterTopologyObservation {
            router_id: row.get("router_entry_id"),
            captured_at: row.get("captured_at"),
            router_alias: row.get::<String, _>("router_alias"),
            source: row.get::<String, _>("source"),
            local_interface: row.get::<Option<String>, _>("local_interface"),
            remote_chassis: row.get::<Option<String>, _>("remote_chassis"),
            remote_port: row.get::<Option<String>, _>("remote_port"),
            mac_address: row.get::<Option<String>, _>("mac_address"),
            vlan_id: row.get::<Option<String>, _>("vlan_id"),
            raw_line: row.get::<String, _>("raw_line"),
        })
        .collect();

    tx.commit().await?;
    let mut report = NetworkInventoryResponse {
        snapshot_version: String::new(),
        hosts,
        interfaces,
        networks,
        routes,
        vpns,
        router_clients,
        router_topology,
    };
    report.snapshot_version = content_version(&serde_json::to_string(&report)?);
    Ok(report)
}

fn identity_name_from_path(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .and_then(|v| v.to_str())
        .unwrap_or(path)
        .replace('.', "-")
}

async fn load_host_rows(
    pool: &SqlitePool,
    owner_email: &str,
    ids: Option<&[String]>,
) -> Result<Vec<sqlx::sqlite::SqliteRow>> {
    let base = "SELECT id, owner_email, source_id, alias, host_name, ssh_user, ssh_port, identity_file, proxy_jump, source_label, source_host, source_user, source_port, options_json, tags_json, last_success_at, last_failure_at, os_release, distro, probed_hostname, probed_machine_id, archived_at FROM ssh_host_entries WHERE owner_email = ?";
    if let Some(ids) = ids {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = std::iter::repeat("?")
            .take(ids.len())
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!("{base} AND archived_at IS NULL AND id IN ({placeholders}) ORDER BY source_label, alias");
        let mut query = sqlx::query(&sql).bind(owner_email.to_string());
        for id in ids {
            query = query.bind(id);
        }
        Ok(query.fetch_all(pool).await?)
    } else {
        Ok(sqlx::query(&format!(
            "{base} AND archived_at IS NULL ORDER BY source_label, alias"
        ))
        .bind(owner_email)
        .fetch_all(pool)
        .await?)
    }
}

fn row_tags(row: &sqlx::sqlite::SqliteRow) -> BTreeSet<String> {
    let raw = row
        .try_get::<String, _>("tags_json")
        .unwrap_or_else(|_| "[]".to_string());
    serde_json::from_str::<Vec<String>>(&raw)
        .unwrap_or_default()
        .into_iter()
        .collect()
}

fn parse_os_release_id(content: &str) -> Option<String> {
    for line in content.lines() {
        if let Some(value) = line.strip_prefix("ID=") {
            return Some(value.trim_matches('"').to_ascii_lowercase());
        }
    }
    None
}

async fn store_authorized_keys(
    pool: &SqlitePool,
    owner_email: &str,
    row: &sqlx::sqlite::SqliteRow,
    content: &str,
) -> Result<()> {
    let mut keys = Vec::new();
    for line in content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        keys.push(
            ssh_import::parse_authorized_key(line)
                .ok_or_else(|| anyhow!("invalid authorized keys snapshot"))?,
        );
    }
    let host_id: String = row.get("id");
    let host_alias: String = row.get("alias");
    let ssh_user: Option<String> = row.get("ssh_user");
    let mut tx = pool.begin().await?;
    let current = serde_json::to_string(&keys.iter().map(|(_, key, _)| key).collect::<Vec<_>>())?;
    sqlx::query("INSERT INTO host_key_revocations (id, owner_email, host_entry_id, fingerprint)
        SELECT lower(hex(randomblob(16))),owner_email,host_entry_id,fingerprint FROM host_authorized_keys
        WHERE owner_email=? AND host_entry_id=? AND revoked_at IS NULL
        AND public_key NOT IN (SELECT value FROM json_each(?))")
        .bind(owner_email).bind(&host_id).bind(&current).execute(&mut *tx).await?;
    sqlx::query("UPDATE host_authorized_keys SET revoked_at = CURRENT_TIMESTAMP WHERE owner_email = ? AND host_entry_id = ?
        AND revoked_at IS NULL AND public_key NOT IN (SELECT value FROM json_each(?))")
        .bind(owner_email).bind(&host_id).bind(&current).execute(&mut *tx).await?;
    let empty = keys.is_empty();
    for (kind, key, print) in keys {
        sqlx::query("INSERT INTO host_authorized_keys (id,owner_email,host_entry_id,host_alias,ssh_user,public_key,key_type,fingerprint)
                     VALUES (?,?,?,?,?,?,?,?) ON CONFLICT(owner_email,host_entry_id,public_key) DO UPDATE
                     SET revoked_at = NULL, comment = NULL, fingerprint = excluded.fingerprint, imported_at = CURRENT_TIMESTAMP")
            .bind(uuid::Uuid::new_v4().to_string()).bind(owner_email).bind(&host_id).bind(&host_alias)
            .bind(&ssh_user).bind(key).bind(kind).bind(print).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    if empty {
        Err(anyhow!("empty"))
    } else {
        Ok(())
    }
}

async fn collect_network_snapshot(
    pool: &SqlitePool,
    owner_email: &str,
    row: &sqlx::sqlite::SqliteRow,
    authority: &Authority,
    platform: &str,
) -> Result<()> {
    let (addr, v4, v6, neigh) = match platform {
        "linux" | "openwrt" => (
            "command -v ip >/dev/null || exit 69; ip address",
            "ip -4 -o route show table all 2>/dev/null || ip -4 route show table all",
            "ip -6 -o route show table all 2>/dev/null || ip -6 route show table all",
            "ip neigh show",
        ),
        "macos" => (
            "ifconfig -a",
            "netstat -rn -f inet",
            "netstat -rn -f inet6",
            "arp -an",
        ),
        _ => return Err(anyhow!("unsupported")),
    };
    let ip_addr = authority.command(row, addr).await?;
    let ipv4 = authority.command(row, v4).await?;
    let ipv6 = authority.command(row, v6).await?;
    let arp = authority.command(row, neigh).await.unwrap_or_default();
    let (interfaces, routes) = parse_network(platform, &ip_addr, &ipv4, &ipv6)?;
    let mut tx = pool.begin().await?;
    let host_entry_id = row.get::<String, _>("id");
    let host_alias = row.get::<String, _>("alias");
    sqlx::query("DELETE FROM host_network_interfaces WHERE owner_email = ? AND host_entry_id = ?")
        .bind(owner_email)
        .bind(&host_entry_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM host_network_routes WHERE owner_email = ? AND host_entry_id = ?")
        .bind(owner_email)
        .bind(&host_entry_id)
        .execute(&mut *tx)
        .await?;

    let arp_entries = parse_gateway_macs(&arp);
    let mut routes = routes;
    for route in &mut routes {
        if let Some(gateway_ip) = route.gateway_ip.as_deref() {
            route.gateway_mac = arp_entries.get(gateway_ip).cloned();
        }
        sqlx::query(
            "INSERT INTO host_network_routes (id, owner_email, host_entry_id, host_alias, interface_name, ip_family, destination, gateway_ip, gateway_mac, route_kind, raw_line, route_scope, metric, table_name)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(owner_email)
        .bind(&host_entry_id)
        .bind(&host_alias)
        .bind(&route.interface_name)
        .bind(&route.ip_family)
        .bind(&route.destination)
        .bind(&route.gateway_ip)
        .bind(&route.gateway_mac)
        .bind(&route.route_kind)
        .bind(&route.raw_line)
        .bind(&route.route_scope)
        .bind(route.metric.map(i64::from))
        .bind(&route.table_name)
        .execute(&mut *tx)
        .await?;
    }

    for iface in interfaces {
        let candidates = routes
            .iter()
            .filter(|route| {
                route.destination == "default"
                    && route.ip_family == iface.ip_family.clone().unwrap_or_default()
                    && route.interface_name.as_deref() == Some(iface.interface_name.as_str())
            })
            .collect::<Vec<_>>();
        // Multiple scoped/default candidates remain separate in the route table.
        let matching_route = if candidates.len() == 1 {
            candidates.first().copied()
        } else {
            None
        };
        sqlx::query(
            "INSERT INTO host_network_interfaces (id, owner_email, host_entry_id, host_alias, interface_name, ip_cidr, mac_address, ip_family, network_cidr, gateway_ip, gateway_mac, address_source, interface_kind, admin_up, link_state)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(owner_email)
        .bind(&host_entry_id)
        .bind(&host_alias)
        .bind(&iface.interface_name)
        .bind(&iface.ip_cidr)
        .bind(&iface.mac_address)
        .bind(&iface.ip_family)
        .bind(&iface.network_cidr)
        .bind(matching_route.and_then(|route| route.gateway_ip.clone()))
        .bind(matching_route.and_then(|route| route.gateway_mac.clone()))
        .bind(&iface.address_source)
        .bind(&iface.interface_kind)
        .bind(iface.admin_up)
        .bind(&iface.link_state)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn collect_openvpn_inventory(
    pool: &SqlitePool,
    owner_email: &str,
    row: &sqlx::sqlite::SqliteRow,
    authority: &Authority,
) -> Result<()> {
    let output = authority.command(row, OPENVPN_DISCOVERY_COMMAND).await?;
    let configs = parse_openvpn_inventory(&output)?;
    let mut tx = pool.begin().await?;
    let host_entry_id = row.get::<String, _>("id");
    let host_alias = row.get::<String, _>("alias");
    sqlx::query("DELETE FROM host_openvpn_configs WHERE owner_email = ? AND host_entry_id = ?")
        .bind(owner_email)
        .bind(&host_entry_id)
        .execute(&mut *tx)
        .await?;
    let empty = configs.is_empty();
    for config in configs {
        sqlx::query(
            "INSERT INTO host_openvpn_configs
          (id,owner_email,host_entry_id,host_alias,config_path,mode,status,proto,dev,local_port)
          VALUES (?,?,?,?,?,?,?,?,?,?)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(owner_email)
        .bind(&host_entry_id)
        .bind(&host_alias)
        .bind(&config.config_path)
        .bind(&config.mode)
        .bind(&config.status)
        .bind(&config.proto)
        .bind(&config.dev)
        .bind(&config.local_port)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    if empty {
        Err(anyhow!("empty"))
    } else {
        Ok(())
    }
}

async fn collect_openwrt_clients(
    pool: &SqlitePool,
    owner_email: &str,
    row: &sqlx::sqlite::SqliteRow,
    authority: &Authority,
) -> Result<()> {
    let output = authority
        .command(row, OPENWRT_CLIENT_DISCOVERY_COMMAND)
        .await?;
    let body = output
        .strip_suffix("__NETWARD_COMPLETE__\n")
        .ok_or_else(|| anyhow!("incomplete OpenWrt observation"))?;
    let clients = parse_openwrt_clients(body);
    let topology = parse_openwrt_topology_observations(body);
    let empty = clients.is_empty() && topology.is_empty();
    let mut tx = pool.begin().await?;
    let router_entry_id = row.get::<String, _>("id");
    let router_alias = row.get::<String, _>("alias");
    sqlx::query("DELETE FROM router_clients WHERE owner_email = ? AND router_entry_id = ?")
        .bind(owner_email)
        .bind(&router_entry_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM router_topology_observations WHERE owner_email = ? AND router_entry_id = ?",
    )
    .bind(owner_email)
    .bind(&router_entry_id)
    .execute(&mut *tx)
    .await?;
    for client in clients {
        sqlx::query(
            "INSERT INTO router_clients (id, owner_email, router_entry_id, router_alias, source, ip_address, mac_address, hostname, interface_name, expires_at, raw_line)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(owner_email, router_entry_id, source, ip_address, mac_address) DO UPDATE SET hostname = excluded.hostname, interface_name = excluded.interface_name, expires_at = excluded.expires_at, raw_line = excluded.raw_line, captured_at = CURRENT_TIMESTAMP",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(owner_email)
        .bind(&router_entry_id)
        .bind(&router_alias)
        .bind(&client.source)
        .bind(&client.ip_address)
        .bind(&client.mac_address)
        .bind(&client.hostname)
        .bind(&client.interface_name)
        .bind(&client.expires_at)
        .bind(&client.raw_line)
        .execute(&mut *tx)
        .await?;
    }
    for observation in topology {
        sqlx::query(
            "INSERT INTO router_topology_observations (id, owner_email, router_entry_id, router_alias, source, local_interface, remote_chassis, remote_port, mac_address, vlan_id, raw_line)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(owner_email)
        .bind(&router_entry_id)
        .bind(&router_alias)
        .bind(&observation.source)
        .bind(&observation.local_interface)
        .bind(&observation.remote_chassis)
        .bind(&observation.remote_port)
        .bind(&observation.mac_address)
        .bind(&observation.vlan_id)
        .bind(&observation.raw_line)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    if empty {
        Err(anyhow!("empty"))
    } else {
        Ok(())
    }
}

// Emit only typed enums and numeric ports, never configuration text, paths or process arguments.
const OPENVPN_DISCOVERY_COMMAND: &str = r#"
set -e
command -v awk >/dev/null 2>&1 || exit 69
for f in /etc/openvpn/*.conf /etc/openvpn/server/*.conf /etc/openvpn/client/*.conf; do
  [ -e "$f" ] || continue
  [ -f "$f" ] && [ -r "$f" ] || exit 77
  echo INSTANCE
  awk '
    /^[[:space:]]*<\// { if ($1 == "</" section ">") section = ""; next }
    section != "" { next }
    /^[[:space:]]*<[[:alnum:]_-]+>/ { section=$1; sub(/^</,"",section); sub(/>$/,"",section); next }
    $1 == "client" && NF == 1 { print "mode client" }
    ($1 == "server" || $1 == "server-ipv6") { print "mode server" }
    $1 == "proto" && $2 ~ /^(udp|udp4|udp6|tcp|tcp4|tcp6|tcp-client|tcp-server)$/ { print "proto " $2 }
    ($1 == "port" || $1 == "lport") && $2 ~ /^[0-9]+$/ && $2 > 0 && $2 < 65536 { printf "port %d\n", $2 }
    $1 == "dev" && $2 ~ /^(tun|tap)[0-9]*$/ { print "dev " substr($2,1,3) }
    END { if (section != "") exit 65 }
  ' "$f" 2>/dev/null || exit 65
  name=${f##*/}
  name=${name%.conf}
  service=unknown
  case "$name" in
    ''|*[!a-zA-Z0-9_-]*) ;;
    *)
      case "$f" in
        /etc/openvpn/client/*) unit="openvpn-client@$name.service" ;;
        /etc/openvpn/server/*) unit="openvpn-server@$name.service" ;;
        *) unit="openvpn@$name.service" ;;
      esac
      if command -v systemctl >/dev/null 2>&1; then
        state=$(systemctl show --property=LoadState --property=ActiveState "$unit" 2>/dev/null) || state=
        case "$state" in
          *LoadState=loaded*)
            service=$(printf '%s\n' "$state" | sed -n 's/^ActiveState=//p') ;;
        esac
      fi
      ;;
  esac
  case "$service" in active|inactive|failed|activating|deactivating) ;; *) service=unknown ;; esac
  printf 'service %s\n' "$service"
done
if [ -e /etc/config/openvpn ]; then
  [ -f /etc/config/openvpn ] && [ -r /etc/config/openvpn ] || exit 77
  echo INSTANCE_UCI
fi
echo COMPLETE
"#;

const OPENWRT_CLIENT_DISCOVERY_COMMAND: &str = r#"
set -e
command -v ip >/dev/null 2>&1 || exit 69
echo "__NETWARD_DHCP_LEASES__"
[ -e /tmp/dhcp.leases ] || exit 69
[ -r /tmp/dhcp.leases ] || exit 77
cat /tmp/dhcp.leases
echo "__NETWARD_ODHCPD_LEASES__"
for f in /tmp/hosts/odhcpd /tmp/odhcpd/dhcp.leases; do
  [ -e "$f" ] || continue
  [ -r "$f" ] || exit 77
  cat "$f"
done
echo "__NETWARD_NEIGH__"
ip neigh show
if command -v bridge >/dev/null 2>&1; then
  echo "__NETWARD_BRIDGE_FDB__"
  bridge fdb show
  echo "__NETWARD_BRIDGE_VLAN__"
  bridge vlan show
fi
echo "__NETWARD_COMPLETE__"
"#;

fn parse_openvpn_inventory(output: &str) -> Result<Vec<ParsedOpenVpn>> {
    let mut rows: Vec<ParsedOpenVpn> = Vec::new();
    let mut lines = output.lines().peekable();
    while let Some(line) = lines.next() {
        match line {
            "COMPLETE" if lines.peek().is_none() => return Ok(rows),
            "INSTANCE" | "INSTANCE_UCI" => rows.push(ParsedOpenVpn {
                config_path: format!(
                    "{} #{}",
                    if line == "INSTANCE_UCI" {
                        "OpenWrt UCI (presence only)"
                    } else {
                        "OpenVPN config"
                    },
                    rows.len() + 1
                ),
                mode: None,
                status: Some("unknown".into()),
                proto: None,
                dev: None,
                local_port: None,
            }),
            _ => {
                let row = rows
                    .last_mut()
                    .ok_or_else(|| anyhow!("invalid VPN inventory"))?;
                let (key, value) = line
                    .split_once(' ')
                    .ok_or_else(|| anyhow!("invalid VPN inventory"))?;
                match (key, value) {
                    ("mode", "server" | "client") => row.mode = Some(value.into()),
                    (
                        "proto",
                        "udp" | "udp4" | "udp6" | "tcp" | "tcp4" | "tcp6" | "tcp-client"
                        | "tcp-server",
                    ) => row.proto = Some(value.into()),
                    ("dev", "tun" | "tap") => row.dev = Some(value.into()),
                    (
                        "service",
                        "active" | "inactive" | "failed" | "activating" | "deactivating"
                        | "unknown",
                    ) => row.status = Some(value.into()),
                    ("port", value) => {
                        row.local_port = Some(
                            value
                                .parse::<u16>()
                                .ok()
                                .filter(|v| *v > 0)
                                .ok_or_else(|| anyhow!("invalid VPN port"))?
                                .to_string(),
                        )
                    }
                    _ => return Err(anyhow!("invalid VPN inventory")),
                }
            }
        }
    }
    Err(anyhow!("incomplete VPN inventory"))
}

fn parse_openwrt_clients(output: &str) -> Vec<ParsedRouterClient> {
    let mut section = "";
    let mut clients = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        match trimmed {
            "__NETWARD_DHCP_LEASES__" => {
                section = "dhcp";
                continue;
            }
            "__NETWARD_ODHCPD_LEASES__" => {
                section = "odhcpd";
                continue;
            }
            "__NETWARD_NEIGH__" => {
                section = "neigh";
                continue;
            }
            "__NETWARD_BRIDGE_FDB__" => {
                section = "bridge-fdb";
                continue;
            }
            "__NETWARD_BRIDGE_VLAN__"
            | "__NETWARD_IP_LINK_DETAIL__"
            | "__NETWARD_UCI_NETWORK__"
            | "__NETWARD_SWITCH__"
            | "__NETWARD_LLDP__" => {
                section = "topology";
                continue;
            }
            _ if trimmed.is_empty() => continue,
            _ => {}
        }
        let parsed = match section {
            "dhcp" => parse_openwrt_dhcp_lease(trimmed),
            "odhcpd" => parse_openwrt_odhcpd_lease(trimmed),
            "neigh" => parse_neighbor_client(trimmed),
            "bridge-fdb" => parse_bridge_fdb_client(trimmed),
            _ => None,
        };
        if let Some(client) = parsed {
            clients.push(client);
        }
    }
    clients
}

fn parse_openwrt_topology_observations(output: &str) -> Vec<ParsedRouterTopologyObservation> {
    let mut section = "";
    let mut observations = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        match trimmed {
            "__NETWARD_BRIDGE_FDB__" => {
                section = "bridge-fdb";
                continue;
            }
            "__NETWARD_BRIDGE_VLAN__" => {
                section = "bridge-vlan";
                continue;
            }
            "__NETWARD_IP_LINK_DETAIL__" => {
                section = "ip-link-detail";
                continue;
            }
            "__NETWARD_UCI_NETWORK__" => {
                section = "uci-network";
                continue;
            }
            "__NETWARD_SWITCH__" => {
                section = "switch";
                continue;
            }
            "__NETWARD_LLDP__" => {
                section = "lldp";
                continue;
            }
            "__NETWARD_DHCP_LEASES__" | "__NETWARD_ODHCPD_LEASES__" | "__NETWARD_NEIGH__" => {
                section = "";
                continue;
            }
            _ if trimmed.is_empty() => continue,
            _ => {}
        }

        let observation = match section {
            "bridge-fdb" => parse_bridge_fdb_observation(trimmed),
            "bridge-vlan" => parse_bridge_vlan_observation(trimmed),
            "ip-link-detail" => parse_raw_topology_observation("ip-link-detail", trimmed),
            "uci-network" => parse_raw_topology_observation("uci-network", trimmed),
            "switch" => parse_switch_observation(trimmed),
            "lldp" => parse_lldp_observation(trimmed),
            _ => None,
        };
        if let Some(observation) = observation {
            observations.push(observation);
        }
    }
    observations
}

fn parse_openwrt_dhcp_lease(line: &str) -> Option<ParsedRouterClient> {
    let parts = line.split_whitespace().collect::<Vec<_>>();
    if parts.len() < 4 || !looks_like_mac(parts[1]) {
        return None;
    }
    Some(ParsedRouterClient {
        source: "dhcp-lease".to_string(),
        expires_at: unix_expiry_to_text(parts[0]),
        mac_address: Some(parts[1].to_ascii_lowercase()),
        ip_address: Some(parts[2].to_string()),
        hostname: normalize_client_name(parts[3]),
        interface_name: None,
        raw_line: line.to_string(),
    })
}

fn parse_openwrt_odhcpd_lease(line: &str) -> Option<ParsedRouterClient> {
    if line.starts_with('#') {
        return None;
    }
    let parts = line.split_whitespace().collect::<Vec<_>>();
    let ip = parts
        .iter()
        .find(|part| part.contains(':') && part.parse::<IpAddr>().is_ok())
        .or_else(|| {
            parts.iter().find(|part| {
                part.contains('/')
                    && part
                        .split('/')
                        .next()
                        .unwrap_or("")
                        .parse::<IpAddr>()
                        .is_ok()
            })
        })?;
    let hostname = parts
        .iter()
        .find(|part| {
            !part.contains(':')
                && !part.contains('/')
                && **part != "ipv6"
                && **part != "lease"
                && !part.chars().all(|ch| ch.is_ascii_digit())
        })
        .and_then(|value| normalize_client_name(value));
    Some(ParsedRouterClient {
        source: "odhcpd-lease".to_string(),
        ip_address: Some(ip.split('/').next().unwrap_or(ip).to_string()),
        mac_address: parts
            .iter()
            .find(|part| looks_like_mac(part))
            .map(|v| v.to_ascii_lowercase()),
        hostname,
        interface_name: None,
        expires_at: None,
        raw_line: line.to_string(),
    })
}

fn parse_neighbor_client(line: &str) -> Option<ParsedRouterClient> {
    let parts = line.split_whitespace().collect::<Vec<_>>();
    if parts.is_empty() {
        return None;
    }
    if line.contains(" lladdr ") {
        let ip = parts.first()?.to_string();
        let interface_name = token_after(&parts, "dev").map(str::to_string);
        let mac = token_after(&parts, "lladdr").map(|value| value.to_ascii_lowercase());
        return Some(ParsedRouterClient {
            source: "neighbor".to_string(),
            ip_address: Some(ip),
            mac_address: mac,
            hostname: None,
            interface_name,
            expires_at: None,
            raw_line: line.to_string(),
        });
    }
    if let Some(idx) = parts.iter().position(|part| *part == "at") {
        let mac = parts.get(idx + 1).map(|value| value.to_ascii_lowercase());
        let ip = parts
            .iter()
            .find(|part| part.starts_with('(') && part.ends_with(')'))
            .map(|part| part.trim_matches(['(', ')']).to_string());
        return Some(ParsedRouterClient {
            source: "arp".to_string(),
            ip_address: ip,
            mac_address: mac,
            hostname: parts.first().and_then(|value| normalize_client_name(value)),
            interface_name: None,
            expires_at: None,
            raw_line: line.to_string(),
        });
    }
    None
}

fn parse_bridge_fdb_client(line: &str) -> Option<ParsedRouterClient> {
    let parts = line.split_whitespace().collect::<Vec<_>>();
    let mac = parts.iter().find(|part| looks_like_mac(part))?;
    let local = line.to_ascii_lowercase();
    if local.contains("self permanent") || local.contains("permanent self") {
        return None;
    }
    Some(ParsedRouterClient {
        source: "bridge-fdb".to_string(),
        ip_address: None,
        mac_address: Some(mac.to_ascii_lowercase()),
        hostname: None,
        interface_name: token_after(&parts, "dev")
            .or_else(|| {
                parts
                    .first()
                    .copied()
                    .filter(|first| !looks_like_mac(first))
            })
            .map(str::to_string),
        expires_at: None,
        raw_line: line.to_string(),
    })
}

fn parse_bridge_fdb_observation(line: &str) -> Option<ParsedRouterTopologyObservation> {
    let parts = line.split_whitespace().collect::<Vec<_>>();
    let mac = parts
        .iter()
        .find(|part| looks_like_mac(part))
        .map(|value| value.to_ascii_lowercase());
    Some(ParsedRouterTopologyObservation {
        source: "bridge-fdb".to_string(),
        local_interface: token_after(&parts, "dev")
            .or_else(|| {
                parts
                    .first()
                    .copied()
                    .filter(|first| !looks_like_mac(first))
            })
            .map(str::to_string),
        remote_chassis: None,
        remote_port: None,
        mac_address: mac,
        vlan_id: token_after(&parts, "vlan").map(str::to_string),
        raw_line: line.to_string(),
    })
}

fn parse_bridge_vlan_observation(line: &str) -> Option<ParsedRouterTopologyObservation> {
    let parts = line.split_whitespace().collect::<Vec<_>>();
    let vlan_id = parts
        .iter()
        .position(|part| *part == "vid")
        .and_then(|idx| parts.get(idx + 1))
        .or_else(|| {
            parts
                .iter()
                .find(|part| part.chars().all(|ch| ch.is_ascii_digit()))
        })
        .map(|value| (*value).to_string());
    Some(ParsedRouterTopologyObservation {
        source: "bridge-vlan".to_string(),
        local_interface: parts.first().map(|value| (*value).to_string()),
        remote_chassis: None,
        remote_port: None,
        mac_address: None,
        vlan_id,
        raw_line: line.to_string(),
    })
}

fn parse_switch_observation(line: &str) -> Option<ParsedRouterTopologyObservation> {
    parse_raw_topology_observation("switch", line)
}

fn parse_lldp_observation(line: &str) -> Option<ParsedRouterTopologyObservation> {
    if line.starts_with("lldp.") {
        let parts = line.split(['.', '=']).collect::<Vec<_>>();
        let local_interface = parts.get(1).map(|value| (*value).to_string());
        let remote_chassis = line
            .split_once("chassis.name=")
            .map(|(_, value)| value.to_string())
            .or_else(|| {
                line.split_once("chassis.mac=")
                    .map(|(_, value)| value.to_string())
            });
        let remote_port = line
            .split_once("port.descr=")
            .map(|(_, value)| value.to_string())
            .or_else(|| {
                line.split_once("port.id=")
                    .map(|(_, value)| value.to_string())
            });
        return Some(ParsedRouterTopologyObservation {
            source: "lldp".to_string(),
            local_interface,
            remote_chassis,
            remote_port,
            mac_address: line
                .split(|ch: char| ch.is_whitespace() || ch == '=')
                .find(|part| looks_like_mac(part))
                .map(|value| value.to_ascii_lowercase()),
            vlan_id: None,
            raw_line: line.to_string(),
        });
    }
    parse_raw_topology_observation("lldp", line)
}

fn parse_raw_topology_observation(
    source: &str,
    line: &str,
) -> Option<ParsedRouterTopologyObservation> {
    Some(ParsedRouterTopologyObservation {
        source: source.to_string(),
        local_interface: line
            .split_whitespace()
            .find(|part| {
                part.starts_with("br-")
                    || part.starts_with("eth")
                    || part.starts_with("lan")
                    || part.starts_with("wan")
            })
            .map(|value| value.trim_end_matches(':').to_string()),
        remote_chassis: None,
        remote_port: None,
        mac_address: line
            .split_whitespace()
            .find(|part| looks_like_mac(part.trim_matches(',')))
            .map(|value| value.trim_matches(',').to_ascii_lowercase()),
        vlan_id: line
            .split_whitespace()
            .find_map(|part| {
                part.strip_prefix("vid:")
                    .or_else(|| part.strip_prefix("vlan:"))
            })
            .map(str::to_string),
        raw_line: line.to_string(),
    })
}

fn looks_like_mac(value: &str) -> bool {
    let parts = value.split(':').collect::<Vec<_>>();
    parts.len() == 6
        && parts
            .iter()
            .all(|part| part.len() == 2 && part.chars().all(|ch| ch.is_ascii_hexdigit()))
}

fn normalize_client_name(value: &str) -> Option<String> {
    let value = value.trim().trim_matches('*').trim_matches('-');
    if value.is_empty() || value == "*" || value == "?" {
        None
    } else {
        Some(value.to_string())
    }
}

fn unix_expiry_to_text(value: &str) -> Option<String> {
    let timestamp = value.parse::<i64>().ok()?;
    if timestamp <= 0 {
        return Some("expired".to_string());
    }
    chrono::DateTime::from_timestamp(timestamp, 0).map(|dt| dt.to_rfc3339())
}

async fn update_probe_job(
    jobs: &Arc<RwLock<BTreeMap<String, ProbeJob>>>,
    job_id: &str,
    ok: bool,
    partial: bool,
) {
    let mut guard = jobs.write().await;
    if let Some(job) = guard.get_mut(job_id) {
        job.completed += 1;
        if ok && partial {
            job.partial += 1;
        } else if ok {
            job.success += 1;
        } else {
            job.failed += 1;
        }
    }
}

async fn update_import_job(
    jobs: &Arc<RwLock<BTreeMap<String, ImportJob>>>,
    job_id: &str,
    entry_id: &str,
    imported_count: usize,
    status: &str,
) {
    let mut guard = jobs.write().await;
    if let Some(job) = guard.get_mut(job_id) {
        job.completed += 1;
        job.imported += imported_count;
        job.outcomes.insert(entry_id.into(), status.into());
        if status == "missing" {
            job.missing += 1;
        } else if status != "ok" {
            job.failed += 1;
        }
    }
}

fn parse_network(
    platform: &str,
    interfaces: &str,
    ipv4: &str,
    ipv6: &str,
) -> Result<(Vec<ParsedInterface>, Vec<ParsedRoute>)> {
    let macos = match platform {
        "macos" => true,
        "linux" | "openwrt" => false,
        _ => return Err(anyhow!("unsupported")),
    };
    let interfaces = parse_interfaces(interfaces, macos)?;
    if macos
        && [ipv4, ipv6]
            .iter()
            .any(|out| !out.lines().any(|line| line.starts_with("Destination")))
    {
        return Err(anyhow!("unsupported"));
    }
    let mut routes = Vec::new();
    for (family, output) in [("ipv4", ipv4), ("ipv6", ipv6)] {
        let parsed = parse_route_table(output, family, macos);
        if !macos && !output.trim().is_empty() && parsed.is_empty() {
            return Err(anyhow!("unsupported"));
        }
        routes.extend(parsed);
    }
    Ok((interfaces, routes))
}

fn parse_interfaces(output: &str, macos: bool) -> Result<Vec<ParsedInterface>> {
    let mut result = Vec::new();
    let mut current: Option<ParsedInterface> = None;
    let mut addresses = Vec::<(String, String, String)>::new();
    fn flush(
        result: &mut Vec<ParsedInterface>,
        current: &mut Option<ParsedInterface>,
        addresses: &mut Vec<(String, String, String)>,
    ) {
        if let Some(iface) = current.take() {
            if addresses.is_empty() {
                result.push(iface);
                return;
            }
            for (ip, family, source) in addresses.drain(..) {
                result.push(ParsedInterface {
                    network_cidr: network_cidr(&ip),
                    ip_cidr: Some(ip),
                    ip_family: Some(family),
                    address_source: Some(source),
                    ..iface.clone()
                });
            }
        }
    }
    for line in output.lines() {
        let trimmed = line.trim();
        let header = if macos {
            line.split_once(": flags=").map(|(name, _)| name)
        } else {
            line.split_once(": ")
                .filter(|(index, _)| !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|(_, rest)| rest.split(':').next())
                .map(|name| name.split('@').next().unwrap_or(name))
        };
        if let Some(name) = header {
            flush(&mut result, &mut current, &mut addresses);
            let flags = line
                .split_once('<')
                .and_then(|(_, v)| v.split_once('>'))
                .map(|(v, _)| v);
            let link_state = if macos {
                None
            } else {
                match token_after(&line.split_whitespace().collect::<Vec<_>>(), "state") {
                    Some("UP") => Some("active".into()),
                    Some("DOWN") => Some("inactive".into()),
                    _ => None,
                }
            };
            current = Some(ParsedInterface {
                interface_name: name.into(),
                interface_kind: Some(interface_kind(name)),
                ip_cidr: None,
                mac_address: None,
                ip_family: None,
                network_cidr: None,
                address_source: None,
                admin_up: flags.map(|flags| flags.split(',').any(|flag| flag == "UP")),
                link_state,
            });
            continue;
        }
        let Some(iface) = current.as_mut() else {
            continue;
        };
        let parts = trimmed.split_whitespace().collect::<Vec<_>>();
        match parts.first().copied() {
            Some("ether" | "link/ether") => {
                iface.mac_address = parts
                    .get(1)
                    .filter(|mac| looks_like_mac(mac))
                    .map(|mac| (*mac).to_string())
            }
            Some("status:") if macos => {
                iface.link_state = parts
                    .get(1)
                    .filter(|state| matches!(**state, "active" | "inactive"))
                    .map(|state| (*state).to_string())
            }
            Some("inet" | "inet6") => {
                let family = if parts[0] == "inet" { "ipv4" } else { "ipv6" };
                let mut ip = parts
                    .get(1)
                    .ok_or_else(|| anyhow!("unsupported"))?
                    .split('%')
                    .next()
                    .unwrap_or_default()
                    .to_string();
                if macos {
                    let prefix = if family == "ipv4" {
                        token_after(&parts, "netmask")
                            .and_then(|mask| mask.strip_prefix("0x"))
                            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                            .filter(|mask| mask.trailing_zeros() + mask.count_ones() == 32)
                            .map(u32::count_ones)
                    } else {
                        token_after(&parts, "prefixlen").and_then(|value| value.parse().ok())
                    };
                    ip = format!("{ip}/{}", prefix.ok_or_else(|| anyhow!("unsupported"))?);
                }
                if network_cidr(&ip).is_none() {
                    return Err(anyhow!("unsupported"));
                }
                addresses.push((
                    ip,
                    family.into(),
                    if macos {
                        "unknown".into()
                    } else {
                        address_source(trimmed)
                    },
                ));
            }
            _ => {}
        }
    }
    flush(&mut result, &mut current, &mut addresses);
    if result.is_empty() {
        return Err(anyhow!("unsupported"));
    }
    Ok(result)
}

fn linux_route_lines(output: &str) -> Vec<String> {
    let mut combined = Vec::<String>::new();
    for raw in output.lines() {
        let line = raw.trim();
        if line.starts_with("nexthop ") {
            if let Some(previous) = combined.last_mut() {
                previous.push(' ');
                previous.push_str(line);
            }
        } else if !line.is_empty() {
            combined.push(line.into());
        }
    }
    combined
        .into_iter()
        .flat_map(|line| {
            let mut parts = line
                .split("nexthop ")
                .map(|part| part.trim().trim_end_matches(char::from(92)).trim());
            let base = parts.next().unwrap_or_default();
            let multipath = parts
                .filter(|path| !path.is_empty())
                .map(|path| format!("{base} {path}"))
                .collect::<Vec<_>>();
            if multipath.is_empty() {
                vec![line]
            } else {
                multipath
            }
        })
        .collect()
}

fn parse_route_table(output: &str, family: &str, macos: bool) -> Vec<ParsedRoute> {
    let mut routes = Vec::new();
    let mut iface_col = None;
    let lines = if macos {
        output.lines().map(str::to_string).collect()
    } else {
        linux_route_lines(output)
    };
    for raw in &lines {
        let fields = raw.split_whitespace().collect::<Vec<_>>();
        let Some(&first) = fields.first() else {
            continue;
        };
        if macos && first == "Destination" {
            iface_col = fields.iter().position(|field| *field == "Netif");
            continue;
        }
        let (destination, gateway, interface, scope, metric, kind) = if macos {
            let Some(iface) = iface_col.and_then(|column| fields.get(column)) else {
                continue;
            };
            let Some(gateway) = fields.get(1) else {
                continue;
            };
            let scoped = fields.get(2).is_some_and(|flags| flags.contains('I'))
                || gateway.contains('%')
                || first.contains('%');
            (
                first,
                Some(*gateway),
                Some(*iface),
                scoped.then_some(*iface),
                None,
                Some("observed"),
            )
        } else {
            let typ = matches!(
                first,
                "unreachable"
                    | "blackhole"
                    | "prohibit"
                    | "throw"
                    | "local"
                    | "broadcast"
                    | "multicast"
            );
            let destination = if typ {
                fields.get(1).copied().unwrap_or_default()
            } else {
                first
            };
            (
                destination,
                token_after(&fields, "via"),
                token_after(&fields, "dev"),
                token_after(&fields, "scope"),
                token_after(&fields, "metric").and_then(|v| v.parse::<u32>().ok()),
                Some(if typ { first } else { "unicast" }),
            )
        };
        let base = destination
            .split('/')
            .next()
            .unwrap_or_default()
            .split('%')
            .next()
            .unwrap_or_default();
        let legacy_macos_v4 =
            macos && !base.is_empty() && base.split('.').all(|part| part.parse::<u8>().is_ok());
        if destination != "default" && base.parse::<IpAddr>().is_err() && !legacy_macos_v4 {
            continue;
        }
        let gateway_ip = gateway
            .and_then(|value| value.split('%').next())
            .and_then(|value| value.parse::<IpAddr>().ok())
            .map(|v| v.to_string());
        routes.push(ParsedRoute {
            interface_name: interface.map(str::to_string),
            ip_family: family.into(),
            destination: destination.into(),
            gateway_ip,
            gateway_mac: None,
            route_kind: kind.map(str::to_string),
            raw_line: raw.clone(),
            route_scope: scope.map(str::to_string),
            table_name: if macos {
                None
            } else {
                Some(token_after(&fields, "table").unwrap_or("main").into())
            },
            metric,
        });
    }
    routes
}

fn token_after<'a>(parts: &'a [&str], key: &str) -> Option<&'a str> {
    parts
        .iter()
        .position(|part| *part == key)
        .and_then(|idx| parts.get(idx + 1).copied())
}

fn parse_gateway_macs(output: &str) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    for line in output.lines().map(str::trim) {
        let parts = line.split_whitespace().collect::<Vec<_>>();
        if let Some(idx) = parts.iter().position(|part| *part == "lladdr") {
            if let (Some(ip), Some(mac)) = (parts.first(), parts.get(idx + 1)) {
                result.insert(ip.trim_matches(['(', ')']).to_string(), (*mac).to_string());
            }
        }
        if let Some(idx) = parts.iter().position(|part| *part == "at") {
            if let Some(mac) = parts.get(idx + 1) {
                let ip = parts
                    .iter()
                    .find(|part| part.starts_with('(') && part.ends_with(')'))
                    .map(|part| part.trim_matches(['(', ')']).to_string());
                if let Some(ip) = ip {
                    result.insert(ip, (*mac).to_string());
                }
            }
        }
    }
    result
}

fn address_source(line: &str) -> String {
    if line.split_whitespace().any(|value| value == "dynamic") {
        "dynamic".into()
    } else if line.split_whitespace().any(|value| value == "temporary") {
        "temporary".into()
    } else {
        "unknown".into()
    }
}

fn interface_kind(interface_name: &str) -> String {
    let name = interface_name.to_ascii_lowercase();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|prefix| name.starts_with(prefix));
    if starts(&["lo"]) {
        "loopback"
    } else if starts(&["ppp"]) {
        "ppp"
    } else if starts(&["utun", "tun", "tap", "wg", "vpn", "tailscale", "zt"]) {
        "tunnel (name hint)"
    } else if starts(&["br", "bridge"]) {
        "bridge (name hint)"
    } else if starts(&["vlan"]) || name.contains('.') {
        "vlan (name hint)"
    } else if starts(&["veth", "vet", "docker", "virbr", "vmnet", "awdl"]) {
        "virtual (name hint)"
    } else if starts(&["wl", "wifi"]) {
        "wifi (name hint)"
    } else if starts(&["eth", "en"]) {
        "ethernet-like (name hint)"
    } else {
        "unknown"
    }
    .into()
}

fn network_cidr(ip_cidr: &str) -> Option<String> {
    let (ip, prefix) = ip_cidr.split_once('/')?;
    let prefix = prefix.parse::<u8>().ok()?;
    let ip = ip.parse::<IpAddr>().ok()?;
    match ip {
        IpAddr::V4(ip) => ipv4_network_cidr(ip, prefix),
        IpAddr::V6(ip) => ipv6_network_cidr(ip, prefix),
    }
}

fn ipv4_network_cidr(ip: Ipv4Addr, prefix: u8) -> Option<String> {
    if prefix > 32 {
        return None;
    }
    let raw = u32::from(ip);
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    Some(format!("{}/{}", Ipv4Addr::from(raw & mask), prefix))
}

fn ipv6_network_cidr(ip: Ipv6Addr, prefix: u8) -> Option<String> {
    if prefix > 128 {
        return None;
    }
    let raw = u128::from(ip);
    let mask = if prefix == 0 {
        0
    } else {
        u128::MAX << (128 - prefix)
    };
    Some(format!("{}/{}", Ipv6Addr::from(raw & mask), prefix))
}

async fn save_user_key(
    pool: &SqlitePool,
    owner_email: &str,
    payload: UpsertUserKeyRequest,
) -> Result<()> {
    let (key_type, public_key, fingerprint) = ssh_import::parse_authorized_key(&payload.public_key)
        .ok_or_else(|| anyhow!("invalid public key"))?;
    sqlx::query(
        "INSERT INTO user_ssh_keys (id, owner_email, name, private_key_path, public_key, key_type, fingerprint)
         VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(owner_email, name) DO UPDATE SET private_key_path = excluded.private_key_path, public_key = excluded.public_key, key_type = excluded.key_type, fingerprint = excluded.fingerprint",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(owner_email)
    .bind(payload.name)
    .bind(payload.private_key_path)
    .bind(public_key)
    .bind(key_type)
    .bind(fingerprint)
    .execute(pool)
    .await?;
    Ok(())
}

async fn deliver_magic_link(state: &AppState, email: &str, login_url: &str) -> Result<()> {
    #[cfg(test)]
    if let Some(mailbox) = &state.test_mailbox {
        mailbox
            .write()
            .await
            .push((email.to_owned(), login_url.to_owned()));
        return Ok(());
    }
    send_magic_link(&state.config, email, login_url).await
}

async fn send_magic_link(config: &Config, to: &str, login_url: &str) -> Result<()> {
    let Some(host) = config.smtp_relay_host.as_deref() else {
        return Err(anyhow!("SMTP_RELAY_HOST is not configured"));
    };

    let body = format!(
        "Netward Manager / 網境管家\n\nClick this link to login:\n{login_url}\n\nIf you did not request this link, ignore this email."
    );
    let email = Message::builder()
        .from(config.from_email.parse::<Mailbox>()?)
        .to(to.parse::<Mailbox>()?)
        .subject("Your Netward Manager login link")
        .body(body)?;

    let mut builder =
        AsyncSmtpTransport::<Tokio1Executor>::relay(host)?.port(config.smtp_relay_port);
    if let (Some(user), Some(pass)) = (&config.smtp_relay_user, &config.smtp_relay_pass) {
        builder = builder.credentials(Credentials::new(user.clone(), pass.clone()));
    }
    builder.build().send(email).await?;
    Ok(())
}

fn error(status: StatusCode, err: anyhow::Error) -> axum::response::Response {
    (
        status,
        Json(ApiError {
            error: if status.is_server_error() && status != StatusCode::SERVICE_UNAVAILABLE {
                "operation failed".into()
            } else {
                err.to_string()
            },
        }),
    )
        .into_response()
}

#[cfg(test)]
mod tests;
