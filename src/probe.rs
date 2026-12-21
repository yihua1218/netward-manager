//! Local probe authority is separate from tenant inventory. This module never
//! reads a tenant's identity path, jump expression or SSH options.
use anyhow::{anyhow, Result};
use serde::Deserialize;
use sqlx::{sqlite::SqliteRow, Row};
use std::{net::IpAddr, path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub owner: String,
    pub entry_id: String,
    pub endpoint: String,
    pub user: String,
    pub port: u16,
    pub alias: String,
    pub identity_file: PathBuf,
    pub known_hosts: PathBuf,
    pub proxy_jump: Option<String>,
    #[serde(default)]
    pub audit_keys: bool,
    #[serde(default)]
    pub import_config: bool,
}

#[derive(Clone, Default)]
pub struct Authority {
    pub config: PathBuf,
    pub profiles: Vec<Profile>,
    #[cfg(test)]
    pub fixture: Option<
        std::sync::Arc<
            std::sync::Mutex<
                std::collections::BTreeMap<String, std::result::Result<String, &'static str>>,
            >,
        >,
    >,
}

pub fn safe_atom(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 255
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
}

pub fn endpoint(value: &str) -> Option<String> {
    if let Ok(ip) = value.trim_matches(['[', ']']).parse::<IpAddr>() {
        return Some(ip.to_string());
    }
    safe_atom(value)
        .then(|| value.trim_end_matches('.').to_ascii_lowercase())
        .filter(|v| !v.is_empty())
}

fn jump_chain(value: Option<&str>) -> Option<Vec<&str>> {
    match value {
        None | Some("none") => Some(vec![]),
        Some(value) => {
            let aliases = value.split(',').collect::<Vec<_>>();
            (aliases.len() <= 3 && aliases.iter().all(|alias| safe_atom(alias))).then_some(aliases)
        }
    }
}

async fn validate_jump_config(
    path: &std::path::Path,
    service_ssh: Option<&PathBuf>,
) -> Result<std::collections::BTreeSet<String>> {
    use std::collections::BTreeMap;
    let text = tokio::fs::read_to_string(path).await?;
    let mut blocks = BTreeMap::<String, BTreeMap<String, String>>::new();
    let mut current = None;
    for line in text
        .lines()
        .map(|line| line.split('#').next().unwrap_or("").trim())
        .filter(|line| !line.is_empty())
    {
        let (key, value) = line
            .split_once(char::is_whitespace)
            .ok_or_else(|| anyhow!("invalid dedicated probe config"))?;
        let value = value.trim();
        let key = key.to_ascii_lowercase();
        if key == "host" {
            if !safe_atom(value) || blocks.contains_key(value) {
                return Err(anyhow!("use separate, literal jump Host blocks"));
            }
            blocks.insert(value.to_string(), BTreeMap::new());
            current = Some(value);
            continue;
        }
        let options = current
            .and_then(|alias| blocks.get_mut(alias))
            .ok_or_else(|| anyhow!("dedicated config options need an explicit Host"))?;
        let valid = match key.as_str() {
            "hostname" => endpoint(value).is_some(),
            "user" => safe_atom(value),
            "port" => value.parse::<u16>().is_ok_and(|port| port > 0),
            "identityfile" | "userknownhostsfile" => {
                let file = std::path::Path::new(value);
                file.is_absolute()
                    && crate::ssh_import::safe_path(value)
                    && tokio::fs::metadata(file).await?.is_file()
                    && !service_ssh.is_some_and(|dir| {
                        file.starts_with(dir)
                            || std::fs::canonicalize(file).map_or(true, |p| p.starts_with(dir))
                    })
            }
            "globalknownhostsfile" => value == "/dev/null",
            "stricthostkeychecking" | "identitiesonly" | "batchmode" => value == "yes",
            "identityagent" | "controlpath" => value == "none",
            "forwardagent" | "permitlocalcommand" => value == "no",
            _ => false,
        };
        if !valid || options.insert(key, value.into()).is_some() {
            return Err(anyhow!(
                "unsupported or duplicate dedicated probe SSH option"
            ));
        }
    }
    for options in blocks.values() {
        for name in [
            "hostname",
            "user",
            "identityfile",
            "userknownhostsfile",
            "globalknownhostsfile",
            "stricthostkeychecking",
            "identitiesonly",
            "batchmode",
        ] {
            if !options.contains_key(name) {
                return Err(anyhow!("jump Host lacks required dedicated options"));
            }
        }
    }
    Ok(blocks.into_keys().collect())
}

impl Authority {
    pub async fn load() -> Result<Self> {
        let Some(file) = std::env::var_os("NETWARD_PROBE_PROFILES") else {
            return Ok(Self::default());
        };
        let path = PathBuf::from(file);
        let config = PathBuf::from(
            std::env::var_os("NETWARD_PROBE_SSH_CONFIG")
                .ok_or_else(|| anyhow!("dedicated probe SSH config required"))?,
        );
        if !path.is_absolute()
            || !config.is_absolute()
            || !tokio::fs::metadata(&config).await?.is_file()
        {
            return Err(anyhow!(
                "probe authority requires absolute paths and a dedicated SSH config"
            ));
        }
        let config = tokio::fs::canonicalize(config).await?;
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            if config.starts_with(home.join(".ssh")) {
                return Err(anyhow!(
                    "probe authority may not use the service account SSH directory"
                ));
            }
        }
        let profiles: Vec<Profile> = serde_json::from_slice(&tokio::fs::read(path).await?)
            .map_err(|_| anyhow!("invalid probe profiles"))?;
        let service_ssh = std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".ssh"));
        let jump_aliases = validate_jump_config(&config, service_ssh.as_ref()).await?;
        let mut keys = std::collections::HashSet::new();
        for profile in &profiles {
            for file in [&profile.identity_file, &profile.known_hosts] {
                if !file.is_absolute()
                    || !file.to_str().is_some_and(crate::ssh_import::safe_path)
                    || !tokio::fs::metadata(file).await?.is_file()
                    || service_ssh
                        .as_ref()
                        .is_some_and(|dir| file.starts_with(dir))
                {
                    return Err(anyhow!(
                        "dedicated probe identity and known hosts are required"
                    ));
                }
                if let Some(dir) = service_ssh.as_ref() {
                    if tokio::fs::canonicalize(file).await?.starts_with(dir) {
                        return Err(anyhow!(
                            "dedicated probe files cannot reference the service SSH directory"
                        ));
                    }
                }
            }
            if !safe_atom(&profile.alias)
                || endpoint(&profile.endpoint).is_none()
                || !safe_atom(&profile.user)
                || profile.port == 0
                || uuid::Uuid::parse_str(&profile.entry_id).is_err()
                || !jump_chain(profile.proxy_jump.as_deref()).is_some_and(|aliases| {
                    aliases.iter().all(|alias| jump_aliases.contains(*alias))
                })
                || !keys.insert((&profile.owner, &profile.entry_id))
            {
                return Err(anyhow!("invalid or duplicate probe profile"));
            }
        }
        Ok(Self {
            config,
            profiles,
            ..Self::default()
        })
    }

    pub fn profile(&self, row: &SqliteRow) -> Option<&Profile> {
        let owner: String = row.get("owner_email");
        let id: String = row.get("id");
        let host = row
            .get::<Option<String>, _>("host_name")
            .unwrap_or_else(|| row.get("alias"));
        let user: Option<String> = row.get("ssh_user");
        let port = row.get::<Option<i64>, _>("ssh_port").unwrap_or(22);
        let jump: Option<String> = row.get("proxy_jump");
        let host = endpoint(&host)?;
        self.profiles.iter().find(|p| {
            p.owner == owner
                && p.entry_id == id
                && endpoint(&p.endpoint).as_deref() == Some(&host)
                && user.as_deref() == Some(&p.user)
                && i64::from(p.port) == port
                && jump_chain(p.proxy_jump.as_deref()) == jump_chain(jump.as_deref())
        })
    }

    pub async fn command(&self, row: &SqliteRow, remote: &str) -> Result<String> {
        let profile = self.profile(row).ok_or_else(|| anyhow!("not_authorized"))?;
        #[cfg(test)]
        if let Some(fixture) = &self.fixture {
            return fixture
                .lock()
                .unwrap()
                .get(remote)
                .cloned()
                .unwrap_or(Err("unsupported"))
                .map_err(|reason| anyhow!("{reason}"));
        }
        self.run(profile, remote).await
    }

    async fn run(&self, profile: &Profile, remote: &str) -> Result<String> {
        let host = endpoint(&profile.endpoint).ok_or_else(|| anyhow!("not_authorized"))?;
        let mut command = Command::new("/usr/bin/ssh");
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LC_ALL", "C")
            .arg("-F")
            .arg(&self.config)
            .args([
                "-o",
                "BatchMode=yes",
                "-o",
                "ConnectTimeout=5",
                "-o",
                "ConnectionAttempts=1",
                "-o",
                "StrictHostKeyChecking=yes",
                "-o",
                "GlobalKnownHostsFile=/dev/null",
                "-o",
                "IdentitiesOnly=yes",
                "-o",
                "IdentityAgent=none",
                "-o",
                "ForwardAgent=no",
                "-o",
                "ForwardX11=no",
                "-o",
                "ClearAllForwardings=yes",
                "-o",
                "PermitLocalCommand=no",
                "-o",
                "ControlMaster=no",
                "-o",
                "ControlPath=none",
                "-o",
                "UpdateHostKeys=no",
                "-T",
            ])
            .arg("-o")
            .arg(format!(
                "UserKnownHostsFile=\"{}\"",
                profile.known_hosts.display()
            ))
            .arg("-i")
            .arg(&profile.identity_file)
            .arg("-o")
            .arg(format!(
                "ProxyJump={}",
                profile.proxy_jump.as_deref().unwrap_or("none")
            ))
            .arg("-o")
            .arg(format!("HostName={host}"))
            .arg("-l")
            .arg(&profile.user)
            .arg("-p")
            .arg(profile.port.to_string())
            .arg("--")
            .arg(&profile.alias)
            .arg(remote);
        command_output(&mut command, None, Duration::from_secs(12)).await
    }
}

pub(crate) async fn command_output(
    command: &mut Command,
    input: Option<&str>,
    time_limit: Duration,
) -> Result<String> {
    let mut child = command
        .kill_on_drop(true)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| anyhow!("error"))?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take().ok_or_else(|| anyhow!("error"))?;
    let stderr = child.stderr.take().ok_or_else(|| anyhow!("error"))?;
    let send_input = async {
        if let (Some(mut stdin), Some(input)) = (stdin, input) {
            if let Err(error) = stdin.write_all(input.as_bytes()).await {
                if error.kind() != std::io::ErrorKind::BrokenPipe {
                    return Err(error);
                }
            }
        }
        Ok(())
    };
    let operation = async {
        let mut output = Vec::new();
        let mut diagnostic = Vec::new();
        const LIMIT: u64 = 1024 * 1024;
        let read_stdout = async {
            stdout.take(LIMIT + 1).read_to_end(&mut output).await?;
            if output.len() as u64 > LIMIT {
                return Err(anyhow!("output_limit"));
            }
            Ok(())
        };
        let read_stderr = async {
            stderr.take(8193).read_to_end(&mut diagnostic).await?;
            if diagnostic.len() > 8192 {
                return Err(anyhow!("output_limit"));
            }
            Ok(())
        };
        tokio::try_join!(read_stdout, read_stderr, async { Ok(send_input.await?) })?;
        let status = child.wait().await?;
        match status.code() {
            Some(0) => String::from_utf8(output).map_err(|_| anyhow!("invalid_output")),
            Some(44) => Err(anyhow!("missing")),
            Some(69) => Err(anyhow!("unsupported")),
            Some(77) => Err(anyhow!("denied")),
            Some(255) => {
                let diagnostic = String::from_utf8_lossy(&diagnostic);
                let reason = if diagnostic
                    .lines()
                    .any(|line| line.contains("Permission denied ("))
                {
                    "authentication_denied"
                } else if diagnostic
                    .lines()
                    .any(|line| line == "Host key verification failed.")
                {
                    "host_key_unverified"
                } else if diagnostic.lines().any(|line| {
                    line.starts_with("ssh: connect to host ")
                        && line.ends_with(": Connection refused")
                }) {
                    "ssh_refused"
                } else {
                    "connection_unverified"
                };
                Err(anyhow!("{reason}"))
            }
            _ => Err(anyhow!("error")),
        }
    };
    timeout(time_limit, operation)
        .await
        .map_err(|_| anyhow!("timeout"))?
}
