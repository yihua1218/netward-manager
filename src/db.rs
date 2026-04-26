use crate::models::{AppSetting, BackupRun, User};
use anyhow::Result;
use sqlx::{
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
    SqlitePool,
};
use std::path::Path;
use std::str::FromStr;

pub async fn connect(database_url: &str) -> Result<SqlitePool> {
    let file_path = database_url
        .trim_start_matches("sqlite:")
        .trim_start_matches("//");
    if file_path != ":memory:" {
        if let Some(parent) = Path::new(file_path).parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent).await?;
            }
        }
    }

    let options = SqliteConnectOptions::from_str(database_url)?.create_if_missing(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await?;

    migrate(&pool).await?;
    Ok(pool)
}

pub async fn migrate(pool: &SqlitePool) -> Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS users (
            id TEXT PRIMARY KEY NOT NULL,
            email TEXT UNIQUE NOT NULL,
            magic_token TEXT,
            role TEXT NOT NULL DEFAULT 'user',
            display_name TEXT,
            preferred_language TEXT NOT NULL DEFAULT 'zh-TW',
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS app_settings (
            key TEXT PRIMARY KEY NOT NULL,
            value TEXT NOT NULL,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS inventory_documents (
            id TEXT PRIMARY KEY NOT NULL,
            source_path TEXT NOT NULL,
            content TEXT NOT NULL,
            content_json TEXT NOT NULL,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS backup_runs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            status TEXT NOT NULL,
            message TEXT,
            started_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            finished_at TEXT
        );",
    )
    .execute(pool)
    .await?;

    seed_setting(pool, "backup.enabled", "false").await?;
    seed_setting(pool, "backup.interval_seconds", "3600").await?;
    seed_setting(pool, "auth.guest_access", "summary_only").await?;
    Ok(())
}

async fn seed_setting(pool: &SqlitePool, key: &str, value: &str) -> Result<()> {
    sqlx::query("INSERT OR IGNORE INTO app_settings (key, value) VALUES (?, ?)")
        .bind(key)
        .bind(value)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn get_user(pool: &SqlitePool, email: &str) -> Result<Option<User>> {
    Ok(
        sqlx::query_as::<_, User>("SELECT * FROM users WHERE email = ?")
            .bind(email)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn upsert_magic_token(
    pool: &SqlitePool,
    email: &str,
    role: &str,
    token: &str,
) -> Result<()> {
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO users (id, email, magic_token, role) VALUES (?, ?, ?, ?)
         ON CONFLICT(email) DO UPDATE SET magic_token = excluded.magic_token, role = excluded.role, updated_at = CURRENT_TIMESTAMP",
    )
    .bind(id)
    .bind(email)
    .bind(token)
    .bind(role)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn clear_magic_token(pool: &SqlitePool, user_id: &str) -> Result<()> {
    sqlx::query("UPDATE users SET magic_token = NULL, updated_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn settings(pool: &SqlitePool) -> Result<Vec<AppSetting>> {
    Ok(sqlx::query_as::<_, AppSetting>(
        "SELECT key, value, updated_at FROM app_settings ORDER BY key",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn backup_runs(pool: &SqlitePool) -> Result<Vec<BackupRun>> {
    Ok(sqlx::query_as::<_, BackupRun>(
        "SELECT id, status, message, started_at, finished_at FROM backup_runs ORDER BY id DESC LIMIT 10",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn store_inventory_snapshot(
    pool: &SqlitePool,
    source_path: &str,
    content: &str,
    content_json: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO inventory_documents (id, source_path, content, content_json)
         VALUES ('default', ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET source_path = excluded.source_path, content = excluded.content, content_json = excluded.content_json, updated_at = CURRENT_TIMESTAMP",
    )
    .bind(source_path)
    .bind(content)
    .bind(content_json)
    .execute(pool)
    .await?;
    Ok(())
}
