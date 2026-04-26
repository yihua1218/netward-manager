use anyhow::Result;
use sqlx::{PgPool, Row, SqlitePool};
use std::time::Duration;

use crate::config::Config;

pub async fn run_once(sqlite: &SqlitePool, postgres_url: &str) -> Result<()> {
    let pg = PgPool::connect(postgres_url).await?;
    migrate_postgres(&pg).await?;

    let run_id = insert_backup_run(sqlite, "running", None).await?;
    let result = copy_tables(sqlite, &pg).await;
    match result {
        Ok(count) => {
            finish_backup_run(
                sqlite,
                run_id,
                "success",
                Some(&format!("copied {count} rows")),
            )
            .await?;
            Ok(())
        }
        Err(err) => {
            finish_backup_run(sqlite, run_id, "error", Some(&err.to_string())).await?;
            Err(err)
        }
    }
}

pub fn spawn_periodic_backup(sqlite: SqlitePool, config: Config) {
    let Some(postgres_url) = config.postgres_backup_url.clone() else {
        return;
    };
    let interval_seconds = config.postgres_backup_interval_seconds.max(60);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(interval_seconds));
        loop {
            interval.tick().await;
            if let Err(err) = run_once(&sqlite, &postgres_url).await {
                tracing::error!("PostgreSQL backup failed: {err:#}");
            }
        }
    });
}

async fn migrate_postgres(pg: &PgPool) -> Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS netward_users (
            id TEXT PRIMARY KEY,
            email TEXT UNIQUE NOT NULL,
            role TEXT NOT NULL,
            display_name TEXT,
            preferred_language TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );",
    )
    .execute(pg)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS netward_app_settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );",
    )
    .execute(pg)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS netward_inventory_documents (
            id TEXT PRIMARY KEY,
            source_path TEXT NOT NULL,
            content TEXT NOT NULL,
            content_json TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );",
    )
    .execute(pg)
    .await?;

    Ok(())
}

async fn copy_tables(sqlite: &SqlitePool, pg: &PgPool) -> Result<usize> {
    let mut copied = 0;

    for row in sqlx::query(
        "SELECT id, email, role, display_name, preferred_language, created_at, updated_at FROM users",
    )
    .fetch_all(sqlite)
    .await?
    {
        sqlx::query(
            "INSERT INTO netward_users (id, email, role, display_name, preferred_language, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT(id) DO UPDATE SET email = excluded.email, role = excluded.role, display_name = excluded.display_name,
             preferred_language = excluded.preferred_language, created_at = excluded.created_at, updated_at = excluded.updated_at",
        )
        .bind(row.get::<String, _>("id"))
        .bind(row.get::<String, _>("email"))
        .bind(row.get::<String, _>("role"))
        .bind(row.get::<Option<String>, _>("display_name"))
        .bind(row.get::<String, _>("preferred_language"))
        .bind(row.get::<String, _>("created_at"))
        .bind(row.get::<String, _>("updated_at"))
        .execute(pg)
        .await?;
        copied += 1;
    }

    for row in sqlx::query("SELECT key, value, updated_at FROM app_settings")
        .fetch_all(sqlite)
        .await?
    {
        sqlx::query(
            "INSERT INTO netward_app_settings (key, value, updated_at) VALUES ($1, $2, $3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        )
        .bind(row.get::<String, _>("key"))
        .bind(row.get::<String, _>("value"))
        .bind(row.get::<String, _>("updated_at"))
        .execute(pg)
        .await?;
        copied += 1;
    }

    for row in sqlx::query(
        "SELECT id, source_path, content, content_json, updated_at FROM inventory_documents",
    )
    .fetch_all(sqlite)
    .await?
    {
        sqlx::query(
            "INSERT INTO netward_inventory_documents (id, source_path, content, content_json, updated_at)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT(id) DO UPDATE SET source_path = excluded.source_path, content = excluded.content,
             content_json = excluded.content_json, updated_at = excluded.updated_at",
        )
        .bind(row.get::<String, _>("id"))
        .bind(row.get::<String, _>("source_path"))
        .bind(row.get::<String, _>("content"))
        .bind(row.get::<String, _>("content_json"))
        .bind(row.get::<String, _>("updated_at"))
        .execute(pg)
        .await?;
        copied += 1;
    }

    Ok(copied)
}

async fn insert_backup_run(
    sqlite: &SqlitePool,
    status: &str,
    message: Option<&str>,
) -> Result<i64> {
    let result = sqlx::query("INSERT INTO backup_runs (status, message) VALUES (?, ?)")
        .bind(status)
        .bind(message)
        .execute(sqlite)
        .await?;
    Ok(result.last_insert_rowid())
}

async fn finish_backup_run(
    sqlite: &SqlitePool,
    id: i64,
    status: &str,
    message: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "UPDATE backup_runs SET status = ?, message = ?, finished_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(status)
    .bind(message)
    .bind(id)
    .execute(sqlite)
    .await?;
    Ok(())
}
