use anyhow::{ensure, Context, Result};
use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::HashSet, fs, io::Write, net::IpAddr, path::PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub alias: String,
    pub host: String,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity: Option<String>,
    pub jump: Option<String>,
    pub source: String,
    pub line: u32,
    pub archived: bool,
    pub fallback: Option<IpAddr>,
}
impl Entry {
    pub fn valid(&self) -> bool {
        crate::web::valid_connection(
            if self.alias.parse::<std::net::Ipv6Addr>().is_ok() {
                "ipv6"
            } else {
                &self.alias
            },
            &self.host,
            self.user.as_deref(),
            self.port,
            self.identity.as_deref(),
            self.jump.as_deref(),
        ) && crate::probe::safe_atom(&self.source)
            && self.fallback.is_none_or(|alt| {
                self.jump.is_none() && self.host.parse::<IpAddr>().is_ok_and(|ip| ip != alt)
            })
    }
}

pub fn render(entries: &[Entry]) -> Result<String> {
    let mut aliases = HashSet::new();
    let mut out = String::from("# Managed by Netward v1\n");
    for e in entries.iter().filter(|e| !e.archived) {
        ensure!(e.valid(), "invalid SSH entry");
        let a = &e.alias;
        ensure!(
            aliases.insert(a.to_ascii_lowercase()),
            "重複別名 {a}，請先改名或封存"
        );
        let h = crate::probe::endpoint(&e.host).context("invalid endpoint")?;
        if let Some(alt) = e.fallback {
            let port = e.port.unwrap_or(22);
            // The helper arguments are parsed IP / u16 values, never shell text.
            out.push_str(&format!("\nMatch originalhost {a} exec \"netward reachable {h} {port}\"\n  HostName {h}\nHost {a}\n  HostName {alt}\n  Port {port}\n  HostKeyAlias {a}\n  StrictHostKeyChecking yes\n  ControlPath none\n"));
        } else {
            out.push_str(&format!("\nHost {a}\n  HostName {h}\n"));
            if let Some(port) = e.port {
                out.push_str(&format!("  Port {port}\n"))
            }
        }
        for (k, v) in [
            ("User", &e.user),
            ("IdentityFile", &e.identity),
            ("ProxyJump", &e.jump),
        ] {
            if let Some(v) = v {
                out.push_str(&format!("  {k} {v}\n"))
            }
        }
    }
    out.push_str("\nHost *\n");
    Ok(out)
}

#[derive(Debug, Args)]
pub struct Options {
    /// Trusted HTTPS origin (HTTP only on loopback).
    #[arg(long)]
    server: String,
    /// Ask server to mail a fresh link before reading it from stdin.
    #[arg(long)]
    email: Option<String>,
    #[command(subcommand)]
    action: Action,
}
#[derive(Debug, Subcommand)]
enum Action {
    Search {
        #[arg(default_value = "")]
        query: String,
    },
    Edit {
        alias: String,
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        user: Option<String>,
        #[arg(long)]
        port: Option<u16>,
        #[arg(long)]
        rename: Option<String>,
    },
    Sync {
        #[arg(long)]
        client: String,
        #[arg(long)]
        directory: PathBuf,
        #[arg(long)]
        apply: bool,
        #[arg(long)]
        allow_routing: bool,
        /// Stop if the published version has changed since review.
        #[arg(long)]
        revision: Option<i64>,
    },
}
#[derive(Deserialize)]
struct Snapshot {
    revision: i64,
    entries: Vec<Entry>,
}

pub async fn run(o: Options) -> Result<()> {
    let url = url::Url::parse(&o.server)?;
    ensure!(
        url.scheme() == "https"
            || (url.scheme() == "http"
                && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))),
        "HTTPS required"
    );
    let root = format!("{}/api", url.origin().ascii_serialization());
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(30))
        .build()?;
    if let Some(email) = o.email {
        http.post(format!("{root}/auth/magic-link"))
            .json(&json!({"email":email}))
            .send()
            .await?
            .error_for_status()?;
    }
    eprintln!("請從標準輸入傳入未使用的登入連結（不要在命令列傳入憑證）");
    use std::io::IsTerminal;
    let input = if std::io::stdin().is_terminal() {
        rpassword::read_password()?
    } else {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        line
    };
    let link = url::Url::parse(input.trim()).context("invalid login URL")?;
    ensure!(link.origin() == url.origin(), "wrong server");
    let token = uuid::Uuid::parse_str(
        link.fragment()
            .and_then(|v| v.strip_prefix("token="))
            .context("missing token")?,
    )?;
    let response = http
        .post(format!("{root}/auth/verify"))
        .json(&json!({"token":token}))
        .send()
        .await?
        .error_for_status()?;
    let cookie = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|h| h.to_str().ok()?.split(';').next())
        .find(|v| v.starts_with("netward_session="))
        .context("no session")?;
    let result = execute(&http, &root, cookie, o.action).await;
    let _ = http
        .post(format!("{root}/auth/logout"))
        .header("cookie", cookie)
        .send()
        .await;
    result
}

async fn execute(http: &reqwest::Client, root: &str, cookie: &str, action: Action) -> Result<()> {
    let center = format!("{root}/center");
    let mut data = http
        .get(&center)
        .query(&[("published", matches!(action, Action::Sync { .. }))])
        .header("cookie", cookie)
        .send()
        .await?
        .error_for_status()?
        .json::<Snapshot>()
        .await?;
    match action {
        Action::Search { query } => {
            for e in data.entries {
                let row = serde_json::to_string(&e)?;
                if row.to_lowercase().contains(&query.to_lowercase()) {
                    println!("{row}")
                }
            }
        }
        Action::Edit {
            alias,
            host,
            user,
            port,
            rename,
        } => {
            let mut hits = data
                .entries
                .iter_mut()
                .filter(|e| !e.archived && e.alias.eq_ignore_ascii_case(&alias));
            let e = hits.next().context("unknown alias")?;
            ensure!(hits.next().is_none(), "resolve duplicate in Web first");
            if let Some(v) = host {
                e.host = v
            }
            if let Some(v) = rename {
                e.alias = v
            }
            e.user = user.or(e.user.take());
            e.port = port.or(e.port);
            ensure!(e.valid(), "invalid fields");
            http.post(&center)
                .header("cookie", cookie)
                .json(&json!({"base":data.revision,"action":"draft","entries":data.entries}))
                .send()
                .await?
                .error_for_status()?;
            println!("已儲存草稿，請在 SSH 中心比較並發布");
        }
        Action::Sync {
            client,
            directory,
            apply,
            allow_routing,
            revision,
        } => {
            ensure!(
                data.revision > 0 && crate::probe::safe_atom(&client),
                "no release or invalid client"
            );
            ensure!(
                allow_routing
                    || !data
                        .entries
                        .iter()
                        .any(|e| !e.archived && e.fallback.is_some()),
                "review routing in Web and opt in with --allow-routing"
            );
            ensure!(
                revision.is_none_or(|id| id == data.revision),
                "published version changed, review again"
            );
            let config = render(&data.entries)?;
            println!(
                "v{} → {}",
                data.revision,
                directory.join("netward.conf").display()
            );
            install(&directory, &config, apply)?;
            if apply {
                http.post(format!("{center}/receipt"))
                    .header("cookie", cookie)
                    .json(&json!({"client":client,"revision":data.revision}))
                    .send()
                    .await
                    .context("installed, receipt unavailable")?
                    .error_for_status()
                    .context("installed, receipt rejected")?;
                println!("已寫入並回報版本");
            }
        }
    }
    Ok(())
}

fn install(dir: &std::path::Path, config: &str, apply: bool) -> Result<()> {
    anyhow::ensure!(
        !dir.join(".device.json").exists(),
        "paired directory is managed by auto sync"
    );
    write_fragment(dir, config, apply, None)
}
pub(crate) fn write_fragment(
    dir: &std::path::Path,
    config: &str,
    apply: bool,
    automatic: Option<&str>,
) -> Result<()> {
    let target = dir.join("netward.conf");
    let old = match target.symlink_metadata() {
        Ok(meta) => {
            ensure!(meta.is_file(), "not a regular file");
            let text = fs::read_to_string(&target)?;
            ensure!(
                text.starts_with("# Managed by Netward v1\n"),
                "unmanaged file"
            );
            Some(text)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if old.as_deref() == Some(config) {
        if automatic.is_none() {
            println!("設定相同");
        }
        return Ok(());
    }
    if let Some(expected) = automatic {
        ensure!(
            old.as_deref()
                .map(crate::autosync::checksum)
                .unwrap_or_default()
                == expected,
            "local changes"
        );
    } else {
        println!(
            "{}",
            similar::TextDiff::from_lines(old.as_deref().unwrap_or(""), config)
                .unified_diff()
                .header("installed", "published")
        );
    }
    if !apply {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(config.as_bytes())?;
    temp.as_file().sync_all()?;
    if let Some(old) = old {
        ensure!(fs::read_to_string(&target)? == old, "local config changed");
        let mut previous = tempfile::NamedTempFile::new_in(dir)?;
        previous.write_all(old.as_bytes())?;
        previous.persist(dir.join("netward.previous"))?;
        temp.persist(target)?;
    } else {
        temp.persist_noclobber(target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolated_install_preserves_unmanaged_and_previous() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path();
        let target = dir.join("netward.conf");
        let a = render(&[]).unwrap();
        install(dir, &a, false).unwrap();
        assert!(!target.exists());
        install(dir, &a, true).unwrap();
        let b = format!("{a}# updated\n");
        install(dir, &b, true).unwrap();
        install(dir, &b, true).unwrap();
        assert_eq!(fs::read_to_string(dir.join("netward.previous")).unwrap(), a);
        fs::write(&target, "handwritten").unwrap();
        assert!(install(dir, &a, true).is_err());
        assert_eq!(fs::read_to_string(target).unwrap(), "handwritten");
    }
    #[cfg(unix)]
    #[test]
    fn openssh_resolves_both_routes_without_contacting_hosts() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let helper = t.path().join("netward");
        fs::write(
            &helper,
            "#!/bin/sh\n[ \"$*\" = 'reachable 192.0.2.5 8022' ] && [ \"$FIXTURE\" = lan ]\n",
        )
        .unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        let e:Entry=serde_json::from_value(json!({"alias":"station","host":"192.0.2.5","fallback":"100.64.0.2","port":8022,"user":"tester","source":"fixture","archived":false,"line":1})).unwrap();
        let config = t.path().join("config");
        fs::write(&config, render(&[e]).unwrap()).unwrap();
        for (scenario, host) in [("lan", "192.0.2.5"), ("away", "100.64.0.2")] {
            let out = std::process::Command::new("ssh")
                .env_clear()
                .env("PATH", format!("{}:/usr/bin:/bin", t.path().display()))
                .env("SHELL", "/bin/sh")
                .env("FIXTURE", scenario)
                .args(["-G", "-F"])
                .arg(&config)
                .arg("station")
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let text = String::from_utf8(out.stdout).unwrap();
            for key in [
                format!("hostname {host}"),
                "port 8022".into(),
                "user tester".into(),
                "hostkeyalias station".into(),
                "stricthostkeychecking true".into(),
            ] {
                assert!(
                    text.lines().any(|line| line == key),
                    "missing {key} for {scenario}"
                );
            }
        }
    }
}
