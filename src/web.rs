use crate::ai::AiClient;
use crate::backup;
use crate::config::{normalize_email, Config};
use crate::db;
use crate::inventory::{Inventory, InventorySummary};
use crate::models::User;
use crate::ssh_config::{render_ssh_config, validate_inventory};
use crate::ssh_import;
use crate::topology::{build_topology, export_plantuml, TopologyResponse};
use anyhow::{anyhow, Result};
use axum::{
    extract::{Path as AxumPath, Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post, put},
    Json, Router,
};
use lettre::{
    message::Mailbox, transport::smtp::authentication::Credentials, AsyncSmtpTransport,
    AsyncTransport, Message, Tokio1Executor,
};
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::process::Command;
use tokio::sync::RwLock;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

#[derive(Clone)]
struct AppState {
    repo: PathBuf,
    pool: SqlitePool,
    config: Config,
    ai_client: AiClient,
    probe_jobs: Arc<RwLock<BTreeMap<String, ProbeJob>>>,
    import_jobs: Arc<RwLock<BTreeMap<String, ImportJob>>>,
}

#[derive(Deserialize)]
struct AuthQuery {
    email: Option<String>,
}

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
    email: Option<String>,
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
struct RestoreConfigRequest {
    path: String,
}

#[derive(Deserialize)]
struct ProblemReportRequest {
    email: Option<String>,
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
    email: Option<String>,
    message: String,
    guest_name: Option<String>,
}

#[derive(Deserialize)]
struct AssistantFeedbackRequest {
    email: Option<String>,
    ai_reply: String,
    rating: String,
    suggestion: Option<String>,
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
}

#[derive(Serialize)]
struct DiffPreview {
    diff: String,
}

#[derive(Serialize)]
struct ConfigBackupResponse {
    current: Option<SshConfigAnalysis>,
    backups: Vec<SshConfigAnalysis>,
    remote_configs: Vec<SshConfigAnalysis>,
}

#[derive(Serialize)]
struct SshConfigAnalysis {
    id: String,
    path: String,
    source_label: String,
    source_host: Option<String>,
    captured_at: Option<String>,
    host_count: usize,
    issues: Vec<ConfigIssue>,
}

#[derive(Clone, Deserialize, Serialize)]
struct ConfigIssue {
    severity: String,
    code: String,
    message: String,
}

#[derive(Serialize)]
struct HostGroup {
    key: String,
    label: String,
    host_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
struct NetworkInventoryResponse {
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
    host_id: String,
    host_alias: String,
    interface_name: String,
    ip_cidr: Option<String>,
    mac_address: Option<String>,
    address_source: Option<String>,
    interface_kind: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct DiscoveredRoute {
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
    host_alias: String,
    config_path: String,
    mode: Option<String>,
    enabled: Option<String>,
    status: Option<String>,
    proto: Option<String>,
    dev: Option<String>,
    remote: Option<String>,
    local_port: Option<String>,
    tunnel_network: Option<String>,
    routes: Vec<String>,
    raw_config: String,
}

#[derive(Debug, Clone, Serialize)]
struct RouterClient {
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
}

#[derive(Debug, Clone)]
struct ParsedRoute {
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
    enabled: Option<String>,
    status: Option<String>,
    proto: Option<String>,
    dev: Option<String>,
    remote: Option<String>,
    local_port: Option<String>,
    tunnel_network: Option<String>,
    routes: Vec<String>,
    raw_config: String,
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
    postgres_backup_configured: bool,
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
    if let Err(err) = ssh_import::import_from_config(&pool, &config).await {
        tracing::warn!("startup SSH import failed: {err:#}");
    }
    backup::spawn_periodic_backup(pool.clone(), config.clone());

    let state = AppState {
        repo,
        pool,
        ai_client: AiClient::new(&config),
        config,
        probe_jobs: Arc::new(RwLock::new(BTreeMap::new())),
        import_jobs: Arc::new(RwLock::new(BTreeMap::new())),
    };
    let app = Router::new()
        .route("/api/about", get(about))
        .route("/api/problem-reports", get(problem_reports))
        .route("/api/problem-reports", post(post_problem_report))
        .route("/api/problem-reports/:id", put(update_problem_report))
        .route("/api/assistant/chat", post(post_assistant_chat))
        .route("/api/assistant/feedback", post(post_assistant_feedback))
        .route("/api/me", get(get_me))
        .route("/api/auth/magic-link", post(post_magic_link))
        .route("/api/auth/verify", post(post_verify))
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
        .route("/api/config/diff", get(config_diff))
        .route("/api/config/backups", get(config_backups))
        .route("/api/config/backup-now", post(config_backup_now))
        .route("/api/config/apply", post(config_apply_generated))
        .route("/api/config/restore", post(config_restore_backup))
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
        .layer(CorsLayer::permissive())
        .with_state(state);

    let addr: SocketAddr = bind.parse()?;
    println!("Netward Manager listening on http://{addr}");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

async fn about(State(state): State<AppState>) -> Json<AboutResponse> {
    Json(AboutResponse {
        name: "Netward Manager",
        chinese_name: "網境管家",
        version: env!("CARGO_PKG_VERSION"),
        mvp_scope: "local inventory and SSH config generation",
        auth: "email magic link",
        database: "SQLite primary, optional PostgreSQL backup",
        postgres_backup_configured: state.config.postgres_backup_url.is_some(),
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

async fn get_me(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(email) = query.email.map(normalize_email).filter(|v| !v.is_empty()) else {
        return Json(None::<User>).into_response();
    };

    match db::get_user(&state.pool, &email).await {
        Ok(Some(mut user)) => {
            user.role = role_for_email(&state, &email);
            Json(Some(user)).into_response()
        }
        Ok(None) => Json(None::<User>).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn post_magic_link(
    State(state): State<AppState>,
    Json(payload): Json<MagicLinkRequest>,
) -> impl IntoResponse {
    let email = normalize_email(payload.email);
    if !email.contains('@') {
        return error(StatusCode::BAD_REQUEST, anyhow!("valid email is required"));
    }
    let token = uuid::Uuid::new_v4().to_string();
    let role = role_for_email(&state, &email);
    if let Err(err) = db::upsert_magic_token(&state.pool, &email, &role, &token).await {
        return error(StatusCode::INTERNAL_SERVER_ERROR, err);
    }

    let login_url = format!(
        "{}/login?token={}",
        state.config.public_url.trim_end_matches('/'),
        token
    );
    println!("Magic login link for {email}: {login_url}");
    tracing::info!("Magic login link for {email}: {login_url}");

    let delivery = send_magic_link(&state.config, &email, &login_url).await;
    match delivery {
        Ok(()) => Json(serde_json::json!({ "status": "success" })).into_response(),
        Err(err) => {
            tracing::warn!("magic-link email delivery skipped/failed: {err:#}");
            Json(serde_json::json!({
                "status": "ok_debug",
                "message": "Email delivery is not configured; magic link was logged on the server."
            }))
            .into_response()
        }
    }
}

async fn post_verify(
    State(state): State<AppState>,
    Json(payload): Json<VerifyRequest>,
) -> impl IntoResponse {
    let token = payload.token.trim();
    let query = sqlx::query_as::<_, User>("SELECT * FROM users WHERE magic_token = ?")
        .bind(token)
        .fetch_optional(&state.pool)
        .await;

    match query {
        Ok(Some(mut user)) => {
            if let Err(err) = db::clear_magic_token(&state.pool, &user.id).await {
                return error(StatusCode::INTERNAL_SERVER_ERROR, err);
            }
            user.magic_token = None;
            user.role = role_for_email(&state, &user.email);
            Json(Some(user)).into_response()
        }
        Ok(None) => Json(None::<User>).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err.into()),
    }
}

async fn post_problem_report(
    State(state): State<AppState>,
    Json(payload): Json<ProblemReportRequest>,
) -> impl IntoResponse {
    let email = payload
        .email
        .map(normalize_email)
        .filter(|value| !value.is_empty());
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
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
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
    Query(query): Query<AuthQuery>,
    AxumPath(id): AxumPath<String>,
    Json(payload): Json<UpdateProblemReportRequest>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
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

async fn post_assistant_chat(
    State(state): State<AppState>,
    Json(payload): Json<AssistantChatRequest>,
) -> impl IntoResponse {
    let email = payload
        .email
        .map(normalize_email)
        .filter(|value| !value.is_empty());
    let message = payload.message.trim();
    if message.is_empty() {
        return error(StatusCode::BAD_REQUEST, anyhow!("message is required"));
    }
    let response = assistant_reply(
        &state,
        email.as_deref(),
        payload.guest_name.as_deref(),
        message,
    )
    .await;
    let _ = sqlx::query(
        "INSERT INTO assistant_chat_logs (id, owner_email, user_message, assistant_reply)
         VALUES (?, ?, ?, ?)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(&email)
    .bind(message)
    .bind(&response.reply)
    .execute(&state.pool)
    .await;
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
    Json(payload): Json<AssistantFeedbackRequest>,
) -> impl IntoResponse {
    let email = payload
        .email
        .map(normalize_email)
        .filter(|value| !value.is_empty());
    if !matches!(payload.rating.as_str(), "up" | "down") {
        return error(
            StatusCode::BAD_REQUEST,
            anyhow!("rating must be up or down"),
        );
    }
    let subject = format!("Assistant feedback: {}", payload.rating);
    let details = match payload
        .suggestion
        .as_deref()
        .filter(|v| !v.trim().is_empty())
    {
        Some(suggestion) => format!(
            "AI reply:\n{}\n\nSuggestion:\n{}",
            payload.ai_reply,
            suggestion.trim()
        ),
        None => format!("AI reply:\n{}", payload.ai_reply),
    };
    match sqlx::query(
        "INSERT INTO user_problem_reports (id, owner_email, category, subject, details)
         VALUES (?, ?, 'assistant-feedback', ?, ?)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(email)
    .bind(subject)
    .bind(details)
    .execute(&state.pool)
    .await
    {
        Ok(_) => Json(serde_json::json!({ "status": "success" })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err.into()),
    }
}

async fn get_inventory(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_user_inventory(&state, &user.email, true).await {
        Ok(inventory) => Json(inventory).into_response(),
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn networks(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_network_inventory(&state.pool, &user.email).await {
        Ok(report) => Json(report).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn get_topology(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_user_inventory(&state, &user.email, false).await {
        Ok(inventory) => {
            let mut topology = build_topology(&inventory);
            if let Ok(report) = load_network_inventory(&state.pool, &user.email).await {
                apply_observed_router_client_counts(&mut topology, &report);
            }
            Json(topology).into_response()
        }
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn export_topology_plantuml(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_user_inventory(&state, &user.email, false).await {
        Ok(inventory) => {
            let mut topology = build_topology(&inventory);
            if let Ok(report) = load_network_inventory(&state.pool, &user.email).await {
                apply_observed_router_client_counts(&mut topology, &report);
            }
            let puml = export_plantuml(&topology);
            (
                StatusCode::OK,
                [("content-type", "text/plain; charset=utf-8")],
                puml,
            )
                .into_response()
        }
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

fn apply_observed_router_client_counts(
    topology: &mut TopologyResponse,
    report: &NetworkInventoryResponse,
) {
    let mut counts: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let router_identifiers = topology
        .nodes
        .iter()
        .filter(|node| node.node_type == "router")
        .flat_map(|node| {
            let metadata = node.metadata.as_object();
            [
                Some(node.label.clone()),
                metadata
                    .and_then(|m| m.get("ip"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                metadata
                    .and_then(|m| m.get("hostname"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
            ]
        })
        .flatten()
        .map(|value| value.to_ascii_lowercase())
        .collect::<BTreeSet<_>>();
    for client in &report.router_clients {
        if client.source == "bridge-fdb" {
            continue;
        }
        let key = client.ip_address.as_deref().or(client.hostname.as_deref());
        if key
            .map(|value| router_identifiers.contains(&value.to_ascii_lowercase()))
            .unwrap_or(false)
        {
            continue;
        }
        let key = key
            .or(client.mac_address.as_deref())
            .unwrap_or(client.raw_line.as_str())
            .to_string();
        counts
            .entry(client.router_alias.clone())
            .or_default()
            .insert(key);
    }

    for node in &mut topology.nodes {
        if node.node_type != "router" {
            continue;
        }
        let observed = counts.get(&node.label).map(BTreeSet::len).unwrap_or(0);
        if let Some(metadata) = node.metadata.as_object_mut() {
            let inventory_count = metadata
                .get("connectedHostCount")
                .and_then(|value| value.as_u64())
                .unwrap_or(0) as usize;
            let connected = if observed > 0 {
                observed
            } else {
                inventory_count
            };
            metadata.insert(
                "connectedHostCount".to_string(),
                serde_json::json!(connected),
            );
            metadata.insert(
                "observedClientCount".to_string(),
                serde_json::json!(observed),
            );
        }
    }
}

async fn summary(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let user = authenticated_user(&state, query.email).await;
    let inventory_result = if let Some(user) = user.as_ref() {
        load_user_inventory(&state, &user.email, false).await
    } else {
        load_guest_summary_inventory(&state).await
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
                summary_extra(&state.pool, None).await
            };
            if let Ok(extra) = extra {
                if let Some(obj) = value.as_object_mut() {
                    obj.insert("archived_hosts".to_string(), serde_json::json!(extra.0));
                    obj.insert("duplicate_hosts".to_string(), serde_json::json!(extra.1));
                    obj.insert("merge_suggestions".to_string(), serde_json::json!(extra.2));
                    if let Ok(user_count) = user_count(&state.pool).await {
                        obj.insert("users".to_string(), serde_json::json!(user_count));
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
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_user_inventory(&state, &user.email, false).await {
        Ok(inventory) => Json(validate_inventory(&inventory)).into_response(),
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn config_preview(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_user_inventory(&state, &user.email, false).await {
        Ok(inventory) => Json(ConfigPreview {
            config: render_ssh_config(&inventory),
        })
        .into_response(),
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn config_diff(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_user_inventory(&state, &user.email, false).await {
        Ok(inventory) => {
            let desired = render_ssh_config(&inventory);
            Json(DiffPreview {
                diff: desired
                    .lines()
                    .map(|line| format!("+{line}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            })
            .into_response()
        }
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn config_backups(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_config_backups(&state.pool, &user.email).await {
        Ok(response) => Json(response).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn config_backup_now(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match backup_current_ssh_config(&state.pool, &user.email, "manual").await {
        Ok(Some(analysis)) => Json(analysis).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, anyhow!("~/.ssh/config not found")),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn config_apply_generated(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    let inventory = match load_user_inventory(&state, &user.email, false).await {
        Ok(inventory) => inventory,
        Err(err) => return error(StatusCode::NOT_FOUND, err),
    };
    let validation = validate_inventory(&inventory);
    if validation.has_errors() {
        return error(
            StatusCode::BAD_REQUEST,
            anyhow!("refusing to replace ~/.ssh/config while validation has errors"),
        );
    }
    if let Err(err) = backup_current_ssh_config(&state.pool, &user.email, "before-apply").await {
        return error(StatusCode::INTERNAL_SERVER_ERROR, err);
    }
    let target = default_ssh_config_path();
    if let Some(parent) = target.parent() {
        if let Err(err) = tokio::fs::create_dir_all(parent).await {
            return error(StatusCode::INTERNAL_SERVER_ERROR, err.into());
        }
    }
    let desired = render_ssh_config(&inventory);
    if let Err(err) = tokio::fs::write(&target, desired).await {
        return error(StatusCode::INTERNAL_SERVER_ERROR, err.into());
    }
    match store_local_config_document(&state.pool, &user.email, &target, "current").await {
        Ok(Some(analysis)) => Json(analysis).into_response(),
        Ok(None) => Json(serde_json::json!({ "status": "success" })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn config_restore_backup(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
    Json(payload): Json<RestoreConfigRequest>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    let backup = PathBuf::from(&payload.path);
    if !is_allowed_ssh_config_backup(&backup) {
        return error(StatusCode::BAD_REQUEST, anyhow!("invalid backup path"));
    }
    if !tokio::fs::try_exists(&backup).await.unwrap_or(false) {
        return error(StatusCode::NOT_FOUND, anyhow!("backup not found"));
    }
    if let Err(err) = backup_current_ssh_config(&state.pool, &user.email, "before-restore").await {
        return error(StatusCode::INTERNAL_SERVER_ERROR, err);
    }
    let target = default_ssh_config_path();
    if let Some(parent) = target.parent() {
        if let Err(err) = tokio::fs::create_dir_all(parent).await {
            return error(StatusCode::INTERNAL_SERVER_ERROR, err.into());
        }
    }
    if let Err(err) = tokio::fs::copy(&backup, &target).await {
        return error(StatusCode::INTERNAL_SERVER_ERROR, err.into());
    }
    match store_local_config_document(&state.pool, &user.email, &target, "restored").await {
        Ok(Some(analysis)) => Json(analysis).into_response(),
        Ok(None) => Json(serde_json::json!({ "status": "success" })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn settings(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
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
        database_url: state.config.database_url.clone(),
        postgres_backup_configured: state.config.postgres_backup_url.is_some(),
        postgres_backup_interval_seconds: state.config.postgres_backup_interval_seconds,
        smtp_configured: state.config.smtp_relay_host.is_some(),
        admin_email: state.config.admin_email.clone(),
    })
    .into_response()
}

async fn update_setting(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
    Json(payload): Json<UpdateSettingRequest>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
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
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match db::user_settings(&state.pool, &user.email).await {
        Ok(settings) => Json(serde_json::json!({ "settings": settings })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn user_ssh_keys(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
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
    Query(query): Query<AuthQuery>,
    Json(payload): Json<ArchiveKeysRequest>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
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
    Query(query): Query<AuthQuery>,
    Json(payload): Json<UpsertUserKeyRequest>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match save_user_key(&state.pool, &user.email, payload).await {
        Ok(_) => Json(serde_json::json!({ "status": "success" })).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn generate_user_ssh_key(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
    Json(payload): Json<GenerateUserKeyRequest>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    let key_type = payload.key_type.unwrap_or_else(|| "ed25519".to_string());
    let safe_name = payload.name.replace('/', "_");
    let base_dir = std::path::Path::new("data/user_keys").join(user.email.replace('@', "_"));
    if let Err(err) = tokio::fs::create_dir_all(&base_dir).await {
        return error(StatusCode::INTERNAL_SERVER_ERROR, err.into());
    }
    let private_path = base_dir.join(&safe_name);
    let output = Command::new("ssh-keygen")
        .arg("-t")
        .arg(&key_type)
        .arg("-N")
        .arg("")
        .arg("-C")
        .arg(format!("netward:{}", user.email))
        .arg("-f")
        .arg(&private_path)
        .output()
        .await;
    if let Err(err) = output {
        return error(StatusCode::INTERNAL_SERVER_ERROR, err.into());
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
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match sqlx::query(
        "SELECT host_alias, ssh_user, key_type, comment, fingerprint, public_key FROM host_authorized_keys WHERE owner_email = ? ORDER BY fingerprint, host_alias",
    )
    .bind(&user.email)
    .fetch_all(&state.pool)
    .await
    {
        Ok(rows) => Json(serde_json::json!({
            "authorized_keys": rows.into_iter().map(|row| serde_json::json!({
                "host_alias": row.get::<String, _>("host_alias"),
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
    Query(query): Query<AuthQuery>,
    Json(payload): Json<UpdateSettingRequest>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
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
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    if user.role != "admin" {
        return error(StatusCode::FORBIDDEN, anyhow!("admin role required"));
    }
    let owner_email = state
        .config
        .initial_ssh_owner_email
        .as_deref()
        .unwrap_or(&user.email);
    match ssh_import::import_initial_host(&state.pool, &state.config, owner_email).await {
        Ok(report) => Json(report).into_response(),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn ssh_host_groups(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_host_rows(&state.pool, &user.email, None).await {
        Ok(rows) => {
            let mut probed_identity: BTreeMap<String, Vec<String>> = BTreeMap::new();
            let mut exact_host: BTreeMap<String, Vec<String>> = BTreeMap::new();
            let mut openwrt_identity: BTreeMap<String, Vec<String>> = BTreeMap::new();
            let mut subnet: BTreeMap<String, Vec<String>> = BTreeMap::new();
            let mut similar: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for row in rows {
                let id = row.get::<String, _>("id");
                let alias = row.get::<String, _>("alias");
                let host_name = row
                    .get::<Option<String>, _>("host_name")
                    .unwrap_or_default();
                if let Some(machine_id) = row
                    .try_get::<Option<String>, _>("probed_machine_id")
                    .ok()
                    .flatten()
                {
                    probed_identity
                        .entry(format!("machine-id:{machine_id}"))
                        .or_default()
                        .push(id.clone());
                } else if let Some(hostname) = row
                    .try_get::<Option<String>, _>("probed_hostname")
                    .ok()
                    .flatten()
                {
                    probed_identity
                        .entry(format!("hostname:{hostname}"))
                        .or_default()
                        .push(id.clone());
                }
                let endpoint_key = ssh_host_identity_key(&host_name, &alias);
                if endpoint_key != "unknown" {
                    exact_host
                        .entry(endpoint_key.clone())
                        .or_default()
                        .push(id.clone());
                }
                let tags = row_tags(&row);
                let distro = row.get::<Option<String>, _>("distro").unwrap_or_default();
                if tags.iter().any(|tag| tag == "openwrt" || tag == "router") || distro == "openwrt"
                {
                    openwrt_identity
                        .entry(endpoint_key)
                        .or_default()
                        .push(id.clone());
                }
                subnet
                    .entry(ipv4_subnet_key(&host_name))
                    .or_default()
                    .push(id.clone());
                let sig = format!(
                    "user={} port={} identity={} proxy={}",
                    row.get::<Option<String>, _>("ssh_user").unwrap_or_default(),
                    row.get::<Option<i64>, _>("ssh_port").unwrap_or(22),
                    row.get::<Option<String>, _>("identity_file")
                        .unwrap_or_default(),
                    row.get::<Option<String>, _>("proxy_jump")
                        .unwrap_or_default()
                );
                similar.entry(sig).or_default().push(id);
            }
            let groups =
                probed_identity
                    .into_iter()
                    .filter(|(_, ids)| ids.len() > 1)
                    .map(|(key, ids)| HostGroup {
                        label: format!("Same probed host {key}"),
                        key: format!("probed:{key}"),
                        host_ids: ids,
                    })
                    .chain(openwrt_identity
                    .into_iter()
                    .filter(|(_, ids)| ids.len() > 1)
                    .map(|(key, ids)| HostGroup {
                        label: format!("OpenWrt duplicate {key}"),
                        key: format!("openwrt:{key}"),
                        host_ids: ids,
                    }))
                    .chain(exact_host.into_iter().filter(|(_, ids)| ids.len() > 1).map(
                        |(key, ids)| HostGroup {
                            label: format!("Same host {key}"),
                            key: format!("host:{key}"),
                            host_ids: ids,
                        },
                    ))
                    .chain(
                        subnet
                            .into_iter()
                            .filter(|(_, ids)| ids.len() > 1)
                            .map(|(key, ids)| HostGroup {
                                label: format!("Subnet {key}"),
                                key: format!("subnet:{key}"),
                                host_ids: ids,
                            }),
                    )
                    .chain(similar.into_iter().filter(|(_, ids)| ids.len() > 1).map(
                        |(key, ids)| HostGroup {
                            label: format!("Similar {key}"),
                            key: format!("similar:{key}"),
                            host_ids: ids,
                        },
                    ))
                    .collect::<Vec<_>>();
            Json(serde_json::json!({ "groups": groups })).into_response()
        }
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
}

async fn merge_ssh_hosts(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
    Json(payload): Json<MergeHostsRequest>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    if payload.ids.is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            anyhow!("at least one host id is required"),
        );
    }
    let rows = match load_host_rows(&state.pool, &user.email, Some(&payload.ids)).await {
        Ok(rows) => rows,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let mut tags = BTreeSet::new();
    for row in &rows {
        tags.extend(row_tags(row));
        tags.insert(format!("alias:{}", row.get::<String, _>("alias")));
        if let Some(probed_hostname) = row.get::<Option<String>, _>("probed_hostname") {
            tags.insert(format!("alias:{probed_hostname}"));
            tags.insert(format!("hostname:{probed_hostname}"));
        }
        if let Some(machine_id) = row.get::<Option<String>, _>("probed_machine_id") {
            tags.insert(format!("machine-id:{machine_id}"));
        }
    }
    if is_safe_ssh_alias(&payload.merged.alias) {
        tags.insert(format!("alias:{}", payload.merged.alias.trim()));
    }
    tags.insert("merged".to_string());
    let tags_json = serde_json::to_string(&tags.into_iter().collect::<Vec<_>>())
        .unwrap_or_else(|_| "[]".to_string());
    let merged_hostname = is_safe_ssh_alias(&payload.merged.alias).then(|| payload.merged.alias.trim().to_string());
    for id in payload.ids {
        if let Err(err) = sqlx::query(
            "UPDATE ssh_host_entries
             SET tags_json = ?, probed_hostname = COALESCE(?, probed_hostname), imported_at = CURRENT_TIMESTAMP
             WHERE owner_email = ? AND id = ?",
        )
        .bind(&tags_json)
        .bind(&merged_hostname)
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

async fn archive_ssh_hosts(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
    Json(payload): Json<ArchiveHostsRequest>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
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
            "UPDATE ssh_host_entries SET archived_at = NULL WHERE owner_email = ? AND id = ?"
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
    Query(query): Query<AuthQuery>,
    Json(payload): Json<CreateHostRequest>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    let source_label = payload.source_label.unwrap_or_else(|| "manual".to_string());
    let source_id = format!("manual:{}:{source_label}", user.email);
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
    Query(query): Query<AuthQuery>,
    Json(payload): Json<HostActionRequest>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    let rows = match load_host_rows(&state.pool, &user.email, payload.ids.as_deref()).await {
        Ok(rows) => rows,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let job_id = uuid::Uuid::new_v4().to_string();
    let job = ProbeJob {
        id: job_id.clone(),
        owner_email: user.email.clone(),
        total: rows.len(),
        completed: 0,
        success: 0,
        failed: 0,
        status: "running".to_string(),
        message: None,
    };
    state.probe_jobs.write().await.insert(job_id.clone(), job);
    let pool = state.pool.clone();
    let jobs = state.probe_jobs.clone();
    let owner_email = user.email.clone();
    let spawned_job_id = job_id.clone();
    tokio::spawn(async move {
        run_probe_job(pool, jobs, spawned_job_id, owner_email, rows).await;
    });
    Json(serde_json::json!({ "status": "started", "job_id": job_id })).into_response()
}

async fn probe_status(
    State(state): State<AppState>,
    Query(query): Query<ProbeStatusQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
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
) {
    for row in rows {
        let id = row.get::<String, _>("id");
        match probe_row(&row).await {
            Ok((os_release, distro, probed_hostname, probed_machine_id)) => {
                let mut tags = row_tags(&row);
                let old_alias = row.get::<String, _>("alias");
                tags.retain(|tag| tag != "cannot-login");
                tags.insert("can-login".to_string());
                if let Some(machine_id) = probed_machine_id.as_deref() {
                    tags.insert(format!("machine-id:{machine_id}"));
                }
                if let Some(distro) = distro.as_deref() {
                    tags.insert(format!("distro:{distro}"));
                    if distro == "openwrt" {
                        tags.insert("openwrt".to_string());
                        tags.insert("router".to_string());
                    }
                }
                let authorized_keys =
                    ssh_row_command(&row, "cat ~/.ssh/authorized_keys 2>/dev/null || true")
                        .await
                        .unwrap_or_default();
                let _ = store_authorized_keys(&pool, &owner_email, &row, &authorized_keys).await;
                let _ = collect_network_snapshot(&pool, &owner_email, &row).await;
                let _ = collect_openvpn_inventory(&pool, &owner_email, &row).await;
                if distro.as_deref() == Some("openwrt") {
                    let _ = collect_openwrt_clients(&pool, &owner_email, &row).await;
                }
                let alias_update =
                    choose_probed_alias(&pool, &owner_email, &row, probed_hostname.as_deref())
                        .await
                        .unwrap_or_else(|| old_alias.clone());
                if alias_update != old_alias {
                    tags.insert(format!("alias:{old_alias}"));
                }
                let _ = sqlx::query(
                    "UPDATE ssh_host_entries SET alias = ?, tags_json = ?, last_success_at = CURRENT_TIMESTAMP, os_release = ?, distro = ?, probed_hostname = ?, probed_machine_id = ? WHERE owner_email = ? AND id = ?",
                )
                .bind(alias_update)
                .bind(serde_json::to_string(&tags.into_iter().collect::<Vec<_>>()).unwrap_or_else(|_| "[]".to_string()))
                .bind(os_release)
                .bind(distro)
                .bind(probed_hostname)
                .bind(probed_machine_id)
                .bind(&owner_email)
                .bind(id)
                .execute(&pool)
                .await;
                update_probe_job(&jobs, &job_id, true).await;
            }
            Err(_) => {
                let mut tags = row_tags(&row);
                tags.insert("cannot-login".to_string());
                let _ = sqlx::query(
                    "UPDATE ssh_host_entries SET tags_json = ?, last_failure_at = CURRENT_TIMESTAMP WHERE owner_email = ? AND id = ?",
                )
                .bind(serde_json::to_string(&tags.into_iter().collect::<Vec<_>>()).unwrap_or_else(|_| "[]".to_string()))
                .bind(&owner_email)
                .bind(id)
                .execute(&pool)
                .await;
                update_probe_job(&jobs, &job_id, false).await;
            }
        }
    }
    let mut guard = jobs.write().await;
    if let Some(job) = guard.get_mut(&job_id) {
        job.status = "finished".to_string();
    }
}

async fn import_from_reachable_hosts(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
    Json(payload): Json<HostActionRequest>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    let rows = match load_host_rows(&state.pool, &user.email, payload.ids.as_deref()).await {
        Ok(rows) => rows,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let rows = rows
        .into_iter()
        .filter(|row| row.get::<Option<String>, _>("last_success_at").is_some())
        .collect::<Vec<_>>();
    let job_id = uuid::Uuid::new_v4().to_string();
    let job = ImportJob {
        id: job_id.clone(),
        owner_email: user.email.clone(),
        total: rows.len(),
        completed: 0,
        imported: 0,
        failed: 0,
        status: "running".to_string(),
        message: None,
    };
    state.import_jobs.write().await.insert(job_id.clone(), job);
    let pool = state.pool.clone();
    let jobs = state.import_jobs.clone();
    let owner_email = user.email.clone();
    let spawned_job_id = job_id.clone();
    tokio::spawn(async move {
        run_import_reachable_job(pool, jobs, spawned_job_id, owner_email, rows).await;
    });
    Json(serde_json::json!({ "status": "started", "job_id": job_id })).into_response()
}

async fn import_reachable_status(
    State(state): State<AppState>,
    Query(query): Query<ProbeStatusQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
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
) {
    for row in rows {
        let config_text = match ssh_row_command(&row, "cat ~/.ssh/config 2>/dev/null || true").await
        {
            Ok(text) => text,
            Err(_) => {
                update_import_job(&jobs, &job_id, 0, false).await;
                continue;
            }
        };
        let parent_alias = row.get::<String, _>("alias");
        let source_id = uuid::Uuid::new_v4().to_string();
        let source_host = row
            .get::<Option<String>, _>("host_name")
            .unwrap_or(parent_alias.clone());
        let source_user = row
            .get::<Option<String>, _>("ssh_user")
            .unwrap_or_else(|| "root".to_string());
        let source_port = row.get::<Option<i64>, _>("ssh_port").unwrap_or(22);
        let source_label = format!("reachable:{parent_alias}");
        let _ = sqlx::query(
            "INSERT OR IGNORE INTO ssh_import_sources (id, owner_email, source_label, source_host, source_user, source_port, config_paths, key_dir)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&source_id)
        .bind(&owner_email)
        .bind(&source_label)
        .bind(&source_host)
        .bind(&source_user)
        .bind(source_port)
        .bind("[\"~/.ssh/config\"]")
        .bind("~/.ssh")
        .execute(&pool)
        .await;

        let _ = store_ssh_config_document(
            &pool,
            &owner_email,
            "remote",
            &source_label,
            Some(&source_host),
            Some(&source_user),
            Some(source_port),
            "~/.ssh/config",
            &config_text,
        )
        .await;

        let mut imported_for_host = 0;
        for host in ssh_import::parse_ssh_config(&config_text) {
            for alias in host.aliases {
                if alias.contains('*') || alias.contains('?') {
                    continue;
                }
                let _ = sqlx::query(
                    "INSERT OR IGNORE INTO ssh_host_entries
                     (id, owner_email, source_id, source_label, source_host, source_user, source_port, alias, host_name, ssh_user, ssh_port, identity_file, proxy_jump, options_json, tags_json)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                )
                .bind(uuid::Uuid::new_v4().to_string())
                .bind(&owner_email)
                .bind(&source_id)
                .bind(&source_label)
                .bind(&source_host)
                .bind(&source_user)
                .bind(source_port)
                .bind(&alias)
                .bind(ssh_import::parsed_option(&host.options, "hostname"))
                .bind(ssh_import::parsed_option(&host.options, "user"))
                .bind(ssh_import::parsed_option(&host.options, "port").and_then(|v| v.parse::<i64>().ok()))
                .bind(ssh_import::parsed_option(&host.options, "identityfile"))
                .bind(ssh_import::parsed_option(&host.options, "proxyjump"))
                .bind(serde_json::to_string(&host.options).unwrap_or_else(|_| "{}".to_string()))
                .bind("[\"imported\",\"nested-import\"]")
                .execute(&pool)
                .await;
                imported_for_host += 1;
            }
        }
        update_import_job(&jobs, &job_id, imported_for_host, true).await;
    }
    let mut guard = jobs.write().await;
    if let Some(job) = guard.get_mut(&job_id) {
        job.status = "finished".to_string();
    }
}

async fn run_backup(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(user) = authenticated_user(&state, query.email).await else {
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

async fn init_inventory(State(state): State<AppState>) -> impl IntoResponse {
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

async fn authenticated_user(state: &AppState, email: Option<String>) -> Option<User> {
    let email = email.map(normalize_email).filter(|v| !v.is_empty())?;
    let mut user = db::get_user(&state.pool, &email).await.ok().flatten()?;
    user.role = role_for_email(state, &email);
    Some(user)
}

fn role_for_email(state: &AppState, email: &str) -> String {
    if Some(email) == state.config.admin_email.as_deref() {
        "admin".to_string()
    } else {
        "user".to_string()
    }
}

async fn load_guest_summary_inventory(state: &AppState) -> Result<Inventory> {
    let mut inventory = load_summary_inventory(state).await?;
    let counts = sqlx::query(
        "SELECT
            (SELECT COUNT(DISTINCT source_label) FROM ssh_host_entries) AS networks,
            (SELECT COUNT(*) FROM ssh_host_entries) AS hosts,
            (SELECT COUNT(*) FROM ssh_key_inventory) + (SELECT COUNT(*) FROM user_ssh_keys) AS identities",
    )
    .fetch_one(&state.pool)
    .await?;
    let hosts = counts.get::<i64, _>("hosts");
    if hosts > 0 {
        inventory.networks = (0..counts.get::<i64, _>("networks"))
            .map(|idx| crate::inventory::ManagedNetwork {
                name: format!("managed-network-{}", idx + 1),
                description: None,
                tags: vec![],
            })
            .collect();
        inventory.hosts = (0..hosts)
            .map(|idx| crate::inventory::Host {
                name: format!("host-{}", idx + 1),
                ..Default::default()
            })
            .collect();
        inventory.identities = (0..counts.get::<i64, _>("identities"))
            .map(|idx| crate::inventory::SshIdentity {
                name: format!("identity-{}", idx + 1),
                ..Default::default()
            })
            .collect();
    }
    Ok(inventory)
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
            GROUP BY {group_owner}COALESCE(host_name, alias), COALESCE(ssh_user, ''), COALESCE(ssh_port, 22)
            HAVING COUNT(*) > 1
        )"
    );
    let suggestions_sql = format!(
        "SELECT COUNT(*) FROM (
            SELECT 1
            FROM ssh_host_entries
            WHERE {owner_clause}archived_at IS NULL
            GROUP BY {group_owner}COALESCE(host_name, alias), COALESCE(ssh_user, ''), COALESCE(ssh_port, 22)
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

async fn user_count(pool: &SqlitePool) -> Result<i64> {
    Ok(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await?
        .max(0))
}

struct AssistantResponse {
    reply: String,
    total_tokens: u32,
    duration_ms: u64,
    finish_reason: Option<String>,
    source: &'static str,
}

async fn assistant_reply(
    state: &AppState,
    email: Option<&str>,
    guest_name: Option<&str>,
    message: &str,
) -> AssistantResponse {
    let context = assistant_context(state, email).await;
    if state.ai_client.enabled() {
        let system_prompt = r#"You are Netward Assistant, a product assistant for Netward Manager.
Scope: SSH inventory, OpenWrt/router discovery, network topology, VPN/OpenVPN visibility, SSH key and authorized_keys audit, config backup/restore, validation issues, and troubleshooting this system.
Answer in the user's language. Be concise, practical, and operational. If the user asks for unrelated coding or general questions, briefly redirect to Netward tasks.
Never invent private inventory facts beyond the provided context.
FAQ:
- missing_identity: An SSH Host references an IdentityFile/key that is not in this user's managed identity inventory. Common causes are importing ~/.ssh/config without the matching key, a stale duplicate host, or an alias/name such as "win-amd" being used where Netward expects an imported key path/name. Recommended actions: import the missing key, correct IdentityFile, generate a user key in Settings, or merge/archive stale duplicates."#;
        let guest = guest_name
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("guest");
        let user_prompt = format!(
            "User: {}\nDisplay name for guest, if any: {}\n\nCurrent Netward context:\n{}\n\nQuestion:\n{}",
            email.unwrap_or("guest"),
            guest,
            context,
            message
        );
        match state.ai_client.chat(system_prompt, &user_prompt).await {
            Ok(result) => {
                return AssistantResponse {
                    reply: result.content,
                    total_tokens: result.total_tokens,
                    duration_ms: result.duration_ms,
                    finish_reason: result.finish_reason,
                    source: "ai_model",
                };
            }
            Err(err) => {
                tracing::warn!(
                    "AI assistant backend failed, falling back to deterministic guidance: {err:#}"
                );
            }
        }
    }

    AssistantResponse {
        reply: deterministic_assistant_reply(email, message, &context),
        total_tokens: 0,
        duration_ms: 0,
        finish_reason: Some("fallback".to_string()),
        source: "fallback",
    }
}

async fn assistant_context(state: &AppState, email: Option<&str>) -> String {
    let user_label = email.unwrap_or("guest");
    if let Some(email) = email {
        match load_user_inventory(state, email, false).await {
            Ok(inventory) => {
                let validation = validate_inventory(&inventory);
                format!(
                    "{} has {} SSH hosts, {} routers, {} identities, {} VPN profiles, and {} validation issue(s).",
                    user_label,
                    inventory.hosts.len(),
                    inventory.routers.len(),
                    inventory.identities.len(),
                    inventory.vpn_profiles.len(),
                    validation.issues.len()
                )
            }
            Err(_) => "Private inventory is not loaded yet.".to_string(),
        }
    } else {
        "Guest mode: only aggregate/project-level guidance is available; private inventory details are hidden.".to_string()
    }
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

async fn load_summary_inventory(state: &AppState) -> Result<Inventory> {
    let path = state.repo.join("inventory/netward.yaml");
    let content = tokio::fs::read_to_string(&path).await?;
    let inventory: Inventory = serde_yaml::from_str(&content)?;
    let json = serde_json::to_string(&inventory)?;
    if let Err(err) =
        db::store_inventory_snapshot(&state.pool, "", &path.to_string_lossy(), &content, &json)
            .await
    {
        tracing::warn!("failed to store inventory snapshot: {err:#}");
    }
    Ok(inventory)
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
        let options = ssh_options_from_json(
            &row.get::<String, _>("options_json"),
            &identity_file,
            &row.get::<Option<String>, _>("proxy_jump"),
        );
        let mut tags = row_tags(&row).into_iter().collect::<Vec<_>>();
        if let Some(machine_id) = probed_machine_id.as_deref() {
            tags.push(format!("machine-id:{machine_id}"));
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
        let aliases = display_aliases_for_host(&alias, probed_hostname.as_deref(), &tags);
        inventory.hosts.push(crate::inventory::Host {
            name: row.get::<String, _>("id"),
            aliases,
            host_name: row.get::<Option<String>, _>("host_name"),
            network: Some(source_label.clone()),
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

    let network_names = inventory
        .hosts
        .iter()
        .filter_map(|h| h.network.clone())
        .collect::<std::collections::BTreeSet<_>>();
    inventory.networks = network_names
        .into_iter()
        .map(|name| crate::inventory::ManagedNetwork {
            name,
            description: Some("Imported SSH source namespace".to_string()),
            tags: vec!["imported".to_string()],
        })
        .collect();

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

    let content = serde_yaml::to_string(&inventory)?;
    let json = serde_json::to_string(&inventory)?;
    if let Err(err) = db::store_inventory_snapshot(
        &state.pool,
        owner_email,
        "sqlite:ssh_import",
        &content,
        &json,
    )
    .await
    {
        tracing::warn!("failed to store user inventory snapshot: {err:#}");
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
        "SELECT COUNT(DISTINCT host_entry_id) FROM host_authorized_keys WHERE owner_email = ? AND public_key = ?",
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
    let rows = sqlx::query(
        "SELECT host_entry_id, host_alias, interface_name, ip_cidr, mac_address, ip_family, network_cidr, gateway_ip, gateway_mac, address_source, interface_kind
         FROM host_network_interfaces
         WHERE owner_email = ? AND network_cidr IS NOT NULL
         ORDER BY ip_family, network_cidr, gateway_ip, gateway_mac, host_alias, interface_name",
    )
    .bind(owner_email)
    .fetch_all(pool)
    .await?;

    let mut networks: BTreeMap<String, DiscoveredNetwork> = BTreeMap::new();
    for row in rows {
        let network_cidr = row.get::<String, _>("network_cidr");
        let ip_family = row
            .get::<Option<String>, _>("ip_family")
            .unwrap_or_else(|| "unknown".to_string());
        let gateway_ip = row.get::<Option<String>, _>("gateway_ip");
        let gateway_mac = row.get::<Option<String>, _>("gateway_mac");
        let key = format!(
            "{}|{}|{}|{}",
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
        let host = NetworkHost {
            host_id: row.get::<String, _>("host_entry_id"),
            host_alias: row.get::<String, _>("host_alias"),
            interface_name: row.get::<String, _>("interface_name"),
            ip_cidr: row.get::<Option<String>, _>("ip_cidr"),
            mac_address: row.get::<Option<String>, _>("mac_address"),
            address_source: row.get::<Option<String>, _>("address_source"),
            interface_kind: row.get::<Option<String>, _>("interface_kind"),
        };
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
        "SELECT host_alias, interface_name, ip_family, destination, gateway_ip, gateway_mac, route_kind
         FROM host_network_routes
         WHERE owner_email = ?
         ORDER BY host_alias, ip_family, destination",
    )
    .bind(owner_email)
    .fetch_all(pool)
    .await?;
    let routes = route_rows
        .into_iter()
        .map(|row| DiscoveredRoute {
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
        "SELECT host_alias, config_path, mode, enabled, status, proto, dev, remote, local_port, tunnel_network, routes_json, raw_config
         FROM host_openvpn_configs
         WHERE owner_email = ?
         ORDER BY host_alias, mode, config_path",
    )
    .bind(owner_email)
    .fetch_all(pool)
    .await?;
    let vpns = vpn_rows
        .into_iter()
        .map(|row| {
            let routes_json = row
                .get::<Option<String>, _>("routes_json")
                .unwrap_or_else(|| "[]".to_string());
            DiscoveredOpenVpn {
                host_alias: row.get::<String, _>("host_alias"),
                config_path: row.get::<String, _>("config_path"),
                mode: row.get::<Option<String>, _>("mode"),
                enabled: row.get::<Option<String>, _>("enabled"),
                status: row.get::<Option<String>, _>("status"),
                proto: row.get::<Option<String>, _>("proto"),
                dev: row.get::<Option<String>, _>("dev"),
                remote: row.get::<Option<String>, _>("remote"),
                local_port: row.get::<Option<String>, _>("local_port"),
                tunnel_network: row.get::<Option<String>, _>("tunnel_network"),
                routes: serde_json::from_str(&routes_json).unwrap_or_default(),
                raw_config: row.get::<String, _>("raw_config"),
            }
        })
        .collect();

    let client_rows = sqlx::query(
        "SELECT router_alias, source, ip_address, mac_address, hostname, interface_name, expires_at, raw_line
         FROM router_clients
         WHERE owner_email = ?
         ORDER BY router_alias, source, hostname, ip_address, mac_address",
    )
    .bind(owner_email)
    .fetch_all(pool)
    .await?;
    let router_clients = client_rows
        .into_iter()
        .map(|row| RouterClient {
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
        "SELECT router_alias, source, local_interface, remote_chassis, remote_port, mac_address, vlan_id, raw_line
         FROM router_topology_observations
         WHERE owner_email = ?
         ORDER BY router_alias, source, local_interface, remote_chassis, remote_port",
    )
    .bind(owner_email)
    .fetch_all(pool)
    .await?;
    let router_topology = topology_rows
        .into_iter()
        .map(|row| RouterTopologyObservation {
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

    Ok(NetworkInventoryResponse {
        networks,
        routes,
        vpns,
        router_clients,
        router_topology,
    })
}

async fn load_config_backups(pool: &SqlitePool, owner_email: &str) -> Result<ConfigBackupResponse> {
    let current_path = default_ssh_config_path();
    let current = if tokio::fs::try_exists(&current_path).await.unwrap_or(false) {
        let analysis = analyze_local_config_file(&current_path, "current").await?;
        if let Err(err) =
            store_local_config_document(pool, owner_email, &current_path, "current").await
        {
            tracing::warn!("failed to persist current ssh config analysis: {err:#}");
        }
        analysis
    } else {
        None
    };

    let mut backups = Vec::new();
    if let Some(dir) = current_path.parent() {
        if let Ok(mut entries) = tokio::fs::read_dir(dir).await {
            while let Some(entry) = entries.next_entry().await? {
                let path = entry.path();
                if is_allowed_ssh_config_backup(&path) {
                    if let Ok(Some(analysis)) = analyze_local_config_file(&path, "backup").await {
                        backups.push(analysis);
                    }
                }
            }
        }
    }
    backups.sort_by(|a, b| b.path.cmp(&a.path));

    let rows = sqlx::query(
        "SELECT id, source_label, source_host, path, host_count, issues_json, captured_at
         FROM ssh_config_documents
         WHERE owner_email = ? AND scope = 'remote'
         ORDER BY captured_at DESC, source_label",
    )
    .bind(owner_email)
    .fetch_all(pool)
    .await?;
    let remote_configs = rows
        .into_iter()
        .map(|row| SshConfigAnalysis {
            id: row.get::<String, _>("id"),
            path: row.get::<String, _>("path"),
            source_label: row.get::<String, _>("source_label"),
            source_host: row.get::<Option<String>, _>("source_host"),
            captured_at: row.get::<Option<String>, _>("captured_at"),
            host_count: row.get::<i64, _>("host_count").max(0) as usize,
            issues: serde_json::from_str(
                &row.get::<Option<String>, _>("issues_json")
                    .unwrap_or_else(|| "[]".to_string()),
            )
            .unwrap_or_default(),
        })
        .collect();

    Ok(ConfigBackupResponse {
        current,
        backups,
        remote_configs,
    })
}

async fn backup_current_ssh_config(
    pool: &SqlitePool,
    owner_email: &str,
    label: &str,
) -> Result<Option<SshConfigAnalysis>> {
    let target = default_ssh_config_path();
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    if !tokio::fs::try_exists(&target).await.unwrap_or(false) {
        tokio::fs::write(
            &target,
            "# Netward Manager baseline: no previous ~/.ssh/config existed when backup was requested.\n",
        )
        .await?;
    }
    let now = chrono::Utc::now();
    let stamp = format!(
        "{}{:09}",
        now.format("%Y%m%d%H%M%S"),
        now.timestamp_subsec_nanos()
    );
    let backup = target.with_file_name(format!("config-{stamp}"));
    tokio::fs::copy(&target, &backup).await?;
    let analysis = analyze_local_config_file(&backup, label).await?;
    if let Err(err) = store_local_config_document(pool, owner_email, &backup, label).await {
        tracing::warn!("backup file was created but analysis persistence failed: {err:#}");
    }
    Ok(analysis)
}

async fn store_local_config_document(
    pool: &SqlitePool,
    owner_email: &str,
    path: &Path,
    label: &str,
) -> Result<Option<SshConfigAnalysis>> {
    let content = match tokio::fs::read_to_string(path).await {
        Ok(content) => content,
        Err(_) => return Ok(None),
    };
    let path_text = path.to_string_lossy().to_string();
    store_ssh_config_document(
        pool,
        owner_email,
        "local",
        label,
        None,
        None,
        None,
        &path_text,
        &content,
    )
    .await
    .map(Some)
}

async fn analyze_local_config_file(path: &Path, label: &str) -> Result<Option<SshConfigAnalysis>> {
    let content = match tokio::fs::read_to_string(path).await {
        Ok(content) => content,
        Err(_) => return Ok(None),
    };
    let path_text = path.to_string_lossy().to_string();
    let (host_count, issues) = analyze_ssh_config_text(&content);
    Ok(Some(SshConfigAnalysis {
        id: path_text.clone(),
        path: path_text,
        source_label: label.to_string(),
        source_host: None,
        captured_at: None,
        host_count,
        issues,
    }))
}

async fn store_ssh_config_document(
    pool: &SqlitePool,
    owner_email: &str,
    scope: &str,
    source_label: &str,
    source_host: Option<&str>,
    source_user: Option<&str>,
    source_port: Option<i64>,
    path: &str,
    content: &str,
) -> Result<SshConfigAnalysis> {
    let (host_count, issues) = analyze_ssh_config_text(content);
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO ssh_config_documents (id, owner_email, scope, source_label, source_host, source_user, source_port, path, content, host_count, issues_json)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(owner_email, scope, source_label, path) DO UPDATE SET source_host = excluded.source_host, source_user = excluded.source_user, source_port = excluded.source_port, content = excluded.content, host_count = excluded.host_count, issues_json = excluded.issues_json, captured_at = CURRENT_TIMESTAMP",
    )
    .bind(&id)
    .bind(owner_email)
    .bind(scope)
    .bind(source_label)
    .bind(source_host)
    .bind(source_user)
    .bind(source_port)
    .bind(path)
    .bind(content)
    .bind(host_count as i64)
    .bind(serde_json::to_string(&issues).unwrap_or_else(|_| "[]".to_string()))
    .execute(pool)
    .await?;
    Ok(SshConfigAnalysis {
        id,
        path: path.to_string(),
        source_label: source_label.to_string(),
        source_host: source_host.map(str::to_string),
        captured_at: None,
        host_count,
        issues,
    })
}

fn analyze_ssh_config_text(content: &str) -> (usize, Vec<ConfigIssue>) {
    let hosts = ssh_import::parse_ssh_config(content);
    let mut issues = Vec::new();
    let mut aliases = BTreeMap::<String, String>::new();
    for host in &hosts {
        let label = host.aliases.first().cloned().unwrap_or_default();
        if host
            .aliases
            .iter()
            .any(|alias| alias.contains('*') || alias.contains('?'))
        {
            issues.push(ConfigIssue {
                severity: "warning".to_string(),
                code: "wildcard_alias".to_string(),
                message: format!("Host block '{}' uses wildcard aliases", label),
            });
        }
        if ssh_import::parsed_option(&host.options, "hostname").is_none() {
            issues.push(ConfigIssue {
                severity: "warning".to_string(),
                code: "missing_hostname".to_string(),
                message: format!("Host block '{}' has no HostName", label),
            });
        }
        if matches!(
            ssh_import::parsed_option(&host.options, "stricthostkeychecking"),
            Some("no" | "false" | "off")
        ) {
            issues.push(ConfigIssue {
                severity: "warning".to_string(),
                code: "unsafe_host_key_checking".to_string(),
                message: format!("Host block '{}' disables strict host key checking", label),
            });
        }
        for alias in &host.aliases {
            if let Some(existing) = aliases.insert(alias.clone(), label.clone()) {
                issues.push(ConfigIssue {
                    severity: "error".to_string(),
                    code: "duplicate_alias".to_string(),
                    message: format!(
                        "SSH alias '{}' is duplicated in '{}' and '{}'",
                        alias, existing, label
                    ),
                });
            }
        }
    }
    (
        hosts.iter().map(|host| host.aliases.len().max(1)).sum(),
        issues,
    )
}

fn default_ssh_config_path() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".ssh")
        .join("config")
}

fn is_allowed_ssh_config_backup(path: &Path) -> bool {
    let Some(file_name) = path.file_name().and_then(|value| value.to_str()) else {
        return false;
    };
    let suffix = file_name.strip_prefix("config-").unwrap_or_default();
    !suffix.is_empty()
        && suffix.chars().all(|ch| ch.is_ascii_digit())
        && path.parent() == default_ssh_config_path().parent()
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
    let base = "SELECT id, source_id, alias, host_name, ssh_user, ssh_port, identity_file, proxy_jump, source_label, source_host, source_user, source_port, options_json, tags_json, last_success_at, last_failure_at, os_release, distro, probed_hostname, probed_machine_id, archived_at FROM ssh_host_entries WHERE owner_email = ?";
    if let Some(ids) = ids {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = std::iter::repeat("?")
            .take(ids.len())
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!("{base} AND id IN ({placeholders}) ORDER BY source_label, alias");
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

fn ssh_options_from_json(
    raw: &str,
    identity_file: &Option<String>,
    proxy_jump: &Option<String>,
) -> crate::inventory::SshOptions {
    let mut options = crate::inventory::SshOptions::default();
    let raw_options = parse_raw_ssh_options(raw);
    for option in &raw_options {
        match option.key.to_ascii_lowercase().as_str() {
            "identitiesonly" => options.identities_only = parse_ssh_bool(&option.value),
            "forwardagent" => options.forward_agent = parse_ssh_bool(&option.value),
            "localforward" => options.local_forward.push(option.value.clone()),
            "remoteforward" => options.remote_forward.push(option.value.clone()),
            "serveraliveinterval" => {
                options.server_alive_interval = option.value.parse::<u16>().ok()
            }
            "stricthostkeychecking" => options.strict_host_key_checking = Some(option.value.clone()),
            "userknownhostsfile" => options.user_known_hosts_file = Some(option.value.clone()),
            _ => {}
        }
    }
    options.raw_options = raw_options
        .into_iter()
        .filter(|option| {
            let key = option.key.to_ascii_lowercase();
            !matches!(
                key.as_str(),
                "hostname"
                    | "user"
                    | "port"
                    | "identitiesonly"
                    | "forwardagent"
                    | "localforward"
                    | "remoteforward"
                    | "serveraliveinterval"
                    | "stricthostkeychecking"
                    | "userknownhostsfile"
            )
                && !(key == "identityfile" && identity_file.is_some())
                && !(key == "proxyjump" && proxy_jump.is_some())
        })
        .collect();
    options
}

fn parse_raw_ssh_options(raw: &str) -> Vec<crate::inventory::SshRawOption> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    match value {
        serde_json::Value::Array(items) => items
            .into_iter()
            .filter_map(|item| {
                Some(crate::inventory::SshRawOption {
                    key: item.get("key")?.as_str()?.to_string(),
                    value: item.get("value")?.as_str()?.to_string(),
                })
            })
            .collect(),
        serde_json::Value::Object(map) => map
            .into_iter()
            .filter_map(|(key, value)| {
                Some(crate::inventory::SshRawOption {
                    key,
                    value: value.as_str()?.to_string(),
                })
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn parse_ssh_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "yes" | "true" | "on" => Some(true),
        "no" | "false" | "off" => Some(false),
        _ => None,
    }
}

fn ipv4_subnet_key(host: &str) -> String {
    let parts = host.split('.').collect::<Vec<_>>();
    if parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok()) {
        format!("{}.{}.{}.0/24", parts[0], parts[1], parts[2])
    } else if host.is_empty() {
        "unknown".to_string()
    } else {
        "non-ip-or-dns".to_string()
    }
}

fn ssh_host_identity_key(host_name: &str, alias: &str) -> String {
    let value = if host_name.trim().is_empty() {
        alias
    } else {
        host_name
    };
    let normalized = value
        .trim()
        .trim_start_matches("ssh://")
        .trim_matches(['[', ']'])
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if normalized.is_empty() {
        "unknown".to_string()
    } else {
        normalized
    }
}

async fn probe_row(
    row: &sqlx::sqlite::SqliteRow,
) -> Result<(String, Option<String>, Option<String>, Option<String>)> {
    let output = ssh_row_command(row, "cat /etc/os-release 2>/dev/null || uname -a").await?;
    let distro = parse_os_release_id(&output);
    let hostname_output = ssh_row_command(
        row,
        "(uci -q get system.@system[0].hostname 2>/dev/null || hostname -s 2>/dev/null || hostname 2>/dev/null || cat /proc/sys/kernel/hostname 2>/dev/null) | head -n 1",
    )
    .await
    .unwrap_or_default();
    let probed_hostname = normalize_probed_hostname(&hostname_output);
    let machine_id_output = ssh_row_command(
        row,
        "(cat /etc/machine-id 2>/dev/null || cat /var/lib/dbus/machine-id 2>/dev/null || cat /proc/sys/kernel/hostname 2>/dev/null) | head -n 1",
    )
    .await
    .unwrap_or_default();
    let probed_machine_id = normalize_machine_id(&machine_id_output);
    Ok((output, distro, probed_hostname, probed_machine_id))
}

async fn choose_probed_alias(
    pool: &SqlitePool,
    owner_email: &str,
    row: &sqlx::sqlite::SqliteRow,
    probed_hostname: Option<&str>,
) -> Option<String> {
    let hostname = probed_hostname?.trim();
    if !is_safe_ssh_alias(hostname) {
        return None;
    }
    let id = row.get::<String, _>("id");
    let source_id = match row.try_get::<String, _>("source_id") {
        Ok(source_id) => source_id,
        Err(_) => sqlx::query_scalar::<_, String>(
            "SELECT source_id FROM ssh_host_entries WHERE owner_email = ? AND id = ?",
        )
        .bind(owner_email)
        .bind(&id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()?,
    };
    let existing = sqlx::query_scalar::<_, Option<String>>(
        "SELECT id FROM ssh_host_entries WHERE owner_email = ? AND source_id = ? AND alias = ? AND id != ? LIMIT 1",
    )
    .bind(owner_email)
    .bind(source_id)
    .bind(hostname)
    .bind(id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();
    if existing.is_some() {
        None
    } else {
        Some(hostname.to_string())
    }
}

fn normalize_probed_hostname(output: &str) -> Option<String> {
    output
        .lines()
        .map(str::trim)
        .find(|line| is_safe_ssh_alias(line))
        .map(str::to_string)
}

fn normalize_machine_id(output: &str) -> Option<String> {
    output
        .lines()
        .map(str::trim)
        .find(|line| {
            !line.is_empty()
                && line.len() <= 128
                && line
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        })
        .map(str::to_string)
}

fn display_aliases_for_host(
    alias: &str,
    probed_hostname: Option<&str>,
    tags: &[String],
) -> Vec<String> {
    let mut aliases = Vec::new();
    if let Some(hostname) = probed_hostname {
        aliases.push(hostname.to_string());
    }
    aliases.push(alias.to_string());
    aliases.extend(
        tags.iter()
            .filter_map(|tag| tag.strip_prefix("alias:").map(str::to_string)),
    );
    let mut seen = BTreeSet::new();
    aliases
        .into_iter()
        .filter(|alias| seen.insert(alias.clone()))
        .collect()
}

fn is_safe_ssh_alias(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
}

async fn ssh_row_command(row: &sqlx::sqlite::SqliteRow, remote_command: &str) -> Result<String> {
    let alias = row.get::<String, _>("alias");
    let host = row.get::<Option<String>, _>("host_name").unwrap_or(alias);
    let user = row.get::<Option<String>, _>("ssh_user");
    let port = row.get::<Option<i64>, _>("ssh_port").unwrap_or(22);
    let identity_file = row.get::<Option<String>, _>("identity_file");
    let proxy_jump = row.get::<Option<String>, _>("proxy_jump");
    let mut cmd = Command::new("ssh");
    cmd.arg("-o")
        .arg("BatchMode=yes")
        .arg("-o")
        .arg("ConnectTimeout=5")
        .arg("-p")
        .arg(port.to_string());
    if let Some(identity_file) = identity_file {
        cmd.arg("-i").arg(identity_file);
    }
    if let Some(proxy_jump) = proxy_jump {
        if !proxy_jump.trim().is_empty() {
            cmd.arg("-J").arg(proxy_jump);
        }
    }
    let target = if let Some(user) = user {
        format!("{user}@{host}")
    } else {
        host
    };
    let output = cmd.arg(target).arg(remote_command).output().await?;
    if !output.status.success() {
        return Err(anyhow!(
            "ssh failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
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
    let host_entry_id = row.get::<String, _>("id");
    let host_alias = row.get::<String, _>("alias");
    let ssh_user = row.get::<Option<String>, _>("ssh_user");
    for line in content
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("ssh-"))
    {
        let mut parts = line.split_whitespace();
        let Some(key_type) = parts.next() else {
            continue;
        };
        let Some(blob) = parts.next() else { continue };
        let comment = parts.collect::<Vec<_>>().join(" ");
        let public_key = format!("{key_type} {blob}");
        sqlx::query(
            "INSERT INTO host_authorized_keys (id, owner_email, host_entry_id, host_alias, ssh_user, public_key, key_type, comment, fingerprint)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(owner_email, host_entry_id, public_key) DO UPDATE SET comment = excluded.comment, fingerprint = excluded.fingerprint, imported_at = CURRENT_TIMESTAMP",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(owner_email)
        .bind(&host_entry_id)
        .bind(&host_alias)
        .bind(&ssh_user)
        .bind(&public_key)
        .bind(key_type)
        .bind(if comment.is_empty() { None } else { Some(comment) })
        .bind(simple_fingerprint(&public_key))
        .execute(pool)
        .await?;
    }
    Ok(())
}

async fn collect_network_snapshot(
    pool: &SqlitePool,
    owner_email: &str,
    row: &sqlx::sqlite::SqliteRow,
) -> Result<()> {
    let ip_addr = ssh_row_command(
        row,
        "ip addr 2>/dev/null || ifconfig -a 2>/dev/null || true",
    )
    .await
    .unwrap_or_default();
    let ip_route = ssh_row_command(
        row,
        "(ip route 2>/dev/null; ip -6 route 2>/dev/null) || route -n 2>/dev/null || true",
    )
    .await
    .unwrap_or_default();
    let arp = ssh_row_command(row, "arp -an 2>/dev/null || ip neigh 2>/dev/null || true")
        .await
        .unwrap_or_default();
    let bridge_fdb = ssh_row_command(
        row,
        "bridge fdb show 2>/dev/null || for b in $(ls /sys/class/net 2>/dev/null | grep '^br'); do brctl showmacs \"$b\" 2>/dev/null; done || true",
    )
    .await
    .unwrap_or_default();
    let bridge_vlan = ssh_row_command(
        row,
        "(bridge vlan show 2>/dev/null; ip -d link show 2>/dev/null; uci show network 2>/dev/null | grep -E 'vlan|device|ifname|ports' || true; swconfig dev switch0 show 2>/dev/null || true) || true",
    )
    .await
    .unwrap_or_default();
    let lldp = ssh_row_command(
        row,
        "(lldpcli -f keyvalue show neighbors 2>/dev/null || lldpctl 2>/dev/null || true)",
    )
    .await
    .unwrap_or_default();
    let host_entry_id = row.get::<String, _>("id");
    let host_alias = row.get::<String, _>("alias");
    sqlx::query(
        "INSERT INTO host_network_snapshots (id, owner_email, host_entry_id, host_alias, ip_addr_output, ip_route_output, arp_output, bridge_fdb_output, bridge_vlan_output, lldp_output)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(owner_email)
    .bind(&host_entry_id)
    .bind(&host_alias)
    .bind(&ip_addr)
    .bind(&ip_route)
    .bind(&arp)
    .bind(&bridge_fdb)
    .bind(&bridge_vlan)
    .bind(&lldp)
    .execute(pool)
    .await?;

    sqlx::query("DELETE FROM host_network_interfaces WHERE owner_email = ? AND host_entry_id = ?")
        .bind(owner_email)
        .bind(&host_entry_id)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM host_network_routes WHERE owner_email = ? AND host_entry_id = ?")
        .bind(owner_email)
        .bind(&host_entry_id)
        .execute(pool)
        .await?;

    let arp_entries = parse_gateway_macs(&arp);
    let mut routes = parse_default_routes(&ip_route);
    for route in &mut routes {
        if let Some(gateway_ip) = route.gateway_ip.as_deref() {
            route.gateway_mac = arp_entries.get(gateway_ip).cloned();
        }
        sqlx::query(
            "INSERT INTO host_network_routes (id, owner_email, host_entry_id, host_alias, interface_name, ip_family, destination, gateway_ip, gateway_mac, route_kind, raw_line)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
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
        .execute(pool)
        .await?;
    }

    for iface in parse_ip_addr_interfaces(&ip_addr) {
        let matching_route = routes.iter().find(|route| {
            route.ip_family == iface.ip_family.clone().unwrap_or_default()
                && route.interface_name.as_deref() == Some(iface.interface_name.as_str())
        });
        sqlx::query(
            "INSERT INTO host_network_interfaces (id, owner_email, host_entry_id, host_alias, interface_name, ip_cidr, mac_address, ip_family, network_cidr, gateway_ip, gateway_mac, address_source, interface_kind)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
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
        .execute(pool)
        .await?;
    }
    Ok(())
}

async fn collect_openvpn_inventory(
    pool: &SqlitePool,
    owner_email: &str,
    row: &sqlx::sqlite::SqliteRow,
) -> Result<()> {
    let output = ssh_row_command(row, OPENVPN_DISCOVERY_COMMAND)
        .await
        .unwrap_or_default();
    let host_entry_id = row.get::<String, _>("id");
    let host_alias = row.get::<String, _>("alias");
    sqlx::query("DELETE FROM host_openvpn_configs WHERE owner_email = ? AND host_entry_id = ?")
        .bind(owner_email)
        .bind(&host_entry_id)
        .execute(pool)
        .await?;
    for config in parse_openvpn_inventory(&output) {
        sqlx::query(
            "INSERT INTO host_openvpn_configs (id, owner_email, host_entry_id, host_alias, config_path, mode, enabled, status, proto, dev, remote, local_port, tunnel_network, routes_json, raw_config)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(owner_email, host_entry_id, config_path) DO UPDATE SET mode = excluded.mode, enabled = excluded.enabled, status = excluded.status, proto = excluded.proto, dev = excluded.dev, remote = excluded.remote, local_port = excluded.local_port, tunnel_network = excluded.tunnel_network, routes_json = excluded.routes_json, raw_config = excluded.raw_config, captured_at = CURRENT_TIMESTAMP",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(owner_email)
        .bind(&host_entry_id)
        .bind(&host_alias)
        .bind(&config.config_path)
        .bind(&config.mode)
        .bind(&config.enabled)
        .bind(&config.status)
        .bind(&config.proto)
        .bind(&config.dev)
        .bind(&config.remote)
        .bind(&config.local_port)
        .bind(&config.tunnel_network)
        .bind(serde_json::to_string(&config.routes).unwrap_or_else(|_| "[]".to_string()))
        .bind(&config.raw_config)
        .execute(pool)
        .await?;
    }
    Ok(())
}

async fn collect_openwrt_clients(
    pool: &SqlitePool,
    owner_email: &str,
    row: &sqlx::sqlite::SqliteRow,
) -> Result<()> {
    let output = ssh_row_command(row, OPENWRT_CLIENT_DISCOVERY_COMMAND)
        .await
        .unwrap_or_default();
    let router_entry_id = row.get::<String, _>("id");
    let router_alias = row.get::<String, _>("alias");
    sqlx::query("DELETE FROM router_clients WHERE owner_email = ? AND router_entry_id = ?")
        .bind(owner_email)
        .bind(&router_entry_id)
        .execute(pool)
        .await?;
    sqlx::query(
        "DELETE FROM router_topology_observations WHERE owner_email = ? AND router_entry_id = ?",
    )
    .bind(owner_email)
    .bind(&router_entry_id)
    .execute(pool)
    .await?;
    for client in parse_openwrt_clients(&output) {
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
        .execute(pool)
        .await?;
    }
    for observation in parse_openwrt_topology_observations(&output) {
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
        .execute(pool)
        .await?;
    }
    Ok(())
}

const OPENVPN_DISCOVERY_COMMAND: &str = r#"
set +e
for f in /etc/openvpn/*.conf /etc/openvpn/server/*.conf /etc/openvpn/client/*.conf; do
  [ -f "$f" ] || continue
  echo "__NETWARD_OPENVPN_FILE__ $f"
  sed -E 's/^([[:space:]]*(auth-user-pass|askpass|secret|key|pkcs12|cert|ca|tls-auth|tls-crypt|crl-verify)[[:space:]]+).*/\1<redacted>/I; s/(<key>|<cert>|<ca>|<tls-auth>|<tls-crypt>).*$/\1<redacted>/I' "$f" 2>/dev/null
done
if [ -f /etc/config/openvpn ]; then
  echo "__NETWARD_OPENVPN_FILE__ /etc/config/openvpn"
  sed -E "s/(option[[:space:]]+(secret|key|pkcs12|cert|ca|tls_auth|tls_crypt|auth_user_pass)[[:space:]]+).*/\1'<redacted>'/I" /etc/config/openvpn 2>/dev/null
fi
echo "__NETWARD_OPENVPN_STATUS__"
(ps w 2>/dev/null || ps 2>/dev/null) | grep '[o]penvpn' || true
systemctl is-active 'openvpn*' 2>/dev/null || true
"/usr/sbin/service" openvpn status 2>/dev/null || true
"#;

const OPENWRT_CLIENT_DISCOVERY_COMMAND: &str = r#"
set +e
echo "__NETWARD_DHCP_LEASES__"
cat /tmp/dhcp.leases 2>/dev/null || true
echo "__NETWARD_ODHCPD_LEASES__"
cat /tmp/hosts/odhcpd 2>/dev/null || true
cat /tmp/odhcpd/dhcp.leases 2>/dev/null || true
echo "__NETWARD_NEIGH__"
ip neigh show 2>/dev/null || arp -an 2>/dev/null || true
echo "__NETWARD_BRIDGE_FDB__"
bridge fdb show 2>/dev/null || for b in $(ls /sys/class/net 2>/dev/null | grep '^br'); do brctl showmacs "$b" 2>/dev/null; done || true
echo "__NETWARD_BRIDGE_VLAN__"
bridge vlan show 2>/dev/null || true
echo "__NETWARD_IP_LINK_DETAIL__"
ip -d link show 2>/dev/null || true
echo "__NETWARD_UCI_NETWORK__"
uci show network 2>/dev/null | grep -E 'vlan|device|ifname|ports|vid|proto' || true
echo "__NETWARD_SWITCH__"
swconfig dev switch0 show 2>/dev/null || true
echo "__NETWARD_LLDP__"
lldpcli -f keyvalue show neighbors 2>/dev/null || lldpctl 2>/dev/null || true
"#;

fn parse_openvpn_inventory(output: &str) -> Vec<ParsedOpenVpn> {
    let (config_output, status_output) = output
        .split_once("__NETWARD_OPENVPN_STATUS__")
        .unwrap_or((output, ""));
    let mut configs = Vec::new();
    let mut current_path: Option<String> = None;
    let mut current_lines: Vec<String> = Vec::new();

    for line in config_output.lines() {
        if let Some(path) = line.strip_prefix("__NETWARD_OPENVPN_FILE__ ") {
            if let Some(path) = current_path.take() {
                configs.extend(parse_openvpn_config_blob(
                    &path,
                    &current_lines.join("\n"),
                    status_output,
                ));
                current_lines.clear();
            }
            current_path = Some(path.trim().to_string());
        } else if current_path.is_some() {
            current_lines.push(line.to_string());
        }
    }
    if let Some(path) = current_path {
        configs.extend(parse_openvpn_config_blob(
            &path,
            &current_lines.join("\n"),
            status_output,
        ));
    }
    configs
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

fn parse_openvpn_config_blob(
    config_path: &str,
    raw_config: &str,
    status_output: &str,
) -> Vec<ParsedOpenVpn> {
    if config_path == "/etc/config/openvpn" {
        let mut sections = Vec::new();
        let mut section_name = "openvpn".to_string();
        let mut lines = Vec::new();
        for line in raw_config.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("config openvpn") {
                if !lines.is_empty() {
                    sections.push(parse_single_openvpn_config(
                        &format!("{config_path}:{section_name}"),
                        &lines.join("\n"),
                        status_output,
                    ));
                    lines.clear();
                }
                section_name = trimmed
                    .split_whitespace()
                    .nth(2)
                    .map(clean_openvpn_value)
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| "openvpn".to_string());
            }
            lines.push(line.to_string());
        }
        if !lines.is_empty() {
            sections.push(parse_single_openvpn_config(
                &format!("{config_path}:{section_name}"),
                &lines.join("\n"),
                status_output,
            ));
        }
        sections
    } else {
        vec![parse_single_openvpn_config(
            config_path,
            raw_config,
            status_output,
        )]
    }
}

fn parse_single_openvpn_config(
    config_path: &str,
    raw_config: &str,
    status_output: &str,
) -> ParsedOpenVpn {
    let mut proto = None;
    let mut dev = None;
    let mut remote = None;
    let mut local_port = None;
    let mut tunnel_network = None;
    let mut routes = Vec::new();
    let mut enabled = None;
    let mut mode = None;

    for raw_line in raw_config.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let parts = line.split_whitespace().collect::<Vec<_>>();
        if parts.is_empty() {
            continue;
        }
        if parts.first() == Some(&"option") {
            let key = parts.get(1).copied().unwrap_or_default();
            let value = parts.get(2).map(|v| clean_openvpn_value(v));
            match key {
                "enabled" => enabled = value,
                "client" if value.as_deref() == Some("1") => mode = Some("client".to_string()),
                "remote" => remote = value,
                "proto" => proto = value,
                "dev" => dev = value,
                "port" | "lport" => local_port = value,
                "server" | "server_ipv6" | "ifconfig" => {
                    tunnel_network = value;
                    mode.get_or_insert_with(|| "server".to_string());
                }
                "route" | "route_ipv6" | "push" => {
                    if let Some(value) = value {
                        routes.push(value);
                    }
                }
                _ => {}
            }
            continue;
        }
        match parts[0] {
            "client" => mode = Some("client".to_string()),
            "server" | "server-ipv6" | "ifconfig-pool" => {
                mode.get_or_insert_with(|| "server".to_string());
                tunnel_network = Some(parts.iter().skip(1).copied().collect::<Vec<_>>().join(" "));
            }
            "remote" => {
                mode.get_or_insert_with(|| "client".to_string());
                remote = Some(parts.iter().skip(1).copied().collect::<Vec<_>>().join(" "));
            }
            "proto" => proto = parts.get(1).map(|v| (*v).to_string()),
            "dev" => dev = parts.get(1).map(|v| (*v).to_string()),
            "port" | "lport" => local_port = parts.get(1).map(|v| (*v).to_string()),
            "route" | "route-ipv6" | "push" => {
                routes.push(parts.iter().skip(1).copied().collect::<Vec<_>>().join(" "));
            }
            _ => {}
        }
    }

    ParsedOpenVpn {
        config_path: config_path.to_string(),
        mode,
        enabled,
        status: Some(openvpn_status(config_path, status_output)),
        proto,
        dev,
        remote,
        local_port,
        tunnel_network,
        routes,
        raw_config: raw_config.to_string(),
    }
}

fn clean_openvpn_value(value: &str) -> String {
    value
        .trim_matches('"')
        .trim_matches('\'')
        .trim_end_matches(';')
        .to_string()
}

fn openvpn_status(config_path: &str, status_output: &str) -> String {
    let needle = config_path
        .rsplit(['/', ':'])
        .next()
        .unwrap_or(config_path)
        .trim_end_matches(".conf");
    let lower = status_output.to_ascii_lowercase();
    if !needle.is_empty() && lower.contains(&needle.to_ascii_lowercase()) {
        "running".to_string()
    } else if lower.contains("active") || lower.contains("openvpn") {
        "detected".to_string()
    } else {
        "unknown".to_string()
    }
}

async fn update_probe_job(jobs: &Arc<RwLock<BTreeMap<String, ProbeJob>>>, job_id: &str, ok: bool) {
    let mut guard = jobs.write().await;
    if let Some(job) = guard.get_mut(job_id) {
        job.completed += 1;
        if ok {
            job.success += 1;
        } else {
            job.failed += 1;
        }
    }
}

async fn update_import_job(
    jobs: &Arc<RwLock<BTreeMap<String, ImportJob>>>,
    job_id: &str,
    imported_count: usize,
    ok: bool,
) {
    let mut guard = jobs.write().await;
    if let Some(job) = guard.get_mut(job_id) {
        job.completed += 1;
        job.imported += imported_count;
        if !ok {
            job.failed += 1;
        }
    }
}

fn parse_ip_addr_interfaces(output: &str) -> Vec<ParsedInterface> {
    let mut result = Vec::new();
    let mut current_iface: Option<String> = None;
    let mut current_mac: Option<String> = None;
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some((idx, rest)) = trimmed.split_once(": ") {
            if idx.chars().all(|c| c.is_ascii_digit()) {
                current_iface = rest.split(':').next().map(|v| v.to_string());
                current_mac = None;
            }
        }
        if let Some(mac) = trimmed
            .strip_prefix("link/")
            .and_then(|v| v.split_whitespace().nth(1))
        {
            current_mac = Some(mac.to_string());
        }
        if let Some(ip) = trimmed
            .strip_prefix("inet ")
            .and_then(|v| v.split_whitespace().next())
        {
            if let Some(iface) = current_iface.clone() {
                result.push(ParsedInterface {
                    interface_kind: Some(interface_kind(&iface)),
                    address_source: Some(address_source(trimmed)),
                    network_cidr: network_cidr(ip),
                    ip_family: Some("ipv4".to_string()),
                    interface_name: iface,
                    ip_cidr: Some(ip.to_string()),
                    mac_address: current_mac.clone(),
                });
            }
        }
        if let Some(ip) = trimmed
            .strip_prefix("inet6 ")
            .and_then(|v| v.split_whitespace().next())
        {
            if let Some(iface) = current_iface.clone() {
                result.push(ParsedInterface {
                    interface_kind: Some(interface_kind(&iface)),
                    address_source: Some(address_source(trimmed)),
                    network_cidr: network_cidr(ip),
                    ip_family: Some("ipv6".to_string()),
                    interface_name: iface,
                    ip_cidr: Some(ip.to_string()),
                    mac_address: current_mac.clone(),
                });
            }
        }
    }
    result
}

fn parse_default_routes(output: &str) -> Vec<ParsedRoute> {
    output
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("default ") || line.starts_with("default\t"))
        .map(|line| {
            let parts = line.split_whitespace().collect::<Vec<_>>();
            let gateway_ip = token_after(&parts, "via").map(str::to_string);
            let interface_name = token_after(&parts, "dev").map(str::to_string);
            let ip_family = gateway_ip
                .as_deref()
                .and_then(|ip| ip.parse::<IpAddr>().ok())
                .map(|ip| {
                    if ip.is_ipv4() {
                        "ipv4".to_string()
                    } else {
                        "ipv6".to_string()
                    }
                })
                .unwrap_or_else(|| {
                    if line.contains(" proto ra") || line.contains(" metric ") && line.contains(':')
                    {
                        "ipv6".to_string()
                    } else {
                        "ipv4".to_string()
                    }
                });
            ParsedRoute {
                interface_name: interface_name.clone(),
                ip_family,
                destination: "default".to_string(),
                gateway_ip,
                gateway_mac: None,
                route_kind: interface_name.as_deref().map(interface_kind),
                raw_line: line.to_string(),
            }
        })
        .collect()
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
    if line.contains(" dynamic") || line.contains(" mngtmpaddr") {
        "dynamic".to_string()
    } else {
        "static".to_string()
    }
}

fn interface_kind(interface_name: &str) -> String {
    let name = interface_name.to_ascii_lowercase();
    if name.contains("ppp") || name.contains("pppoe") {
        "pppoe".to_string()
    } else if name.contains("tun")
        || name.contains("tap")
        || name.contains("wg")
        || name.contains("vpn")
        || name.contains("tailscale")
        || name.contains("zt")
    {
        "vpn".to_string()
    } else if name.contains("br") || name.contains("bridge") {
        "bridge".to_string()
    } else if name.contains("vlan") || name.contains('.') {
        "vlan".to_string()
    } else if name.contains("wl") || name.contains("wifi") {
        "wifi".to_string()
    } else {
        "ethernet".to_string()
    }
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
    let key_type = payload
        .public_key
        .split_whitespace()
        .next()
        .map(|v| v.to_string());
    sqlx::query(
        "INSERT INTO user_ssh_keys (id, owner_email, name, private_key_path, public_key, key_type, fingerprint)
         VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(owner_email, name) DO UPDATE SET private_key_path = excluded.private_key_path, public_key = excluded.public_key, key_type = excluded.key_type, fingerprint = excluded.fingerprint",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(owner_email)
    .bind(payload.name)
    .bind(payload.private_key_path)
    .bind(&payload.public_key)
    .bind(key_type)
    .bind(simple_fingerprint(&payload.public_key))
    .execute(pool)
    .await?;
    Ok(())
}

fn simple_fingerprint(public_key: &str) -> String {
    format!("inline:{}", public_key.chars().take(32).collect::<String>())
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
            error: err.to_string(),
        }),
    )
        .into_response()
}
