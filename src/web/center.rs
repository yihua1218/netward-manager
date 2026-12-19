use super::*;
use crate::managed::{render, Entry};
use serde_json::json;

#[derive(Deserialize)]
pub(super) struct Lookup {
    revision: Option<i64>,
    published: Option<bool>,
}

pub(super) async fn read(
    State(state): State<AppState>,
    Extension(Principal(user)): Extension<Principal>,
    Query(q): Query<Lookup>,
) -> impl IntoResponse {
    let Some(user) = user else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    match snapshot(&state.pool, &user.email, q).await {
        Ok(mut data) => {
            data["review_only"] = json!(state.config.review_only);
            Json(data).into_response()
        }
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn snapshot(pool: &SqlitePool, owner: &str, q: Lookup) -> Result<serde_json::Value> {
    let mut tx = pool.begin().await?;
    let history=sqlx::query("SELECT revision,published,created FROM ssh_revisions WHERE owner=? ORDER BY revision DESC")
        .bind(owner).fetch_all(&mut *tx).await?.iter().map(|r|json!({"revision":r.get::<i64,_>(0),"published":r.get::<bool,_>(1),"created":r.get::<String,_>(2)})).collect::<Vec<_>>();
    let revision = |published: bool| {
        history
            .iter()
            .find(|r| !published || r["published"] == true)
            .and_then(|r| r["revision"].as_i64())
            .unwrap_or(0)
    };
    let live = revision(true);
    let id = q
        .revision
        .unwrap_or_else(|| revision(q.published.unwrap_or(false)));
    let entries = load(&mut tx, owner, id).await?;
    let baseline = load(&mut tx, owner, live).await?;
    let clients=sqlx::query("SELECT client,revision,updated FROM ssh_receipts WHERE owner=? ORDER BY client")
        .bind(owner).fetch_all(&mut *tx).await?.iter().map(|r|json!({"client":r.get::<String,_>(0),"revision":r.get::<i64,_>(1),"updated":r.get::<String,_>(2)})).collect::<Vec<_>>();
    tx.commit().await?;
    let mut inventory = vec![];
    if !q.published.unwrap_or(false) && q.revision.is_none() {
        for row in load_host_rows(pool, owner, None).await? {
            let alias: String = row.get("alias");
            let item = Entry {
                host: row
                    .get::<Option<String>, _>("host_name")
                    .unwrap_or_else(|| alias.clone()),
                alias,
                user: row.get("ssh_user"),
                port: row
                    .get::<Option<i64>, _>("ssh_port")
                    .map(u16::try_from)
                    .transpose()?,
                identity: row.get("identity_file"),
                jump: row.get("proxy_jump"),
                source: row.get("source_label"),
                line: 0,
                archived: false,
                fallback: None,
            };
            if item.valid() {
                inventory.push(json!({"entry":item,"success":row.get::<Option<String>,_>("last_success_at"),"failure":row.get::<Option<String>,_>("last_failure_at")}));
            }
        }
    }
    Ok(
        json!({"revision":id,"head":revision(false),"live":live,"entries":entries,"history":history,"clients":clients,"inventory":inventory,"config":render(&baseline)?}),
    )
}

async fn load(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    owner: &str,
    id: i64,
) -> Result<Vec<Entry>> {
    if id == 0 {
        return Ok(vec![]);
    }
    let raw: String =
        sqlx::query_scalar("SELECT entries FROM ssh_revisions WHERE owner=? AND revision=?")
            .bind(owner)
            .bind(id)
            .fetch_one(&mut **tx)
            .await?;
    Ok(serde_json::from_str(&raw)?)
}

#[derive(Deserialize)]
pub(super) struct Change {
    base: i64,
    entries: Vec<Entry>,
    action: String,
}

pub(super) async fn save(
    State(state): State<AppState>,
    Extension(Principal(user)): Extension<Principal>,
    Json(change): Json<Change>,
) -> impl IntoResponse {
    let Some(user) = user else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if state.config.review_only && change.action == "publish" {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !matches!(change.action.as_str(), "preview" | "draft" | "publish")
        || change.entries.len() > 2000
        || change.entries.iter().any(|e| !e.valid())
    {
        return error(
            StatusCode::BAD_REQUEST,
            anyhow!("請檢查主機欄位、來源名稱及備援 IP"),
        );
    }
    let cfg = render(&change.entries);
    if change.action != "draft" {
        let desired = match cfg {
            Ok(c) => c,
            Err(e) => return error(StatusCode::CONFLICT, e),
        };
        if change.action == "preview" {
            let live = match snapshot(
                &state.pool,
                &user.email,
                Lookup {
                    published: Some(true),
                    revision: None,
                },
            )
            .await
            {
                Ok(s) => s,
                Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e),
            };
            if live["head"] != change.base {
                return StatusCode::CONFLICT.into_response();
            }
            let diff =
                similar::TextDiff::from_lines(live["config"].as_str().unwrap_or(""), &desired)
                    .unified_diff()
                    .context_radius(3)
                    .header("published", "proposed")
                    .to_string();
            return Json(json!({"diff":diff,"config":desired})).into_response();
        }
    }
    let raw = serde_json::to_string(&change.entries).unwrap();
    if raw.len() > 1_500_000 {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    }
    // One statement makes comparison and insert atomic, including first publication.
    match sqlx::query("INSERT INTO ssh_revisions(owner,revision,published,entries) SELECT ?,?, ?,? WHERE (SELECT coalesce(max(revision),0) FROM ssh_revisions WHERE owner=?)=?")
        .bind(&user.email).bind(change.base.saturating_add(1)).bind(change.action=="publish").bind(raw).bind(&user.email).bind(change.base).execute(&state.pool).await{
        Ok(r) if r.rows_affected()==1=>Json(json!({"revision":change.base+1})).into_response(),
        Ok(_)=>error(StatusCode::CONFLICT,anyhow!("版本已更新，請重新載入並比較")),
        Err(e)=>error(StatusCode::INTERNAL_SERVER_ERROR,e.into())
    }
}

#[derive(Deserialize)]
pub(super) struct Receipt {
    client: String,
    revision: i64,
}
pub(super) async fn receipt(
    State(state): State<AppState>,
    Extension(Principal(user)): Extension<Principal>,
    Json(r): Json<Receipt>,
) -> impl IntoResponse {
    let Some(user) = user else {
        return StatusCode::UNAUTHORIZED;
    };
    if !crate::probe::safe_atom(&r.client) {
        return StatusCode::BAD_REQUEST;
    }
    match sqlx::query("INSERT INTO ssh_receipts(owner,client,revision) SELECT owner,?,revision FROM ssh_revisions WHERE owner=? AND revision=? AND published=1 ON CONFLICT(owner,client) DO UPDATE SET revision=excluded.revision,updated=CURRENT_TIMESTAMP")
        .bind(r.client).bind(user.email).bind(r.revision).execute(&state.pool).await{
        Ok(result) if result.rows_affected()==1=>StatusCode::NO_CONTENT,
        Ok(_)=>StatusCode::BAD_REQUEST,
        Err(_)=>StatusCode::INTERNAL_SERVER_ERROR
    }
}
