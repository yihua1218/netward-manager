#[derive(Clone)]
pub struct Config {
    pub sso: bool,
    pub review_only: bool,
    pub public_url: String,
    pub database_url: String,
    pub admin_email: Option<String>,
    pub smtp_relay_host: Option<String>,
    pub smtp_relay_port: u16,
    pub smtp_relay_user: Option<String>,
    pub smtp_relay_pass: Option<String>,
    pub from_email: String,
    pub postgres_backup_url: Option<String>,
    pub postgres_backup_interval_seconds: u64,
    pub initial_ssh_import_on_startup: bool,
    pub initial_ssh_owner_email: Option<String>,
    pub initial_ssh_source_label: String,
    pub initial_ssh_host: Option<String>,
    pub initial_ssh_config_paths: Vec<String>,
    pub initial_ssh_key_dir: String,
    pub ingress_synthetic: bool,
    pub ingress_snapshot_file: Option<std::path::PathBuf>,
}

impl Config {
    pub fn from_env(default_bind: &str) -> Self {
        let public_url =
            std::env::var("PUBLIC_URL").unwrap_or_else(|_| format!("http://{default_bind}"));
        Self {
            sso: bool_env("NETWARD_YIHUA_SSO", false),
            review_only: bool_env("NETWARD_REVIEW_ONLY", false),
            public_url,
            database_url: std::env::var("DATABASE_URL")
                .unwrap_or_else(|_| "sqlite:data/netward.sqlite".to_string()),
            admin_email: std::env::var("ADMIN_EMAIL")
                .ok()
                .map(normalize_email)
                .filter(|v| !v.is_empty()),
            smtp_relay_host: std::env::var("SMTP_RELAY_HOST")
                .ok()
                .filter(|v| !v.is_empty()),
            smtp_relay_port: std::env::var("SMTP_RELAY_PORT")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(587),
            smtp_relay_user: std::env::var("SMTP_RELAY_USER")
                .ok()
                .filter(|v| !v.is_empty()),
            smtp_relay_pass: std::env::var("SMTP_RELAY_PASS")
                .ok()
                .filter(|v| !v.is_empty()),
            from_email: std::env::var("NETWARD_FROM_EMAIL")
                .unwrap_or_else(|_| "netward@localhost".to_string()),
            postgres_backup_url: std::env::var("POSTGRES_BACKUP_URL")
                .ok()
                .filter(|v| !v.is_empty()),
            postgres_backup_interval_seconds: std::env::var("POSTGRES_BACKUP_INTERVAL_SECONDS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(3600),
            initial_ssh_import_on_startup: bool_env("NETWARD_INITIAL_SSH_IMPORT_ON_STARTUP", false),
            initial_ssh_owner_email: std::env::var("NETWARD_INITIAL_SSH_OWNER_EMAIL")
                .ok()
                .map(normalize_email)
                .filter(|v| !v.is_empty()),
            initial_ssh_source_label: std::env::var("NETWARD_INITIAL_SSH_SOURCE_LABEL")
                .unwrap_or_else(|_| "initial-host".to_string()),
            initial_ssh_host: std::env::var("NETWARD_INITIAL_SSH_HOST")
                .ok()
                .filter(|v| !v.is_empty()),
            initial_ssh_config_paths: std::env::var("NETWARD_INITIAL_SSH_CONFIG_PATHS")
                .unwrap_or_default()
                .split(',')
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .collect(),
            initial_ssh_key_dir: std::env::var("NETWARD_INITIAL_SSH_KEY_DIR").unwrap_or_default(),
            ingress_synthetic: bool_env("NETWARD_INGRESS_SYNTHETIC", false),
            ingress_snapshot_file: std::env::var_os("NETWARD_INGRESS_SNAPSHOT_FILE")
                .filter(|path| !path.is_empty())
                .map(std::path::PathBuf::from),
        }
    }
}

pub fn normalize_email(email: String) -> String {
    email.trim().to_lowercase()
}

fn bool_env(key: &str, default_value: bool) -> bool {
    std::env::var(key)
        .ok()
        .map(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(default_value)
}
