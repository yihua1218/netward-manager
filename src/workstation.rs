//! Operator CLI only. SSH configuration comes from OpenSSH on the invoking machine.
mod windows;

use crate::network_observation::{
    parse_interface_observation, parse_os_release_id, parse_route_observation, ExcludedRows,
    ParsedInterface, ParsedRoute, LINUX_ADDRESS_FALLBACK, LINUX_NETWORK, MACOS_NETWORK,
};
use crate::probe::{command_output, endpoint, safe_atom};
use anyhow::{bail, Result};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::{collections::BTreeMap, time::Duration};
use tokio::process::Command;

const CONFIG_TIMEOUT: Duration = Duration::from_secs(5);
const LOCAL_TIMEOUT: Duration = Duration::from_secs(20);
const SSH_TIMEOUT: Duration = Duration::from_secs(120);
const FRAME: &str = "NETWARD/1";
const HOSTNAME_COMMAND: &str =
    "if name=$(hostname 2>/dev/null) && [ -n \"$name\" ]; then printf \"%s\\n\" \"$name\"; else uname -n; fi";

#[derive(Debug, Serialize)]
struct SshEndpoint {
    hostname: String,
    port: u16,
    user: String,
}

#[derive(Serialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
enum Target {
    Local,
    Ssh {
        alias: String,
        endpoint: Option<SshEndpoint>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Ok,
    Empty,
    Partial,
    Missing,
    Unsupported,
    InvalidOutput,
    Error,
    Denied,
    Unavailable,
    ProxyUnsupported,
    ConfigurationError,
    AuthenticationDenied,
    HostKeyUnverified,
    SshRefused,
    ConnectionUnverified,
    OutputLimit,
    Timeout,
}

impl Status {
    fn from_process_error(error: anyhow::Error) -> Self {
        match error.to_string().as_str() {
            "authentication_denied" => Self::AuthenticationDenied,
            "host_key_unverified" => Self::HostKeyUnverified,
            "ssh_refused" => Self::SshRefused,
            "connection_unverified" => Self::ConnectionUnverified,
            "invalid_output" => Self::InvalidOutput,
            "output_limit" => Self::OutputLimit,
            "timeout" => Self::Timeout,
            "missing" => Self::Missing,
            "unsupported" => Self::Unsupported,
            "denied" => Self::Denied,
            _ => Self::Error,
        }
    }

    fn successful(self) -> bool {
        matches!(self, Self::Ok | Self::Empty)
    }
}

#[derive(Serialize)]
struct Section<T> {
    status: Status,
    data: Option<T>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    excluded_rows: ExcludedRows,
    #[serde(skip_serializing_if = "Option::is_none")]
    route_view: Option<MacosRouteView>,
}

impl<T> Section<T> {
    fn unavailable(status: Status) -> Self {
        Self {
            status,
            data: None,
            excluded_rows: BTreeMap::new(),
            route_view: None,
        }
    }

    fn observed(data: T, status: Status) -> Self {
        Self {
            status,
            data: Some(data),
            excluded_rows: BTreeMap::new(),
            route_view: None,
        }
    }
}

#[derive(Serialize)]
struct MacosRouteView {
    command: &'static str,
    scope: &'static str,
    system_wide_completeness: &'static str,
    row_classes: BTreeMap<&'static str, usize>,
}

#[derive(Serialize)]
struct Snapshot {
    #[serde(flatten)]
    target: Target,
    started_at: DateTime<Utc>,
    finished_at: DateTime<Utc>,
    // For SSH, ok means both connection and execution of the collection protocol were observed.
    execution: Status,
    hostname: Section<String>,
    execution_user: Section<String>,
    platform: Section<&'static str>,
    os_release_id: Section<String>,
    interfaces: Section<Vec<ParsedInterface>>,
    ipv4_routes: Section<Vec<ParsedRoute>>,
    ipv6_routes: Section<Vec<ParsedRoute>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    windows: Option<windows::Details>,
}

impl Snapshot {
    fn new(target: Target) -> Self {
        let now = Utc::now();
        Self {
            target,
            started_at: now,
            finished_at: now,
            execution: Status::Unavailable,
            hostname: Section::unavailable(Status::Unavailable),
            execution_user: Section::unavailable(Status::Unavailable),
            platform: Section::unavailable(Status::Unavailable),
            os_release_id: Section::unavailable(Status::Unavailable),
            interfaces: Section::unavailable(Status::Unavailable),
            ipv4_routes: Section::unavailable(Status::Unavailable),
            ipv6_routes: Section::unavailable(Status::Unavailable),
            windows: None,
        }
    }

    fn complete(&self) -> bool {
        [
            self.execution,
            self.hostname.status,
            self.execution_user.status,
            self.platform.status,
            self.interfaces.status,
            self.ipv4_routes.status,
            self.ipv6_routes.status,
        ]
        .into_iter()
        .all(Status::successful)
            && self.windows.as_ref().is_none_or(windows::Details::complete)
    }
}

pub(crate) async fn run(
    local: bool,
    aliases: Vec<String>,
    windows_aliases: Vec<String>,
    json: bool,
) -> Result<()> {
    if !local && aliases.is_empty() && windows_aliases.is_empty() {
        bail!("select --local, --ssh ALIAS or --windows-ssh ALIAS");
    }
    if aliases
        .iter()
        .chain(&windows_aliases)
        .any(|alias| !safe_atom(alias))
    {
        bail!("SSH aliases may contain only ASCII letters, digits, dots, underscores and hyphens and cannot start with a hyphen");
    }

    let script = collection_script();
    let mut snapshots = Vec::new();
    if local {
        snapshots.push(collect_local(&script).await);
    }
    for (targets, force_windows) in [(aliases, false), (windows_aliases, true)] {
        for alias in targets {
            let mut snapshot = Snapshot::new(Target::Ssh {
                alias,
                endpoint: None,
            });
            collect_ssh(&mut snapshot, &script, force_windows).await;
            snapshot.finished_at = Utc::now();
            snapshots.push(snapshot);
        }
    }

    if json {
        println!("{}", serde_json::to_string_pretty(&snapshots)?);
    } else {
        for snapshot in &snapshots {
            print_snapshot(snapshot);
        }
    }
    if snapshots.iter().any(|snapshot| !snapshot.complete()) {
        bail!("one or more workstation snapshots are incomplete");
    }
    Ok(())
}

fn ssh_command() -> Command {
    let mut command = Command::new("/usr/bin/ssh");
    command.env("LC_ALL", "C").arg("-T");
    for option in [
        "StrictHostKeyChecking=yes",
        "UpdateHostKeys=no",
        "KnownHostsCommand=none",
        "VerifyHostKeyDNS=no",
        "NoHostAuthenticationForLocalhost=no",
        "ForwardAgent=no",
        "ForwardX11=no",
        "GSSAPIDelegateCredentials=no",
        "ClearAllForwardings=yes",
        "Tunnel=no",
        "ControlMaster=no",
        "ControlPath=none",
        "PermitLocalCommand=no",
        "RemoteCommand=none",
        "SessionType=default",
        "StdinNull=no",
        "ForkAfterAuthentication=no",
        "CanonicalizeHostname=no",
        "ConnectTimeout=5",
        "ConnectionAttempts=1",
        "LogLevel=ERROR",
    ] {
        command.args(["-o", option]);
    }
    command
}

fn parse_ssh_config(output: &str) -> std::result::Result<SshEndpoint, Status> {
    let fields: BTreeMap<_, _> = output
        .lines()
        .filter_map(|line| line.split_once(' '))
        .collect();
    if ["proxyjump", "proxycommand"].iter().any(|key| {
        fields
            .get(key)
            .is_some_and(|value| !value.eq_ignore_ascii_case("none"))
    }) {
        return Err(Status::ProxyUnsupported);
    }
    let invalid = Status::ConfigurationError;
    let hostname = fields.get("hostname").copied().ok_or(invalid)?;
    if endpoint(hostname).is_none() {
        return Err(invalid);
    }
    let user = fields
        .get("user")
        .copied()
        .filter(|user| {
            !user.is_empty() && !user.chars().any(|ch| ch.is_whitespace() || ch.is_control())
        })
        .ok_or(invalid)?;
    let port = fields
        .get("port")
        .and_then(|port| port.parse::<u16>().ok())
        .filter(|port| *port > 0)
        .ok_or(invalid)?;
    Ok(SshEndpoint {
        hostname: hostname.into(),
        port,
        user: user.into(),
    })
}

#[derive(Clone, Copy)]
enum RemoteProbe {
    Unix,
    Platform,
    Windows,
}

fn remote_command(alias: &str, target: &SshEndpoint, probe: RemoteProbe) -> Command {
    let mut command = ssh_command();
    command
        .args(["-o", "ProxyCommand=none", "-o", "ProxyJump=none", "-o"])
        .arg(format!("HostName={}", target.hostname))
        .arg("-p")
        .arg(target.port.to_string())
        .args(["-l", &target.user, "--", alias]);
    match probe {
        RemoteProbe::Unix => command.arg("sh -s"),
        RemoteProbe::Platform => command.arg("uname -s"),
        RemoteProbe::Windows => command.arg(windows::encoded_command()),
    };
    command
}

async fn collect_local(script: &str) -> Snapshot {
    let mut snapshot = Snapshot::new(Target::Local);
    let result = collect_local_output(script).await;
    snapshot.finished_at = Utc::now();
    match result {
        Ok(output) => decode(&mut snapshot, &output),
        Err(status) => {
            snapshot.execution = status;
            if cfg!(windows) {
                snapshot.platform = Section::observed("windows", Status::Unsupported);
            }
        }
    }
    snapshot
}

async fn collect_local_output(script: &str) -> std::result::Result<String, Status> {
    if !cfg!(unix) {
        return Err(Status::Unsupported);
    }
    let mut command = Command::new("/bin/sh");
    command
        .arg("-s")
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin");
    command_output(&mut command, Some(script), LOCAL_TIMEOUT)
        .await
        .map_err(Status::from_process_error)
}

async fn resolve_ssh(alias: &str) -> std::result::Result<SshEndpoint, Status> {
    if !cfg!(unix) {
        return Err(Status::Unsupported);
    }
    let config = command_output(
        ssh_command().args(["-G", "--", alias]),
        None,
        CONFIG_TIMEOUT,
    )
    .await
    .map_err(|error| match Status::from_process_error(error) {
        Status::Error => Status::ConfigurationError,
        status => status,
    })?;
    parse_ssh_config(&config)
}

fn windows_uname(output: &str) -> bool {
    let name = output.trim();
    name == "Windows_NT"
        || ["MINGW32_NT-", "MINGW64_NT-", "MSYS_NT-", "CYGWIN_NT-"]
            .into_iter()
            .any(|prefix| name.starts_with(prefix) && safe_atom(name))
}

async fn collect_ssh(snapshot: &mut Snapshot, script: &str, force_windows: bool) {
    let Target::Ssh { alias, endpoint } = &mut snapshot.target else {
        unreachable!()
    };
    let alias = alias.clone();
    let resolved = match resolve_ssh(&alias).await {
        Ok(resolved) => resolved,
        Err(status) => {
            snapshot.execution = status;
            return;
        }
    };
    let mut unix = remote_command(&alias, &resolved, RemoteProbe::Unix);
    let mut platform = remote_command(&alias, &resolved, RemoteProbe::Platform);
    let mut powershell = remote_command(&alias, &resolved, RemoteProbe::Windows);
    *endpoint = Some(resolved);
    let mut confirmed_windows = false;
    if !force_windows {
        match command_output(&mut unix, Some(script), SSH_TIMEOUT).await {
            Ok(output) => {
                decode(snapshot, &output);
                confirmed_windows = snapshot.platform.data == Some("windows");
                if !confirmed_windows && snapshot.execution != Status::InvalidOutput {
                    return;
                }
            }
            Err(error) => {
                snapshot.execution = Status::from_process_error(error);
                if !matches!(
                    snapshot.execution,
                    Status::Error | Status::InvalidOutput | Status::Unsupported
                ) {
                    return;
                }
            }
        }
        if !confirmed_windows
            && !command_output(&mut platform, None, SSH_TIMEOUT)
                .await
                .is_ok_and(|output| windows_uname(&output))
        {
            return;
        }
    }
    snapshot.platform = Section::unavailable(Status::Unavailable);
    match command_output(&mut powershell, None, SSH_TIMEOUT).await {
        Ok(output) => windows::decode(snapshot, &output),
        Err(error) => snapshot.execution = Status::from_process_error(error),
    }
    if !force_windows && snapshot.platform.data.is_none() {
        snapshot.platform = Section::observed("windows", Status::Ok);
    }
}

fn collection_script() -> String {
    let linux = network_script(LINUX_NETWORK, ["ip", "ip", "ip"]);
    let macos = network_script(MACOS_NETWORK, ["ifconfig", "netstat", "netstat"]);
    format!(
        r#"export LC_ALL=C
printf '%s\n' '{FRAME}'
section() {{
    name=$1
    shift
    "$@"
    printf '\n%s %s %s\n' '{FRAME}' "$name" "$?"
}}
platform=$(uname -s 2>/dev/null)
platform_status=$?
printf '%s\n%s platform %s\n' "$platform" '{FRAME}' "$platform_status"
section hostname sh -c '{HOSTNAME_COMMAND}'
section user id -un
case "$platform" in
Linux)
    section os_release sh -c '[ -r /etc/os-release ] || exit 44; cat /etc/os-release'
    {linux}
    section interface_addresses sh -c '{LINUX_ADDRESS_FALLBACK} 2>/dev/null'
    ;;
Darwin)
    {macos}
    ;;
esac
printf '%s\n' '{FRAME} done'
"#
    )
}

fn network_script(commands: [&str; 3], tools: [&str; 3]) -> String {
    ["interfaces", "ipv4", "ipv6"]
        .into_iter()
        .zip(commands)
        .zip(tools)
        .map(|((name, command), tool)| {
            format!("section {name} sh -c 'command -v {tool} >/dev/null || exit 69; {command}'\n")
        })
        .collect()
}

fn frames(output: &str) -> Option<BTreeMap<&str, (Status, String)>> {
    let mut frames = BTreeMap::new();
    let mut data = String::new();
    let mut lines = output.lines().skip_while(|line| *line != FRAME);
    lines.next()?;
    for line in lines {
        if line == "NETWARD/1 done" {
            return data.is_empty().then_some(frames);
        }
        if let Some(frame) = line.strip_prefix("NETWARD/1 ") {
            let (section, code) = frame.split_once(' ')?;
            let status = match code.parse::<u8>().ok()? {
                0 => Status::Ok,
                44 => Status::Missing,
                69 => Status::Unsupported,
                77 => Status::Denied,
                _ => Status::Error,
            };
            if frames
                .insert(section, (status, std::mem::take(&mut data)))
                .is_some()
            {
                return None;
            }
        } else {
            data.push_str(line);
            data.push('\n');
        }
    }
    None
}

fn section<T>(
    frames: &BTreeMap<&str, (Status, String)>,
    name: &str,
    parse: impl FnOnce(&str) -> Option<(T, Status)>,
) -> Section<T> {
    match frames.get(name) {
        Some((Status::Ok, data)) => match parse(data) {
            Some((value, status)) => Section::observed(value, status),
            None => Section::unavailable(Status::InvalidOutput),
        },
        Some((status, _)) => Section::unavailable(*status),
        None => Section::unavailable(Status::Missing),
    }
}

fn decode(snapshot: &mut Snapshot, output: &str) {
    let Some(frames) = frames(output) else {
        snapshot.execution = Status::InvalidOutput;
        return;
    };
    snapshot.execution = Status::Ok;
    let identity = |data: &str| {
        let value = data.trim();
        (!value.is_empty() && value.len() <= 255 && !value.chars().any(char::is_control))
            .then(|| (value.to_string(), Status::Ok))
    };
    snapshot.hostname = section(&frames, "hostname", identity);
    snapshot.execution_user = section(&frames, "user", identity);
    snapshot.os_release_id = Section::unavailable(Status::Unsupported);
    snapshot.platform = section(&frames, "platform", |data| {
        Some(match data.trim() {
            "Darwin" => ("macos", Status::Ok),
            name if windows_uname(name) => ("windows", Status::Unsupported),
            "Linux" => {
                snapshot.os_release_id = section(&frames, "os_release", |data| {
                    parse_os_release_id(data)
                        .filter(|id| safe_atom(id))
                        .map(|id| (id, Status::Ok))
                });
                if snapshot.os_release_id.data.as_deref() == Some("openwrt") {
                    ("openwrt", Status::Ok)
                } else {
                    ("linux", Status::Ok)
                }
            }
            _ => ("unknown", Status::Unsupported),
        })
    });
    if snapshot.platform.status != Status::Ok {
        let status = if snapshot.platform.status == Status::Unsupported {
            Status::Unsupported
        } else {
            Status::Unavailable
        };
        snapshot.interfaces.status = status;
        snapshot.ipv4_routes.status = status;
        snapshot.ipv6_routes.status = status;
        return;
    }
    let macos = snapshot.platform.data == Some("macos");
    snapshot.interfaces = match frames.get("interfaces") {
        Some((Status::Ok, data)) => {
            let fallback = frames
                .get("interface_addresses")
                .filter(|(status, _)| *status == Status::Ok)
                .map_or("", |(_, data)| data.as_str());
            let (items, invalid) = parse_interface_observation(data, macos, fallback);
            if items.is_empty() {
                Section::unavailable(Status::InvalidOutput)
            } else {
                observation(items, BTreeMap::from([("invalid_address", invalid)]))
            }
        }
        _ => section(&frames, "interfaces", |_| None),
    };
    for (name, command, target) in [
        ("ipv4", MACOS_NETWORK[1], &mut snapshot.ipv4_routes),
        ("ipv6", MACOS_NETWORK[2], &mut snapshot.ipv6_routes),
    ] {
        *target = match frames.get(name) {
            Some((Status::Ok, data)) => match parse_route_observation(data, name, macos) {
                Ok((routes, excluded)) => observation(routes, excluded),
                Err(_) => Section::unavailable(Status::InvalidOutput),
            },
            _ => section(&frames, name, |_| None),
        };
        if macos {
            let mut row_classes = BTreeMap::new();
            for class in target
                .data
                .iter()
                .flatten()
                .filter_map(|route| route.row_class)
            {
                *row_classes.entry(class).or_default() += 1;
            }
            target.route_view = Some(MacosRouteView {
                command,
                scope: "collector_process_visible",
                system_wide_completeness: "unverified",
                row_classes,
            });
        }
    }
}

fn observation<T>(items: Vec<T>, mut excluded: ExcludedRows) -> Section<Vec<T>> {
    excluded.retain(|_, count| *count > 0);
    let mut section = match (items.is_empty(), excluded.is_empty()) {
        (true, false) => Section::unavailable(Status::InvalidOutput),
        (false, false) => Section::observed(items, Status::Partial),
        (true, true) => Section::observed(items, Status::Empty),
        (false, true) => Section::observed(items, Status::Ok),
    };
    section.excluded_rows = excluded;
    section
}
fn print_snapshot(snapshot: &Snapshot) {
    match &snapshot.target {
        Target::Local => println!("Local workstation"),
        Target::Ssh { alias, endpoint } => {
            println!("SSH alias {alias}");
            if let Some(endpoint) = endpoint {
                println!(
                    "  Endpoint {:?} port {} as {:?}",
                    endpoint.hostname, endpoint.port, endpoint.user
                );
            }
        }
    }
    println!("  {} to {}", snapshot.started_at, snapshot.finished_at);
    println!("  Execution {:?}", snapshot.execution);
    println!(
        "  Hostname {:?} {:?}",
        snapshot.hostname.status, snapshot.hostname.data
    );
    println!(
        "  Execution account {:?} {:?}",
        snapshot.execution_user.status, snapshot.execution_user.data
    );
    println!(
        "  Platform {:?} {:?}",
        snapshot.platform.status, snapshot.platform.data
    );
    println!(
        "  OS release {:?} {:?}",
        snapshot.os_release_id.status, snapshot.os_release_id.data
    );
    if let Some(details) = &snapshot.windows {
        details.print();
    }
    println!("  Interfaces {:?}", snapshot.interfaces.status);
    print_excluded(&snapshot.interfaces.excluded_rows);
    for interface in snapshot.interfaces.data.iter().flatten() {
        println!(
            "    {:?} address={:?} peer={:?} admin_up={:?} link={:?}",
            interface.interface_name,
            interface.ip_cidr,
            interface.peer_cidr,
            interface.admin_up,
            interface.link_state
        );
        if let Some(index) = interface.interface_index {
            println!(
                "      index={index} family={:?} interface_metric={:?} adapter={:?}",
                interface.ip_family, interface.interface_metric, interface.adapter_status
            );
        }
    }
    for (family, routes) in [
        ("IPv4", &snapshot.ipv4_routes),
        ("IPv6", &snapshot.ipv6_routes),
    ] {
        println!("  {family} routes {:?}", routes.status);
        if let Some(view) = &routes.route_view {
            println!("    {} ({})", view.command, view.scope);
            println!(
                "    System-wide completeness {}",
                view.system_wide_completeness
            );
            for (class, count) in &view.row_classes {
                println!("    {class} {count}");
            }
        }
        print_excluded(&routes.excluded_rows);
        for route in routes.data.iter().flatten() {
            println!(
                "    {:?} gateway={:?} zone={:?} interface={:?} scope={:?} table={:?} metric={:?} kind={:?} class={:?} flags={:?} expires={:?} from={:?}",
                route.destination,
                route.gateway_ip.as_ref().or(route.gateway_link.as_ref()),
                route.gateway_zone,
                route.interface_name,
                route.route_scope,
                route.table_name,
                route.metric,
                route.route_kind,
                route.row_class,
                route.flags,
                route.expires_in_seconds,
                route.source_selector,
            );
            if let Some(index) = route.interface_index {
                println!(
                    "      index={index} interface_metric={:?}",
                    route.interface_metric
                );
            }
        }
    }
}

fn print_excluded(rows: &ExcludedRows) {
    for (reason, count) in rows {
        println!("    Excluded {count} ({reason})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_detection_requires_a_recognized_uname() {
        assert!(windows_uname("Windows_NT\r\n"));
        assert!(windows_uname("MSYS_NT-10.0-22631"));
        for output in [
            "Linux",
            "Darwin",
            "Windows_NT\nother",
            "SomethingWindows_NT",
        ] {
            assert!(!windows_uname(output));
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn hostname_uses_uname_when_hostname_is_unavailable() {
        for (hostname_body, expected) in [
            ("printf 'discard-me'; return 127", "fixture-fallback"),
            (":", "fixture-fallback"),
            ("printf 'fixture-primary\\n'", "fixture-primary"),
        ] {
            let shell = format!(
                "hostname() {{ {hostname_body}; }}\nuname() {{ [ \"$1\" = -n ] && printf 'fixture-fallback\\n'; }}\n{HOSTNAME_COMMAND}"
            );
            let mut command = Command::new("/bin/sh");
            command.args(["-c", &shell]);
            let output = command_output(&mut command, None, LOCAL_TIMEOUT)
                .await
                .unwrap();
            assert_eq!(output.trim(), expected);
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn openssh_config_fixture_keeps_ports_and_disables_forwarding() {
        let path = std::env::temp_dir().join(format!("netward-ssh-{}", uuid::Uuid::new_v4()));
        std::fs::write(
            &path,
            "Host fixture-one fixture-two fixture-jump fixture-proxy
  HostName machine.example.invalid
  User observer
  StrictHostKeyChecking no
  VerifyHostKeyDNS yes
  NoHostAuthenticationForLocalhost yes
  ForwardAgent yes
  ForwardX11 yes
  GSSAPIDelegateCredentials yes
  LocalForward 8080 localhost:80
  RemoteForward 9000 localhost:90
  DynamicForward 1080
  ControlMaster auto
  ControlPath /tmp/netward-fixture-socket
  PermitLocalCommand yes
  RemoteCommand echo replaced
  IdentityFile /fixture/not-a-real-key
Host fixture-one
  Port 2201
Host fixture-two
  Port 2202
Host fixture-jump
  ProxyJump jump.example.invalid
Host fixture-proxy
  ProxyCommand false
",
        )
        .unwrap();

        for (alias, expected) in [("fixture-one", 2201), ("fixture-two", 2202)] {
            let mut preflight = ssh_command();
            preflight.args(["-G", "-F"]).arg(&path).args(["--", alias]);
            let raw = command_output(&mut preflight, None, CONFIG_TIMEOUT)
                .await
                .unwrap();
            let endpoint = parse_ssh_config(&raw).unwrap();
            assert_eq!(endpoint.hostname, "machine.example.invalid");
            assert_eq!(endpoint.port, expected);
            assert_eq!(endpoint.user, "observer");

            for (probe, invocation) in [
                (RemoteProbe::Unix, "sh -s"),
                (RemoteProbe::Platform, "uname -s"),
                (
                    RemoteProbe::Windows,
                    "powershell.exe -NoLogo -NoProfile -NonInteractive -EncodedCommand ",
                ),
            ] {
                let actual = remote_command(alias, &endpoint, probe);
                let mut offline = Command::new(actual.as_std().get_program());
                offline
                    .args(["-G", "-F"])
                    .arg(&path)
                    .args(actual.as_std().get_args());
                let effective = command_output(&mut offline, None, CONFIG_TIMEOUT)
                    .await
                    .unwrap();
                for line in [
                    "forwardagent no",
                    "forwardx11 no",
                    "gssapidelegatecredentials no",
                    "nohostauthenticationforlocalhost no",
                    "verifyhostkeydns false",
                    "clearallforwardings yes",
                    "controlmaster false",
                    "permitlocalcommand no",
                    "stricthostkeychecking true",
                    "requesttty false",
                    "tunnel false",
                    "updatehostkeys false",
                ] {
                    assert!(effective.lines().any(|item| item == line), "{line}");
                }
                assert!(!effective
                    .lines()
                    .any(|item| item.starts_with("localforward ")
                        || item.starts_with("remoteforward ")
                        || item.starts_with("dynamicforward ")));
                assert!(actual
                    .as_std()
                    .get_args()
                    .last()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .starts_with(invocation));
            }
            let output = serde_json::to_string(&endpoint).unwrap();
            assert!(!output.contains("not-a-real-key"));
        }
        for alias in ["fixture-jump", "fixture-proxy"] {
            let mut preflight = ssh_command();
            preflight.args(["-G", "-F"]).arg(&path).args(["--", alias]);
            let raw = command_output(&mut preflight, None, CONFIG_TIMEOUT)
                .await
                .unwrap();
            assert_eq!(
                parse_ssh_config(&raw).unwrap_err(),
                Status::ProxyUnsupported
            );
        }
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn openwrt_sections_keep_good_data_when_other_sections_fail() {
        let mut snapshot = Snapshot::new(Target::Local);
        decode(
            &mut snapshot,
            "\
login banner
NETWARD/1
Linux
NETWARD/1 platform 0
fixture-host
NETWARD/1 hostname 0
observer
NETWARD/1 user 0
ID=openwrt
NETWARD/1 os_release 0
2: eth0@if7: <BROADCAST,UP,LOWER_UP> mtu 1500 state UP
    inet 192.0.2.100/24 scope global eth0
NETWARD/1 interfaces 0
default metric 10 nexthop via 192.0.2.2 dev eth1 nexthop via 192.0.2.3 dev eth2
NETWARD/1 ipv4 0
NETWARD/1 ipv6 69
NETWARD/1 done
",
        );
        assert_eq!(snapshot.execution, Status::Ok);
        assert_eq!(snapshot.platform.data, Some("openwrt"));
        assert_eq!(
            snapshot.interfaces.data.as_ref().unwrap()[0].interface_name,
            "eth0"
        );
        assert_eq!(snapshot.ipv6_routes.status, Status::Unsupported);
        assert!(snapshot.ipv6_routes.data.is_none());
        assert_eq!(snapshot.ipv4_routes.data.as_ref().unwrap().len(), 2);
        let json = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(json["ipv4_routes"]["data"][0]["gateway_ip"], "192.0.2.2");
        assert_eq!(json["ipv4_routes"]["data"][1]["gateway_ip"], "192.0.2.3");
        assert!(json["ipv4_routes"]["data"][0].get("raw_line").is_none());
        assert!(!snapshot.complete());
    }

    #[test]
    fn macos_scoped_defaults_and_link_gateways_are_kept() {
        let mut snapshot = Snapshot::new(Target::Local);
        decode(
            &mut snapshot,
            "\
NETWARD/1
Darwin
NETWARD/1 platform 0
fixture-mac
NETWARD/1 hostname 0
observer
NETWARD/1 user 0
en0: flags=8863<UP,BROADCAST,RUNNING> mtu 1500
  inet 192.0.2.100 netmask 0xffffff00
  status: active
NETWARD/1 interfaces 0
Destination Gateway Flags Netif Expire
NETWARD/1 ipv4 0
Destination Gateway Flags Netif Expire
default fe80::1%en0 UGcIg en0
default fe80::1%utun2 UGcIg utun2
default link#4 UCSIg utun3
2001:db8::10 2:0:0:0:0:1 UHLWI en0 251
2001:db8::11 link#4 UHWIi en0
2001:db8::12 fe80::1 UH en0
2001:db8::13 link#4 UHL en0
NETWARD/1 ipv6 0
NETWARD/1 done
",
        );
        assert!(snapshot.complete());
        assert_eq!(snapshot.ipv4_routes.status, Status::Empty);
        let view = snapshot.ipv6_routes.route_view.unwrap();
        assert_eq!(view.scope, "collector_process_visible");
        assert_eq!(view.system_wide_completeness, "unverified");
        assert_eq!(view.command, "netstat -rn -f inet6");
        assert_eq!(view.row_classes["route"], 3);
        assert_eq!(view.row_classes["cloned_link_layer_cache"], 1);
        assert_eq!(view.row_classes["cloned_route"], 1);
        assert_eq!(view.row_classes["host_route"], 1);
        assert_eq!(view.row_classes["link_layer_cache"], 1);
        let routes = snapshot.ipv6_routes.data.unwrap();
        assert_eq!(routes.len(), 7);
        assert_eq!(routes.iter().filter(|route| route.is_default).count(), 3);
        assert_eq!(routes[0].gateway_ip.as_deref(), Some("fe80::1"));
        assert_eq!(routes[0].route_scope.as_deref(), Some("en0"));
        assert_eq!(routes[1].gateway_zone.as_deref(), Some("utun2"));
        assert_eq!(routes[1].interface_name.as_deref(), Some("utun2"));
        assert_eq!(routes[2].gateway_link.as_deref(), Some("link#4"));
    }

    #[test]
    fn missing_invalid_and_failed_are_distinct() {
        let mut snapshot = Snapshot::new(Target::Local);
        decode(
            &mut snapshot,
            "\
NETWARD/1
Linux
NETWARD/1 platform 0
NETWARD/1 interfaces 1
malformed route
NETWARD/1 ipv4 0
NETWARD/1 ipv6 0
NETWARD/1 done
",
        );
        assert_eq!(snapshot.hostname.status, Status::Missing);
        assert_eq!(snapshot.interfaces.status, Status::Error);
        assert_eq!(snapshot.ipv4_routes.status, Status::InvalidOutput);
        assert_eq!(snapshot.ipv6_routes.status, Status::Empty);
        let mut unframed = Snapshot::new(Target::Local);
        decode(&mut unframed, "Microsoft Windows [Version fixture]");
        assert_eq!(unframed.execution, Status::InvalidOutput);
        assert_eq!(unframed.interfaces.status, Status::Unavailable);
    }

    #[test]
    fn busybox_text_recovers_addresses_and_keeps_ipv6_anycast() {
        let mut snapshot = Snapshot::new(Target::Local);
        decode(
            &mut snapshot,
            "\
NETWARD/1
Linux
NETWARD/1 platform 0
fixture-router
NETWARD/1 hostname 0
observer
NETWARD/1 user 0
ID=openwrt
NETWARD/1 os_release 0
2: lan@if7: <BROADCAST,UP,LOWER_UP> mtu 1500 state UP
    inet6 fe80::10%lan/64 scope link
    inet6 2001:db8:1::10 scope global
3: wan: <POINTOPOINT,UP> mtu 1500 state UP
    inet 192.0.2.10 peer 192.0.2.11/24 scope global wan
4: spare: <BROADCAST> mtu 1500 state DOWN
NETWARD/1 interfaces 0
2: lan    inet6 2001:db8:1::10/64 scope global
3: wan    inet6 2001:db8:1::10/128 scope global
NETWARD/1 interface_addresses 0
default via 192.0.2.11 dev wan
NETWARD/1 ipv4 0
default from 2001:db8:1::/64 via fe80::1 dev wan metric 512
anycast 2001:db8:1:: dev lan table local metric 0
anycast fe80:: dev lan table local proto kernel metric 0
local 2001:db8:1::10 dev lan table local metric 0
multicast ff00::/8 dev lan table local metric 256
unreachable 2001:db8:2::/64 dev lo metric 1024
NETWARD/1 ipv6 0
NETWARD/1 done
",
        );
        assert!(snapshot.complete());
        let interfaces = snapshot.interfaces.data.unwrap();
        assert_eq!(interfaces.len(), 4);
        assert_eq!(interfaces[0].ip_cidr.as_deref(), Some("fe80::10/64"));
        assert_eq!(interfaces[1].ip_cidr.as_deref(), Some("2001:db8:1::10/64"));
        assert_eq!(interfaces[2].ip_cidr.as_deref(), Some("192.0.2.10/32"));
        assert_eq!(interfaces[2].peer_cidr.as_deref(), Some("192.0.2.11/24"));
        assert_eq!(interfaces[3].interface_name, "spare");
        assert!(interfaces[3].ip_cidr.is_none());
        let routes = snapshot.ipv6_routes.data.unwrap();
        assert_eq!(routes.len(), 6);
        assert_eq!(
            routes[0].source_selector.as_deref(),
            Some("2001:db8:1::/64")
        );
        let anycast = &routes[1..3];
        assert!(anycast
            .iter()
            .all(|route| route.route_kind.as_deref() == Some("anycast")
                && route.table_name.as_deref() == Some("local")
                && !route.is_default));
    }

    #[test]
    fn macos_preserves_link_info_and_counts_unparsed_rows() {
        let (routes, excluded) = parse_route_observation(
            "\
Routing tables

Internet6:
Destination Gateway Flags Netif Expire
2001:db8::10 2:0:0:0:0:1 UHLWI en0 251
fe80::4%utun9 link#12 UHLWI utun9
malformed link#12 UHLWI utun9
short-row
",
            "ipv6",
            true,
        )
        .unwrap();
        assert_eq!(routes.len(), 2);
        assert_eq!(routes[0].flags.as_deref(), Some("UHLWI"));
        assert_eq!(routes[0].gateway_link.as_deref(), Some("2:0:0:0:0:1"));
        assert_eq!(routes[0].expires_in_seconds, Some(251));
        assert_eq!(routes[1].route_scope.as_deref(), Some("utun9"));
        assert_eq!(excluded.get("unrecognized_destination"), Some(&1));
        assert_eq!(excluded.get("missing_route_columns"), Some(&1));
        let section = observation(routes, excluded);
        assert_eq!(section.status, Status::Partial);
        assert_eq!(
            serde_json::to_value(section).unwrap()["excluded_rows"]["missing_route_columns"],
            1
        );
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    #[ignore = "reads live macOS routes; prints aggregate counts only"]
    async fn macos_same_sample_route_completeness() {
        use std::collections::BTreeSet;

        let output = collect_local_output(&collection_script()).await.unwrap();
        let native = frames(&output).unwrap();
        let mut snapshot = Snapshot::new(Target::Local);
        decode(&mut snapshot, &output);
        let interfaces = snapshot.interfaces.data.as_ref().unwrap();
        let interfaces = interfaces
            .iter()
            .map(|item| &item.interface_name)
            .collect::<BTreeSet<_>>();
        println!("macOS unique interfaces: {}", interfaces.len());
        for (name, parsed) in [
            ("ipv4", snapshot.ipv4_routes),
            ("ipv6", snapshot.ipv6_routes),
        ] {
            let (_, raw) = &native[name];
            let mut lines = raw
                .lines()
                .skip_while(|line| !line.starts_with("Destination"));
            let header = lines.next().unwrap().split_whitespace().collect::<Vec<_>>();
            let iface_column = header.iter().position(|&word| word == "Netif").unwrap();
            let flags_column = header.iter().position(|&word| word == "Flags").unwrap();
            let mut native_defaults = BTreeMap::new();
            let mut link_info_rows = 0;
            let native_rows = lines
                .filter(|line| !line.trim().is_empty())
                .collect::<Vec<_>>();
            for line in &native_rows {
                let fields = line.split_whitespace().collect::<Vec<_>>();
                link_info_rows += usize::from(fields[flags_column].contains('L'));
                if fields[0] == "default" {
                    *native_defaults.entry(fields[iface_column]).or_insert(0) += 1;
                }
            }
            let view = parsed.route_view.unwrap();
            assert_eq!(view.system_wide_completeness, "unverified");
            let routes = parsed.data.unwrap();
            let mut defaults = BTreeMap::new();
            for route in routes.iter().filter(|route| route.is_default) {
                *defaults
                    .entry(route.interface_name.as_deref().unwrap())
                    .or_insert(0) += 1;
            }
            let excluded = parsed.excluded_rows.values().sum::<usize>();
            println!("{name}: native={}, CLI={}, link info={link_info_rows}, defaults={}, excluded={excluded}",
                native_rows.len(), routes.len(), native_defaults.values().sum::<usize>());
            assert_eq!(parsed.status, Status::Ok);
            assert_eq!(excluded, 0);
            assert_eq!(native_rows.len(), routes.len());
            assert_eq!(routes.len(), view.row_classes.values().sum::<usize>());
            assert!(native_rows
                .iter()
                .zip(&routes)
                .all(|(line, route)| *line == route.raw_line));
            assert!(
                defaults == native_defaults,
                "default interface counts differ"
            );
            assert_eq!(
                link_info_rows,
                routes
                    .iter()
                    .filter(|route| route
                        .flags
                        .as_deref()
                        .is_some_and(|flags| flags.contains('L')))
                    .count()
            );
        }
    }
}
