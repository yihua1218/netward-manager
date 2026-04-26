use crate::inventory::{Inventory, InventorySummary};
use crate::ssh_config::{render_ssh_config, validate_inventory};
use anyhow::Result;
use axum::{
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde::Serialize;
use std::net::SocketAddr;
use std::path::PathBuf;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

#[derive(Clone)]
struct AppState {
    repo: PathBuf,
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
}

pub async fn serve(repo: PathBuf, bind: &str) -> Result<()> {
    let state = AppState { repo };
    let app = Router::new()
        .route("/api/about", get(about))
        .route("/api/inventory", get(get_inventory))
        .route("/api/summary", get(summary))
        .route("/api/validate", get(validate))
        .route("/api/config/preview", get(config_preview))
        .route("/api/config/diff", get(config_diff))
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

async fn about() -> Json<AboutResponse> {
    Json(AboutResponse {
        name: "Netward Manager",
        chinese_name: "網境管家",
        version: env!("CARGO_PKG_VERSION"),
        mvp_scope: "local inventory and SSH config generation",
    })
}

async fn get_inventory(State(state): State<AppState>) -> impl IntoResponse {
    match Inventory::load(&state.repo).await {
        Ok(inventory) => Json(inventory).into_response(),
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn summary(State(state): State<AppState>) -> impl IntoResponse {
    match Inventory::load(&state.repo).await {
        Ok(inventory) => {
            let validation = validate_inventory(&inventory);
            Json(InventorySummary::from_inventory(&inventory, validation)).into_response()
        }
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn validate(State(state): State<AppState>) -> impl IntoResponse {
    match Inventory::load(&state.repo).await {
        Ok(inventory) => Json(validate_inventory(&inventory)).into_response(),
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn config_preview(State(state): State<AppState>) -> impl IntoResponse {
    match Inventory::load(&state.repo).await {
        Ok(inventory) => Json(ConfigPreview {
            config: render_ssh_config(&inventory),
        })
        .into_response(),
        Err(err) => error(StatusCode::NOT_FOUND, err),
    }
}

async fn config_diff(State(state): State<AppState>) -> impl IntoResponse {
    match Inventory::load(&state.repo).await {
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

fn error(status: StatusCode, err: anyhow::Error) -> axum::response::Response {
    (
        status,
        Json(ApiError {
            error: err.to_string(),
        }),
    )
        .into_response()
}
