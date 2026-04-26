use crate::backup;
use crate::config::{normalize_email, Config};
use crate::db;
use crate::inventory::{Inventory, InventorySummary};
use crate::models::User;
use crate::ssh_config::{render_ssh_config, validate_inventory};
use anyhow::{anyhow, Result};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use lettre::{
    message::Mailbox, transport::smtp::authentication::Credentials, AsyncSmtpTransport,
    AsyncTransport, Message, Tokio1Executor,
};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::net::SocketAddr;
use std::path::PathBuf;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

#[derive(Clone)]
struct AppState {
    repo: PathBuf,
    pool: SqlitePool,
    config: Config,
}

#[derive(Deserialize)]
struct AuthQuery {
    email: Option<String>,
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
struct AboutResponse {
    name: &'static str,
    chinese_name: &'static str,
    version: &'static str,
    mvp_scope: &'static str,
    auth: &'static str,
    database: &'static str,
    postgres_backup_configured: bool,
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
    backup::spawn_periodic_backup(pool.clone(), config.clone());

    let state = AppState { repo, pool, config };
    let app = Router::new()
        .route("/api/about", get(about))
        .route("/api/me", get(get_me))
        .route("/api/auth/magic-link", post(post_magic_link))
        .route("/api/auth/verify", post(post_verify))
        .route("/api/inventory", get(get_inventory))
        .route("/api/summary", get(summary))
        .route("/api/validate", get(validate))
        .route("/api/config/preview", get(config_preview))
        .route("/api/config/diff", get(config_diff))
        .route("/api/settings", get(settings))
        .route("/api/backup/run", post(run_backup))
        .route("/api/init", post(init_inventory))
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
    })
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

async fn get_inventory(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(_) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_and_snapshot(&state).await {
        Ok(inventory) => Json(inventory).into_response(),
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn summary(State(state): State<AppState>) -> impl IntoResponse {
    match load_and_snapshot(&state).await {
        Ok(inventory) => {
            let validation = validate_inventory(&inventory);
            Json(InventorySummary::from_inventory(&inventory, validation)).into_response()
        }
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn validate(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(_) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_and_snapshot(&state).await {
        Ok(inventory) => Json(validate_inventory(&inventory)).into_response(),
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn config_preview(
    State(state): State<AppState>,
    Query(query): Query<AuthQuery>,
) -> impl IntoResponse {
    let Some(_) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_and_snapshot(&state).await {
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
    let Some(_) = authenticated_user(&state, query.email).await else {
        return error(StatusCode::UNAUTHORIZED, anyhow!("login required"));
    };
    match load_and_snapshot(&state).await {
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

async fn load_and_snapshot(state: &AppState) -> Result<Inventory> {
    let path = state.repo.join("inventory/netward.yaml");
    let content = tokio::fs::read_to_string(&path).await?;
    let inventory: Inventory = serde_yaml::from_str(&content)?;
    let json = serde_json::to_string(&inventory)?;
    if let Err(err) =
        db::store_inventory_snapshot(&state.pool, &path.to_string_lossy(), &content, &json).await
    {
        tracing::warn!("failed to store inventory snapshot: {err:#}");
    }
    Ok(inventory)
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
