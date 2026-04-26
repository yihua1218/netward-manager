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
            owner_email TEXT NOT NULL DEFAULT '',
            source_path TEXT NOT NULL,
            content TEXT NOT NULL,
            content_json TEXT NOT NULL,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );",
    )
    .execute(pool)
    .await?;

    let _ = sqlx::query(
        "ALTER TABLE inventory_documents ADD COLUMN owner_email TEXT NOT NULL DEFAULT ''",
    )
    .execute(pool)
    .await;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS user_app_settings (
            owner_email TEXT NOT NULL,
            key TEXT NOT NULL,
            value TEXT NOT NULL,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            PRIMARY KEY(owner_email, key)
        );",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS user_problem_reports (
            id TEXT PRIMARY KEY NOT NULL,
            owner_email TEXT,
            category TEXT NOT NULL,
            subject TEXT NOT NULL,
            details TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'open',
            read_at TEXT,
            handled_at TEXT,
            admin_reply TEXT,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );",
    )
    .execute(pool)
    .await?;
    for alter in [
        "ALTER TABLE user_problem_reports ADD COLUMN read_at TEXT",
        "ALTER TABLE user_problem_reports ADD COLUMN handled_at TEXT",
        "ALTER TABLE user_problem_reports ADD COLUMN admin_reply TEXT",
    ] {
        let _ = sqlx::query(alter).execute(pool).await;
    }

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS assistant_chat_logs (
            id TEXT PRIMARY KEY NOT NULL,
            owner_email TEXT,
            user_message TEXT NOT NULL,
            assistant_reply TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS ssh_import_sources (
            id TEXT PRIMARY KEY NOT NULL,
            owner_email TEXT NOT NULL,
            source_label TEXT NOT NULL,
            source_host TEXT NOT NULL,
            source_user TEXT NOT NULL,
            source_port INTEGER NOT NULL,
            config_paths TEXT NOT NULL,
            key_dir TEXT NOT NULL,
            imported_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            UNIQUE(owner_email, source_label, source_host, source_user, source_port)
        );",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS ssh_config_documents (
            id TEXT PRIMARY KEY NOT NULL,
            owner_email TEXT NOT NULL,
            scope TEXT NOT NULL,
            source_label TEXT NOT NULL,
            source_host TEXT,
            source_user TEXT,
            source_port INTEGER,
            path TEXT NOT NULL,
            content TEXT NOT NULL,
            host_count INTEGER NOT NULL DEFAULT 0,
            issues_json TEXT NOT NULL DEFAULT '[]',
            captured_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            UNIQUE(owner_email, scope, source_label, path)
        );",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS ssh_host_entries (
            id TEXT PRIMARY KEY NOT NULL,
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
            imported_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            UNIQUE(owner_email, source_id, alias)
        );",
    )
    .execute(pool)
    .await?;

    for alter in [
        "ALTER TABLE ssh_host_entries ADD COLUMN tags_json TEXT NOT NULL DEFAULT '[]'",
        "ALTER TABLE ssh_host_entries ADD COLUMN last_success_at TEXT",
        "ALTER TABLE ssh_host_entries ADD COLUMN last_failure_at TEXT",
        "ALTER TABLE ssh_host_entries ADD COLUMN os_release TEXT",
        "ALTER TABLE ssh_host_entries ADD COLUMN distro TEXT",
        "ALTER TABLE ssh_host_entries ADD COLUMN probed_hostname TEXT",
        "ALTER TABLE ssh_host_entries ADD COLUMN probed_machine_id TEXT",
        "ALTER TABLE ssh_host_entries ADD COLUMN archived_at TEXT",
    ] {
        let _ = sqlx::query(alter).execute(pool).await;
    }

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS ssh_key_inventory (
            id TEXT PRIMARY KEY NOT NULL,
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
            imported_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            UNIQUE(owner_email, source_id, key_path)
        );",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS user_ssh_keys (
            id TEXT PRIMARY KEY NOT NULL,
            owner_email TEXT NOT NULL,
            name TEXT NOT NULL,
            private_key_path TEXT,
            public_key TEXT NOT NULL,
            key_type TEXT,
            fingerprint TEXT,
            archived_at TEXT,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            UNIQUE(owner_email, name)
        );",
    )
    .execute(pool)
    .await?;

    for alter in [
        "ALTER TABLE ssh_key_inventory ADD COLUMN archived_at TEXT",
        "ALTER TABLE user_ssh_keys ADD COLUMN archived_at TEXT",
    ] {
        let _ = sqlx::query(alter).execute(pool).await;
    }

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS host_authorized_keys (
            id TEXT PRIMARY KEY NOT NULL,
            owner_email TEXT NOT NULL,
            host_entry_id TEXT NOT NULL,
            host_alias TEXT NOT NULL,
            ssh_user TEXT,
            public_key TEXT NOT NULL,
            key_type TEXT,
            comment TEXT,
            fingerprint TEXT,
            imported_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            UNIQUE(owner_email, host_entry_id, public_key)
        );",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS host_network_snapshots (
            id TEXT PRIMARY KEY NOT NULL,
            owner_email TEXT NOT NULL,
            host_entry_id TEXT NOT NULL,
            host_alias TEXT NOT NULL,
            ip_addr_output TEXT NOT NULL,
            ip_route_output TEXT NOT NULL,
            arp_output TEXT NOT NULL,
            captured_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS host_network_interfaces (
            id TEXT PRIMARY KEY NOT NULL,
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
            captured_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS host_network_routes (
            id TEXT PRIMARY KEY NOT NULL,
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
            captured_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS host_openvpn_configs (
            id TEXT PRIMARY KEY NOT NULL,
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
            routes_json TEXT NOT NULL DEFAULT '[]',
            raw_config TEXT NOT NULL,
            captured_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            UNIQUE(owner_email, host_entry_id, config_path)
        );",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS router_clients (
            id TEXT PRIMARY KEY NOT NULL,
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
            captured_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            UNIQUE(owner_email, router_entry_id, source, ip_address, mac_address)
        );",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS router_topology_observations (
            id TEXT PRIMARY KEY NOT NULL,
            owner_email TEXT NOT NULL,
            router_entry_id TEXT NOT NULL,
            router_alias TEXT NOT NULL,
            source TEXT NOT NULL,
            local_interface TEXT,
            remote_chassis TEXT,
            remote_port TEXT,
            mac_address TEXT,
            vlan_id TEXT,
            raw_line TEXT NOT NULL,
            captured_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );",
    )
    .execute(pool)
    .await?;

    for migration in [
        "ALTER TABLE host_network_interfaces ADD COLUMN ip_family TEXT",
        "ALTER TABLE host_network_interfaces ADD COLUMN network_cidr TEXT",
        "ALTER TABLE host_network_interfaces ADD COLUMN gateway_ip TEXT",
        "ALTER TABLE host_network_interfaces ADD COLUMN gateway_mac TEXT",
        "ALTER TABLE host_network_interfaces ADD COLUMN address_source TEXT",
        "ALTER TABLE host_network_interfaces ADD COLUMN interface_kind TEXT",
        "ALTER TABLE host_network_snapshots ADD COLUMN bridge_fdb_output TEXT",
        "ALTER TABLE host_network_snapshots ADD COLUMN bridge_vlan_output TEXT",
        "ALTER TABLE host_network_snapshots ADD COLUMN lldp_output TEXT",
    ] {
        let _ = sqlx::query(migration).execute(pool).await;
    }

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
    seed_setting(pool, "ssh_import.on_startup", "false").await?;
    seed_setting(pool, "ssh_import.config_paths", "~/.ssh/config").await?;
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
    owner_email: &str,
    source_path: &str,
    content: &str,
    content_json: &str,
) -> Result<()> {
    let id = if owner_email.is_empty() {
        "guest-summary".to_string()
    } else {
        format!("user:{owner_email}")
    };
    sqlx::query(
        "INSERT INTO inventory_documents (id, owner_email, source_path, content, content_json)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET owner_email = excluded.owner_email, source_path = excluded.source_path, content = excluded.content, content_json = excluded.content_json, updated_at = CURRENT_TIMESTAMP",
    )
    .bind(id)
    .bind(owner_email)
    .bind(source_path)
    .bind(content)
    .bind(content_json)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_setting(pool: &SqlitePool, key: &str, value: &str) -> Result<()> {
    sqlx::query(
        "INSERT INTO app_settings (key, value) VALUES (?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = CURRENT_TIMESTAMP",
    )
    .bind(key)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn user_settings(pool: &SqlitePool, owner_email: &str) -> Result<Vec<AppSetting>> {
    Ok(sqlx::query_as::<_, AppSetting>(
        "SELECT key, value, updated_at FROM user_app_settings WHERE owner_email = ? ORDER BY key",
    )
    .bind(owner_email)
    .fetch_all(pool)
    .await?)
}

pub async fn update_user_setting(
    pool: &SqlitePool,
    owner_email: &str,
    key: &str,
    value: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO user_app_settings (owner_email, key, value) VALUES (?, ?, ?)
         ON CONFLICT(owner_email, key) DO UPDATE SET value = excluded.value, updated_at = CURRENT_TIMESTAMP",
    )
    .bind(owner_email)
    .bind(key)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_user_preferred_language(
    pool: &SqlitePool,
    owner_email: &str,
    preferred_language: &str,
) -> Result<()> {
    sqlx::query(
        "UPDATE users SET preferred_language = ?, updated_at = CURRENT_TIMESTAMP WHERE email = ?",
    )
    .bind(preferred_language)
    .bind(owner_email)
    .execute(pool)
    .await?;
    Ok(())
}
