use crate::managed::{render, write_fragment, Entry};
use anyhow::{ensure, Context, Result};
use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{IsTerminal, Write},
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Debug, Args)]
pub struct Options {
    /// Private directory dedicated to one paired device.
    #[arg(long)]
    directory: PathBuf,
    #[command(subcommand)]
    action: Action,
}
#[derive(Debug, Subcommand)]
enum Action {
    Pair {
        #[arg(long)]
        server: String,
        #[arg(long)]
        allow_routing: bool,
    },
    Start {
        #[arg(long,default_value_t=60,value_parser=clap::value_parser!(u64).range(5..=86400))]
        interval: u64,
    },
    Watch {
        #[arg(long,default_value_t=60,value_parser=clap::value_parser!(u64).range(5..=86400))]
        interval: u64,
    },
    Stop,
    Once,
    Status,
}
#[derive(Serialize, Deserialize)]
struct Device {
    origin: String,
    token: String,
    name: String,
    allow_routing: bool,
    revision: i64,
    checksum: String,
}
#[derive(Deserialize)]
struct Release {
    revision: i64,
    entries: Vec<Entry>,
}
#[derive(Deserialize)]
struct Credential {
    token: String,
    name: String,
}

pub fn checksum(s: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(s))
}
fn origin(server: &str) -> Result<String> {
    let url = url::Url::parse(server)?;
    ensure!(
        url.scheme() == "https"
            || (url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))),
        "HTTPS required except numeric loopback"
    );
    Ok(url.origin().ascii_serialization())
}
fn store(dir: &Path, d: &Device, new: bool) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(&serde_json::to_vec(d)?)?;
    file.as_file().sync_all()?;
    let dest = dir.join(".device.json");
    if new {
        file.persist_noclobber(dest)?;
    } else {
        file.persist(dest)?;
    }
    Ok(())
}
fn private(dir: &Path) -> Result<()> {
    ensure!(dir.symlink_metadata()?.is_dir(), "use a private directory");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            dir.metadata()?.permissions().mode() & 0o077 == 0,
            "directory must have mode 0700"
        );
    }
    Ok(())
}
fn lock(dir: &Path) -> Result<fs::File> {
    let f = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(".sync.lock"))?;
    f.try_lock().context("sync already running")?;
    Ok(f)
}

pub async fn run(opts: Options) -> Result<()> {
    let dir = opts.directory;
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()?;
    if let Action::Pair {
        server,
        allow_routing,
    } = opts.action
    {
        let origin = origin(&server)?;
        if !dir.exists() {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.recursive(true).create(&dir)?;
        }
        private(&dir)?;
        ensure!(
            fs::read_dir(&dir)?.next().is_none(),
            "use an empty private directory"
        );
        eprintln!("請貼上 SSH 中心的一次性配對碼");
        let code = if std::io::stdin().is_terminal() {
            rpassword::read_password()?
        } else {
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            line
        };
        let c = http
            .post(format!("{origin}/api/device/pair"))
            .bearer_auth(code.trim())
            .send()
            .await?
            .error_for_status()?
            .json::<Credential>()
            .await?;
        let d = Device {
            origin,
            token: c.token,
            name: c.name,
            allow_routing,
            revision: 0,
            checksum: String::new(),
        };
        store(&dir, &d, true)?;
        println!("{} 已配對。執行 start 開始同步。", d.name);
        return Ok(());
    }
    private(&dir)?;
    let path = dir.join(".device.json");
    ensure!(path.symlink_metadata()?.is_file(), "missing device file");
    let mut d: Device = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(d.origin == origin(&d.origin)?, "invalid device origin");
    let stop = dir.join(".stop");
    let interval = match opts.action {
        Action::Pair { .. } => unreachable!(),
        Action::Stop => {
            let file = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&stop);
            if let Err(e) = file {
                ensure!(
                    e.kind() == std::io::ErrorKind::AlreadyExists,
                    "cannot stop worker"
                );
            }
            println!("已要求停止同步");
            return Ok(());
        }
        Action::Status => {
            println!(
                "{} v{} {}",
                d.name,
                d.revision,
                if lock(&dir).is_ok() {
                    "stopped"
                } else {
                    "running"
                }
            );
            return Ok(());
        }
        Action::Start { interval } => {
            drop(lock(&dir)?);
            if stop.exists() {
                fs::remove_file(&stop)?;
            }
            use std::process::{Command, Stdio};
            let mut c = Command::new(std::env::current_exe()?);
            c.args(["auto", "--directory"])
                .arg(dir.canonicalize()?)
                .args(["watch", "--interval", &interval.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                c.process_group(0);
            }
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                c.creation_flags(0x08000000);
            }
            let mut child = c.spawn()?;
            for _ in 0..50 {
                ensure!(child.try_wait()?.is_none(), "worker exited");
                if lock(&dir).is_err() {
                    println!("背景同步已啟動，每 {interval} 秒檢查一次");
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            anyhow::bail!("worker startup unconfirmed")
        }
        Action::Watch { interval } => Some(interval),
        Action::Once => None,
    };
    let _lock = lock(&dir)?;
    loop {
        if interval.is_some() && stop.exists() {
            return Ok(());
        }
        let result = tick(&http, &dir, &mut d).await;
        let Some(seconds) = interval else {
            return result;
        };
        if let Err(err) = result {
            if err
                .downcast_ref::<reqwest::Error>()
                .and_then(|e| e.status())
                == Some(reqwest::StatusCode::UNAUTHORIZED)
            {
                anyhow::bail!("device authorization expired or revoked")
            }
            eprintln!("同步未完成，稍後重試");
        }
        for _ in 0..seconds {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if stop.exists() {
                return Ok(());
            }
        }
    }
}

async fn poll(http: &reqwest::Client, d: &Device, status: &str) -> Result<Release> {
    Ok(http
        .post(format!("{}/api/device/poll", d.origin))
        .bearer_auth(&d.token)
        .json(&serde_json::json!({"revision":d.revision,"status":status}))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}
async fn tick(http: &reqwest::Client, dir: &Path, d: &mut Device) -> Result<()> {
    let path = dir.join("netward.conf");
    let current = match path.symlink_metadata() {
        Ok(m) if m.is_file() => fs::read_to_string(&path).ok().map(|s| checksum(&s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(String::new()),
        _ => None,
    };
    let drift = current.as_ref() != Some(&d.checksum);
    let release = poll(http, d, if drift { "local_change" } else { "ok" }).await?;
    if release.revision == d.revision {
        ensure!(!drift, "local change");
        return Ok(());
    }
    let status = if release.revision < d.revision {
        "invalid"
    } else if !d.allow_routing && release.entries.iter().any(|e| e.fallback.is_some()) {
        "routing_disabled"
    } else if let Ok(text) = render(&release.entries) {
        if drift && current != Some(checksum(&text)) {
            "local_change"
        } else if write_fragment(dir, &text, true, Some(&d.checksum)).is_err() {
            "write_failed"
        } else {
            let old = (d.revision, d.checksum.clone());
            d.revision = release.revision;
            d.checksum = checksum(&text);
            if store(dir, d, false).is_ok() {
                "ok"
            } else {
                (d.revision, d.checksum) = old;
                "write_failed"
            }
        }
    } else {
        "invalid"
    };
    poll(http, d, status).await?;
    ensure!(status == "ok", "sync paused: {status}");
    Ok(())
}
