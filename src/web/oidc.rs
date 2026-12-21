use super::*;
use axum::response::Redirect;
use openidconnect::{
    core::{CoreAuthenticationFlow, CoreClient, CoreProviderMetadata, CoreUserInfoClaims},
    AuthorizationCode, ClientId, CsrfToken, IssuerUrl, Nonce, OAuth2TokenResponse,
    PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, TokenResponse,
};

const ISSUER: &str = "https://auth.yihua.app";
const ORIGIN: &str = "https://netward.yihua.app";
const CLIENT: &str = "netward";
const BINDING: &str = "__Host-netward-login";

pub(super) async fn options(State(s): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({"sso":s.config.sso}))
}

#[derive(Deserialize)]
pub(super) struct Reply {
    code: String,
    state: String,
}
pub(super) async fn start(State(s): State<AppState>) -> impl IntoResponse {
    handle(s, None, None).await
}
pub(super) async fn callback(
    State(s): State<AppState>,
    h: HeaderMap,
    Query(q): Query<Reply>,
) -> impl IntoResponse {
    let cookie = h
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.split(';')
                .filter_map(|v| v.trim().split_once('='))
                .find(|(k, _)| *k == BINDING)
        })
        .map(|(_, v)| v.to_owned());
    handle(s, Some(q), cookie).await
}
async fn handle(s: AppState, q: Option<Reply>, cookie: Option<String>) -> axum::response::Response {
    if !s.config.sso || s.config.public_url != ORIGIN || s.config.review_only {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mut response = match flow(s, q, cookie).await {
        Ok(r) => r,
        Err(_) => (
            StatusCode::UNAUTHORIZED,
            "登入未完成或逾時，請回 Netward 重新登入。",
        )
            .into_response(),
    };
    response.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}

async fn flow(
    s: AppState,
    q: Option<Reply>,
    cookie: Option<String>,
) -> Result<axum::response::Response> {
    let now = chrono::Utc::now().timestamp();
    let proof = if let Some(ref reply) = q {
        let cookie = cookie.ok_or_else(|| anyhow!("no browser binding"))?;
        Some(
            sqlx::query(
                "DELETE FROM sso_pending WHERE binding=? AND expires>? RETURNING nonce,verifier",
            )
            .bind(content_version(&format!("{}:{cookie}", reply.state)))
            .bind(now)
            .fetch_one(&s.pool)
            .await?,
        )
    } else {
        None
    };
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(12))
        .build()?;
    let metadata =
        CoreProviderMetadata::discover_async(IssuerUrl::new(ISSUER.into())?, &http).await?;
    let client = CoreClient::from_provider_metadata(metadata, ClientId::new(CLIENT.into()), None)
        .set_redirect_uri(RedirectUrl::new(format!("{ORIGIN}/api/auth/callback"))?);
    if let (Some(reply), Some(proof)) = (q, proof) {
        let response = client
            .exchange_code(AuthorizationCode::new(reply.code))?
            .set_pkce_verifier(PkceCodeVerifier::new(proof.get(1)))
            .request_async(&http)
            .await?;
        let id = response
            .id_token()
            .ok_or_else(|| anyhow!("ID token required"))?;
        let verifier = client.id_token_verifier();
        let claims = id.claims(&verifier, &Nonce::new(proof.get(0)))?;
        let info: CoreUserInfoClaims = client
            .user_info(
                response.access_token().clone(),
                Some(claims.subject().clone()),
            )?
            .request_async(&http)
            .await?;
        anyhow::ensure!(
            info.email_verified() == Some(true),
            "verified email required"
        );
        let email = normalize_email(
            info.email()
                .ok_or_else(|| anyhow!("email required"))?
                .as_str()
                .to_owned(),
        );
        let session = uuid::Uuid::new_v4().to_string();
        login(&s.pool, claims.subject().as_str(), &email, &session).await?;
        return Ok((
            [
                (
                    header::SET_COOKIE,
                    session_cookie(&s.config, &session, SESSION_AGE),
                ),
                (
                    header::SET_COOKIE,
                    format!("{BINDING}=; Secure; HttpOnly; SameSite=Lax; Path=/; Max-Age=0"),
                ),
            ],
            Redirect::to("/center"),
        )
            .into_response());
    }
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, state, nonce) = client
        .authorize_url(
            CoreAuthenticationFlow::AuthorizationCode,
            CsrfToken::new_random,
            Nonce::new_random,
        )
        .add_scope(Scope::new("email".into()))
        .set_pkce_challenge(challenge)
        .url();
    let browser = uuid::Uuid::new_v4().to_string();
    sqlx::query("DELETE FROM sso_pending WHERE expires<=?")
        .bind(now)
        .execute(&s.pool)
        .await?;
    let result = sqlx::query(
        "INSERT INTO sso_pending SELECT ?,?,?,? WHERE (SELECT count(*) FROM sso_pending)<512",
    )
    .bind(content_version(&format!("{}:{browser}", state.secret())))
    .bind(nonce.secret())
    .bind(verifier.secret())
    .bind(now + 600)
    .execute(&s.pool)
    .await?;
    anyhow::ensure!(result.rows_affected() == 1, "busy");
    Ok((
        [(
            header::SET_COOKIE,
            format!("{BINDING}={browser}; Secure; HttpOnly; SameSite=Lax; Path=/; Max-Age=600"),
        )],
        Redirect::to(url.as_str()),
    )
        .into_response())
}

async fn login(pool: &SqlitePool, subject: &str, email: &str, token: &str) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT OR IGNORE INTO sso_identities(subject,email) SELECT ?,? WHERE NOT EXISTS (SELECT 1 FROM users WHERE email=?)").bind(subject).bind(email).bind(email).execute(&mut *tx).await?;
    sqlx::query("SELECT 1 FROM sso_identities WHERE subject=? AND email=?")
        .bind(subject)
        .bind(email)
        .fetch_one(&mut *tx)
        .await?;
    let uid:String=sqlx::query_scalar("INSERT INTO users(id,email) VALUES(?,?) ON CONFLICT(email) DO UPDATE SET updated_at=CURRENT_TIMESTAMP RETURNING id").bind(uuid::Uuid::new_v4().to_string()).bind(email).fetch_one(&mut *tx).await?;
    let now = chrono::Utc::now().timestamp();
    sqlx::query("DELETE FROM sessions WHERE expires_at<=?")
        .bind(now)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO sessions VALUES(?,?,?)")
        .bind(content_version(token))
        .bind(uid)
        .bind(now + SESSION_AGE as i64)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn subject_pinned_to_one_verified_identity() {
        let pool = crate::db::connect("sqlite::memory:").await.unwrap();
        let email = "one@example.invalid";
        login(&pool, "first", email, "session-a").await.unwrap();
        login(&pool, "first", email, "session-b").await.unwrap();
        assert_eq!(
            db::session_user(&pool, "session-b")
                .await
                .unwrap()
                .unwrap()
                .email,
            email
        );
        assert!(login(&pool, "second", email, "session-c").await.is_err());
        assert!(login(&pool, "first", "two@example.invalid", "session-d")
            .await
            .is_err());
        assert!(db::session_user(&pool, "session-c")
            .await
            .unwrap()
            .is_none());
    }
}
