use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Inventory {
    #[serde(default)]
    pub networks: Vec<ManagedNetwork>,
    #[serde(default)]
    pub routers: Vec<Router>,
    #[serde(default)]
    pub hosts: Vec<Host>,
    #[serde(default)]
    pub identities: Vec<SshIdentity>,
    #[serde(default)]
    pub vpn_profiles: Vec<VpnProfile>,
    #[serde(default)]
    pub trust_relationships: Vec<TrustRelationship>,
    #[serde(default)]
    pub render: RenderSettings,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct ManagedNetwork {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Router {
    pub name: String,
    pub hostname: String,
    #[serde(default)]
    pub network: Option<String>,
    #[serde(default)]
    pub openwrt_version: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub lan_interfaces: Vec<String>,
    #[serde(default)]
    pub wan_interfaces: Vec<String>,
    #[serde(default)]
    pub packages: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Host {
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub host_name: Option<String>,
    #[serde(default)]
    pub network: Option<String>,
    #[serde(default)]
    pub users: Vec<HostUser>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub identity: Option<String>,
    #[serde(default)]
    pub proxy_jump: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default = "default_trust_status")]
    pub trust_status: String,
    #[serde(default)]
    pub options: SshOptions,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct HostUser {
    pub user: String,
    #[serde(default)]
    pub alias_suffix: Option<String>,
    #[serde(default)]
    pub identity: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct SshIdentity {
    #[serde(default)]
    pub key_id: Option<String>,
    #[serde(default)]
    pub source_type: Option<String>,
    pub name: String,
    #[serde(default)]
    pub fingerprint: Option<String>,
    #[serde(default)]
    pub public_key: Option<String>,
    #[serde(default)]
    pub key_type: Option<String>,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub identity_file: Option<String>,
    #[serde(default)]
    pub usage: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub host_usage_count: usize,
    #[serde(default)]
    pub trusted_host_count: usize,
    #[serde(default)]
    pub source_host: Option<String>,
    #[serde(default)]
    pub source_user: Option<String>,
    #[serde(default)]
    pub source_port: Option<u16>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VpnType {
    Openvpn,
    Wireguard,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VpnProfile {
    pub name: String,
    #[serde(rename = "type")]
    pub vpn_type: VpnType,
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub peer_identity: Option<String>,
    #[serde(default)]
    pub allowed_ips: Vec<String>,
    #[serde(default)]
    pub dns: Vec<String>,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default = "default_deployment_status")]
    pub deployment_status: String,
    #[serde(default)]
    pub last_status: Option<String>,
    #[serde(default)]
    pub config_source: Option<String>,
    #[serde(default)]
    pub secret_ref: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct TrustRelationship {
    pub host: String,
    pub user: String,
    pub identity: String,
    #[serde(default)]
    pub purpose: Option<String>,
    #[serde(default)]
    pub approved: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct RenderSettings {
    #[serde(default = "default_generated_path")]
    pub generated_path: String,
    #[serde(default)]
    pub include_local_overrides: bool,
    #[serde(default = "default_group_by")]
    pub group_by: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct SshOptions {
    #[serde(default)]
    pub identities_only: Option<bool>,
    #[serde(default)]
    pub forward_agent: Option<bool>,
    #[serde(default)]
    pub local_forward: Vec<String>,
    #[serde(default)]
    pub remote_forward: Vec<String>,
    #[serde(default)]
    pub server_alive_interval: Option<u16>,
    #[serde(default)]
    pub strict_host_key_checking: Option<String>,
    #[serde(default)]
    pub user_known_hosts_file: Option<String>,
    #[serde(default)]
    pub raw_options: Vec<SshRawOption>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct SshRawOption {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct InventorySummary {
    pub networks: usize,
    pub routers: usize,
    pub hosts: usize,
    pub identities: usize,
    pub vpn_profiles: usize,
    pub trust_relationships: usize,
    pub validation: crate::ssh_config::ValidationReport,
}

impl Inventory {
    pub async fn load(repo: &Path) -> Result<Self> {
        let path = repo.join("inventory/netward.yaml");
        let content = tokio::fs::read_to_string(&path)
            .await
            .with_context(|| format!("read inventory at {}", path.display()))?;
        serde_yaml::from_str(&content).with_context(|| format!("parse {}", path.display()))
    }

    pub fn example_yaml() -> &'static str {
        r#"# Netward Manager inventory
networks:
  - name: home
    description: Home network
    tags: [trusted]

routers:
  - name: main-openwrt
    hostname: 192.168.1.1
    network: home
    openwrt_version: "23.05"
    model: "OpenWrt Router"
    lan_interfaces: [br-lan]
    wan_interfaces: [wan]
    packages: [dropbear, wireguard-tools, openvpn-openssl]
    tags: [router, edge]

identities:
  - name: workstation-ed25519
    key_type: ed25519
    owner: yihua
    identity_file: ~/.ssh/id_ed25519
    fingerprint: SHA256:replace-me
    usage: workstation login

hosts:
  - name: nas
    aliases: [nas, storage]
    host_name: 192.168.1.20
    network: home
    port: 22
    identity: workstation-ed25519
    users:
      - user: yihua
    tags: [storage]
    options:
      identities_only: true
      server_alive_interval: 30

vpn_profiles:
  - name: phone-wg
    type: wireguard
    endpoint: vpn.example.net:51820
    allowed_ips: [10.8.0.2/32]
    target: main-openwrt
    deployment_status: planned
    secret_ref: op://netward/wireguard/phone

trust_relationships:
  - host: nas
    user: yihua
    identity: workstation-ed25519
    purpose: admin SSH
    approved: true

render:
  generated_path: ~/.ssh/config.d/netward.generated
  include_local_overrides: true
  group_by: network
"#
    }
}

impl InventorySummary {
    pub fn from_inventory(
        inv: &Inventory,
        validation: crate::ssh_config::ValidationReport,
    ) -> Self {
        Self {
            networks: inv.networks.len(),
            routers: inv.routers.len(),
            hosts: inv.hosts.len(),
            identities: inv.identities.len(),
            vpn_profiles: inv.vpn_profiles.len(),
            trust_relationships: inv.trust_relationships.len(),
            validation,
        }
    }
}

fn default_generated_path() -> String {
    "~/.ssh/config.d/netward.generated".to_string()
}

fn default_group_by() -> String {
    "network".to_string()
}

fn default_trust_status() -> String {
    "unknown".to_string()
}

fn default_deployment_status() -> String {
    "planned".to_string()
}
