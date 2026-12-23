use super::{admin, load_for, Route, Snapshot};
use crate::web::{error, AppState, Principal};
use anyhow::anyhow;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Extension, Json,
};
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

#[derive(Clone, Deserialize, Serialize, PartialEq)]
struct Selector {
    host: String,
    network: String,
    port: u16,
    method: String,
    path: String,
    sni: String,
    edge: String,
    owner: String,
}

impl Selector {
    fn for_route(route: &Route) -> Self {
        Self {
            host: route.host.to_ascii_lowercase(),
            network: route.network.clone(),
            port: route.port,
            method: route.method.clone(),
            path: route.path.clone(),
            sni: route.sni.to_ascii_lowercase(),
            edge: route.edge.clone(),
            owner: route.owner.clone(),
        }
    }

    fn scope_matches(&self, target: &Self) -> bool {
        self.host == target.host
            && self.network == target.network
            && self.port == target.port
            && self.sni == target.sni
            && self.edge == target.edge
            && self.owner == target.owner
    }
}

#[derive(Deserialize, Serialize, PartialEq)]
struct Preview {
    scope: Selector,
    before: String,
    after: String,
    conflicts_before: Vec<String>,
    conflicts_after: Vec<String>,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Pending,
    Approved,
    Rejected,
    Validated,
    RolledBack,
}

// Store persisted event names as data, never an executable operation.
#[derive(Deserialize, Serialize)]
struct AuditEvent {
    actor: String,
    at: DateTime<Utc>,
    event: String,
}

#[derive(Deserialize, Serialize)]
struct Proposal {
    id: String,
    snapshot_id: String,
    route_id: String,
    replacement_route_id: String,
    preview: Preview,
    revision: i64,
    stage: Stage,
    expires_at: DateTime<Utc>,
    effective_backend: Option<String>,
    audit: Vec<AuditEvent>,
}

#[derive(Deserialize)]
pub(crate) struct Create {
    snapshot_id: String,
    route_id: String,
    replacement_route_id: String,
}

#[derive(Deserialize)]
pub(crate) struct Transition {
    expected_revision: i64,
    action: Action,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Approve,
    Reject,
    SimulateHealthy,
    SimulateUnhealthy,
}

type Problem = (StatusCode, &'static str);
const WRONG_SCOPE: Problem = (StatusCode::UNPROCESSABLE_ENTITY, "scope_mismatch");
const STALE: Problem = (StatusCode::CONFLICT, "stale_baseline");
const STORE_ERROR: Problem = (
    StatusCode::SERVICE_UNAVAILABLE,
    "proposal_store_unavailable",
);

fn respond(problem: Problem) -> Response {
    error(problem.0, anyhow!(problem.1))
}

fn exact(route: &Route) -> bool {
    let host = &route.host;
    let named =
        |value: &str| !value.trim().is_empty() && !matches!(value.trim(), "unknown" | "-" | "—");
    host.contains('.')
        && host.parse::<std::net::IpAddr>().is_err()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        && matches!(route.port, 80 | 443)
        && (route.port == 80 || host.eq_ignore_ascii_case(&route.sni))
        && matches!(
            route.method.as_str(),
            "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS"
        )
        && route.path.starts_with('/')
        && !route.path.contains("//")
        && route
            .path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._~-".contains(&b))
        && !route
            .path
            .split('/')
            .any(|segment| matches!(segment, "." | ".."))
        && named(&route.id)
        && named(&route.edge)
        && named(&route.owner)
        && named(&route.network)
        && named(&route.backend)
}

fn overlaps(scope: &Selector, other: &Route) -> bool {
    let host = other.host.to_ascii_lowercase();
    let matches_host = host == scope.host
        || host.strip_prefix("*.").is_some_and(|suffix| {
            scope
                .host
                .strip_suffix(suffix)
                .is_some_and(|prefix| prefix.ends_with('.'))
        });
    matches_host
        && other.network == scope.network
        && other.port == scope.port
        && (other.method == scope.method || matches!(other.method.as_str(), "*" | "unknown"))
        && (other.path == scope.path
            || matches!(other.path.as_str(), "*" | "unknown")
            || other
                .path
                .strip_suffix('*')
                .is_some_and(|prefix| scope.path.starts_with(prefix)))
}

fn preview(snapshot: &Snapshot, route_id: &str, replacement: &str) -> Result<Preview, Problem> {
    let find = |id: &str| {
        snapshot
            .rows
            .iter()
            .find(|row| row.id == id)
            .filter(|row| exact(row))
    };
    let (Some(before), Some(after)) = (find(route_id), find(replacement)) else {
        return Err(WRONG_SCOPE);
    };
    let scope = Selector::for_route(before);
    if !scope.scope_matches(&Selector::for_route(after)) || before.backend == after.backend {
        return Err(WRONG_SCOPE);
    }
    let conflicts = |backend: &str| {
        let mut ids: Vec<_> = snapshot
            .rows
            .iter()
            .filter(|other| {
                other.id != before.id && overlaps(&scope, other) && other.backend != backend
            })
            .map(|other| other.id.clone())
            .collect();
        ids.sort();
        ids
    };
    Ok(Preview {
        conflicts_before: conflicts(&before.backend),
        conflicts_after: conflicts(&after.backend),
        scope,
        before: before.backend.clone(),
        after: after.backend.clone(),
    })
}

async fn latest(state: &AppState) -> Result<Snapshot, Problem> {
    load_for(state)
        .await
        .map_err(|_| (StatusCode::SERVICE_UNAVAILABLE, "inventory_unavailable"))?
        .snapshots
        .into_iter()
        .next()
        .ok_or(STALE)
}

fn event(actor: &str, name: &str) -> AuditEvent {
    AuditEvent {
        actor: actor.to_owned(),
        event: name.to_owned(),
        at: Utc::now(),
    }
}

fn serialize(proposal: &Proposal) -> Result<String, Problem> {
    serde_json::to_string(proposal).map_err(|_| STORE_ERROR)
}

async fn stored(pool: &SqlitePool, id: &str) -> Result<Proposal, Problem> {
    let payload: String = sqlx::query_scalar("SELECT payload FROM ingress_proposals WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|_| STORE_ERROR)?
        .ok_or((StatusCode::NOT_FOUND, "proposal_not_found"))?;
    serde_json::from_str(&payload).map_err(|_| STORE_ERROR)
}

pub(crate) async fn list(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Response {
    if let Err(status) = admin(&principal) {
        return respond((status, "admin_required"));
    }
    let result: Result<Vec<String>, _> = sqlx::query_scalar(
        "SELECT payload FROM ingress_proposals ORDER BY created_at DESC, id DESC LIMIT 100",
    )
    .fetch_all(&state.pool)
    .await;
    let items = result.map_err(|_| STORE_ERROR).and_then(|rows| {
        rows.iter()
            .map(|row| serde_json::from_str::<Proposal>(row).map_err(|_| STORE_ERROR))
            .collect::<Result<Vec<_>, _>>()
    });
    match items {
        Ok(proposals) => Json(serde_json::json!({"proposals": proposals, "synthetic_enabled": state.config.ingress_synthetic})).into_response(),
        Err(problem) => respond(problem),
    }
}

pub(crate) async fn create(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(input): Json<Create>,
) -> Response {
    if let Err(status) = admin(&principal) {
        return respond((status, "admin_required"));
    }
    let actor = &principal.0.as_ref().expect("administrator verified").id;
    let plan = async {
        let snapshot = latest(&state).await?;
        if snapshot.id != input.snapshot_id {
            return Err(STALE);
        }
        let preview = preview(&snapshot, &input.route_id, &input.replacement_route_id)?;
        let proposal = Proposal {
            id: uuid::Uuid::new_v4().to_string(),
            snapshot_id: snapshot.id,
            route_id: input.route_id,
            replacement_route_id: input.replacement_route_id,
            preview,
            revision: 0,
            stage: Stage::Pending,
            effective_backend: None,
            expires_at: Utc::now() + TimeDelta::hours(24),
            audit: vec![event(actor, "created")],
        };
        sqlx::query("INSERT INTO ingress_proposals(id, revision, payload) VALUES(?, ?, ?)")
            .bind(&proposal.id)
            .bind(proposal.revision)
            .bind(serialize(&proposal)?)
            .execute(&state.pool)
            .await
            .map_err(|_| STORE_ERROR)?;
        Ok(proposal)
    }
    .await;
    match plan {
        Ok(proposal) => (StatusCode::CREATED, Json(proposal)).into_response(),
        Err(problem) => respond(problem),
    }
}

fn synthetic_adapter(proposal: &mut Proposal, actor: &str, healthy: bool) {
    // Deliberately a pure fixture adapter. Its in-memory target is never an
    // actual router or a writable configuration file.
    proposal
        .audit
        .push(event(actor, "validated_synthetic_diff"));
    proposal
        .audit
        .push(event(actor, "saved_synthetic_baseline"));
    let mut fixture_backend = proposal.preview.after.clone();
    proposal
        .audit
        .push(event(actor, "applied_to_synthetic_fixture"));
    if healthy {
        proposal.stage = Stage::Validated;
        proposal.audit.push(event(actor, "synthetic_health_passed"));
    } else {
        fixture_backend.clone_from(&proposal.preview.before);
        proposal.stage = Stage::RolledBack;
        proposal.audit.push(event(actor, "synthetic_health_failed"));
        proposal
            .audit
            .push(event(actor, "synthetic_baseline_restored"));
    }
    proposal.effective_backend = Some(fixture_backend);
}

pub(crate) async fn transition(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(input): Json<Transition>,
) -> Response {
    if let Err(status) = admin(&principal) {
        return respond((status, "admin_required"));
    }
    let actor = &principal.0.as_ref().expect("administrator verified").id;
    let updated = async {
        let mut proposal = stored(&state.pool, &id).await?;
        if proposal.revision != input.expected_revision {
            return Err((StatusCode::CONFLICT, "stale_revision"));
        }
        match (proposal.stage, input.action) {
            (Stage::Pending, Action::Reject) => {
                proposal.stage = Stage::Rejected;
                proposal.audit.push(event(actor, "rejected"));
            }
            (Stage::Pending, Action::Approve) => {
                validate_baseline(&state, &proposal).await?;
                proposal.stage = Stage::Approved;
                proposal.audit.push(event(actor, "approved_for_dry_run"));
            }
            (Stage::Approved, action @ (Action::SimulateHealthy | Action::SimulateUnhealthy)) => {
                if !state.config.ingress_synthetic
                    || ![".test", ".invalid", ".example"]
                        .iter()
                        .any(|suffix| proposal.preview.scope.host.ends_with(suffix))
                {
                    return Err((StatusCode::FORBIDDEN, "synthetic_adapter_disabled"));
                }
                validate_baseline(&state, &proposal).await?;
                synthetic_adapter(
                    &mut proposal,
                    actor,
                    matches!(action, Action::SimulateHealthy),
                );
            }
            _ => return Err((StatusCode::CONFLICT, "invalid_transition")),
        }
        proposal.revision += 1;
        let outcome = sqlx::query(
            "UPDATE ingress_proposals SET revision = ?, payload = ? WHERE id = ? AND revision = ?",
        )
        .bind(proposal.revision)
        .bind(serialize(&proposal)?)
        .bind(&id)
        .bind(input.expected_revision)
        .execute(&state.pool)
        .await
        .map_err(|_| STORE_ERROR)?;
        if outcome.rows_affected() != 1 {
            return Err((StatusCode::CONFLICT, "stale_revision"));
        }
        Ok(proposal)
    }
    .await;
    match updated {
        Ok(proposal) => Json(proposal).into_response(),
        Err(problem) => respond(problem),
    }
}

async fn validate_baseline(state: &AppState, proposal: &Proposal) -> Result<(), Problem> {
    if Utc::now() >= proposal.expires_at {
        return Err((StatusCode::CONFLICT, "proposal_expired"));
    }
    let snapshot = latest(state).await?;
    if snapshot.id != proposal.snapshot_id {
        return Err(STALE);
    }
    let now = preview(
        &snapshot,
        &proposal.route_id,
        &proposal.replacement_route_id,
    )?;
    if now != proposal.preview {
        return Err(STALE);
    }
    if !now.conflicts_after.is_empty() {
        return Err((StatusCode::CONFLICT, "route_conflict"));
    }
    Ok(())
}
