use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Config {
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
}

impl Config {
    pub fn from_env(default_bind: &str) -> Self {
        let public_url =
            std::env::var("PUBLIC_URL").unwrap_or_else(|_| format!("http://{default_bind}"));
        Self {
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
        }
    }
}

pub fn normalize_email(email: String) -> String {
    email.trim().to_lowercase()
}
