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

    let options = SqliteConnectOptions::from_str(database_url)?
        .create_if_missing(true)
        .pragma("secure_delete", "ON");
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await?;

    migrate(&pool).await?;
    Ok(pool)
}

pub async fn migrate(pool: &SqlitePool) -> Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS ingress_proposals (
            id TEXT PRIMARY KEY, revision INTEGER NOT NULL, payload TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        )",
    )
    .execute(pool)
    .await?;
    sqlx::query("CREATE TABLE IF NOT EXISTS ai_clients(id TEXT PRIMARY KEY,owner TEXT NOT NULL,code_hash TEXT UNIQUE,token_hash TEXT UNIQUE,expires INTEGER NOT NULL)").execute(pool).await?;
    sqlx::query("CREATE TABLE IF NOT EXISTS sso_pending(binding TEXT PRIMARY KEY,nonce TEXT NOT NULL,verifier TEXT NOT NULL,expires INTEGER NOT NULL)").execute(pool).await?;
    sqlx::query("CREATE TABLE IF NOT EXISTS sso_identities(subject TEXT PRIMARY KEY,email TEXT NOT NULL UNIQUE)").execute(pool).await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS sync_devices (
        id TEXT PRIMARY KEY, owner TEXT NOT NULL, name TEXT NOT NULL COLLATE NOCASE,
        code_hash TEXT UNIQUE, token_hash TEXT UNIQUE, expires INTEGER NOT NULL,
        revision INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL DEFAULT 'pending',
        seen TEXT, UNIQUE(owner,name))",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS ssh_revisions (
        owner TEXT NOT NULL, revision INTEGER NOT NULL, published INTEGER NOT NULL,
        entries TEXT NOT NULL, created TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        PRIMARY KEY(owner,revision))",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS ssh_receipts (
        owner TEXT NOT NULL, client TEXT NOT NULL, revision INTEGER NOT NULL,
        updated TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, PRIMARY KEY(owner,client))",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS users (
            id TEXT PRIMARY KEY NOT NULL,
            email TEXT UNIQUE NOT NULL,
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
            status TEXT,
            proto TEXT,
            dev TEXT,
            local_port TEXT,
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
        "ALTER TABLE host_authorized_keys ADD COLUMN revoked_at TEXT",
        "ALTER TABLE host_network_interfaces ADD COLUMN admin_up BOOLEAN",
        "ALTER TABLE host_network_interfaces ADD COLUMN link_state TEXT",
        "ALTER TABLE host_network_routes ADD COLUMN route_scope TEXT",
        "ALTER TABLE host_network_routes ADD COLUMN metric INTEGER",
        "ALTER TABLE host_network_routes ADD COLUMN table_name TEXT",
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

    migrate_security(pool).await?;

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

async fn migrate_security(pool: &SqlitePool) -> Result<()> {
    let mut tx = pool.begin().await?;
    for sql in [
        "CREATE TABLE IF NOT EXISTS security_migrations (name TEXT PRIMARY KEY)",
        "CREATE TABLE IF NOT EXISTS pending_login (email TEXT PRIMARY KEY, digest TEXT UNIQUE NOT NULL, issued_at INTEGER NOT NULL, expires_at INTEGER NOT NULL)",
        "CREATE TABLE IF NOT EXISTS sessions (digest TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE, expires_at INTEGER NOT NULL)",
        "CREATE INDEX IF NOT EXISTS idx_sessions_expiry ON sessions(expires_at)",
        "CREATE TABLE IF NOT EXISTS host_key_revocations (id TEXT PRIMARY KEY, owner_email TEXT NOT NULL, host_entry_id TEXT NOT NULL, fingerprint TEXT, revoked_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP)",
        "CREATE TABLE IF NOT EXISTS ssh_merge_members (owner_email TEXT NOT NULL, merged_id TEXT NOT NULL, original_id TEXT NOT NULL, PRIMARY KEY(owner_email,merged_id,original_id))",
        "CREATE TABLE IF NOT EXISTS host_probe_sections (owner_email TEXT NOT NULL, host_entry_id TEXT NOT NULL, section TEXT NOT NULL, status TEXT NOT NULL, source TEXT NOT NULL, attempted_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, good_at TEXT, good_source TEXT, PRIMARY KEY(owner_email, host_entry_id, section))",
    ] {
        sqlx::query(sql).execute(&mut *tx).await?;
    }
    let first = sqlx::query(
        "INSERT OR IGNORE INTO security_migrations VALUES ('minimal_credentials_and_vpn_v1')",
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if first {
        for sql in [
            "DELETE FROM host_openvpn_configs",
            "DELETE FROM assistant_chat_logs",
            "UPDATE user_problem_reports SET details = '' WHERE category = 'assistant-feedback'",
        ] {
            sqlx::query(sql).execute(&mut *tx).await?;
        }
    }
    if sqlx::query("INSERT OR IGNORE INTO security_migrations VALUES ('orphan_quarantine_v1')")
        .execute(&mut *tx)
        .await?
        .rows_affected()
        == 1
    {
        // Leave ambiguous history intact, never infer a parent from a mutable alias.
        sqlx::query("UPDATE ssh_host_entries SET archived_at=COALESCE(archived_at,CURRENT_TIMESTAMP)
            WHERE NOT EXISTS (SELECT 1 FROM ssh_import_sources s WHERE s.id=ssh_host_entries.source_id AND s.owner_email=ssh_host_entries.owner_email)")
            .execute(&mut *tx).await?;
        sqlx::query("UPDATE ssh_config_documents SET content='' WHERE content != ''")
            .execute(&mut *tx)
            .await?;
    }
    for (table, column) in [
        ("users", "magic_token"),
        ("host_openvpn_configs", "raw_config"),
        ("host_openvpn_configs", "enabled"),
        ("host_openvpn_configs", "remote"),
        ("host_openvpn_configs", "routes_json"),
        ("host_openvpn_configs", "tunnel_network"),
    ] {
        let names = sqlx::query_scalar::<_, String>(&format!(
            "SELECT name FROM pragma_table_info('{table}')"
        ))
        .fetch_all(&mut *tx)
        .await?;
        if names.iter().any(|name| name == column) {
            sqlx::query(&format!("ALTER TABLE {table} DROP COLUMN {column}"))
                .execute(&mut *tx)
                .await?;
        }
    }
    if sqlx::query(
        "INSERT OR IGNORE INTO security_migrations VALUES ('purge_legacy_device_ids_v1')",
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1
    {
        sqlx::query("UPDATE ssh_host_entries SET probed_machine_id=NULL WHERE probed_machine_id NOT LIKE 'digest:%'")
            .execute(&mut *tx).await?;
    }
    if sqlx::query(
        "INSERT OR IGNORE INTO security_migrations VALUES ('retire_legacy_raw_probe_data_v1')",
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1
    {
        // Old collectors stored complete command transcripts and unclassified options.
        // Typed endpoints/keys/jumps and structured observations remain available.
        for sql in [
            "DELETE FROM host_network_snapshots",
            "UPDATE ssh_host_entries SET options_json='[]'",
            "DELETE FROM router_topology_observations WHERE source = 'uci-network'",
        ] {
            sqlx::query(sql).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    if first {
        // Truncate a local WAL when possible; pre-existing external copies are not covered.
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(pool)
            .await?;
    }
    Ok(())
}

fn digest(token: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(token.as_bytes()))
}

pub async fn issue_magic_token(pool: &SqlitePool, email: &str, token: &str) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let now = chrono::Utc::now().timestamp();
    sqlx::query("DELETE FROM pending_login WHERE expires_at <= ?")
        .bind(now)
        .execute(&mut *tx)
        .await?;
    // Limit outstanding work and credential churn per mailbox.
    let result = sqlx::query(
        "INSERT INTO pending_login (email, digest, issued_at, expires_at)
         SELECT ?, ?, ?, ? WHERE (SELECT count(*) FROM pending_login) < 1000
         ON CONFLICT(email) DO UPDATE SET digest = excluded.digest, issued_at = excluded.issued_at, expires_at = excluded.expires_at
         WHERE pending_login.issued_at <= ?"
    ).bind(email).bind(digest(token)).bind(now).bind(now + 900).bind(now - 60)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(result.rows_affected() == 1)
}

pub async fn discard_magic_token(pool: &SqlitePool, token: &str) -> Result<()> {
    sqlx::query("DELETE FROM pending_login WHERE digest = ?")
        .bind(digest(token))
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn redeem_magic_token(
    pool: &SqlitePool,
    token: &str,
    session: &str,
    age: i64,
    previous: Option<&str>,
) -> Result<Option<User>> {
    let mut tx = pool.begin().await?;
    let now = chrono::Utc::now().timestamp();
    let email = sqlx::query_scalar::<_, String>(
        "DELETE FROM pending_login WHERE digest = ? AND expires_at > ? RETURNING email",
    )
    .bind(digest(token))
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(email) = email else {
        return Ok(None);
    };
    let user = sqlx::query_as::<_, User>("INSERT INTO users (id,email) VALUES (?,?) ON CONFLICT(email) DO UPDATE SET updated_at = CURRENT_TIMESTAMP RETURNING id,email,role,display_name,preferred_language,created_at,updated_at")
        .bind(uuid::Uuid::new_v4().to_string()).bind(email).fetch_one(&mut *tx).await?;
    sqlx::query("DELETE FROM sessions WHERE expires_at <= ? OR digest = ?")
        .bind(now)
        .bind(previous.map(digest))
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO sessions VALUES (?,?,?)")
        .bind(digest(session))
        .bind(&user.id)
        .bind(now + age)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(user))
}

pub async fn session_user(pool: &SqlitePool, session: &str) -> Result<Option<User>> {
    Ok(sqlx::query_as::<_, User>("SELECT u.id,u.email,u.role,u.display_name,u.preferred_language,u.created_at,u.updated_at FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.digest = ? AND s.expires_at > ?")
        .bind(digest(session)).bind(chrono::Utc::now().timestamp()).fetch_optional(pool).await?)
}

pub async fn delete_session(pool: &SqlitePool, session: &str) -> Result<()> {
    sqlx::query("DELETE FROM sessions WHERE digest = ?")
        .bind(digest(session))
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
