use super::*;
use serde_json::json;

pub(super) fn secret() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

#[derive(Deserialize)]
pub(super) struct Name {
    name: String,
}

pub(super) async fn issue(
    State(s): State<AppState>,
    Extension(Principal(u)): Extension<Principal>,
    Json(n): Json<Name>,
) -> impl IntoResponse {
    let Some(u) = u else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if !crate::probe::safe_atom(&n.name) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let code = secret();
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().timestamp();
    let q=sqlx::query("INSERT INTO sync_devices(id,owner,name,code_hash,expires) VALUES(?,?,?,?,?)
        ON CONFLICT(owner,name) DO UPDATE SET id=excluded.id,code_hash=excluded.code_hash,
        token_hash=NULL,expires=excluded.expires,status='pending',seen=NULL,revision=0 WHERE expires<=?")
        .bind(&id).bind(u.email).bind(n.name).bind(content_version(&code)).bind(now+600).bind(now).execute(&s.pool).await;
    match q {
        Ok(r) if r.rows_affected() == 1 => Json(json!({"id":id,"code":code})).into_response(),
        Ok(_) => StatusCode::CONFLICT.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

pub(super) async fn list(
    State(s): State<AppState>,
    Extension(Principal(u)): Extension<Principal>,
) -> impl IntoResponse {
    let Some(u) = u else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    match sqlx::query("SELECT id,name,revision,status,seen,expires FROM sync_devices WHERE owner=? ORDER BY name").bind(u.email).fetch_all(&s.pool).await{
        Ok(rows)=>Json(rows.iter().map(|r|json!({"id":r.get::<String,_>(0),"name":r.get::<String,_>(1),"revision":r.get::<i64,_>(2),"status":r.get::<String,_>(3),"seen":r.get::<Option<String>,_>(4),"expires":r.get::<i64,_>(5)})).collect::<Vec<_>>()).into_response(),
        Err(_)=>StatusCode::INTERNAL_SERVER_ERROR.into_response()
    }
}

pub(super) async fn revoke(
    State(s): State<AppState>,
    Extension(Principal(u)): Extension<Principal>,
    AxumPath(id): AxumPath<String>,
) -> StatusCode {
    let Some(u) = u else {
        return StatusCode::UNAUTHORIZED;
    };
    match sqlx::query("DELETE FROM sync_devices WHERE owner=? AND id=?")
        .bind(u.email)
        .bind(id)
        .execute(&s.pool)
        .await
    {
        Ok(_) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

pub(super) fn bearer(h: &HeaderMap) -> Option<String> {
    h.get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .filter(|v| v.len() == 64 && v.bytes().all(|c| c.is_ascii_hexdigit()))
        .map(content_version)
}

pub(super) async fn pair(State(s): State<AppState>, h: HeaderMap) -> impl IntoResponse {
    let Some(hash) = bearer(&h) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let token = secret();
    let now = chrono::Utc::now().timestamp();
    let result=sqlx::query_scalar::<_,String>("UPDATE sync_devices SET code_hash=NULL,token_hash=?,expires=?,status='paired' WHERE code_hash=? AND expires>? RETURNING name")
        .bind(content_version(&token)).bind(now+90*86400).bind(hash).bind(now).fetch_optional(&s.pool).await;
    match result {
        Ok(Some(name)) => Json(json!({"token":token,"name":name})).into_response(),
        Ok(None) => StatusCode::UNAUTHORIZED.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
pub(super) struct Report {
    revision: i64,
    status: String,
}

pub(super) async fn poll(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(report): Json<Report>,
) -> impl IntoResponse {
    let Some(hash) = bearer(&h) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if !matches!(
        report.status.as_str(),
        "ok" | "local_change" | "routing_disabled" | "write_failed" | "invalid"
    ) || report.revision < 0
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    match release(&s.pool, hash, report).await {
        Ok(Some(r)) => Json(r).into_response(),
        Ok(None) => StatusCode::UNAUTHORIZED.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn release(pool: &SqlitePool, hash: String, r: Report) -> Result<Option<serde_json::Value>> {
    let mut tx = pool.begin().await?;
    let owner=sqlx::query_scalar::<_,String>("UPDATE sync_devices SET seen=CURRENT_TIMESTAMP,status=?,revision=? WHERE token_hash=? AND expires>? RETURNING owner")
        .bind(r.status).bind(r.revision).bind(hash).bind(chrono::Utc::now().timestamp()).fetch_optional(&mut *tx).await?;
    let Some(owner) = owner else { return Ok(None) };
    let latest=sqlx::query("SELECT revision,entries FROM ssh_revisions WHERE owner=? AND published=1 ORDER BY revision DESC LIMIT 1").bind(owner).fetch_optional(&mut *tx).await?;
    let mut revision = 0;
    let mut entries = vec![];
    if let Some(row) = latest {
        revision = row.get(0);
        if revision > r.revision {
            entries = serde_json::from_str::<Vec<crate::managed::Entry>>(row.get(1))?;
            entries.retain(|e| !e.archived);
            for e in &mut entries {
                e.source = "published".into();
                e.line = 0;
            }
        }
    }
    tx.commit().await?;
    Ok(Some(json!({"revision":revision,"entries":entries})))
}
