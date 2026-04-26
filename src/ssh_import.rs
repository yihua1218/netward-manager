use crate::config::Config;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use tokio::process::Command;

#[derive(Debug, Clone, Serialize)]
pub struct ImportReport {
    pub owner_email: String,
    pub source_label: String,
    pub source_host: String,
    pub source_user: String,
    pub source_port: u16,
    pub hosts_imported: usize,
    pub keys_imported: usize,
}

#[derive(Debug)]
pub struct ParsedHost {
    pub aliases: Vec<String>,
    pub options: Vec<ParsedOption>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ParsedOption {
    pub key: String,
    pub value: String,
}

#[derive(Debug)]
struct PublicKey {
    path: String,
    key_type: String,
    public_key: String,
    comment: Option<String>,
}

pub async fn import_from_config(
    pool: &SqlitePool,
    config: &Config,
) -> Result<Option<ImportReport>> {
    if !config.initial_ssh_import_on_startup {
        return Ok(None);
    }
    let Some(owner_email) = config.initial_ssh_owner_email.as_deref() else {
        return Err(anyhow!(
            "NETWARD_INITIAL_SSH_OWNER_EMAIL is required when startup SSH import is enabled"
        ));
    };
    import_initial_host(pool, config, owner_email)
        .await
        .map(Some)
}

pub async fn import_initial_host(
    pool: &SqlitePool,
    config: &Config,
    owner_email: &str,
) -> Result<ImportReport> {
    let source_host = config
        .initial_ssh_host
        .clone()
        .unwrap_or_else(|| local_hostname());
    let source_user = config
        .initial_ssh_user
        .clone()
        .unwrap_or_else(|| std::env::var("USER").unwrap_or_else(|_| "unknown".to_string()));
    let source_id = uuid::Uuid::new_v4().to_string();
    let config_paths_json = serde_json::to_string(&config.initial_ssh_config_paths)?;

    sqlx::query(
        "INSERT INTO ssh_import_sources (id, owner_email, source_label, source_host, source_user, source_port, config_paths, key_dir)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(owner_email, source_label, source_host, source_user, source_port)
         DO UPDATE SET config_paths = excluded.config_paths, key_dir = excluded.key_dir, imported_at = CURRENT_TIMESTAMP",
    )
    .bind(&source_id)
    .bind(owner_email)
    .bind(&config.initial_ssh_source_label)
    .bind(&source_host)
    .bind(&source_user)
    .bind(i64::from(config.initial_ssh_port))
    .bind(config_paths_json)
    .bind(&config.initial_ssh_key_dir)
    .execute(pool)
    .await?;

    let source_id: String = sqlx::query_scalar(
        "SELECT id FROM ssh_import_sources WHERE owner_email = ? AND source_label = ? AND source_host = ? AND source_user = ? AND source_port = ?",
    )
    .bind(owner_email)
    .bind(&config.initial_ssh_source_label)
    .bind(&source_host)
    .bind(&source_user)
    .bind(i64::from(config.initial_ssh_port))
    .fetch_one(pool)
    .await?;

    let mut hosts_imported = 0;
    for path in &config.initial_ssh_config_paths {
        if let Some(content) = read_source_file(config, path).await? {
            for host in parse_ssh_config(&content) {
                for alias in &host.aliases {
                    if alias.contains('*') || alias.contains('?') {
                        continue;
                    }
                    sqlx::query(
                        "INSERT INTO ssh_host_entries
                         (id, owner_email, source_id, source_label, source_host, source_user, source_port, alias, host_name, ssh_user, ssh_port, identity_file, proxy_jump, options_json)
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                         ON CONFLICT(owner_email, source_id, alias) DO UPDATE SET
                         host_name = excluded.host_name, ssh_user = excluded.ssh_user, ssh_port = excluded.ssh_port,
                         identity_file = excluded.identity_file, proxy_jump = excluded.proxy_jump, options_json = excluded.options_json,
                         imported_at = CURRENT_TIMESTAMP",
                    )
                    .bind(uuid::Uuid::new_v4().to_string())
                    .bind(owner_email)
                    .bind(&source_id)
                    .bind(&config.initial_ssh_source_label)
                    .bind(&source_host)
                    .bind(&source_user)
                    .bind(i64::from(config.initial_ssh_port))
                    .bind(alias)
                    .bind(parsed_option(&host.options, "hostname"))
                    .bind(parsed_option(&host.options, "user"))
                    .bind(parsed_option(&host.options, "port").and_then(|v| v.parse::<i64>().ok()))
                    .bind(parsed_option(&host.options, "identityfile"))
                    .bind(parsed_option(&host.options, "proxyjump"))
                    .bind(serde_json::to_string(&host.options)?)
                    .execute(pool)
                    .await?;
                    hosts_imported += 1;
                }
            }
        }
    }

    let mut keys_imported = 0;
    for key in read_public_keys(config).await? {
        sqlx::query(
            "INSERT INTO ssh_key_inventory
             (id, owner_email, source_id, source_label, source_host, source_user, source_port, key_path, key_type, public_key, comment, fingerprint)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(owner_email, source_id, key_path) DO UPDATE SET key_type = excluded.key_type,
             public_key = excluded.public_key, comment = excluded.comment, fingerprint = excluded.fingerprint,
             imported_at = CURRENT_TIMESTAMP",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(owner_email)
        .bind(&source_id)
        .bind(&config.initial_ssh_source_label)
        .bind(&source_host)
        .bind(&source_user)
        .bind(i64::from(config.initial_ssh_port))
        .bind(&key.path)
        .bind(&key.key_type)
        .bind(&key.public_key)
        .bind(&key.comment)
        .bind(fingerprint(&key.public_key))
        .execute(pool)
        .await?;
        keys_imported += 1;
    }

    Ok(ImportReport {
        owner_email: owner_email.to_string(),
        source_label: config.initial_ssh_source_label.clone(),
        source_host,
        source_user,
        source_port: config.initial_ssh_port,
        hosts_imported,
        keys_imported,
    })
}

pub fn parse_ssh_config(content: &str) -> Vec<ParsedHost> {
    let mut hosts = Vec::new();
    let mut current: Option<ParsedHost> = None;
    for raw in content.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = split_option(line) else {
            continue;
        };
        if key.eq_ignore_ascii_case("host") {
            if let Some(host) = current.take() {
                hosts.push(host);
            }
            current = Some(ParsedHost {
                aliases: value.split_whitespace().map(|v| v.to_string()).collect(),
                options: Vec::new(),
            });
        } else if let Some(host) = current.as_mut() {
            host.options.push(ParsedOption {
                key: key.to_string(),
                value: value.to_string(),
            });
        }
    }
    if let Some(host) = current {
        hosts.push(host);
    }
    hosts
}

pub fn parsed_option<'a>(options: &'a [ParsedOption], key: &str) -> Option<&'a str> {
    options
        .iter()
        .find(|option| option.key.eq_ignore_ascii_case(key))
        .map(|option| option.value.as_str())
}

fn split_option(line: &str) -> Option<(&str, &str)> {
    let mut parts = line.splitn(2, char::is_whitespace);
    let key = parts.next()?.trim();
    let value = parts.next()?.trim();
    if key.is_empty() || value.is_empty() {
        None
    } else {
        Some((key, value))
    }
}

async fn read_source_file(config: &Config, path: &str) -> Result<Option<String>> {
    if config.initial_ssh_host.is_some() {
        let remote = expand_remote_path(path);
        let output = ssh_command(config, &format!("cat {}", shell_quote(&remote))).await?;
        if output.trim().is_empty() {
            Ok(None)
        } else {
            Ok(Some(output))
        }
    } else {
        let path = expand_local_path(path);
        if tokio::fs::try_exists(&path).await.unwrap_or(false) {
            Ok(Some(tokio::fs::read_to_string(path).await?))
        } else {
            Ok(None)
        }
    }
}

async fn read_public_keys(config: &Config) -> Result<Vec<PublicKey>> {
    if config.initial_ssh_host.is_some() {
        let dir = expand_remote_path(&config.initial_ssh_key_dir);
        let script = format!(
            "find {} -maxdepth 1 -type f -name '*.pub' -print -exec cat {{}} \\;",
            shell_quote(&dir)
        );
        parse_remote_find_output(&ssh_command(config, &script).await?)
    } else {
        let mut out = Vec::new();
        let dir = expand_local_path(&config.initial_ssh_key_dir);
        let mut entries = match tokio::fs::read_dir(&dir).await {
            Ok(entries) => entries,
            Err(_) => return Ok(out),
        };
        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if path.extension().and_then(|v| v.to_str()) != Some("pub") {
                continue;
            }
            if let Ok(content) = tokio::fs::read_to_string(&path).await {
                if let Some(key) = parse_public_key(path.to_string_lossy().as_ref(), &content) {
                    out.push(key);
                }
            }
        }
        Ok(out)
    }
}

fn parse_remote_find_output(output: &str) -> Result<Vec<PublicKey>> {
    let mut keys = Vec::new();
    let mut current_path: Option<String> = None;
    for line in output.lines() {
        if line.ends_with(".pub") && !line.starts_with("ssh-") {
            current_path = Some(line.to_string());
            continue;
        }
        if let Some(path) = current_path.take() {
            if let Some(key) = parse_public_key(&path, line) {
                keys.push(key);
            }
        }
    }
    Ok(keys)
}

fn parse_public_key(path: &str, content: &str) -> Option<PublicKey> {
    let line = content
        .lines()
        .find(|line| line.trim().starts_with("ssh-"))?
        .trim();
    let mut parts = line.split_whitespace();
    let key_type = parts.next()?.to_string();
    let blob = parts.next()?.to_string();
    let comment = parts.collect::<Vec<_>>().join(" ");
    Some(PublicKey {
        path: path.to_string(),
        key_type,
        public_key: format!("{} {}", line.split_whitespace().next()?, blob),
        comment: if comment.is_empty() {
            None
        } else {
            Some(comment)
        },
    })
}

async fn ssh_command(config: &Config, remote_command: &str) -> Result<String> {
    let host = config
        .initial_ssh_host
        .as_deref()
        .ok_or_else(|| anyhow!("missing SSH host"))?;
    let user = config.initial_ssh_user.as_deref().unwrap_or("root");
    let mut cmd = Command::new("ssh");
    cmd.arg("-p")
        .arg(config.initial_ssh_port.to_string())
        .arg("-o")
        .arg("BatchMode=yes");
    if let Some(identity_file) = config.initial_ssh_identity_file.as_deref() {
        cmd.arg("-i").arg(expand_local_path(identity_file));
    }
    cmd.arg(format!("{user}@{host}")).arg(remote_command);
    let output = cmd.output().await?;
    if !output.status.success() {
        return Err(anyhow!(
            "ssh import command failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn fingerprint(public_key: &str) -> Option<String> {
    Some(format!(
        "inline:{}",
        public_key.chars().take(24).collect::<String>()
    ))
}

fn expand_local_path(path: &str) -> PathBuf {
    if let Some(stripped) = path.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return Path::new(&home).join(stripped);
        }
    }
    PathBuf::from(path)
}

fn expand_remote_path(path: &str) -> String {
    path.to_string()
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn local_hostname() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| "localhost".to_string())
}
