#[test]
fn helper_uses_only_explicit_loopback_port() {
    let local = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = local.local_addr().unwrap().port().to_string();
    let check = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_netward"))
            .args(["reachable", "127.0.0.1", &port])
            .status()
            .unwrap()
            .success()
    };
    assert!(check());
    drop(local);
    assert!(!check());
}
