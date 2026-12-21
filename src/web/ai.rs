// The provider credential never enters the catalog, backup, device or browser.
use super::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[derive(Default, Clone)]
pub(super) struct Service {
    pub(super) path: Option<PathBuf>,
    pub(super) next: Arc<std::sync::Mutex<Option<Instant>>>,
    #[cfg(test)]
    pub(super) mock: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Provider {
    owner: String,
    key: String,
    model: String,
    endpoint: String,
}

impl Service {
    pub(super) fn load(config: &Config) -> Self {
        let path = if config.sso && !config.review_only {
            std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config/netward/openai.json"))
        } else {
            None
        };
        Self {
            path,
            ..Default::default()
        }
    }
    async fn provider(&self, owner: &str) -> Result<Provider, StatusCode> {
        self.read(owner)
            .await
            .ok_or(StatusCode::SERVICE_UNAVAILABLE)
    }
    async fn read(&self, owner: &str) -> Option<Provider> {
        let path = self.path.as_ref()?;
        let meta = tokio::fs::symlink_metadata(path).await.ok()?;
        if !meta.is_file() || meta.len() > 8192 {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let parent = tokio::fs::symlink_metadata(path.parent()?).await.ok()?;
            if !parent.is_dir()
                || parent.mode() & 0o077 != 0
                || meta.mode() & 0o077 != 0
                || meta.uid() != parent.uid()
            {
                return None;
            }
        }
        let p: Provider = serde_json::from_slice(&tokio::fs::read(path).await.ok()?).ok()?;
        let url = url::Url::parse(&p.endpoint).ok()?;
        if p.owner != owner
            || owner.is_empty()
            || p.key.is_empty()
            || !p.key.bytes().all(|b| b.is_ascii_graphic())
            || !crate::probe::safe_atom(&p.model)
            || url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.path().ends_with("/chat/completions")
        {
            return None;
        }
        Some(p)
    }
    fn reserve(&self) -> Result<(), StatusCode> {
        let mut next = self
            .next
            .lock()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let now = Instant::now();
        if next.is_some_and(|t| t > now) {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        *next = Some(now + Duration::from_secs(10));
        Ok(())
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
fn db_error(_: sqlx::Error) -> StatusCode {
    StatusCode::INTERNAL_SERVER_ERROR
}
fn owner(p: Principal) -> Result<String, StatusCode> {
    p.0.map(|u| u.email).ok_or(StatusCode::UNAUTHORIZED)
}
type Reply = Result<Json<Value>, StatusCode>;

pub(super) async fn status(State(s): State<AppState>, Extension(p): Extension<Principal>) -> Reply {
    let email = owner(p)?;
    let clients=sqlx::query("SELECT id,expires,token_hash IS NOT NULL FROM ai_clients WHERE owner=? AND expires>? ORDER BY expires")
        .bind(&email).bind(now()).fetch_all(&s.pool).await.map_err(db_error)?
        .iter().map(|r|json!({"id":r.get::<String,_>(0),"expires":r.get::<i64,_>(1),"paired":r.get::<bool,_>(2)})).collect::<Vec<_>>();
    Ok(Json(
        json!({"model":s.ai.read(&email).await.map(|p|p.model),"clients":clients}),
    ))
}
pub(super) async fn issue(
    State(s): State<AppState>,
    Extension(p): Extension<Principal>,
    Json(_): Json<serde_json::Map<String, Value>>,
) -> Reply {
    let email = owner(p)?;
    s.ai.provider(&email).await?;
    let code = devices::secret();
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query("DELETE FROM ai_clients WHERE expires<=?")
        .bind(now())
        .execute(&s.pool)
        .await
        .map_err(db_error)?;
    let n=sqlx::query("INSERT INTO ai_clients(id,owner,code_hash,expires) SELECT ?,?,?,? WHERE (SELECT count(*) FROM ai_clients WHERE owner=?)<20")
        .bind(&id).bind(&email).bind(content_version(&code)).bind(now()+600).bind(&email).execute(&s.pool).await.map_err(db_error)?;
    if n.rows_affected() == 0 {
        return Err(StatusCode::CONFLICT);
    }
    Ok(Json(json!({"code":code,"id":id})))
}
pub(super) async fn revoke(
    State(s): State<AppState>,
    Extension(p): Extension<Principal>,
    AxumPath(id): AxumPath<String>,
) -> Result<StatusCode, StatusCode> {
    sqlx::query("DELETE FROM ai_clients WHERE id=? AND owner=?")
        .bind(id)
        .bind(owner(p)?)
        .execute(&s.pool)
        .await
        .map_err(db_error)?;
    Ok(StatusCode::NO_CONTENT)
}
pub(super) async fn pair(State(s): State<AppState>, h: HeaderMap) -> Reply {
    let hash = devices::bearer(&h).ok_or(StatusCode::UNAUTHORIZED)?;
    let token = devices::secret();
    let id=sqlx::query_scalar::<_,String>("UPDATE ai_clients SET code_hash=NULL,token_hash=?,expires=? WHERE code_hash=? AND expires>? RETURNING id")
        .bind(content_version(&token)).bind(now()+90*86400).bind(hash).bind(now()).fetch_optional(&s.pool).await.map_err(db_error)?.ok_or(StatusCode::UNAUTHORIZED)?;
    Ok(Json(json!({"token":token,"id":id})))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Group {
    group: u16,
    choices: Vec<Choice>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    id: u16,
    source: Option<u16>,
    host: Option<u16>,
    port: Option<u16>,
    account: Option<u16>,
    identity: Option<u16>,
    jump: Option<u16>,
    alternate: Option<u16>,
    copies: u16,
}

pub(super) async fn web(
    State(s): State<AppState>,
    Extension(p): Extension<Principal>,
    Json(groups): Json<Vec<Group>>,
) -> Reply {
    merge(s.ai, owner(p)?, groups).await
}
pub(super) async fn desktop(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(groups): Json<Vec<Group>>,
) -> Reply {
    let hash = devices::bearer(&h).ok_or(StatusCode::UNAUTHORIZED)?;
    let email = sqlx::query_scalar::<_, String>(
        "SELECT owner FROM ai_clients WHERE token_hash=? AND expires>?",
    )
    .bind(hash)
    .bind(now())
    .fetch_optional(&s.pool)
    .await
    .map_err(db_error)?
    .ok_or(StatusCode::UNAUTHORIZED)?;
    merge(s.ai, email, groups).await
}

async fn merge(ai: Service, email: String, groups: Vec<Group>) -> Reply {
    if groups.is_empty()
        || groups.len() > 64
        || groups.iter().map(|g| g.choices.len()).sum::<usize>() > 256
        || groups.iter().any(|g| {
            g.choices.len() < 2
                || g.choices[0].id != g.group
                || g.choices.iter().any(|c| c.copies == 0)
        })
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let p = ai.provider(&email).await?;
    ai.reserve()?;
    let body = json!({"model":p.model,"store":false,"max_completion_tokens":1024,
        "response_format":{"type":"json_object"},"messages":[
            {"role":"system","content":r#"Select one primary SSH profile per group in order. Return JSON {"picks":[integer IDs]} using only IDs of the respective choices. Labels are opaque equality markers, null means unspecified. Prefer the first for OpenSSH precedence, favor repeated fully specified profiles if the first lacks account or port. Alternatives will be retained."#},
            {"role":"user","content":serde_json::to_string(&groups).map_err(|_|StatusCode::BAD_REQUEST)?}
    ]});
    #[cfg(test)]
    let endpoint = ai.mock.ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    #[cfg(not(test))]
    let endpoint = p.endpoint;
    let data = send(endpoint, p.key, body)
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    let picks = data
        .get("picks")
        .and_then(Value::as_array)
        .ok_or(StatusCode::BAD_GATEWAY)?;
    if picks.len() != groups.len()
        || !groups
            .iter()
            .zip(picks)
            .all(|(g, v)| g.choices.iter().any(|c| v.as_u64() == Some(c.id.into())))
    {
        return Err(StatusCode::BAD_GATEWAY);
    }
    Ok(Json(json!({"picks":picks})))
}
async fn send(endpoint: String, key: String, body: Value) -> Result<Value> {
    let mut r = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(40))
        .build()?
        .post(endpoint)
        .bearer_auth(key)
        .json(&body)
        .send()
        .await?;
    anyhow::ensure!(r.status().is_success(), "provider unavailable");
    let mut buf = Vec::new();
    while let Some(chunk) = r.chunk().await? {
        anyhow::ensure!(buf.len() + chunk.len() <= 65536, "response too large");
        buf.extend_from_slice(&chunk);
    }
    let v: Value = serde_json::from_slice(&buf)?;
    Ok(serde_json::from_str(
        v["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| anyhow!("invalid response"))?,
    )?)
}
