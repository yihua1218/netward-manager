use anyhow::Result;
use sqlx::{PgConnection, PgPool, Row, SqliteConnection, SqlitePool};
use std::time::Duration;

use crate::config::Config;

pub async fn run_once(sqlite: &SqlitePool, postgres_url: &str) -> Result<()> {
    let pg = PgPool::connect(postgres_url).await?;
    migrate_postgres(&pg).await?;

    let run_id = insert_backup_run(sqlite, "running", None).await?;
    let result = async {
        let mut source = sqlite.begin().await?;
        let mut destination = pg.begin().await?;
        let copied = copy_tables(&mut source, &mut destination).await?;
        source.commit().await?;
        destination.commit().await?;
        Ok::<_, anyhow::Error>(copied)
    }
    .await;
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
            finish_backup_run(sqlite, run_id, "error", Some("mirror transaction failed")).await?;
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
            if run_once(&sqlite, &postgres_url).await.is_err() {
                tracing::error!("PostgreSQL mirror failed");
            }
        }
    });
}

async fn migrate_postgres(pg: &PgPool) -> Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS netward_ssh_revisions (
        owner TEXT NOT NULL, revision BIGINT NOT NULL, published BIGINT NOT NULL,
        entries TEXT NOT NULL, created TEXT NOT NULL, PRIMARY KEY(owner,revision))",
    )
    .execute(pg)
    .await?;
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
            status TEXT,
            proto TEXT,
            dev TEXT,
            local_port TEXT,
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

    for sql in [
        "ALTER TABLE netward_host_network_interfaces ADD COLUMN IF NOT EXISTS admin_up BOOLEAN",
        "ALTER TABLE netward_host_network_interfaces ADD COLUMN IF NOT EXISTS link_state TEXT",
        "ALTER TABLE netward_host_network_routes ADD COLUMN IF NOT EXISTS route_scope TEXT",
        "ALTER TABLE netward_host_network_routes ADD COLUMN IF NOT EXISTS metric BIGINT",
        "ALTER TABLE netward_host_network_routes ADD COLUMN IF NOT EXISTS table_name TEXT",
        "CREATE TABLE IF NOT EXISTS netward_host_probe_sections (
           owner_email TEXT NOT NULL, host_entry_id TEXT NOT NULL, section TEXT NOT NULL,
           status TEXT NOT NULL, source TEXT NOT NULL, attempted_at TEXT NOT NULL, good_at TEXT, good_source TEXT,
           PRIMARY KEY(owner_email,host_entry_id,section))",
        "CREATE TABLE IF NOT EXISTS netward_ssh_merge_members (
           owner_email TEXT NOT NULL, merged_id TEXT NOT NULL, original_id TEXT NOT NULL,
           PRIMARY KEY(owner_email,merged_id,original_id))",
        "CREATE TABLE IF NOT EXISTS netward_router_topology_observations (
           id TEXT PRIMARY KEY, owner_email TEXT NOT NULL, router_entry_id TEXT NOT NULL, router_alias TEXT NOT NULL,
           source TEXT NOT NULL, local_interface TEXT, remote_chassis TEXT, remote_port TEXT,
           mac_address TEXT, vlan_id TEXT, raw_line TEXT NOT NULL, captured_at TEXT NOT NULL)",
        "CREATE TABLE IF NOT EXISTS netward_host_authorized_keys (
           id TEXT PRIMARY KEY, owner_email TEXT NOT NULL, host_entry_id TEXT NOT NULL, host_alias TEXT NOT NULL,
           ssh_user TEXT, public_key TEXT NOT NULL, key_type TEXT, comment TEXT, fingerprint TEXT,
           imported_at TEXT NOT NULL, revoked_at TEXT)",
        "CREATE TABLE IF NOT EXISTS netward_host_key_revocations (
           id TEXT PRIMARY KEY, owner_email TEXT NOT NULL, host_entry_id TEXT NOT NULL, fingerprint TEXT, revoked_at TEXT NOT NULL)",
        "CREATE TABLE IF NOT EXISTS netward_user_ssh_keys (
           id TEXT PRIMARY KEY, owner_email TEXT NOT NULL, name TEXT NOT NULL,
           public_key TEXT NOT NULL, key_type TEXT, fingerprint TEXT, archived_at TEXT, created_at TEXT NOT NULL)",
    ] {
        sqlx::query(sql).execute(pg).await?;
    }

    // Legacy replicas had a mandatory column with no default and may contain raw secrets.
    let mut tx = pg.begin().await?;
    sqlx::query("CREATE TABLE IF NOT EXISTS netward_security_migrations (name TEXT PRIMARY KEY)")
        .execute(&mut *tx)
        .await?;
    if sqlx::query("INSERT INTO netward_security_migrations VALUES ('vpn_allowlist_v1') ON CONFLICT DO NOTHING").execute(&mut *tx).await?.rows_affected() == 1 {
        sqlx::query("TRUNCATE netward_host_openvpn_configs").execute(&mut *tx).await?;
        sqlx::query("ALTER TABLE netward_host_openvpn_configs DROP COLUMN IF EXISTS raw_config").execute(&mut *tx).await?;
    }
    for column in ["enabled", "remote", "tunnel_network", "routes_json"] {
        sqlx::query(&format!(
            "ALTER TABLE netward_host_openvpn_configs DROP COLUMN IF EXISTS {column}"
        ))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn copy_tables(sqlite: &mut SqliteConnection, pg: &mut PgConnection) -> Result<usize> {
    // Dedicated mirror tables represent one consistent SQLite read transaction.
    sqlx::query("TRUNCATE netward_ssh_revisions,netward_users,netward_app_settings,netward_inventory_documents,
        netward_ssh_import_sources,netward_ssh_config_documents,netward_ssh_host_entries,
        netward_ssh_key_inventory,netward_host_network_interfaces,netward_host_network_routes,
        netward_host_openvpn_configs,netward_router_clients,netward_host_probe_sections,
        netward_ssh_merge_members,netward_router_topology_observations,netward_host_authorized_keys,netward_host_key_revocations,netward_user_ssh_keys")
        .execute(&mut *pg).await?;
    let mut copied = 0;
    for row in sqlx::query("SELECT owner,revision,published,entries,created FROM ssh_revisions")
        .fetch_all(&mut *sqlite)
        .await?
    {
        let entries: Vec<crate::managed::Entry> = serde_json::from_str(row.get("entries"))?;
        anyhow::ensure!(
            entries.iter().all(crate::managed::Entry::valid),
            "invalid catalog data"
        );
        sqlx::query("INSERT INTO netward_ssh_revisions (owner,revision,published,entries,created) VALUES ($1,$2,$3,$4,$5)")
            .bind(row.get::<String,_>("owner")).bind(row.get::<i64,_>("revision"))
            .bind(row.get::<i64,_>("published")).bind(serde_json::to_string(&entries)?)
            .bind(row.get::<String,_>("created")).execute(&mut *pg).await?;
        copied += 1;
    }

    for row in sqlx::query(
        "SELECT id, email, role, display_name, preferred_language, created_at, updated_at FROM users",
    )
    .fetch_all(&mut *sqlite)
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
        .execute(&mut *pg)
        .await?;
        copied += 1;
    }

    for row in sqlx::query("SELECT key, value, updated_at FROM app_settings")
        .fetch_all(&mut *sqlite)
        .await?
    {
        sqlx::query(
            "INSERT INTO netward_app_settings (key, value, updated_at) VALUES ($1, $2, $3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        )
        .bind(row.get::<String, _>("key"))
        .bind(row.get::<String, _>("value"))
        .bind(row.get::<String, _>("updated_at"))
        .execute(&mut *pg)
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
            "admin_up",
            "link_state",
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
            "route_scope",
            "table_name",
            "metric",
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
            "status",
            "proto",
            "dev",
            "local_port",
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

    for (table, columns) in [
        (
            "host_key_revocations",
            &[
                "id",
                "owner_email",
                "host_entry_id",
                "fingerprint",
                "revoked_at",
            ][..],
        ),
        (
            "router_topology_observations",
            &[
                "id",
                "owner_email",
                "router_entry_id",
                "router_alias",
                "source",
                "local_interface",
                "remote_chassis",
                "remote_port",
                "mac_address",
                "vlan_id",
                "raw_line",
                "captured_at",
            ][..],
        ),
        (
            "host_authorized_keys",
            &[
                "id",
                "owner_email",
                "host_entry_id",
                "host_alias",
                "ssh_user",
                "public_key",
                "key_type",
                "comment",
                "fingerprint",
                "imported_at",
                "revoked_at",
            ][..],
        ),
        (
            "user_ssh_keys",
            &[
                "id",
                "owner_email",
                "name",
                "public_key",
                "key_type",
                "fingerprint",
                "archived_at",
                "created_at",
            ][..],
        ),
        (
            "host_probe_sections",
            &[
                "owner_email",
                "host_entry_id",
                "section",
                "status",
                "source",
                "attempted_at",
                "good_at",
                "good_source",
            ][..],
        ),
        (
            "ssh_merge_members",
            &["owner_email", "merged_id", "original_id"][..],
        ),
    ] {
        copied += copy_passthrough(sqlite, pg, table, &format!("netward_{table}"), columns).await?;
    }

    Ok(copied)
}

async fn copy_passthrough(
    sqlite: &mut SqliteConnection,
    pg: &mut PgConnection,
    sqlite_table: &str,
    pg_table: &str,
    columns: &[&str],
) -> Result<usize> {
    let select_columns = columns
        .iter()
        .map(|column| {
            if sqlite_table == "ssh_config_documents" && *column == "content" {
                "'' AS content"
            } else {
                column
            }
        })
        .collect::<Vec<_>>();
    let select = format!("SELECT {} FROM {}", select_columns.join(", "), sqlite_table);
    let rows = sqlx::query(&select).fetch_all(&mut *sqlite).await?;
    let placeholders = (1..=columns.len())
        .map(|i| format!("${i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let insert = format!(
        "INSERT INTO {pg_table} ({}) VALUES ({placeholders})",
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
            } else if matches!(*column, "ssh_port" | "metric") {
                query = query.bind(row.get::<Option<i64>, _>(*column));
            } else if *column == "admin_up" {
                query = query.bind(row.get::<Option<bool>, _>(*column));
            } else {
                query = query.bind(row.get::<Option<String>, _>(*column));
            }
        }
        query.execute(&mut *pg).await?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "run scripts/postgres-restore-drill.sh with a fresh local socket-only PostgreSQL cluster"]
    async fn postgres_mirror_restore_drill() -> Result<()> {
        let url = std::env::var("NETWARD_TEST_LOCAL_POSTGRES_URL")?;
        let pg = PgPool::connect(&url).await?;
        let fresh = crate::db::connect("sqlite::memory:").await?;
        migrate_postgres(&pg).await?;
        sqlx::raw_sql("ALTER TABLE netward_host_openvpn_configs ADD COLUMN raw_config TEXT;
            INSERT INTO netward_host_openvpn_configs (id,owner_email,host_entry_id,host_alias,config_path,raw_config,captured_at) VALUES
            ('old','fixture@example.invalid','old','old','old','SYNTHETIC_LEGACY_VPN_MARKER','2026-11-01 00:00:00');
            DELETE FROM netward_security_migrations;").execute(&pg).await?;
        sqlx::raw_sql("INSERT INTO users (id,email) VALUES ('fixture','fixture@example.invalid');
            INSERT INTO ssh_revisions(owner,revision,published,entries) VALUES ('fixture@example.invalid',1,1,'[]');
            INSERT INTO pending_login VALUES ('pending@example.invalid','SYNTHETIC_DIGEST',1,2);
            INSERT INTO sessions VALUES ('SYNTHETIC_SESSION','fixture',9999999999);
            INSERT INTO ssh_import_sources (id,owner_email,source_label,source_host,source_user,source_port,config_paths,key_dir)
              VALUES ('source','fixture@example.invalid','fixture','source','operator',22,'[]','');
            INSERT INTO ssh_host_entries (id,owner_email,source_id,source_label,source_host,source_user,source_port,alias,host_name,options_json)
              VALUES ('host','fixture@example.invalid','source','fixture','source','operator',22,'fixture','2001:db8::10','[]');
            INSERT INTO host_openvpn_configs (id,owner_email,host_entry_id,host_alias,config_path,status,proto)
              VALUES ('vpn','fixture@example.invalid','host','fixture','OpenVPN config #1','inactive','udp');
            INSERT INTO host_network_routes (id,owner_email,host_entry_id,host_alias,ip_family,destination,interface_name,raw_line,route_scope,metric,table_name)
              VALUES ('route','fixture@example.invalid','host','fixture','ipv6','default','utun4','default fixture','utun4',20,'main');
            INSERT INTO host_network_interfaces (id,owner_email,host_entry_id,host_alias,interface_name,admin_up,link_state)
              VALUES ('interface','fixture@example.invalid','host','fixture','utun4',1,NULL);
            INSERT INTO host_probe_sections (owner_email,host_entry_id,section,status,source,good_at,good_source)
              VALUES ('fixture@example.invalid','host','network','ok','macos','2026-11-01 00:00:00','macos');")
            .execute(&fresh).await?;
        run_once(&fresh, &url).await?;
        assert_eq!(sqlx::query_scalar::<_,String>("SELECT entries FROM netward_ssh_revisions WHERE owner='fixture@example.invalid' AND revision=1 AND published=1").fetch_one(&pg).await?,"[]");
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM netward_host_openvpn_configs")
            .fetch_one(&pg)
            .await?;
        assert_eq!(count, 1);
        let forbidden: i64 = sqlx::query_scalar("SELECT count(*) FROM information_schema.columns WHERE table_schema = 'public' AND (table_name IN ('netward_sessions','netward_pending_login','netward_assistant_chat_logs') OR column_name IN ('raw_config','magic_token','private_key_path'))")
            .fetch_one(&pg).await?;
        assert_eq!(forbidden, 0);
        let restart = crate::db::connect("sqlite::memory:").await?;
        // A selective restore drill into a second empty SQLite DB, not an application restore command.
        let rows = sqlx::query("SELECT id,owner_email,host_entry_id,host_alias,ip_family,destination,interface_name,raw_line,route_scope,metric,table_name FROM netward_host_network_routes").fetch_all(&pg).await?;
        for row in rows {
            let mut query = sqlx::query("INSERT INTO host_network_routes (id,owner_email,host_entry_id,host_alias,ip_family,destination,interface_name,raw_line,route_scope,metric,table_name) VALUES (?,?,?,?,?,?,?,?,?,?,?)");
            for column in [
                "id",
                "owner_email",
                "host_entry_id",
                "host_alias",
                "ip_family",
                "destination",
                "interface_name",
                "raw_line",
                "route_scope",
            ] {
                query = query.bind(row.get::<Option<String>, _>(column));
            }
            query
                .bind(row.get::<Option<i64>, _>("metric"))
                .bind(row.get::<Option<String>, _>("table_name"))
                .execute(&restart)
                .await?;
        }
        let result: (String, String, String, i64) = sqlx::query_as(
            "SELECT ip_family,destination,route_scope,metric FROM host_network_routes",
        )
        .fetch_one(&restart)
        .await?;
        assert_eq!(
            result,
            ("ipv6".into(), "default".into(), "utun4".into(), 20)
        );
        let recorded: (bool, Option<String>) =
            sqlx::query_as("SELECT admin_up,link_state FROM netward_host_network_interfaces")
                .fetch_one(&pg)
                .await?;
        assert_eq!(recorded, (true, None));

        sqlx::query("DELETE FROM host_openvpn_configs")
            .execute(&fresh)
            .await?;
        run_once(&fresh, &url).await?;
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM netward_host_openvpn_configs")
                .fetch_one(&pg)
                .await?,
            0
        );
        Ok(())
    }
}
