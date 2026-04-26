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
            owner_email TEXT NOT NULL,
            source_path TEXT NOT NULL,
            content TEXT NOT NULL,
            content_json TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );",
    )
    .execute(pg)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS netward_ssh_import_sources (
            id TEXT PRIMARY KEY,
            owner_email TEXT NOT NULL,
            source_label TEXT NOT NULL,
            source_host TEXT NOT NULL,
            source_user TEXT NOT NULL,
            source_port INTEGER NOT NULL,
            config_paths TEXT NOT NULL,
            key_dir TEXT NOT NULL,
            imported_at TEXT NOT NULL
        );",
    )
    .execute(pg)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS netward_ssh_config_documents (
            id TEXT PRIMARY KEY,
            owner_email TEXT NOT NULL,
            scope TEXT NOT NULL,
            source_label TEXT NOT NULL,
            source_host TEXT,
            source_user TEXT,
            source_port INTEGER,
            path TEXT NOT NULL,
            content TEXT NOT NULL,
            host_count INTEGER NOT NULL,
            issues_json TEXT NOT NULL,
            captured_at TEXT NOT NULL
        );",
    )
    .execute(pg)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS netward_ssh_host_entries (
            id TEXT PRIMARY KEY,
            owner_email TEXT NOT NULL,
            source_id TEXT NOT NULL,
            source_label TEXT NOT NULL,
            source_host TEXT NOT NULL,
            source_user TEXT NOT NULL,
            source_port INTEGER NOT NULL,
            alias TEXT NOT NULL,
            host_name TEXT,
            ssh_user TEXT,
            ssh_port INTEGER,
            identity_file TEXT,
            proxy_jump TEXT,
            options_json TEXT NOT NULL,
            tags_json TEXT NOT NULL DEFAULT '[]',
            last_success_at TEXT,
            last_failure_at TEXT,
            os_release TEXT,
            distro TEXT,
            archived_at TEXT,
            imported_at TEXT NOT NULL
        );",
    )
    .execute(pg)
    .await?;

    for migration in [
        "ALTER TABLE netward_ssh_host_entries ADD COLUMN tags_json TEXT NOT NULL DEFAULT '[]'",
        "ALTER TABLE netward_ssh_host_entries ADD COLUMN last_success_at TEXT",
        "ALTER TABLE netward_ssh_host_entries ADD COLUMN last_failure_at TEXT",
        "ALTER TABLE netward_ssh_host_entries ADD COLUMN os_release TEXT",
        "ALTER TABLE netward_ssh_host_entries ADD COLUMN distro TEXT",
        "ALTER TABLE netward_ssh_host_entries ADD COLUMN archived_at TEXT",
    ] {
        let _ = sqlx::query(migration).execute(pg).await;
    }

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS netward_ssh_key_inventory (
            id TEXT PRIMARY KEY,
            owner_email TEXT NOT NULL,
            source_id TEXT NOT NULL,
            source_label TEXT NOT NULL,
            source_host TEXT NOT NULL,
            source_user TEXT NOT NULL,
            source_port INTEGER NOT NULL,
            key_path TEXT NOT NULL,
            key_type TEXT,
            public_key TEXT NOT NULL,
            comment TEXT,
            fingerprint TEXT,
            archived_at TEXT,
            imported_at TEXT NOT NULL
        );",
    )
    .execute(pg)
    .await?;

    let _ = sqlx::query("ALTER TABLE netward_ssh_key_inventory ADD COLUMN archived_at TEXT")
        .execute(pg)
        .await;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS netward_host_network_interfaces (
            id TEXT PRIMARY KEY,
            owner_email TEXT NOT NULL,
            host_entry_id TEXT NOT NULL,
            host_alias TEXT NOT NULL,
            interface_name TEXT NOT NULL,
            ip_cidr TEXT,
            mac_address TEXT,
            ip_family TEXT,
            network_cidr TEXT,
            gateway_ip TEXT,
            gateway_mac TEXT,
            address_source TEXT,
            interface_kind TEXT,
            captured_at TEXT NOT NULL
        );",
    )
    .execute(pg)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS netward_host_network_routes (
            id TEXT PRIMARY KEY,
            owner_email TEXT NOT NULL,
            host_entry_id TEXT NOT NULL,
            host_alias TEXT NOT NULL,
            interface_name TEXT,
            ip_family TEXT NOT NULL,
            destination TEXT NOT NULL,
            gateway_ip TEXT,
            gateway_mac TEXT,
            route_kind TEXT,
            raw_line TEXT NOT NULL,
            captured_at TEXT NOT NULL
        );",
    )
    .execute(pg)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS netward_host_openvpn_configs (
            id TEXT PRIMARY KEY,
            owner_email TEXT NOT NULL,
            host_entry_id TEXT NOT NULL,
            host_alias TEXT NOT NULL,
            config_path TEXT NOT NULL,
            mode TEXT,
            enabled TEXT,
            status TEXT,
            proto TEXT,
            dev TEXT,
            remote TEXT,
            local_port TEXT,
            tunnel_network TEXT,
            routes_json TEXT NOT NULL,
            raw_config TEXT NOT NULL,
            captured_at TEXT NOT NULL
        );",
    )
    .execute(pg)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS netward_router_clients (
            id TEXT PRIMARY KEY,
            owner_email TEXT NOT NULL,
            router_entry_id TEXT NOT NULL,
            router_alias TEXT NOT NULL,
            source TEXT NOT NULL,
            ip_address TEXT,
            mac_address TEXT,
            hostname TEXT,
            interface_name TEXT,
            expires_at TEXT,
            raw_line TEXT NOT NULL,
            captured_at TEXT NOT NULL
        );",
    )
    .execute(pg)
    .await?;

    for migration in [
        "ALTER TABLE netward_host_network_interfaces ADD COLUMN ip_family TEXT",
        "ALTER TABLE netward_host_network_interfaces ADD COLUMN network_cidr TEXT",
        "ALTER TABLE netward_host_network_interfaces ADD COLUMN gateway_ip TEXT",
        "ALTER TABLE netward_host_network_interfaces ADD COLUMN gateway_mac TEXT",
        "ALTER TABLE netward_host_network_interfaces ADD COLUMN address_source TEXT",
        "ALTER TABLE netward_host_network_interfaces ADD COLUMN interface_kind TEXT",
    ] {
        let _ = sqlx::query(migration).execute(pg).await;
    }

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
        "SELECT id, owner_email, source_path, content, content_json, updated_at FROM inventory_documents",
    )
    .fetch_all(sqlite)
    .await?
    {
        sqlx::query(
            "INSERT INTO netward_inventory_documents (id, owner_email, source_path, content, content_json, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT(id) DO UPDATE SET owner_email = excluded.owner_email, source_path = excluded.source_path, content = excluded.content,
             content_json = excluded.content_json, updated_at = excluded.updated_at",
        )
        .bind(row.get::<String, _>("id"))
        .bind(row.get::<String, _>("owner_email"))
        .bind(row.get::<String, _>("source_path"))
        .bind(row.get::<String, _>("content"))
        .bind(row.get::<String, _>("content_json"))
        .bind(row.get::<String, _>("updated_at"))
        .execute(pg)
        .await?;
        copied += 1;
    }

    copied += copy_passthrough(
        sqlite,
        pg,
        "ssh_import_sources",
        "netward_ssh_import_sources",
        &[
            "id",
            "owner_email",
            "source_label",
            "source_host",
            "source_user",
            "source_port",
            "config_paths",
            "key_dir",
            "imported_at",
        ],
    )
    .await?;
    copied += copy_passthrough(
        sqlite,
        pg,
        "ssh_config_documents",
        "netward_ssh_config_documents",
        &[
            "id",
            "owner_email",
            "scope",
            "source_label",
            "source_host",
            "source_user",
            "source_port",
            "path",
            "content",
            "host_count",
            "issues_json",
            "captured_at",
        ],
    )
    .await?;
    copied += copy_passthrough(
        sqlite,
        pg,
        "ssh_host_entries",
        "netward_ssh_host_entries",
        &[
            "id",
            "owner_email",
            "source_id",
            "source_label",
            "source_host",
            "source_user",
            "source_port",
            "alias",
            "host_name",
            "ssh_user",
            "ssh_port",
            "identity_file",
            "proxy_jump",
            "options_json",
            "tags_json",
            "last_success_at",
            "last_failure_at",
            "os_release",
            "distro",
            "archived_at",
            "imported_at",
        ],
    )
    .await?;
    copied += copy_passthrough(
        sqlite,
        pg,
        "ssh_key_inventory",
        "netward_ssh_key_inventory",
        &[
            "id",
            "owner_email",
            "source_id",
            "source_label",
            "source_host",
            "source_user",
            "source_port",
            "key_path",
            "key_type",
            "public_key",
            "comment",
            "fingerprint",
            "archived_at",
            "imported_at",
        ],
    )
    .await?;
    copied += copy_passthrough(
        sqlite,
        pg,
        "host_network_interfaces",
        "netward_host_network_interfaces",
        &[
            "id",
            "owner_email",
            "host_entry_id",
            "host_alias",
            "interface_name",
            "ip_cidr",
            "mac_address",
            "ip_family",
            "network_cidr",
            "gateway_ip",
            "gateway_mac",
            "address_source",
            "interface_kind",
            "captured_at",
        ],
    )
    .await?;
    copied += copy_passthrough(
        sqlite,
        pg,
        "host_network_routes",
        "netward_host_network_routes",
        &[
            "id",
            "owner_email",
            "host_entry_id",
            "host_alias",
            "interface_name",
            "ip_family",
            "destination",
            "gateway_ip",
            "gateway_mac",
            "route_kind",
            "raw_line",
            "captured_at",
        ],
    )
    .await?;
    copied += copy_passthrough(
        sqlite,
        pg,
        "host_openvpn_configs",
        "netward_host_openvpn_configs",
        &[
            "id",
            "owner_email",
            "host_entry_id",
            "host_alias",
            "config_path",
            "mode",
            "enabled",
            "status",
            "proto",
            "dev",
            "remote",
            "local_port",
            "tunnel_network",
            "routes_json",
            "raw_config",
            "captured_at",
        ],
    )
    .await?;
    copied += copy_passthrough(
        sqlite,
        pg,
        "router_clients",
        "netward_router_clients",
        &[
            "id",
            "owner_email",
            "router_entry_id",
            "router_alias",
            "source",
            "ip_address",
            "mac_address",
            "hostname",
            "interface_name",
            "expires_at",
            "raw_line",
            "captured_at",
        ],
    )
    .await?;

    Ok(copied)
}

async fn copy_passthrough(
    sqlite: &SqlitePool,
    pg: &PgPool,
    sqlite_table: &str,
    pg_table: &str,
    columns: &[&str],
) -> Result<usize> {
    let select = format!("SELECT {} FROM {}", columns.join(", "), sqlite_table);
    let rows = sqlx::query(&select).fetch_all(sqlite).await?;
    let placeholders = (1..=columns.len())
        .map(|i| format!("${i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let updates = columns
        .iter()
        .filter(|name| **name != "id")
        .map(|name| format!("{name} = excluded.{name}"))
        .collect::<Vec<_>>()
        .join(", ");
    let insert = format!(
        "INSERT INTO {pg_table} ({}) VALUES ({placeholders}) ON CONFLICT(id) DO UPDATE SET {updates}",
        columns.join(", ")
    );
    let mut copied = 0;
    for row in rows {
        let mut query = sqlx::query(&insert);
        for column in columns {
            if *column == "host_count" {
                query = query.bind(row.get::<i64, _>(*column));
            } else if *column == "source_port" {
                query = query.bind(row.get::<Option<i64>, _>(*column));
            } else if *column == "ssh_port" {
                query = query.bind(row.get::<Option<i64>, _>(*column));
            } else {
                query = query.bind(row.get::<Option<String>, _>(*column));
            }
        }
        query.execute(pg).await?;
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
