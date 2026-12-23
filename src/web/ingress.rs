pub(crate) mod proposals;

use super::{error, AppState, Principal};
use anyhow::{anyhow, Result};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Extension, Json,
};
use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use tokio::io::AsyncReadExt;

const MAX_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Deserialize)]
struct Inventory {
    schema: String,
    snapshots: Vec<Snapshot>,
}

#[derive(Deserialize, Serialize)]
struct Snapshot {
    id: String,
    at: DateTime<FixedOffset>,
    rows: Vec<Route>,
}

#[derive(Deserialize, Serialize, PartialEq)]
struct Route {
    id: String,
    host: String,
    network: String,
    port: u16,
    dns: String,
    edge: String,
    sni: String,
    method: String,
    path: String,
    backend: String,
    owner: String,
    health: Health,
    source: String,
    confidence: Confidence,
    last_verified: Option<DateTime<FixedOffset>>,
    tls_expiry: Option<String>,
    #[serde(default)]
    observations: Vec<Observation>,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
enum Health {
    Healthy,
    Unhealthy,
    Unknown,
    NotConfigured,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
enum Confidence {
    Verified,
    Observed,
    Unknown,
}

#[derive(Deserialize, Serialize, PartialEq)]
struct Observation {
    source: Source,
    state: ObservationState,
    observed_at: DateTime<FixedOffset>,
    revision: Option<String>,
    reference: Option<String>,
}

#[derive(Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
enum Source {
    CloudflareDns,
    HeDdns,
    Haproxy,
    Nginx,
    Apache,
    Caddy,
    HttpTlsProbe,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
enum ObservationState {
    Verified,
    Observed,
    Unknown,
    NotConfigured,
}

#[derive(Serialize)]
struct Snapshots {
    configured: bool,
    snapshots: Vec<Snapshot>,
}

#[derive(Deserialize)]
pub(super) struct DiffQuery {
    before: String,
    after: String,
}

#[derive(Serialize)]
struct Change<'a> {
    id: &'a str,
    kind: &'static str,
    fields: Vec<&'static str>,
}

fn admin(principal: &Principal) -> Result<(), StatusCode> {
    match principal.0.as_ref() {
        Some(user) if user.role == "admin" => Ok(()),
        Some(_) => Err(StatusCode::FORBIDDEN),
        None => Err(StatusCode::UNAUTHORIZED),
    }
}

async fn load(path: &Path) -> Result<Vec<Snapshot>> {
    if !path.is_absolute() || !tokio::fs::metadata(path).await?.is_file() {
        return Err(anyhow!(
            "the configured snapshot source must be an absolute regular file"
        ));
    }
    let mut buffer = Vec::new();
    tokio::fs::File::open(path)
        .await?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut buffer)
        .await?;
    if buffer.len() as u64 > MAX_BYTES {
        return Err(anyhow!("the snapshot source exceeds the size limit"));
    }
    let mut inventory: Inventory = serde_json::from_slice(&buffer)?;
    if inventory.schema != "netward.ingress/v1" {
        return Err(anyhow!("unsupported ingress snapshot schema"));
    }
    let mut ids = BTreeSet::new();
    for snapshot in &inventory.snapshots {
        let mut route_ids = BTreeSet::new();
        if snapshot.id.is_empty()
            || !ids.insert(&snapshot.id)
            || snapshot.rows.iter().any(|row| {
                row.id.is_empty()
                    || row.host.is_empty()
                    || !matches!(row.port, 80 | 443)
                    || !route_ids.insert(&row.id)
            })
        {
            return Err(anyhow!("invalid ingress selectors or duplicate IDs"));
        }
    }
    inventory
        .snapshots
        .sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
    Ok(inventory.snapshots)
}

async fn load_for(state: &AppState) -> Result<Snapshots> {
    let Some(path) = state.config.ingress_snapshot_file.as_deref() else {
        return Ok(Snapshots {
            configured: false,
            snapshots: Vec::new(),
        });
    };
    Ok(Snapshots {
        configured: true,
        snapshots: load(path).await?,
    })
}

fn unavailable(_err: anyhow::Error) -> Response {
    tracing::warn!("could not load validated ingress receipts");
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        anyhow!("ingress receipts unavailable"),
    )
}

pub(super) async fn snapshots(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Response {
    if let Err(status) = admin(&principal) {
        return error(status, anyhow!("admin role required"));
    }
    match load_for(&state).await {
        Ok(payload) => Json(payload).into_response(),
        Err(err) => unavailable(err),
    }
}

pub(super) async fn diff(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<DiffQuery>,
) -> Response {
    if let Err(status) = admin(&principal) {
        return error(status, anyhow!("admin role required"));
    }
    let data = match load_for(&state).await {
        Ok(payload) => payload,
        Err(err) => return unavailable(err),
    };
    let before = data.snapshots.iter().find(|item| item.id == query.before);
    let after = data.snapshots.iter().find(|item| item.id == query.after);
    let (Some(before), Some(after)) = (before, after) else {
        return error(StatusCode::NOT_FOUND, anyhow!("ingress snapshot not found"));
    };
    Json(serde_json::json!({
        "before": before.id,
        "after": after.id,
        "changes": changes(before, after),
    }))
    .into_response()
}

fn observation_versions(route: &Route) -> BTreeMap<&Source, (&ObservationState, Option<&str>)> {
    route
        .observations
        .iter()
        .map(|item| (&item.source, (&item.state, item.revision.as_deref())))
        .collect()
}

fn changes<'a>(before: &'a Snapshot, after: &'a Snapshot) -> Vec<Change<'a>> {
    let index = |rows: &'a [Route]| -> BTreeMap<&'a str, &'a Route> {
        rows.iter().map(|row| (row.id.as_str(), row)).collect()
    };
    let left = index(&before.rows);
    let right = index(&after.rows);
    left.keys()
        .chain(right.keys())
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|id| match (left.get(id), right.get(id)) {
            (None, Some(_)) => Some(Change {
                id,
                kind: "added",
                fields: vec![],
            }),
            (Some(_), None) => Some(Change {
                id,
                kind: "removed",
                fields: vec![],
            }),
            (Some(a), Some(b)) => {
                let fields = [
                    ("host", a.host != b.host),
                    ("network", a.network != b.network),
                    ("port", a.port != b.port),
                    ("dns", a.dns != b.dns),
                    ("edge", a.edge != b.edge),
                    ("sni", a.sni != b.sni),
                    ("method", a.method != b.method),
                    ("path", a.path != b.path),
                    ("backend", a.backend != b.backend),
                    ("owner", a.owner != b.owner),
                    ("health", a.health != b.health),
                    ("source", a.source != b.source),
                    ("confidence", a.confidence != b.confidence),
                    ("tls_expiry", a.tls_expiry != b.tls_expiry),
                    (
                        "observations",
                        observation_versions(a) != observation_versions(b),
                    ),
                ]
                .into_iter()
                .filter_map(|(field, changed)| changed.then_some(field))
                .collect::<Vec<_>>();
                (!fields.is_empty()).then_some(Change {
                    id,
                    kind: "changed",
                    fields,
                })
            }
            (None, None) => None,
        })
        .collect()
}
