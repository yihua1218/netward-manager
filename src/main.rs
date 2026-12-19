mod autosync;
mod backup;
mod config;
mod db;
mod inventory;
mod managed;
mod models;
mod network_observation;
mod probe;
mod ssh_config;
mod ssh_import;
mod topology;
mod web;
mod workstation;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use inventory::{Inventory, InventorySummary};
use similar::TextDiff;
use ssh_config::{render_ssh_config, validate_inventory};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Parser)]
#[command(name = "netward", version, about = "Netward Manager / 網境管家")]
struct Cli {
    #[arg(long, default_value = ".")]
    repo: PathBuf,
    #[arg(long)]
    json: bool,
    #[arg(long, short)]
    verbose: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Manage the same SSH catalog as the Web interface.
    Center(managed::Options),
    /// Pair and run a background SSH configuration subscriber.
    Auto(autosync::Options),
    /// Local OpenSSH Match helper for explicitly configured alternate paths.
    Reachable {
        address: std::net::IpAddr,
        port: u16,
    },
    Init,
    Inventory,
    /// Collect a read-only workstation snapshot from explicitly selected targets.
    Workstation {
        /// Inspect the machine running this CLI.
        #[arg(long)]
        local: bool,
        /// Inspect one OpenSSH alias. Repeat to select more aliases.
        #[arg(long = "ssh", value_name = "ALIAS")]
        aliases: Vec<String>,
        /// Inspect one OpenSSH alias using the Windows collector directly.
        #[arg(long = "windows-ssh", value_name = "ALIAS")]
        windows_aliases: Vec<String>,
    },
    Router,
    Vpn,
    Ssh {
        #[command(subcommand)]
        command: SshCommand,
    },
    Keys,
    Trust,
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    Diff {
        #[arg(long)]
        target: Option<PathBuf>,
    },
    Apply {
        #[arg(long)]
        target: Option<PathBuf>,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        dry_run: bool,
    },
    Server {
        #[arg(long, default_value = "127.0.0.1:4173")]
        bind: String,
    },
}

#[derive(Debug, Subcommand)]
enum SshCommand {
    Preview,
    Validate,
}

#[derive(Debug, Subcommand)]
enum ConfigCommand {
    Preview,
    Validate,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Command::Reachable { address, port } = cli.command {
        let ok = std::net::TcpStream::connect_timeout(
            &std::net::SocketAddr::new(address, port),
            std::time::Duration::from_millis(700),
        )
        .is_ok();
        std::process::exit(if ok { 0 } else { 1 });
    }
    if !matches!(
        cli.command,
        Command::Workstation { .. } | Command::Center(_) | Command::Auto(_)
    ) {
        dotenvy::dotenv().ok();
        tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .init();
    }

    match cli.command {
        Command::Reachable { .. } => unreachable!(),
        Command::Auto(opts) => autosync::run(opts).await,
        Command::Center(opts) => managed::run(opts).await,
        Command::Init => init_repo(&cli.repo).await,
        Command::Inventory => print_summary(&cli.repo, cli.json).await,
        Command::Workstation {
            local,
            aliases,
            windows_aliases,
        } => workstation::run(local, aliases, windows_aliases, cli.json).await,
        Command::Router => print_router_summary(&cli.repo, cli.json).await,
        Command::Vpn => print_vpn_summary(&cli.repo, cli.json).await,
        Command::Ssh { command } => match command {
            SshCommand::Preview => preview_config(&cli.repo).await,
            SshCommand::Validate => validate_cmd(&cli.repo, cli.json).await,
        },
        Command::Keys => print_keys_summary(&cli.repo, cli.json).await,
        Command::Trust => print_trust_summary(&cli.repo, cli.json).await,
        Command::Config { command } => match command {
            ConfigCommand::Preview => preview_config(&cli.repo).await,
            ConfigCommand::Validate => validate_cmd(&cli.repo, cli.json).await,
        },
        Command::Diff { target } => diff_config(&cli.repo, target).await,
        Command::Apply {
            target,
            yes,
            dry_run,
        } => apply_config(&cli.repo, target, yes, dry_run).await,
        Command::Server { bind } => web::serve(cli.repo, &bind).await,
    }
}

async fn init_repo(repo: &Path) -> Result<()> {
    let inv_dir = repo.join("inventory");
    tokio::fs::create_dir_all(&inv_dir).await?;
    let inventory_path = inv_dir.join("netward.yaml");
    if tokio::fs::try_exists(&inventory_path).await? {
        println!("Inventory already exists: {}", inventory_path.display());
        return Ok(());
    }
    tokio::fs::write(&inventory_path, Inventory::example_yaml()).await?;
    println!(
        "Initialized Netward inventory at {}",
        inventory_path.display()
    );
    Ok(())
}

async fn load(repo: &Path) -> Result<Inventory> {
    Inventory::load(repo).await
}

async fn print_summary(repo: &Path, json: bool) -> Result<()> {
    let inv = load(repo).await?;
    let validation = validate_inventory(&inv);
    let summary = InventorySummary::from_inventory(&inv, validation);
    if json {
        println!("{}", serde_json::to_string_pretty(&summary)?);
    } else {
        println!("Networks: {}", summary.networks);
        println!("Routers: {}", summary.routers);
        println!("Hosts: {}", summary.hosts);
        println!("SSH identities: {}", summary.identities);
        println!("VPN profiles: {}", summary.vpn_profiles);
        println!("Trust relationships: {}", summary.trust_relationships);
        println!("Validation issues: {}", summary.validation.issues.len());
    }
    Ok(())
}

async fn validate_cmd(repo: &Path, json: bool) -> Result<()> {
    let inv = load(repo).await?;
    let validation = validate_inventory(&inv);
    if json {
        println!("{}", serde_json::to_string_pretty(&validation)?);
    } else if validation.issues.is_empty() {
        println!("Inventory is valid.");
    } else {
        for issue in &validation.issues {
            println!("[{}] {}", issue.severity, issue.message);
        }
    }
    if validation.has_errors() {
        bail!("inventory validation failed");
    }
    Ok(())
}

async fn preview_config(repo: &Path) -> Result<()> {
    let inv = load(repo).await?;
    let validation = validate_inventory(&inv);
    if validation.has_errors() {
        for issue in validation.issues {
            eprintln!("[{}] {}", issue.severity, issue.message);
        }
        bail!("refusing to render invalid inventory");
    }
    print!("{}", render_ssh_config(&inv));
    Ok(())
}

async fn diff_config(repo: &Path, target: Option<PathBuf>) -> Result<()> {
    let inv = load(repo).await?;
    if validate_inventory(&inv).has_errors() {
        bail!("refusing to diff invalid YAML inventory");
    }
    let desired = render_ssh_config(&inv);
    let target = target.unwrap_or_else(default_generated_config_path);
    let current = match tokio::fs::read_to_string(&target).await {
        Ok(contents) => contents,
        Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err).with_context(|| format!("read baseline {}", target.display())),
    };
    let source = repo.join("inventory/netward.yaml");
    eprintln!(
        "CLI source: {} | baseline/target: {}",
        source.display(),
        target.display()
    );
    let diff = TextDiff::from_lines(&current, &desired);
    print!(
        "{}",
        diff.unified_diff()
            .header("CLI target baseline", "CLI YAML-generated preview")
    );
    Ok(())
}

async fn apply_config(
    repo: &Path,
    target: Option<PathBuf>,
    yes: bool,
    dry_run: bool,
) -> Result<()> {
    let inv = load(repo).await?;
    let validation = validate_inventory(&inv);
    if validation.has_errors() {
        for issue in validation.issues {
            eprintln!("[{}] {}", issue.severity, issue.message);
        }
        bail!("refusing to apply invalid inventory");
    }
    let desired = render_ssh_config(&inv);
    let target = target.unwrap_or_else(default_generated_config_path);
    if dry_run {
        println!("{desired}");
        return Ok(());
    }
    if !yes {
        print!(
            "Write generated SSH config to {}? Type 'yes' to continue: ",
            target.display()
        );
        io::stdout().flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        if answer.trim() != "yes" {
            bail!("apply cancelled");
        }
    }
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    if tokio::fs::try_exists(&target).await? {
        let stamp = chrono::Utc::now().format("%Y%m%d%H%M%S");
        let file_name = target
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("config");
        let backup = target.with_file_name(format!("{file_name}-{stamp}"));
        tokio::fs::copy(&target, &backup)
            .await
            .with_context(|| format!("backup {}", target.display()))?;
        println!("Backup written: {}", backup.display());
    }
    let tmp = target.with_extension("tmp");
    tokio::fs::write(&tmp, desired).await?;
    tokio::fs::rename(&tmp, &target).await?;
    println!("Generated SSH config written: {}", target.display());
    Ok(())
}

async fn print_router_summary(repo: &Path, json: bool) -> Result<()> {
    let inv = load(repo).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&inv.routers)?);
    } else {
        for router in inv.routers {
            println!(
                "{} {} {}",
                router.name,
                router.hostname,
                router.openwrt_version.unwrap_or_default()
            );
        }
    }
    Ok(())
}

async fn print_vpn_summary(repo: &Path, json: bool) -> Result<()> {
    let inv = load(repo).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&inv.vpn_profiles)?);
    } else {
        for vpn in inv.vpn_profiles {
            println!(
                "{} {:?} {}",
                vpn.name,
                vpn.vpn_type,
                vpn.endpoint.unwrap_or_default()
            );
        }
    }
    Ok(())
}

async fn print_keys_summary(repo: &Path, json: bool) -> Result<()> {
    let inv = load(repo).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&inv.identities)?);
    } else {
        for key in inv.identities {
            println!(
                "{} {} {}",
                key.name,
                key.key_type.unwrap_or_default(),
                key.fingerprint.unwrap_or_default()
            );
        }
    }
    Ok(())
}

async fn print_trust_summary(repo: &Path, json: bool) -> Result<()> {
    let inv = load(repo).await?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&inv.trust_relationships)?
        );
    } else {
        for trust in inv.trust_relationships {
            println!(
                "{} trusts {} for {}",
                trust.host, trust.identity, trust.user
            );
        }
    }
    Ok(())
}

fn default_generated_config_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".ssh/config.d/netward.generated")
}
