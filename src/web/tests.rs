use super::*;
use axum::{
    body::{to_bytes, Body},
    http::Request,
};
use tower::ServiceExt;

const OWNER: &str = "one@example.invalid";
const SECOND: &str = "two@example.invalid";
const ADMIN: &str = "admin@example.invalid";

async fn test_state() -> AppState {
    let mut config = Config::from_env("127.0.0.1:4173");
    config.public_url = "https://netward.example.invalid".into();
    config.admin_email = Some(ADMIN.into());
    config.smtp_relay_host = None;
    config.initial_ssh_owner_email = None;
    config.postgres_backup_url = None;
    AppState {
        ai: Default::default(),
        repo: PathBuf::from("/nonexistent-netward-test-repo"),
        pool: db::connect("sqlite::memory:").await.unwrap(),
        config,
        test_mailbox: None,
        authority: Authority::default(),
        probe_jobs: Default::default(),
        import_jobs: Default::default(),
    }
}

async fn call(
    app: &Router,
    method: Method,
    path: &str,
    cookie: Option<&str>,
    data: Option<serde_json::Value>,
) -> (StatusCode, HeaderMap, String) {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    let body = match data {
        Some(data) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(data.to_string())
        }
        None => Body::empty(),
    };
    let result = app
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    let (parts, body) = result.into_parts();
    let body = String::from_utf8(to_bytes(body, 1024 * 1024).await.unwrap().to_vec()).unwrap();
    (parts.status, parts.headers, body)
}

async fn sign_in(state: &AppState, app: &Router, email: &str) -> String {
    let token = uuid::Uuid::new_v4().to_string();
    assert!(db::issue_magic_token(&state.pool, email, &token)
        .await
        .unwrap());
    let (status, headers, body) = call(
        app,
        Method::POST,
        "/api/auth/verify",
        None,
        Some(serde_json::json!({"token":token})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(email));
    assert!(!body.contains("token") && !body.contains("created_at"));
    let cookie = headers[header::SET_COOKIE].to_str().unwrap();
    for flag in ["HttpOnly", "Secure", "SameSite=Strict", "Path=/api"] {
        assert!(cookie.contains(flag));
    }
    cookie.split(';').next().unwrap().to_owned()
}

async fn create(app: &Router, cookie: &str, alias: &str, endpoint: &str) {
    let status = call(
        app,
        Method::POST,
        "/api/ssh-hosts",
        Some(cookie),
        Some(serde_json::json!({
            "alias":alias, "host_name":endpoint, "ssh_user":"operator",
        })),
    )
    .await;
    assert_eq!(status.0, StatusCode::OK, "{}", status.2);
}

#[tokio::test]
async fn session_contract_guest_tenant_role_and_logout() {
    let state = test_state().await;
    let app = app_router(state.clone());
    for (method, path) in [
        (Method::GET, "/api/inventory"),
        (Method::GET, "/api/networks"),
        (Method::GET, "/api/topology"),
        (Method::GET, "/api/authorized-keys"),
        (Method::POST, "/api/init"),
    ] {
        assert_eq!(
            call(&app, method, path, None, None).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    let pending = uuid::Uuid::new_v4().to_string();
    db::issue_magic_token(&state.pool, "pending@example.invalid", &pending)
        .await
        .unwrap();
    let user_count: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(user_count, 0);
    let first = sign_in(&state, &app, OWNER).await;
    let second = sign_in(&state, &app, SECOND).await;
    let admin = sign_in(&state, &app, ADMIN).await;
    create(&app, &first, "alpha", "192.0.2.10").await;
    create(&app, &second, "bravo", "192.0.2.11").await;
    for (cookie, own, other) in [(&first, "alpha", "bravo"), (&second, "bravo", "alpha")] {
        let (status, headers, body) =
            call(&app, Method::GET, "/api/inventory", Some(cookie), None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains(own) && !body.contains(other));
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
    }
    assert_eq!(
        call(&app, Method::POST, "/api/init", Some(&first), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, Method::GET, "/api/settings", Some(&first), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, Method::GET, "/api/settings", Some(&admin), None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, Method::POST, "/api/config/apply", Some(&admin), None)
            .await
            .0,
        StatusCode::GONE
    );
    assert_eq!(
        call(
            &app,
            Method::POST,
            "/api/config/restore",
            Some(&first),
            None
        )
        .await
        .0,
        StatusCode::GONE
    );
    let (status, _, guest) = call(&app, Method::GET, "/api/summary", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!guest.contains("alpha") && !guest.contains("bravo") && !guest.contains("users"));
    let (_, _, chat) = call(
        &app,
        Method::POST,
        "/api/assistant/chat",
        Some(&first),
        Some(serde_json::json!({"message":"SSH help"})),
    )
    .await;
    assert!(
        chat.contains("\"source\":\"local\"") && !chat.contains(OWNER) && !chat.contains("alpha")
    );
    assert!(chat.contains("compare it with a baseline") && chat.contains("download the preview"));
    assert!(chat.contains("does not read or write") && !chat.contains("guest mode"));
    for reply in [chat, deterministic_assistant_reply("help")] {
        for retired in ["back up", "backup", "restore", "replace"] {
            assert!(!reply.contains(retired), "retired SSH action: {retired}");
        }
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM assistant_chat_logs")
            .fetch_one(&state.pool)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        call(&app, Method::POST, "/api/auth/logout", Some(&first), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, Method::GET, "/api/me", Some(&first), None)
            .await
            .2,
        "null"
    );
    assert_eq!(
        call(&app, Method::GET, "/api/inventory", Some(&first), None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn credential_lifecycle_and_legacy_minimization() {
    let state = test_state().await;
    let pool = &state.pool;
    sqlx::raw_sql("ALTER TABLE users ADD COLUMN magic_token TEXT;
        ALTER TABLE host_openvpn_configs ADD COLUMN raw_config TEXT;
        INSERT INTO users (id,email,magic_token) VALUES ('legacy','legacy@example.invalid','SYNTHETIC_LEGACY_TOKEN');
        INSERT INTO host_openvpn_configs (id,owner_email,host_entry_id,host_alias,config_path,raw_config) VALUES ('vpn','legacy@example.invalid','old','old','old','SYNTHETIC_LEGACY_VPN');
        INSERT INTO assistant_chat_logs (id,user_message,assistant_reply) VALUES ('chat','SYNTHETIC_QUESTION','SYNTHETIC_REPLY');
        INSERT INTO ssh_host_entries (id,owner_email,source_id,source_label,source_host,source_user,source_port,alias,options_json)
          VALUES ('orphan','legacy@example.invalid','missing','legacy','old','old',22,'orphan','[]');
        DELETE FROM security_migrations;")
        .execute(pool).await.unwrap();
    db::migrate(pool).await.unwrap();
    for (table, column) in [
        ("users", "magic_token"),
        ("host_openvpn_configs", "raw_config"),
    ] {
        let names = sqlx::query_scalar::<_, String>(&format!(
            "SELECT name FROM pragma_table_info('{table}')"
        ))
        .fetch_all(pool)
        .await
        .unwrap();
        assert!(!names.contains(&column.into()));
    }
    for table in ["host_openvpn_configs", "assistant_chat_logs"] {
        assert_eq!(
            sqlx::query_scalar::<_, i64>(&format!("SELECT count(*) FROM {table}"))
                .fetch_one(pool)
                .await
                .unwrap(),
            0
        );
    }
    assert!(sqlx::query_scalar::<_, Option<String>>(
        "SELECT archived_at FROM ssh_host_entries WHERE id='orphan'"
    )
    .fetch_one(pool)
    .await
    .unwrap()
    .is_some());
    let token = uuid::Uuid::new_v4().to_string();
    assert!(db::issue_magic_token(pool, OWNER, &token).await.unwrap());
    assert!(
        !db::issue_magic_token(pool, OWNER, &uuid::Uuid::new_v4().to_string())
            .await
            .unwrap()
    );
    let digest: String = sqlx::query_scalar("SELECT digest FROM pending_login WHERE email = ?")
        .bind(OWNER)
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(digest.len(), 64);
    assert_ne!(digest, token);
    let a = uuid::Uuid::new_v4().to_string();
    let b = uuid::Uuid::new_v4().to_string();
    let (one, two) = tokio::join!(
        db::redeem_magic_token(pool, &token, &a, 10, None),
        db::redeem_magic_token(pool, &token, &b, 10, None)
    );
    assert_ne!(one.unwrap().is_some(), two.unwrap().is_some());
    let expired = uuid::Uuid::new_v4().to_string();
    db::issue_magic_token(pool, SECOND, &expired).await.unwrap();
    sqlx::query("UPDATE pending_login SET expires_at=0 WHERE email=?")
        .bind(SECOND)
        .execute(pool)
        .await
        .unwrap();
    assert!(db::redeem_magic_token(pool, &expired, &a, 10, None)
        .await
        .unwrap()
        .is_none());
    sqlx::query("UPDATE sessions SET expires_at=0")
        .execute(pool)
        .await
        .unwrap();
    assert!(db::session_user(pool, &a).await.unwrap().is_none());
    db::migrate(pool).await.unwrap();
}

#[tokio::test]
async fn import_idempotency_transaction_and_preview_diff() {
    let state = test_state().await;
    let source = ssh_import::Source {
        owner: OWNER,
        label: "fixture",
        host: "test",
        user: "operator",
        port: 22,
    };
    let mut tx = state.pool.begin().await.unwrap();
    let docs = [("fixture.ssh","User=operator\nHost alpha beta\n  HostName [2001:db8::1]\n  Port = 2222\n  ProxyJump jump.example.invalid\nHost bare\n  Port 22\nHost *\n  User default\n".into())];
    let (source_a, rows, _) = ssh_import::persist_documents(&mut tx, &source, "fixture", &docs)
        .await
        .unwrap();
    assert_eq!(rows, 3);
    tx.commit().await.unwrap();
    let mut tx = state.pool.begin().await.unwrap();
    let (source_b, _, _) = ssh_import::persist_documents(&mut tx, &source, "fixture", &docs)
        .await
        .unwrap();
    assert_eq!(source_a, source_b);
    tx.commit().await.unwrap();
    let rows = load_host_rows(&state.pool, OWNER, None).await.unwrap();
    assert_eq!(rows.len(), 3);
    let preview = tenant_preview(&rows);
    assert!(preview.config.contains("Host bare\n  HostName bare"));
    assert!(preview.config.contains("HostName 2001:db8::1"));
    assert!(preview.config.contains("ProxyJump jump.example.invalid"));
    let difference = unified_diff(
        "Host obsolete\nHost bare\n  HostName bare\n",
        &preview.config,
    );
    assert!(
        difference.contains("-Host obsolete")
            && difference.contains("+Host alpha")
            && difference.contains(" Host bare")
    );
    assert!(unified_diff(&preview.config, &preview.config).is_empty());

    let before: String = rows
        .iter()
        .find(|row| row.get::<String, _>("alias") == "alpha")
        .unwrap()
        .get("id");
    let mut tx = state.pool.begin().await.unwrap();
    let changed = [("fixture.ssh", docs[0].1.replace("2222", "2223"))];
    ssh_import::persist_documents(&mut tx, &source, "fixture", &changed)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let updated = load_host_rows(&state.pool, OWNER, None).await.unwrap();
    let alpha = updated
        .iter()
        .find(|row| row.get::<String, _>("alias") == "alpha")
        .unwrap();
    assert_eq!(alpha.get::<String, _>("id"), before);
    assert_eq!(alpha.get::<i64, _>("ssh_port"), 2223);

    let mut tx = state.pool.begin().await.unwrap();
    let doc_set = [
        ("valid", "Host new\n".into()),
        ("conditional", "Include other.ssh\n".into()),
    ];
    assert!(
        ssh_import::persist_documents(&mut tx, &source, "fixture", &doc_set)
            .await
            .is_err()
    );
    tx.rollback().await.unwrap();
    let mut tx = state.pool.begin().await.unwrap();
    assert!(ssh_import::persist_documents(
        &mut tx,
        &source,
        "fixture",
        &[("match", "Match host a\n".into())]
    )
    .await
    .is_err());
    tx.rollback().await.unwrap();
    assert_eq!(
        load_host_rows(&state.pool, OWNER, None)
            .await
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn platform_network_fixtures_preserve_family_scope_and_state() {
    let ip = "2: eth0@if7: <BROADCAST,UP,LOWER_UP> mtu 1500 state UP\n    link/ether 02:00:00:00:00:02 brd ff:ff:ff:ff:ff:ff\n    inet 192.0.2.150/25 scope global dynamic eth0\n3: tun0: <POINTOPOINT,UP> mtu 1500 state UNKNOWN\n";
    for platform in ["linux", "openwrt"] {
        let (interfaces, routes) = parse_network(
            platform,
            ip,
            "default via 192.0.2.129 dev eth0 metric 10\n192.0.2.128/25 dev eth0 scope link\n",
            "default dev tun0 metric 80\n",
        )
        .unwrap();
        assert_eq!(interfaces[0].interface_name, "eth0");
        assert_eq!(
            interfaces[0].network_cidr.as_deref(),
            Some("192.0.2.128/25")
        );
        assert_eq!(interfaces[1].link_state, None);
        assert_eq!(routes[1].destination, "192.0.2.128/25");
        assert_eq!(routes[2].ip_family, "ipv6");
        assert_eq!(routes[2].interface_name.as_deref(), Some("tun0"));
    }
    let ifconfig = "en0: flags=8863<UP,BROADCAST,RUNNING,SIMPLEX,MULTICAST> mtu 1500\n\tinet 192.0.2.140 netmask 0xffffff80 broadcast 192.0.2.255\n\tstatus: inactive\nutun4: flags=8051<UP,POINTOPOINT,RUNNING,MULTICAST> mtu 1500\n\tinet6 fe80::4%utun4 prefixlen 64 scopeid 0x6\n";
    let v4 = "Routing tables\nInternet:\nDestination Gateway Flags Netif Expire\ndefault 192.0.2.129 UGScg en0\n";
    let v6 = "Routing tables\nInternet6:\nDestination Gateway Flags Netif Expire\ndefault fe80::1%en0 UGcIg en0\ndefault fe80::2%utun4 UGcIg utun4\n";
    let (ifaces, routes) = parse_network("macos", ifconfig, v4, v6).unwrap();
    assert_eq!(ifaces[0].admin_up, Some(true));
    assert_eq!(ifaces[0].link_state.as_deref(), Some("inactive"));
    assert_eq!(ifaces[1].admin_up, Some(true));
    assert_eq!(ifaces[1].link_state, None);
    assert_eq!(routes[1].route_scope.as_deref(), Some("en0"));
    assert_eq!(routes[2].route_scope.as_deref(), Some("utun4"));
    assert_eq!(routes[2].ip_family, "ipv6");
    let result = parse_network(
        "windows",
        "Windows IP Configuration\nEthernet adapter Ethernet:\n",
        "IPv4 Route Table\n",
        "IPv6 Route Table\n",
    );
    assert_eq!(outcome(&result), "unsupported");
}

#[test]
fn vpn_schema_marks_service_not_connectivity() {
    let configs = parse_openvpn_inventory("INSTANCE\nmode client\ndev tun\nservice inactive\nINSTANCE\nmode server\nservice active\nCOMPLETE\n").unwrap();
    assert_eq!(configs[0].status.as_deref(), Some("inactive"));
    assert_eq!(configs[1].status.as_deref(), Some("active"));
    assert!(parse_openvpn_inventory("COMPLETE\n").unwrap().is_empty());
    assert!(parse_openvpn_inventory("INSTANCE\nproto udp\n").is_err());
    assert!(parse_openvpn_inventory(
        "INSTANCE\nunsupported-field SYNTHETIC_PLACEHOLDER\nCOMPLETE\n"
    )
    .is_err());
}

fn synthetic_key(byte: u8) -> String {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut blob = vec![0, 0, 0, 11];
    blob.extend(b"ssh-ed25519");
    blob.extend([0, 0, 0, 32]);
    blob.extend([byte; 32]);
    format!("ssh-ed25519 {}", STANDARD.encode(blob))
}

#[tokio::test]
async fn keys_snapshot_revocation_and_no_partial_commit() {
    let state = test_state().await;
    let app = app_router(state.clone());
    let cookie = sign_in(&state, &app, OWNER).await;
    create(&app, &cookie, "alpha", "192.0.2.10").await;
    let rows = load_host_rows(&state.pool, OWNER, None).await.unwrap();
    let a = synthetic_key(1);
    let b = synthetic_key(2);
    let content = format!("restrict,command=\"read only\" {a} first\n{b} second\n");
    store_authorized_keys(&state.pool, OWNER, &rows[0], &content)
        .await
        .unwrap();
    let records =
        sqlx::query("SELECT fingerprint,revoked_at FROM host_authorized_keys ORDER BY public_key")
            .fetch_all(&state.pool)
            .await
            .unwrap();
    assert_eq!(records.len(), 2);
    assert!(records
        .iter()
        .all(|row| row.get::<String, _>("fingerprint").starts_with("SHA256:")));
    assert!(
        store_authorized_keys(&state.pool, OWNER, &rows[0], "unrecognized fixture line")
            .await
            .is_err()
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM host_authorized_keys WHERE revoked_at IS NULL"
        )
        .fetch_one(&state.pool)
        .await
        .unwrap(),
        2
    );
    store_authorized_keys(&state.pool, OWNER, &rows[0], &a)
        .await
        .unwrap();
    let revoked: String = sqlx::query_scalar(
        "SELECT public_key FROM host_authorized_keys WHERE revoked_at IS NOT NULL",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(revoked, b);
    store_authorized_keys(&state.pool, OWNER, &rows[0], &content)
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM host_key_revocations")
            .fetch_one(&state.pool)
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn end_to_end_selected_probe_retains_last_good_and_reports_partial() {
    let mut state = test_state().await;
    let app = app_router(state.clone());
    let cookie = sign_in(&state, &app, OWNER).await;
    create(&app, &cookie, "alpha", "192.0.2.10").await;
    create(&app, &cookie, "unconfigured", "192.0.2.11").await;
    let rows = load_host_rows(&state.pool, OWNER, None).await.unwrap();
    let id: String = rows[0].get("id");
    let unknown: String = rows[1].get("id");
    let profile = crate::probe::Profile {
        owner: OWNER.into(),
        entry_id: id.clone(),
        endpoint: "192.0.2.10".into(),
        user: "operator".into(),
        port: 22,
        alias: "fixture".into(),
        identity_file: "/not-used/fixture".into(),
        known_hosts: "/not-used/known_hosts".into(),
        proxy_jump: None,
        audit_keys: false,
        import_config: false,
    };
    let fixture = [
        ("echo NETWARD_OK".into(),Ok("NETWARD_OK\n".into())),
        ("uname -s".into(),Ok("Linux\n".into())),
        ("cat /etc/os-release".into(),Ok("ID=openwrt\n".into())),
        ("command -v ip >/dev/null || exit 69; ip address".into(),Ok("2: eth0@if7: <UP> mtu 1500 state UP\n    inet 192.0.2.130/25 scope global eth0\n".into())),
        ("ip -4 -o route show table all 2>/dev/null || ip -4 route show table all".into(),Ok("default via 192.0.2.129 dev eth0\n".into())),
        ("ip -6 -o route show table all 2>/dev/null || ip -6 route show table all".into(),Ok("default dev eth0\n".into())),
        (OPENVPN_DISCOVERY_COMMAND.into(),Ok("INSTANCE\nproto udp\nservice inactive\nCOMPLETE\n".into())),
        (OPENWRT_CLIENT_DISCOVERY_COMMAND.into(),Ok("__NETWARD_DHCP_LEASES__\n1735000000 02:00:00:00:00:01 192.0.2.140 client *\n__NETWARD_ODHCPD_LEASES__\n__NETWARD_NEIGH__\n__NETWARD_COMPLETE__\n".into())),
    ].into_iter().collect();
    let fixture = Arc::new(std::sync::Mutex::new(fixture));
    state.authority = Authority {
        profiles: vec![profile],
        fixture: Some(fixture.clone()),
        ..Default::default()
    };
    let app = app_router(state.clone());
    let run = |ids| {
        let app = &app;
        let cookie = &cookie;
        async move {
            let (status, _, body) = call(
                &app,
                Method::POST,
                "/api/ssh-hosts/probe",
                Some(&cookie),
                Some(serde_json::json!({"ids":ids})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let job: serde_json::Value = serde_json::from_str(&body).unwrap();
            let path = format!(
                "/api/ssh-hosts/probe-status?job_id={}",
                job["job_id"].as_str().unwrap()
            );
            for _ in 0..60 {
                let (_, _, body) = call(&app, Method::GET, &path, Some(&cookie), None).await;
                let progress: serde_json::Value = serde_json::from_str(&body).unwrap();
                if progress["status"] == "finished" {
                    return progress;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            panic!("fixture probe not finished");
        }
    };
    let progress = run(vec![id.clone(), unknown.clone()]).await;
    assert_eq!(progress["success"], 1);
    assert_eq!(progress["failed"], 1);
    let before = load_network_inventory(&state.pool, OWNER).await.unwrap();
    assert_eq!(
        before.interfaces[0].network_cidr.as_deref(),
        Some("192.0.2.128/25")
    );
    assert_eq!(before.router_clients[0].router_id, id);
    assert_eq!(before.vpns[0].status.as_deref(), Some("inactive"));
    assert_eq!(
        before.hosts[1]["sections"]["login"]["status"],
        "not_authorized"
    );

    sqlx::raw_sql("CREATE TRIGGER fixture_write_failure BEFORE INSERT ON host_network_routes BEGIN SELECT RAISE(ABORT,'fixture'); END;")
        .execute(&state.pool).await.unwrap();
    fixture
        .lock()
        .unwrap()
        .insert(OPENVPN_DISCOVERY_COMMAND.into(), Err("denied"));
    let progress = run(vec![id.clone()]).await;
    assert_eq!(progress["partial"], 1);
    let after = load_network_inventory(&state.pool, OWNER).await.unwrap();
    assert_eq!(
        after.interfaces[0].captured_at,
        before.interfaces[0].captured_at
    );
    assert_eq!(after.routes.len(), before.routes.len());
    assert_eq!(after.vpns.len(), before.vpns.len());
    assert_eq!(after.hosts[0]["sections"]["network"]["status"], "error");
    assert_eq!(after.hosts[0]["sections"]["vpn"]["status"], "denied");
    assert!(after.hosts[0]["sections"]["vpn"]["good_at"].is_string());
    let exported = export_plantuml(&observed_topology(&after));
    assert!(exported.contains("192.0.2.128/25") && exported.contains("historical"));
    let (_, _, body) = call(&app, Method::GET, "/api/networks", Some(&cookie), None).await;
    assert!(!body.contains("raw_config"));
}

#[tokio::test]
async fn explicit_merge_persists_values_and_keeps_history() {
    let state = test_state().await;
    let app = app_router(state.clone());
    let cookie = sign_in(&state, &app, OWNER).await;
    create(&app, &cookie, "first", "192.0.2.10").await;
    create(&app, &cookie, "second", "192.0.2.11").await;
    let ids: Vec<String> = load_host_rows(&state.pool, OWNER, None)
        .await
        .unwrap()
        .iter()
        .map(|row| row.get("id"))
        .collect();
    let status = call(&app,Method::POST,"/api/ssh-hosts/merge",Some(&cookie),Some(serde_json::json!({
        "ids": ids,
        "merged":{"alias":"selected","host_name":"2001:db8::2","ssh_user":"alternate","ssh_port":2200,"identity_file":"~/.ssh/example","proxy_jump":"bastion"}
    }))).await;
    assert_eq!(status.0, StatusCode::OK, "{}", status.2);
    let rows = load_host_rows(&state.pool, OWNER, None).await.unwrap();
    assert_eq!(rows.len(), 1);
    let preview = tenant_preview(&rows);
    for value in [
        "Host selected",
        "HostName 2001:db8::2",
        "User alternate",
        "Port 2200",
        "IdentityFile ~/.ssh/example",
        "ProxyJump bastion",
    ] {
        assert!(preview.config.contains(value), "missing {value}");
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM ssh_host_entries WHERE archived_at IS NOT NULL"
        )
        .fetch_one(&state.pool)
        .await
        .unwrap(),
        2
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM ssh_merge_members")
            .fetch_one(&state.pool)
            .await
            .unwrap(),
        2
    );
}

#[test]
fn yaml_legacy_inventory_round_trip() {
    let old = include_str!("../../inventory/netward.yaml");
    let inventory: Inventory = serde_yaml::from_str(old).unwrap();
    let output = serde_yaml::to_string(&inventory).unwrap();
    let again: Inventory = serde_yaml::from_str(&output).unwrap();
    assert_eq!(
        serde_json::to_value(&inventory).unwrap(),
        serde_json::to_value(&again).unwrap()
    );
    let example: Inventory = serde_yaml::from_str(Inventory::example_yaml()).unwrap();
    assert!(!example.hosts.is_empty());
}

#[cfg(unix)]
#[test]
fn vpn_emitter_never_transfers_multiline_material() {
    let dir = std::env::temp_dir().join(format!("netward-vpn-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("openvpn/client")).unwrap();
    std::fs::create_dir_all(dir.join("config")).unwrap();
    std::fs::write(dir.join("openvpn/client/fixture.conf"), "client\nproto udp\ndev tun2\nport 1194\n<key>\nSYNTHETIC_MULTILINE_MARKER\nproto tcp\n</key>\nauth-user-pass SYNTHETIC_FILE\nremote private-name.invalid\n").unwrap();
    std::fs::write(dir.join("config/openvpn"), "SYNTHETIC_UCI_CONTENT").unwrap();
    let program = OPENVPN_DISCOVERY_COMMAND
        .replace("/etc/openvpn", dir.join("openvpn").to_str().unwrap())
        .replace(
            "/etc/config/openvpn",
            dir.join("config/openvpn").to_str().unwrap(),
        );
    let program = format!(
        "systemctl() {{ printf 'LoadState=loaded\\nActiveState=inactive\\n'; }}\n{program}"
    );
    let result = std::process::Command::new("/bin/sh")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .arg("-c")
        .arg(program)
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(result.status.success(), "{:?}", result.status);
    let stdout = String::from_utf8(result.stdout).unwrap();
    let parsed = parse_openvpn_inventory(&stdout).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].proto.as_deref(), Some("udp"));
    assert_eq!(parsed[0].status.as_deref(), Some("inactive"));
    assert!(
        !stdout.contains("SYNTHETIC")
            && !stdout.contains("private-name")
            && !stdout.contains("fixture.conf")
    );
}

#[tokio::test]
async fn magic_link_issued_to_test_mailbox_and_consumed() {
    let mut state = test_state().await;
    let mailbox = Arc::new(RwLock::new(Vec::new()));
    state.test_mailbox = Some(mailbox.clone());
    let app = app_router(state.clone());
    let (status, _, body) = call(
        &app,
        Method::POST,
        "/api/auth/magic-link",
        None,
        Some(serde_json::json!({"email":OWNER})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let delivered = mailbox.read().await;
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].0, OWNER);
    let token = delivered[0]
        .1
        .strip_prefix("https://netward.example.invalid/login#token=")
        .unwrap();
    assert!(!body.contains(token) && !body.contains(OWNER));
    let stored: String = sqlx::query_scalar("SELECT digest FROM pending_login")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_ne!(stored, token);
    for expected in [StatusCode::OK, StatusCode::UNAUTHORIZED] {
        let (status, _, _) = call(
            &app,
            Method::POST,
            "/api/auth/verify",
            None,
            Some(serde_json::json!({"token":token})),
        )
        .await;
        assert_eq!(status, expected);
    }
}

#[test]
fn openwrt_dhcp_family_observations_keep_provenance() {
    let leases = "__NETWARD_DHCP_LEASES__\n1770000000 02:00:00:00:00:01 192.0.2.10 fixture-v4 *\n__NETWARD_ODHCPD_LEASES__\nipv6 lease fixture-v6 2001:db8::10/64\n";
    let parsed = parse_openwrt_clients(leases);
    assert_eq!(parsed[0].source, "dhcp-lease");
    assert_eq!(parsed[0].ip_address.as_deref(), Some("192.0.2.10"));
    assert_eq!(parsed[1].source, "odhcpd-lease");
    assert_eq!(parsed[1].ip_address.as_deref(), Some("2001:db8::10"));
    assert!(parsed[1].mac_address.is_none());
}

#[tokio::test]
async fn same_hostname_distinct_ports_and_linux_text_route_tables() {
    let state = test_state().await;
    let app = app_router(state.clone());
    let cookie = sign_in(&state, &app, OWNER).await;
    for (alias, port) in [("router", 22), ("workstation", 2222)] {
        let (status,_,body) = call(&app,Method::POST,"/api/ssh-hosts",Some(&cookie),Some(serde_json::json!({
            "alias":alias, "host_name":"same.example.invalid","ssh_port":port,"ssh_user":"reader",
        }))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let (status, _, body) = call(
        &app,
        Method::GET,
        "/api/ssh-hosts/groups",
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["groups"],
        serde_json::json!([])
    );

    let ip = "2: eth0: <UP> mtu 1500 state UP\n    inet 192.0.2.140/25 scope global eth0\n";
    let v4 = "default via 192.0.2.129 dev eth0 metric 100\ndefault via 198.51.100.1 dev wlan0 metric 200\nlocal 192.0.2.140 dev eth0 table local proto kernel scope host\n";
    let v6 = "2001:db8::/64 dev eth0 proto kernel metric 256\nlocal ::1 dev lo table local proto kernel metric 0\n";
    let (_, routes) = parse_network("linux", ip, v4, v6).unwrap();
    assert_eq!(
        routes
            .iter()
            .filter(|row| row.table_name.as_deref() == Some("main") && row.destination == "default")
            .count(),
        2
    );
    assert_eq!(
        routes
            .iter()
            .filter(|row| row.table_name.as_deref() == Some("local"))
            .count(),
        2
    );
    assert_eq!(
        routes.iter().filter(|row| row.ip_family == "ipv6").count(),
        2
    );
    assert!(!routes
        .iter()
        .any(|row| row.ip_family == "ipv6" && row.destination == "default"));
}

#[tokio::test]
async fn center_revisions_conflicts_isolation_rollback_and_receipts() {
    use serde_json::{json, Value};
    let state = test_state().await;
    let app = app_router(state.clone());
    let first = sign_in(&state, &app, OWNER).await;
    let second = sign_in(&state, &app, SECOND).await;
    let api = "/api/center";
    let entry = json!({"alias":"station","host":"192.0.2.2","source":"fixture","port":8022,"line":3,"archived":false});
    let mut other = entry.clone();
    other["alias"] = json!("STATION");
    other["port"] = json!(22);
    let mut draft = json!({"entries":[entry,other],"base":0,"action":"draft"});
    assert_eq!(
        call(&app, Method::POST, api, Some(&first), Some(draft.clone()))
            .await
            .0,
        StatusCode::OK
    );
    draft["base"] = json!(1);
    draft["action"] = json!("publish");
    assert_eq!(
        call(&app, Method::POST, api, Some(&first), Some(draft.clone()))
            .await
            .0,
        StatusCode::CONFLICT
    );
    draft["entries"][1]["alias"] = json!("build");
    draft["action"] = json!("preview");
    let diff = call(&app, Method::POST, api, Some(&first), Some(draft.clone())).await;
    assert!(
        diff.2.contains("+Host station")
            && diff.2.contains("Port 8022")
            && diff.2.contains("Port 22"),
        "{}",
        diff.2
    );
    draft["action"] = json!("publish");
    assert_eq!(
        call(&app, Method::POST, api, Some(&first), Some(draft.clone()))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, Method::POST, api, Some(&first), Some(draft.clone()))
            .await
            .0,
        StatusCode::CONFLICT
    );
    draft["base"] = json!(2);
    draft["entries"][0]["archived"] = json!(true);
    draft["action"] = json!("draft");
    assert_eq!(
        call(&app, Method::POST, api, Some(&first), Some(draft.clone()))
            .await
            .0,
        StatusCode::OK
    );
    let latest = call(
        &app,
        Method::GET,
        "/api/center?published=true",
        Some(&first),
        None,
    )
    .await;
    let latest: Value = serde_json::from_str(&latest.2).unwrap();
    assert_eq!(latest["revision"], 2);
    assert_eq!(latest["head"], 3);
    assert_eq!(latest["entries"][0]["archived"], false);
    let past = call(
        &app,
        Method::GET,
        "/api/center?revision=2",
        Some(&first),
        None,
    )
    .await;
    let past: Value = serde_json::from_str(&past.2).unwrap();
    draft["base"] = json!(3);
    draft["entries"] = past["entries"].clone();
    draft["action"] = json!("publish");
    assert_eq!(
        call(&app, Method::POST, api, Some(&first), Some(draft))
            .await
            .0,
        StatusCode::OK
    );
    for client in ["alpha", "beta"] {
        assert_eq!(
            call(
                &app,
                Method::POST,
                "/api/center/receipt",
                Some(&first),
                Some(json!({"client":client,"revision":4}))
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
    }
    let a = call(&app, Method::GET, api, Some(&first), None).await;
    let b = call(&app, Method::GET, api, Some(&second), None).await;
    assert!(a.2.contains("alpha") && a.2.contains("beta"));
    assert!(!b.2.contains("alpha") && !b.2.contains("station"));
}

#[tokio::test]
#[ignore = "requires built frontend, CLI and local Playwright installation"]
async fn center_browser_and_cli() {
    let mut state = test_state().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    state.config.public_url = origin.clone();
    let app = app_router(state.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let temp = tempfile::tempdir().unwrap();
    for step in ["browser", "alpha", "beta", "edit", "search", "verify"] {
        let token = uuid::Uuid::new_v4().to_string();
        assert!(db::issue_magic_token(&state.pool, OWNER, &token)
            .await
            .unwrap());
        let mut cmd = if matches!(step, "browser" | "verify") {
            let mut c = Command::new("node");
            c.args(["scripts/center-browser.cjs", &origin, step]);
            c
        } else {
            let mut c = Command::new("target/debug/netward");
            c.args(["center", "--server", &origin]);
            match step {
                "edit" => {
                    c.args(["edit", "station", "--port", "2222"]);
                }
                "search" => {
                    c.args(["search", "station"]);
                }
                _ => {
                    c.args([
                        "sync",
                        "--client",
                        step,
                        "--revision",
                        "2",
                        "--apply",
                        "--directory",
                    ])
                    .arg(temp.path().join(step));
                }
            }
            c
        };
        let mut child = cmd
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use tokio::io::AsyncWriteExt;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(format!("{origin}/login#token={token}\n").as_bytes())
            .await
            .unwrap();
        let result = child.wait_with_output().await.unwrap();
        assert!(result.status.success(), "{step}");
        if step == "search" {
            assert!(String::from_utf8(result.stdout).unwrap().contains("2222"))
        }
    }
    let read =
        |name: &str| std::fs::read_to_string(temp.path().join(name).join("netward.conf")).unwrap();
    assert_eq!(read("alpha"), read("beta"));
    assert!(read("alpha").contains("HostName 192.0.2.9"));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM ssh_receipts")
            .fetch_one(&state.pool)
            .await
            .unwrap(),
        2
    );
    server.abort();
}

#[tokio::test]
async fn device_pairing_scope_expiry_and_minimal_release() {
    use serde_json::json;
    let state = test_state().await;
    let app = app_router(state.clone());
    let a = sign_in(&state, &app, OWNER).await;
    let b = sign_in(&state, &app, SECOND).await;
    let route = "/api/devices";
    let (_, _, issued) = call(
        &app,
        Method::POST,
        route,
        Some(&a),
        Some(json!({"name":"desk"})),
    )
    .await;
    let issued: serde_json::Value = serde_json::from_str(&issued).unwrap();
    let code = issued["code"].as_str().unwrap();
    let hash = content_version(code);
    let digest: String = sqlx::query_scalar("SELECT code_hash FROM sync_devices")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(digest, hash);
    assert!(!call(&app, Method::GET, route, Some(&a), None)
        .await
        .2
        .contains(code));
    assert_eq!(call(&app, Method::GET, route, Some(&b), None).await.2, "[]");
    let mut h = HeaderMap::new();
    h.insert(
        header::AUTHORIZATION,
        format!("Bearer {code}").parse().unwrap(),
    );
    let paired = devices::pair(State(state.clone()), h.clone())
        .await
        .into_response();
    assert_eq!(paired.status(), StatusCode::OK);
    assert_eq!(
        devices::pair(State(state.clone()), h)
            .await
            .into_response()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let token: serde_json::Value =
        serde_json::from_slice(&to_bytes(paired.into_body(), 2048).await.unwrap()).unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(
        header::AUTHORIZATION,
        format!("Bearer {}", token["token"].as_str().unwrap())
            .parse()
            .unwrap(),
    );
    for (cookie, alias) in [(&a, "visible"), (&b, "other")] {
        let row = json!({"alias":alias,"host":"192.0.2.1","source":"private-source","line":10,"archived":false});
        let mut archived = row.clone();
        archived["alias"] = json!("archived-name");
        archived["archived"] = json!(true);
        assert_eq!(
            call(
                &app,
                Method::POST,
                "/api/center",
                Some(cookie),
                Some(json!({"base":0,"action":"publish","entries":[row,archived]}))
            )
            .await
            .0,
            StatusCode::OK
        );
    }
    let report = || Json(serde_json::from_value(json!({"revision":0,"status":"ok"})).unwrap());
    let result = devices::poll(State(state.clone()), headers.clone(), report())
        .await
        .into_response();
    let body =
        String::from_utf8(to_bytes(result.into_body(), 4096).await.unwrap().to_vec()).unwrap();
    assert!(
        body.contains("visible")
            && !body.contains("private-source")
            && !body.contains("archived-name")
            && !body.contains("other")
    );
    sqlx::query("UPDATE sync_devices SET expires=0")
        .execute(&state.pool)
        .await
        .unwrap();
    assert_eq!(
        devices::poll(State(state), headers, report())
            .await
            .into_response()
            .status(),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn local_review_is_draft_only_and_preserves_ipv6_alias() {
    let mut state = test_state().await;
    state.config.review_only = true;
    let app = app_router(state.clone());
    let cookie = sign_in(&state, &app, OWNER).await;
    let mut payload = serde_json::json!({"base":0,"action":"draft","entries":[{"alias":"2001:db8::1","host":"2001:db8::1","source":"local","line":5,"archived":false}]});
    assert_eq!(
        call(
            &app,
            Method::POST,
            "/api/center",
            Some(&cookie),
            Some(payload.clone())
        )
        .await
        .0,
        StatusCode::OK
    );
    payload["base"] = 1.into();
    payload["action"] = "publish".into();
    assert_eq!(
        call(
            &app,
            Method::POST,
            "/api/center",
            Some(&cookie),
            Some(payload)
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, Method::GET, "/api/devices", Some(&cookie), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
}

#[cfg(unix)]
#[tokio::test]
async fn managed_ai_web_desktop_rotation_and_revocation() {
    use serde_json::{json, Value};
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let private = |path: &std::path::Path, mode| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap()
    };
    private(dir.path(), 0o700);
    let path = dir.path().join("openai.json");
    let write = |key: &str| {
        std::fs::write(&path,json!({"owner":OWNER,"key":key,"model":"gpt-4.1-mini","endpoint":"https://api.example.invalid/v1/chat/completions"}).to_string()).unwrap();
        private(&path, 0o600);
    };
    let mut state = test_state().await;
    state.ai.path = Some(path.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    state.ai.mock = Some(format!("http://{}/", listener.local_addr().unwrap()));
    let mock=Router::new().route("/",post(|h:HeaderMap, Json(v):Json<Value>| async move {
        assert_eq!(v["store"],false);
        assert_eq!(v["model"],"gpt-4.1-mini");
        assert!(!v.to_string().contains("synthetic"));
        let pick=match h[header::AUTHORIZATION].to_str().unwrap(){
            "Bearer synthetic-a"=>0,"Bearer synthetic-b"=>2,_=>99
        };
        Json(json!({"choices":[{"message":{"content":json!({"picks":[pick],"extra":"private"}).to_string()}}]}))
    }));
    let task = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    let app = app_router(state.clone());
    let cookie = sign_in(&state, &app, OWNER).await;
    let other = sign_in(&state, &app, SECOND).await;
    let status = |cookie| call(&app, Method::GET, "/api/ai", Some(cookie), None);
    assert!(status(&cookie).await.2.contains("null"));
    write("synthetic-a");
    private(&path, 0o644);
    assert!(status(&cookie).await.2.contains("null"));
    private(&path, 0o600);
    assert!(status(&other).await.2.contains("null"));
    assert_eq!(
        serde_json::from_str::<Value>(&status(&cookie).await.2).unwrap(),
        json!({"model":"gpt-4.1-mini","clients":[]})
    );
    let groups = json!([{"group":0,"choices":[{"id":0,"copies":2},{"id":2,"copies":1}]}]);
    let web = || {
        call(
            &app,
            Method::POST,
            "/api/ai/merge",
            Some(&cookie),
            Some(groups.clone()),
        )
    };
    assert_eq!(web().await.2, r#"{"picks":[0]}"#);
    assert_eq!(web().await.0, StatusCode::TOO_MANY_REQUESTS);
    let (_, _, body) = call(
        &app,
        Method::POST,
        "/api/ai",
        Some(&cookie),
        Some(json!({})),
    )
    .await;
    let code: Value = serde_json::from_str(&body).unwrap();
    let device = |action: &str, token: &str| {
        let req = Request::builder()
            .method(Method::POST)
            .uri(format!("/api/device/ai-{action}"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(groups.to_string()))
            .unwrap();
        app.clone().oneshot(req)
    };
    let pair = device("pair", code["code"].as_str().unwrap())
        .await
        .unwrap();
    let auth: Value =
        serde_json::from_slice(&to_bytes(pair.into_body(), 4096).await.unwrap()).unwrap();
    let token = auth["token"].as_str().unwrap();
    let reset = || *state.ai.next.lock().unwrap() = None;
    write("synthetic-b");
    reset();
    let result = device("merge", token).await.unwrap();
    assert_eq!(
        to_bytes(result.into_body(), 4096).await.unwrap(),
        r#"{"picks":[2]}"#
    );
    write("synthetic-c");
    reset();
    assert_eq!(web().await.0, StatusCode::BAD_GATEWAY);
    let id = auth["id"].as_str().unwrap();
    assert_eq!(
        call(
            &app,
            Method::DELETE,
            &format!("/api/ai/{id}"),
            Some(&cookie),
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        device("merge", token).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    task.abort();
}

async fn seed_host_search(state: &AppState, app: &Router) -> (String, Vec<String>) {
    let cookie = sign_in(state, app, OWNER).await;
    let fixtures: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../scripts/host-search-fixtures.json")).unwrap();
    for (i, row) in fixtures.iter().take(3).enumerate() {
        let result = call(
            app,
            Method::POST,
            "/api/ssh-hosts",
            Some(&cookie),
            Some(serde_json::json!({
                "alias":row["alias"], "host_name":row["host"], "ssh_user":row["user"],
                "ssh_port":row["port"], "source_label":if i == 1 { "fixture-v6" } else { "fixture" },
            })),
        )
        .await;
        assert_eq!(result.0, StatusCode::OK, "{}", result.2);
        sqlx::query("UPDATE ssh_host_entries SET tags_json=? WHERE owner_email=? AND host_name=?")
            .bind(row["tags"].to_string())
            .bind(OWNER)
            .bind(row["host"].as_str())
            .execute(&state.pool)
            .await
            .unwrap();
    }
    let ids = sqlx::query_scalar("SELECT id FROM ssh_host_entries ORDER BY rowid")
        .fetch_all(&state.pool)
        .await
        .unwrap();
    (cookie, ids)
}

#[tokio::test]
async fn host_search_edit_and_archive_keep_scope_history_and_atomicity() {
    let state = test_state().await;
    let app = app_router(state.clone());
    let (cookie, ids) = seed_host_search(&state, &app).await;
    let other = sign_in(&state, &app, SECOND).await;
    let entry = format!("/api/ssh-hosts/entry?id={}", ids[0]);
    for (session, expected) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(other.as_str()), StatusCode::NOT_FOUND),
    ] {
        assert_eq!(
            call(&app, Method::GET, &entry, session, None).await.0,
            expected
        );
    }
    let prev: serde_json::Value =
        serde_json::from_str(&call(&app, Method::GET, &entry, Some(&cookie), None).await.2)
            .unwrap();
    let mut edited = prev.clone();
    edited["ssh_port"] = 2022.into();
    let edit = serde_json::json!({"previous": prev, "edited": edited});
    for (session, expected) in [
        (Some(other.as_str()), StatusCode::CONFLICT),
        (Some(cookie.as_str()), StatusCode::OK),
        (Some(cookie.as_str()), StatusCode::CONFLICT),
    ] {
        assert_eq!(
            call(&app, Method::PUT, &entry, session, Some(edit.clone()))
                .await
                .0,
            expected
        );
    }
    let old: (Option<String>, i64) =
        sqlx::query_as("SELECT archived_at,ssh_port FROM ssh_host_entries WHERE id=?")
            .bind(&ids[0])
            .fetch_one(&state.pool)
            .await
            .unwrap();
    assert!(old.0.is_some());
    assert_eq!(old.1, 22);
    let current: (String, i64, String) = sqlx::query_as("SELECT id,ssh_port,tags_json FROM ssh_host_entries WHERE host_name='192.0.2.10' AND archived_at IS NULL")
        .fetch_one(&state.pool).await.unwrap();
    assert_ne!(current.0, ids[0]);
    assert_eq!((current.1, current.2.as_str()), (2022, "[\"studio\"]"));
    let archive = "/api/ssh-hosts/archive";
    let invalid = serde_json::json!({"ids":[ids[1], "zz-missing"], "archived":true});
    assert_eq!(
        call(&app, Method::POST, archive, Some(&cookie), Some(invalid))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        load_host_rows(&state.pool, OWNER, None)
            .await
            .unwrap()
            .len(),
        3
    );
    let restore = serde_json::json!({"ids":[ids[0]], "archived":false});
    assert_eq!(
        call(&app, Method::POST, archive, Some(&cookie), Some(restore))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        load_host_rows(&state.pool, OWNER, None)
            .await
            .unwrap()
            .len(),
        4
    );
}

#[tokio::test]
#[ignore = "requires built frontend and Chrome with Playwright, or preview mode"]
async fn host_search_browser() {
    let preview = std::env::var("NETWARD_HOST_SEARCH_PREVIEW").as_deref() == Ok("1");
    let port = if preview {
        std::env::var("NETWARD_HOST_SEARCH_PREVIEW_PORT")
            .ok()
            .map(|port| port.parse::<u16>().expect("valid preview port"))
            .unwrap_or(4197)
    } else {
        0
    };
    let listener =
        tokio::net::TcpListener::bind(std::net::SocketAddr::from(([127, 0, 0, 1], port)))
            .await
            .unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let mut state = test_state().await;
    seed_host_search(&state, &app_router(state.clone())).await;
    state.config.public_url = origin.clone();
    let fixture_pool = state.pool.clone();
    let app = app_router(state.clone())
        .route(
            "/__host-search-demo",
            get(move || async move {
                let token = uuid::Uuid::new_v4().to_string();
                db::issue_magic_token(&fixture_pool, OWNER, &token)
                    .await
                    .unwrap();
                axum::response::Redirect::temporary(&format!("/login#token={token}"))
            }),
        )
        .layer(middleware::from_fn(
            |request: Request<Body>, next: middleware::Next| async move {
                let path = request.uri().path();
                let method = request.method();
                let allowed = match *method {
                    Method::GET => matches!(
                        path,
                        "/api/about"
                            | "/api/auth/options"
                            | "/api/me"
                            | "/api/summary"
                            | "/api/inventory"
                            | "/api/networks"
                            | "/api/config/preview"
                            | "/api/problem-reports"
                            | "/api/ssh-hosts/entry"
                            | "/api/ssh-hosts/groups"
                            | "/api/center"
                            | "/api/authorized-keys"
                    ),
                    Method::POST => matches!(
                        path,
                        "/api/auth/verify"
                            | "/api/auth/logout"
                            | "/api/ssh-hosts/merge"
                            | "/api/ssh-hosts/archive"
                    ),
                    Method::PUT => path == "/api/ssh-hosts/entry",
                    _ => false,
                };
                if path.starts_with("/api/") && !allowed {
                    return StatusCode::FORBIDDEN.into_response();
                }
                next.run(request).await
            },
        ));
    if preview {
        println!("Synthetic preview: {origin}/__host-search-demo");
        axum::serve(listener, app).await.unwrap();
        return;
    }
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let status = Command::new("node")
        .args(["scripts/host-search-browser.cjs", "web", &origin])
        .status()
        .await
        .unwrap();
    server.abort();
    assert!(status.success());
}

#[tokio::test]
async fn static_brand_and_favicon_assets_serve_without_spa_fallback() {
    let public_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("frontend/public");
    let dist_dir =
        std::env::temp_dir().join(format!("netward-static-assets-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dist_dir).unwrap();
    let sentinel_html = "<!doctype html><html><body>SPA_FALLBACK_SENTINEL</body></html>";
    std::fs::write(dist_dir.join("index.html"), sentinel_html).unwrap();

    let expected_assets = [
        (
            "favicon.ico",
            &["image/x-icon", "image/vnd.microsoft.icon"][..],
        ),
        ("favicon-16x16.png", &["image/png"][..]),
        ("favicon-32x32.png", &["image/png"][..]),
        ("apple-touch-icon.png", &["image/png"][..]),
        ("icon-192.png", &["image/png"][..]),
        ("icon-512.png", &["image/png"][..]),
        ("brand-icon.png", &["image/png"][..]),
        (
            "site.webmanifest",
            &["application/manifest+json", "application/json"][..],
        ),
    ];

    for (name, _) in expected_assets {
        let src = public_dir.join(name);
        assert!(
            src.is_file(),
            "missing required public asset: {}",
            src.display()
        );
        std::fs::copy(&src, dist_dir.join(name)).unwrap();
    }

    let state = test_state().await;
    let app = app_router_with_dist(state, &dist_dir);

    for (name, allowed_mimes) in expected_assets {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri(format!("/{name}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let (parts, body) = response.into_parts();
        let bytes = to_bytes(body, 2 * 1024 * 1024).await.unwrap();
        assert_eq!(parts.status, StatusCode::OK, "failed to serve /{name}");
        let ct = parts
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            allowed_mimes.iter().any(|mime| ct.starts_with(mime)),
            "unexpected content-type for /{name}: {ct}"
        );
        assert_ne!(
            bytes.as_ref(),
            sentinel_html.as_bytes(),
            "/{name} unexpectedly fell back to index.html"
        );
        assert_eq!(
            bytes.as_ref(),
            std::fs::read(public_dir.join(name)).unwrap().as_slice(),
            "/{name} body mismatch"
        );
    }

    // Unknown non-API path falls back to index.html via not_found_service
    let (status, _, body) = call(&app, Method::GET, "/unknown-spa-view", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, sentinel_html);

    let _ = std::fs::remove_dir_all(&dist_dir);
}

#[tokio::test]
async fn ingress_receipts_require_the_existing_admin_session() {
    let mut state = test_state().await;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("receipts.json");
    std::fs::write(
        &path,
        include_str!("../../tests/fixtures/ingress-snapshots.json"),
    )
    .unwrap();
    state.config.ingress_snapshot_file = Some(path.clone());
    let app = app_router(state.clone());
    let list = "/api/ingress/snapshots";
    let compare = "/api/ingress/diff?before=preview-0&after=preview-1";
    let viewer = sign_in(&state, &app, OWNER).await;
    let admin = sign_in(&state, &app, ADMIN).await;

    assert_eq!(
        call(&app, Method::GET, list, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    for uri in [list, compare] {
        let (status, _, body) = call(&app, Method::GET, uri, Some(&viewer), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(!body.contains("portal.example.test"));
    }
    let (status, headers, body) = call(&app, Method::GET, list, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
    let payload: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(payload["snapshots"][0]["id"], "preview-1");
    assert!(body.contains("synthetic-receipt"));
    assert!(body.contains("not-configured"));

    let (status, _, body) = call(&app, Method::GET, compare, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    let diff: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(diff["changes"].as_array().unwrap().iter().any(|change| {
        change["id"] == "portal-one"
            && change["fields"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("dns"))
    }));
    assert_ne!(
        call(&app, Method::POST, list, Some(&admin), None).await.0,
        StatusCode::OK
    );

    std::fs::write(&path, r#"{"schema":"unknown","snapshots":[]}"#).unwrap();
    let (status, _, body) = call(&app, Method::GET, list, Some(&admin), None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(!body.contains(path.to_str().unwrap()));
}

#[tokio::test]
async fn unconfigured_ingress_returns_empty_inventory() {
    let mut state = test_state().await;
    state.config.ingress_snapshot_file = None;
    let app = app_router(state.clone());
    let admin = sign_in(&state, &app, ADMIN).await;
    let (status, _, body) = call(
        &app,
        Method::GET,
        "/api/ingress/snapshots",
        Some(&admin),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap(),
        serde_json::json!({"configured": false, "snapshots": []})
    );
}

#[tokio::test]
async fn ingress_proposal_workflow_preserves_audit_and_never_applies_live() {
    use serde_json::{json, Value};

    let mut state = test_state().await;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("proposal-fixture.json");
    let mut sample: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/ingress-snapshots.json")).unwrap();
    let base = sample["snapshots"][0]["rows"][0].clone();
    let mut replacement = base.clone();
    replacement["id"] = json!("candidate");
    replacement["path"] = json!("/preview-target");
    replacement["backend"] = json!("synthetic replacement");
    let mut out_of_scope = replacement.clone();
    out_of_scope["id"] = json!("other-network");
    out_of_scope["network"] = json!("other-network");
    sample["snapshots"][0]["rows"] = json!([base, replacement, out_of_scope]);
    sample["snapshots"][0]["id"] = json!("fixture-baseline");
    std::fs::write(&path, sample.to_string()).unwrap();
    state.config.ingress_snapshot_file = Some(path.clone());
    state.config.ingress_synthetic = true;
    let app = app_router(state.clone());
    let admin = sign_in(&state, &app, ADMIN).await;
    let user = sign_in(&state, &app, OWNER).await;
    let api = "/api/ingress/proposals";
    let input = |version: &str, target: &str| {
        Some(json!({"snapshot_id":version, "route_id":"portal-one", "replacement_route_id":target}))
    };
    assert_eq!(
        call(&app, Method::GET, api, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(
            &app,
            Method::POST,
            api,
            Some(&user),
            input("fixture-baseline", "candidate")
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::POST,
            api,
            Some(&admin),
            input("fixture-baseline", "other-network")
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        call(
            &app,
            Method::POST,
            api,
            Some(&admin),
            input("older", "candidate")
        )
        .await
        .0,
        StatusCode::CONFLICT
    );

    let create = || {
        call(
            &app,
            Method::POST,
            api,
            Some(&admin),
            input("fixture-baseline", "candidate"),
        )
    };
    let (status, _, body) = create().await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let first: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(first["preview"]["after"], "synthetic replacement");
    assert!(first["preview"]["conflicts_after"]
        .as_array()
        .unwrap()
        .is_empty());
    let endpoint = format!("{api}/{}", first["id"].as_str().unwrap());
    let move_to = |revision, action| Some(json!({"expected_revision": revision, "action": action}));
    let (status, _, body) = call(
        &app,
        Method::POST,
        &endpoint,
        Some(&admin),
        move_to(0, "approve"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        call(
            &app,
            Method::POST,
            &endpoint,
            Some(&admin),
            move_to(0, "simulate_healthy")
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let (status, _, body) = call(
        &app,
        Method::POST,
        &endpoint,
        Some(&admin),
        move_to(1, "simulate_unhealthy"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let result: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(result["stage"], "rolled_back");
    assert_eq!(result["effective_backend"], first["preview"]["before"]);
    assert_eq!(
        result["audit"].as_array().unwrap().last().unwrap()["event"],
        "synthetic_baseline_restored"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), sample.to_string());

    let (_, _, body) = create().await;
    let second: Value = serde_json::from_str(&body).unwrap();
    let endpoint = format!("{api}/{}", second["id"].as_str().unwrap());
    assert_eq!(
        call(
            &app,
            Method::POST,
            &endpoint,
            Some(&admin),
            move_to(0, "approve")
        )
        .await
        .0,
        StatusCode::OK
    );
    let mut disabled = state.clone();
    disabled.config.ingress_synthetic = false;
    assert_eq!(
        call(
            &app_router(disabled),
            Method::POST,
            &endpoint,
            Some(&admin),
            move_to(1, "simulate_healthy")
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (status, _, body) = call(
        &app,
        Method::POST,
        &endpoint,
        Some(&admin),
        move_to(1, "simulate_healthy"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["stage"],
        "validated"
    );

    let (_, _, body) = create().await;
    let expired: Value = serde_json::from_str(&body).unwrap();
    let expired_id = expired["id"].as_str().unwrap();
    sqlx::query("UPDATE ingress_proposals SET payload = json_set(payload, '$.expires_at', '2000-01-01T00:00:00Z') WHERE id = ?")
        .bind(expired_id).execute(&state.pool).await.unwrap();
    let (_, _, body) = call(
        &app,
        Method::POST,
        &format!("{api}/{expired_id}"),
        Some(&admin),
        move_to(0, "approve"),
    )
    .await;
    assert!(body.contains("proposal_expired"));

    let (_, _, body) = create().await;
    let stale: Value = serde_json::from_str(&body).unwrap();
    sample["snapshots"][0]["id"] = json!("fixture-new");
    std::fs::write(&path, sample.to_string()).unwrap();
    let (_, _, body) = call(
        &app,
        Method::POST,
        &format!("{api}/{}", stale["id"].as_str().unwrap()),
        Some(&admin),
        move_to(0, "approve"),
    )
    .await;
    assert!(body.contains("stale_baseline"));

    let mut conflicting = sample["snapshots"][0]["rows"][0].clone();
    conflicting["id"] = json!("competing");
    conflicting["backend"] = json!("competing backend");
    sample["snapshots"][0]["rows"]
        .as_array_mut()
        .unwrap()
        .push(conflicting);
    std::fs::write(&path, sample.to_string()).unwrap();
    let (_, _, body) = call(
        &app,
        Method::POST,
        api,
        Some(&admin),
        input("fixture-new", "candidate"),
    )
    .await;
    let conflict: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(conflict["preview"]["conflicts_after"], json!(["competing"]));
    let endpoint = format!("{api}/{}", conflict["id"].as_str().unwrap());
    let (_, _, body) = call(
        &app,
        Method::POST,
        &endpoint,
        Some(&admin),
        move_to(0, "approve"),
    )
    .await;
    assert!(body.contains("route_conflict"));
    assert_eq!(
        call(
            &app,
            Method::POST,
            &endpoint,
            Some(&admin),
            move_to(0, "reject")
        )
        .await
        .0,
        StatusCode::OK
    );

    let (_, _, body) = call(&app, Method::GET, api, Some(&admin), None).await;
    assert!(body.contains("synthetic_baseline_restored") && body.contains("rejected"));
}
