use crate::config::Config;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use sqlx::{Sqlite, SqlitePool, Transaction};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct ImportReport {
    pub owner_email: String,
    pub source_label: String,
    pub source_host: String,
    pub source_user: String,
    pub source_port: u16,
    pub hosts_imported: usize,
    pub keys_imported: usize,
    pub missing_paths: Vec<String>,
    pub omitted_options: Vec<String>,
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
    if config.initial_ssh_host.is_some() {
        return Err(anyhow!(
            "use the dedicated probe profile to import from remote hosts"
        ));
    }
    let source = Source {
        owner: owner_email,
        label: &config.initial_ssh_source_label,
        host: "operator-configured",
        user: "operator-configured",
        port: 22,
    };
    let mut report = ImportReport {
        owner_email: owner_email.into(),
        source_label: source.label.into(),
        source_host: source.host.into(),
        source_user: source.user.into(),
        source_port: 22,
        keys_imported: 0,
        hosts_imported: 0,
        missing_paths: vec![],
        omitted_options: vec![],
    };
    let mut documents = Vec::new();
    for path in &config.initial_ssh_config_paths {
        match tokio::fs::read_to_string(expand_local_path(path)).await {
            Ok(text) => documents.push((path.as_str(), text)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                report.missing_paths.push(path.clone())
            }
            Err(err) => return Err(err.into()),
        }
    }
    if documents.is_empty() {
        return Ok(report);
    }
    let keys = read_public_keys(config).await?;
    let mut tx = pool.begin().await?;
    let (source_id, hosts, omitted) =
        persist_documents(&mut tx, &source, "operator", &documents).await?;
    report.hosts_imported = hosts;
    report.omitted_options = omitted;
    for key in keys {
        let Some(fingerprint) = fingerprint(&key.public_key) else {
            continue;
        };
        report.keys_imported += sqlx::query(
            "INSERT INTO ssh_key_inventory
             (id, owner_email, source_id, source_label, source_host, source_user, source_port, key_path, key_type, public_key, comment, fingerprint)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?)
             ON CONFLICT(owner_email, source_id, key_path) DO UPDATE SET key_type = excluded.key_type,
             public_key = excluded.public_key, comment = NULL, fingerprint = excluded.fingerprint, imported_at = CURRENT_TIMESTAMP")
            .bind(uuid::Uuid::new_v4().to_string()).bind(source.owner).bind(&source_id).bind(source.label)
            .bind(source.host).bind(source.user).bind(source.port).bind(&key.path).bind(&key.key_type)
            .bind(&key.public_key).bind(fingerprint).execute(&mut *tx).await?.rows_affected() as usize;
    }
    tx.commit().await?;
    Ok(report)
}

pub struct Source<'a> {
    pub owner: &'a str,
    pub label: &'a str,
    pub host: &'a str,
    pub user: &'a str,
    pub port: i64,
}

pub async fn persist_documents(
    tx: &mut Transaction<'_, Sqlite>,
    source: &Source<'_>,
    scope: &str,
    documents: &[(&str, String)],
) -> Result<(String, usize, Vec<String>)> {
    use std::collections::BTreeSet;
    let source_id: String = sqlx::query_scalar(
        "INSERT INTO ssh_import_sources (id,owner_email,source_label,source_host,source_user,source_port,config_paths,key_dir)
         VALUES (?,?,?,?,?,?,?,'') ON CONFLICT(owner_email,source_label,source_host,source_user,source_port)
         DO UPDATE SET config_paths = excluded.config_paths, imported_at = CURRENT_TIMESTAMP RETURNING id")
        .bind(uuid::Uuid::new_v4().to_string()).bind(source.owner).bind(source.label)
        .bind(source.host).bind(source.user).bind(source.port)
        .bind(serde_json::to_string(&documents.iter().map(|(path,_)| *path).collect::<Vec<_>>())?)
        .fetch_one(&mut **tx).await?;
    let mut seen = BTreeSet::new();
    let mut warnings = BTreeSet::new();
    let mut written = 0;
    for (path, text) in documents {
        let (hosts, omitted) = parse_safe_config(text)?;
        warnings.extend(omitted.iter().cloned());
        sqlx::query(
            "INSERT INTO ssh_config_documents (id,owner_email,scope,source_label,source_host,source_user,source_port,path,content,host_count,issues_json)
             VALUES (?,?,?,?,?,?,?,?,'',?,?) ON CONFLICT(owner_email,scope,source_label,path) DO UPDATE SET
             content = '', host_count = excluded.host_count, issues_json = excluded.issues_json, captured_at = CURRENT_TIMESTAMP")
            .bind(uuid::Uuid::new_v4().to_string()).bind(source.owner).bind(scope).bind(source.label)
            .bind(source.host).bind(source.user).bind(source.port).bind(path).bind(hosts.len() as i64)
            .bind(serde_json::to_string(&omitted)?).execute(&mut **tx).await?;
        for host in hosts {
            let alias = &host.aliases[0];
            if !seen.insert(alias.to_ascii_lowercase()) {
                return Err(anyhow!("duplicate explicit alias across source documents"));
            }
            let options = &host.options;
            written += sqlx::query(
                "INSERT INTO ssh_host_entries (id,owner_email,source_id,source_label,source_host,source_user,source_port,alias,host_name,ssh_user,ssh_port,identity_file,proxy_jump,options_json)
                 VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(owner_email,source_id,alias) DO UPDATE SET
                 source_label = excluded.source_label, host_name = excluded.host_name, ssh_user = excluded.ssh_user, ssh_port = excluded.ssh_port,
                 identity_file = excluded.identity_file, proxy_jump = excluded.proxy_jump, options_json = excluded.options_json, imported_at = CURRENT_TIMESTAMP")
                .bind(uuid::Uuid::new_v4().to_string()).bind(source.owner).bind(&source_id).bind(source.label)
                .bind(source.host).bind(source.user).bind(source.port).bind(alias)
                .bind(parsed_option(options,"hostname").unwrap_or(alias)).bind(parsed_option(options,"user"))
                .bind(parsed_option(options,"port").and_then(|v| v.parse::<u16>().ok()).map(i64::from))
                .bind(parsed_option(options,"identityfile")).bind(parsed_option(options,"proxyjump"))
                .bind(serde_json::to_string(options)?).execute(&mut **tx).await?.rows_affected() as usize;
        }
    }
    Ok((source_id, written, warnings.into_iter().collect()))
}

fn parse_safe_config(content: &str) -> Result<(Vec<ParsedHost>, Vec<String>)> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut blocks = Vec::new();
    let mut current = ParsedHost {
        aliases: vec!["*".into()],
        options: vec![],
    };
    let mut candidates = BTreeSet::new();
    let mut omitted = BTreeSet::new();
    for raw in content.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (key, value) =
            split_option(line).ok_or_else(|| anyhow!("unsupported SSH config syntax"))?;
        let key = key.to_ascii_lowercase();
        match key.as_str() {
            "include" | "match" => {
                return Err(anyhow!(
                    "Include/Match must be resolved by the operator into an explicit source list"
                ))
            }
            "host" => {
                blocks.push(current);
                let aliases = value
                    .split_whitespace()
                    .map(str::to_ascii_lowercase)
                    .collect::<Vec<_>>();
                if aliases
                    .iter()
                    .any(|alias| alias != "*" && !crate::probe::safe_atom(alias))
                {
                    return Err(anyhow!("unsupported SSH Host pattern"));
                }
                candidates.extend(aliases.iter().filter(|alias| *alias != "*").cloned());
                current = ParsedHost {
                    aliases,
                    options: vec![],
                };
            }
            _ => {
                let safe = match key.as_str() {
                    "hostname" => crate::probe::endpoint(value).is_some(),
                    "user" => crate::probe::safe_atom(value),
                    "port" => value.parse::<u16>().is_ok_and(|v| v > 0),
                    "identityfile" => safe_path(value),
                    "proxyjump" => safe_jump(value),
                    "serveraliveinterval" => value.parse::<u16>().is_ok(),
                    _ => false,
                };
                if safe {
                    current.options.push(ParsedOption {
                        key,
                        value: value.into(),
                    });
                } else {
                    if matches!(
                        key.as_str(),
                        "hostname"
                            | "user"
                            | "port"
                            | "identityfile"
                            | "proxyjump"
                            | "proxycommand"
                            | "canonicalizehostname"
                    ) {
                        return Err(anyhow!(
                            "connection behavior must be represented in explicit SSH inventory"
                        ));
                    }
                    omitted.insert("non_inventory_option_omitted".to_string());
                }
            }
        }
    }
    blocks.push(current);
    let hosts = candidates
        .into_iter()
        .map(|alias| {
            let mut options = BTreeMap::new();
            for block in &blocks {
                if block
                    .aliases
                    .iter()
                    .any(|candidate| candidate == "*" || candidate == &alias)
                {
                    for option in &block.options {
                        options.entry(&option.key).or_insert_with(|| option.clone());
                    }
                }
            }
            ParsedHost {
                aliases: vec![alias],
                options: options.into_values().collect(),
            }
        })
        .collect();
    Ok((hosts, omitted.into_iter().collect()))
}

pub fn safe_path(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 512
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || b"/_-.~".contains(&ch))
}

pub fn safe_jump(value: &str) -> bool {
    if value == "none" {
        return true;
    }
    !value.is_empty()
        && value.len() <= 512
        && value.split(',').all(|jump| {
            let (user, target) = jump
                .split_once('@')
                .map_or((None, jump), |(u, h)| (Some(u), h));
            if user.is_some_and(|u| !crate::probe::safe_atom(u)) {
                return false;
            }
            let (host, port) = if let Some(rest) = target.strip_prefix('[') {
                let Some((host, suffix)) = rest.split_once(']') else {
                    return false;
                };
                (
                    host,
                    suffix.strip_prefix(':').or_else(|| {
                        if suffix.is_empty() {
                            None
                        } else {
                            Some("")
                        }
                    }),
                )
            } else if let Some((host, port)) = target.split_once(':') {
                (host, Some(port))
            } else {
                (target, None)
            };
            crate::probe::endpoint(host).is_some()
                && port.is_none_or(|p| p.parse::<u16>().is_ok_and(|v| v > 0))
        })
}

pub fn parsed_option<'a>(options: &'a [ParsedOption], key: &str) -> Option<&'a str> {
    options
        .iter()
        .find(|option| option.key.eq_ignore_ascii_case(key))
        .map(|option| option.value.as_str())
}

fn split_option(line: &str) -> Option<(&str, &str)> {
    let index = line.find(|ch: char| ch.is_ascii_whitespace() || ch == '=')?;
    let key = &line[..index];
    let value = line[index..].trim_start().trim_start_matches('=').trim();
    (!key.is_empty() && !value.is_empty()).then_some((key, value))
}

async fn read_public_keys(config: &Config) -> Result<Vec<PublicKey>> {
    let mut out = Vec::new();
    if config.initial_ssh_key_dir.is_empty() {
        return Ok(out);
    }
    let dir = expand_local_path(&config.initial_ssh_key_dir);
    let mut entries = match tokio::fs::read_dir(&dir).await {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(err) => return Err(err.into()),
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

fn parse_public_key(path: &str, content: &str) -> Option<PublicKey> {
    let line = content
        .lines()
        .find(|line| line.trim().starts_with("ssh-"))?
        .trim();
    let mut parts = line.split_whitespace();
    let key_type = parts.next()?.to_string();
    let blob = parts.next()?.to_string();
    Some(PublicKey {
        path: path.to_string(),
        key_type,
        public_key: format!("{} {}", line.split_whitespace().next()?, blob),
    })
}

pub fn fingerprint(public_key: &str) -> Option<String> {
    use base64::{
        engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
        Engine,
    };
    use sha2::{Digest, Sha256};
    let mut parts = public_key.split_whitespace();
    let kind = parts.next()?;
    let encoded = parts.next()?;
    let blob = STANDARD
        .decode(encoded)
        .or_else(|_| STANDARD_NO_PAD.decode(encoded))
        .ok()?;
    let size = u32::from_be_bytes(blob.get(..4)?.try_into().ok()?) as usize;
    if blob.get(4..4_usize.checked_add(size)?)? != kind.as_bytes() || blob.len() <= 4 + size {
        return None;
    }
    Some(format!(
        "SHA256:{}",
        STANDARD_NO_PAD.encode(Sha256::digest(blob))
    ))
}

pub fn parse_authorized_key(line: &str) -> Option<(String, String, String)> {
    // Split at unquoted whitespace so command="..." and other options cannot be mistaken for key material.
    let mut tokens = Vec::new();
    let mut start = None;
    let mut quoted = false;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        if ch.is_whitespace() && !quoted && !escaped {
            if let Some(begin) = start.take() {
                tokens.push(&line[begin..index]);
            }
        } else {
            start.get_or_insert(index);
            if escaped {
                escaped = false;
            } else if ch == '\\' && quoted {
                escaped = true;
            } else if ch == '"' {
                quoted = !quoted;
            }
        }
        if tokens.len() >= 3 {
            break;
        }
    }
    if let Some(begin) = start {
        if tokens.len() < 3 {
            tokens.push(&line[begin..]);
        }
    }
    for index in 0..=1 {
        let Some(kind) = tokens.get(index) else {
            continue;
        };
        if !["ssh-", "ecdsa-", "sk-"]
            .iter()
            .any(|prefix| kind.starts_with(prefix))
        {
            continue;
        }
        let Some(blob) = tokens.get(index + 1) else {
            continue;
        };
        let key = format!("{kind} {blob}");
        if let Some(print) = fingerprint(&key) {
            return Some(((*kind).to_string(), key, print));
        }
    }
    None
}

fn expand_local_path(path: &str) -> PathBuf {
    if let Some(stripped) = path.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return Path::new(&home).join(stripped);
        }
    }
    PathBuf::from(path)
}
