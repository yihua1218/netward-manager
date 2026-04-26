use crate::inventory::{Host, Inventory, Router, TrustRelationship, VpnProfile, VpnType};
use crate::topology::{TopologyEdge, TopologyNode, TopologyResponse};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub fn build_topology(inventory: &Inventory) -> TopologyResponse {
    let mut builder = TopologyBuilder::default();
    let router_host_counts = router_host_counts(inventory);

    for network in &inventory.networks {
        let node_id = format!("network:{}", slug(&network.name));
        builder.add_node(TopologyNode {
            id: node_id,
            node_type: "network".to_string(),
            label: network.name.clone(),
            status: Some("unknown".to_string()),
            metadata: json!({
                "description": network.description,
                "tags": network.tags,
            }),
        });
    }

    for host in &inventory.hosts {
        builder.add_host(host);
    }

    for router in &inventory.routers {
        builder.add_router(
            router,
            router_host_counts.get(&router.name).copied().unwrap_or(0),
        );
    }

    for host in &inventory.hosts {
        builder.add_host_network_edges(host);
        builder.add_proxy_jump_edge(host);
    }

    for router in &inventory.routers {
        builder.add_router_network_edges(router);
    }

    for profile in &inventory.vpn_profiles {
        builder.add_vpn(profile);
    }

    for identity in &inventory.identities {
        let node_id = format!("ssh_key:{}", slug(&identity.name));
        builder.add_node(TopologyNode {
            id: node_id,
            node_type: "ssh_key".to_string(),
            label: identity.name.clone(),
            status: Some("unknown".to_string()),
            metadata: json!({
                "fingerprint": identity.fingerprint,
                "keyType": identity.key_type,
                "identityFile": identity.identity_file,
                "owner": identity.owner,
                "sourceType": identity.source_type,
                "sourceHost": identity.source_host,
                "usage": identity.usage,
                "tags": identity.tags,
            }),
        });
    }

    for trust in &inventory.trust_relationships {
        builder.add_trust_edge(trust);
    }

    builder.finish()
}

pub fn export_plantuml(topology: &TopologyResponse) -> String {
    let mut output = String::from("@startuml\n");
    output.push_str("title Netward Manager Network Topology\n");
    for node in &topology.nodes {
        let alias = plantuml_alias(&node.id);
        let label = node.label.replace('"', "'");
        let line = match node.node_type.as_str() {
            "subnet" => format!("cloud \"{label}\" as {alias}\n"),
            "router" => format!("node \"{label}\" as {alias}\n"),
            "ssh_key" => format!("artifact \"{label}\" as {alias}\n"),
            "vpn" => format!("cloud \"{label}\" as {alias}\n"),
            _ => format!("node \"{label}\" as {alias}\n"),
        };
        output.push_str(&line);
    }
    for edge in &topology.edges {
        output.push_str(&format!(
            "{} --> {} : {}\n",
            plantuml_alias(&edge.source),
            plantuml_alias(&edge.target),
            edge.label
                .as_deref()
                .unwrap_or(&edge.edge_type)
                .replace('"', "'")
        ));
    }
    output.push_str("@enduml\n");
    output
}

#[derive(Default)]
struct TopologyBuilder {
    nodes: BTreeMap<String, TopologyNode>,
    edges: BTreeMap<String, TopologyEdge>,
    host_ids: BTreeMap<String, String>,
    router_ids: BTreeMap<String, String>,
    router_identity_ids: BTreeMap<String, String>,
}

impl TopologyBuilder {
    fn add_host(&mut self, host: &Host) {
        let label = host
            .aliases
            .first()
            .cloned()
            .unwrap_or_else(|| host.name.clone());
        let id = format!("host:{}", slug(&label));
        self.host_ids.insert(host.name.clone(), id.clone());
        self.host_ids.insert(label.clone(), id.clone());
        for alias in &host.aliases {
            self.host_ids.insert(alias.clone(), id.clone());
        }
        let status = if host.tags.iter().any(|tag| tag == "can-login") {
            "ok"
        } else if host.tags.iter().any(|tag| tag == "cannot-login") {
            "error"
        } else {
            "unknown"
        };
        self.add_node(TopologyNode {
            id,
            node_type: "host".to_string(),
            label,
            status: Some(status.to_string()),
            metadata: json!({
                "id": host.name,
                "aliases": host.aliases,
                "hostname": host.host_name,
                "ip": host.host_name,
                "network": host.network,
                "subnet": host.host_name.as_deref().and_then(infer_ipv4_subnet),
                "users": host.users,
                "user": host.users.first().map(|item| item.user.clone()),
                "port": host.port.unwrap_or(22),
                "identity": host.identity,
                "proxyJump": host.proxy_jump,
                "tags": host.tags,
                "notes": host.notes,
                "trustStatus": host.trust_status,
            }),
        });
    }

    fn add_router(&mut self, router: &Router, connected_host_count: usize) {
        let identity = router_identity_key(router);
        if let Some(existing_id) = self.router_identity_ids.get(&identity).cloned() {
            self.router_ids
                .insert(router.name.clone(), existing_id.clone());
            self.router_ids
                .insert(router.hostname.clone(), existing_id.clone());
            self.host_ids
                .insert(router.name.clone(), existing_id.clone());
            self.host_ids
                .insert(router.hostname.clone(), existing_id.clone());
            self.merge_router_metadata(&existing_id, router, connected_host_count);
            return;
        }

        let id = format!("router:{}", slug(&identity));
        self.router_identity_ids
            .insert(identity.clone(), id.clone());
        self.router_ids.insert(router.name.clone(), id.clone());
        self.router_ids.insert(router.hostname.clone(), id.clone());
        self.host_ids.insert(router.name.clone(), id.clone());
        self.host_ids.insert(router.hostname.clone(), id.clone());
        self.add_node(TopologyNode {
            id,
            node_type: "router".to_string(),
            label: router.name.clone(),
            status: Some("ok".to_string()),
            metadata: json!({
                "ip": router.hostname,
                "hostname": router.hostname,
                "network": router.network,
                "subnet": infer_ipv4_subnet(&router.hostname),
                "model": router.model,
                "firmware": router.openwrt_version,
                "defaultGateway": is_likely_default_gateway(&router.hostname),
                "connectedHostCount": connected_host_count,
                "duplicateRouterCount": 1,
                "duplicateAliases": [router.name.clone()],
                "duplicateHostnames": [router.hostname.clone()],
                "lanInterfaces": router.lan_interfaces,
                "wanInterfaces": router.wan_interfaces,
                "packages": router.packages,
                "tags": router.tags,
                "notes": router.notes,
            }),
        });
    }

    fn merge_router_metadata(
        &mut self,
        node_id: &str,
        router: &Router,
        connected_host_count: usize,
    ) {
        let Some(node) = self.nodes.get_mut(node_id) else {
            return;
        };
        let Some(metadata) = node.metadata.as_object_mut() else {
            return;
        };
        let existing_count = metadata
            .get("connectedHostCount")
            .and_then(|value| value.as_u64())
            .unwrap_or(0) as usize;
        metadata.insert(
            "connectedHostCount".to_string(),
            json!(existing_count.max(connected_host_count)),
        );
        let duplicate_count = metadata
            .get("duplicateRouterCount")
            .and_then(|value| value.as_u64())
            .unwrap_or(1)
            + 1;
        metadata.insert("duplicateRouterCount".to_string(), json!(duplicate_count));
        append_json_string(metadata, "duplicateAliases", &router.name);
        append_json_string(metadata, "duplicateHostnames", &router.hostname);
        if metadata.get("firmware").is_none_or(|value| value.is_null()) {
            metadata.insert("firmware".to_string(), json!(router.openwrt_version));
        }
        if metadata.get("model").is_none_or(|value| value.is_null()) {
            metadata.insert("model".to_string(), json!(router.model));
        }
    }

    fn add_host_network_edges(&mut self, host: &Host) {
        let Some(host_id) = self.resolve_host(host.name.as_str()) else {
            return;
        };
        if let Some(network) = &host.network {
            let network_id = format!("network:{}", slug(network));
            self.add_edge(TopologyEdge {
                id: format!("edge:lan:{host_id}:{network_id}"),
                source: host_id.clone(),
                target: network_id,
                edge_type: "lan".to_string(),
                label: Some("LAN".to_string()),
                metadata: json!({ "network": network }),
            });
        }
        if let Some(subnet) = host.host_name.as_deref().and_then(infer_ipv4_subnet) {
            self.add_subnet(&subnet);
            let subnet_id = format!("subnet:{subnet}");
            self.add_edge(TopologyEdge {
                id: format!("edge:lan:{host_id}:{subnet_id}"),
                source: host_id,
                target: subnet_id,
                edge_type: "lan".to_string(),
                label: Some("LAN".to_string()),
                metadata: json!({ "subnet": subnet }),
            });
        }
    }

    fn add_router_network_edges(&mut self, router: &Router) {
        let Some(router_id) = self.resolve_router(router.name.as_str()) else {
            return;
        };
        if let Some(network) = &router.network {
            let network_id = format!("network:{}", slug(network));
            self.add_edge(TopologyEdge {
                id: format!("edge:gateway:{network_id}:{router_id}"),
                source: network_id,
                target: router_id.clone(),
                edge_type: "gateway".to_string(),
                label: Some("default gateway".to_string()),
                metadata: json!({ "network": network, "gatewayIp": router.hostname }),
            });
        }
        if let Some(subnet) = infer_ipv4_subnet(&router.hostname) {
            self.add_subnet(&subnet);
            let subnet_id = format!("subnet:{subnet}");
            self.add_edge(TopologyEdge {
                id: format!("edge:gateway:{subnet_id}:{router_id}"),
                source: subnet_id,
                target: router_id,
                edge_type: "gateway".to_string(),
                label: Some("default gateway".to_string()),
                metadata: json!({ "subnet": subnet, "gatewayIp": router.hostname }),
            });
        }
    }

    fn add_proxy_jump_edge(&mut self, host: &Host) {
        let Some(target_id) = self.resolve_host(host.name.as_str()) else {
            return;
        };
        let Some(proxy_jump) = host
            .proxy_jump
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
        else {
            return;
        };
        let jump_alias = proxy_jump
            .split(',')
            .next_back()
            .unwrap_or(proxy_jump)
            .rsplit('@')
            .next()
            .unwrap_or(proxy_jump)
            .trim();
        let source_id = self
            .resolve_host(jump_alias)
            .unwrap_or_else(|| format!("host:{}", slug(jump_alias)));
        if !self.nodes.contains_key(&source_id) {
            self.add_node(TopologyNode {
                id: source_id.clone(),
                node_type: "host".to_string(),
                label: jump_alias.to_string(),
                status: Some("unknown".to_string()),
                metadata: json!({ "proxyJumpOnly": true, "proxyJump": proxy_jump }),
            });
        }
        self.add_edge(TopologyEdge {
            id: format!("edge:proxy_jump:{source_id}:{target_id}"),
            source: source_id,
            target: target_id,
            edge_type: "proxy_jump".to_string(),
            label: Some("ProxyJump".to_string()),
            metadata: json!({ "proxyJump": proxy_jump }),
        });
    }

    fn add_vpn(&mut self, profile: &VpnProfile) {
        let target = profile.target.as_deref().and_then(|target| {
            self.resolve_host(target)
                .or_else(|| self.resolve_router(target))
        });
        let endpoint_router = profile
            .endpoint
            .as_deref()
            .and_then(endpoint_host)
            .and_then(|endpoint| self.resolve_router(endpoint));
        let vpn_id = format!("vpn:{}", slug(&profile.name));
        self.add_node(TopologyNode {
            id: vpn_id.clone(),
            node_type: "vpn".to_string(),
            label: profile.name.clone(),
            status: Some(vpn_status(profile).to_string()),
            metadata: json!({
                "vpnType": match profile.vpn_type { VpnType::Openvpn => "openvpn", VpnType::Wireguard => "wireguard" },
                "endpoint": profile.endpoint,
                "peerIdentity": profile.peer_identity,
                "allowedIps": profile.allowed_ips,
                "dns": profile.dns,
                "target": profile.target,
                "deploymentStatus": profile.deployment_status,
                "lastStatus": profile.last_status,
                "configSource": profile.config_source,
                "tags": profile.tags,
            }),
        });
        if let Some(target_id) = target {
            if let Some(endpoint_router_id) = endpoint_router {
                if endpoint_router_id != target_id {
                    self.add_edge(TopologyEdge {
                        id: format!("edge:vpn:{target_id}:{endpoint_router_id}"),
                        source: target_id.clone(),
                        target: endpoint_router_id,
                        edge_type: "vpn".to_string(),
                        label: Some(match profile.vpn_type {
                            VpnType::Openvpn => "OpenVPN".to_string(),
                            VpnType::Wireguard => "WireGuard".to_string(),
                        }),
                        metadata: json!({
                            "profile": profile.name,
                            "endpoint": profile.endpoint,
                            "allowedIps": profile.allowed_ips,
                            "deploymentStatus": profile.deployment_status,
                            "lastStatus": profile.last_status,
                        }),
                    });
                }
            }
            self.add_edge(TopologyEdge {
                id: format!("edge:vpn:{target_id}:{vpn_id}"),
                source: target_id,
                target: vpn_id,
                edge_type: "vpn".to_string(),
                label: Some(match profile.vpn_type {
                    VpnType::Openvpn => "OpenVPN".to_string(),
                    VpnType::Wireguard => "WireGuard".to_string(),
                }),
                metadata: json!({
                    "endpoint": profile.endpoint,
                    "allowedIps": profile.allowed_ips,
                    "deploymentStatus": profile.deployment_status,
                    "lastStatus": profile.last_status,
                }),
            });
        }
    }

    fn add_trust_edge(&mut self, trust: &TrustRelationship) {
        let Some(host_id) = self.resolve_host(&trust.host) else {
            return;
        };
        let key_id = format!("ssh_key:{}", slug(&trust.identity));
        if !self.nodes.contains_key(&key_id) {
            self.add_node(TopologyNode {
                id: key_id.clone(),
                node_type: "ssh_key".to_string(),
                label: trust.identity.clone(),
                status: Some("unknown".to_string()),
                metadata: json!({ "fromTrustRelationship": true }),
            });
        }
        self.add_edge(TopologyEdge {
            id: format!("edge:trust:{key_id}:{host_id}:{}", slug(&trust.user)),
            source: key_id,
            target: host_id,
            edge_type: "trust".to_string(),
            label: Some("authorized_keys".to_string()),
            metadata: json!({
                "host": trust.host,
                "user": trust.user,
                "identity": trust.identity,
                "purpose": trust.purpose,
                "approved": trust.approved,
            }),
        });
    }

    fn add_subnet(&mut self, subnet: &str) {
        let id = format!("subnet:{subnet}");
        self.add_node(TopologyNode {
            id,
            node_type: "subnet".to_string(),
            label: subnet.to_string(),
            status: Some("unknown".to_string()),
            metadata: json!({ "cidr": subnet }),
        });
    }

    fn add_node(&mut self, node: TopologyNode) {
        self.nodes.entry(node.id.clone()).or_insert(node);
    }

    fn add_edge(&mut self, edge: TopologyEdge) {
        if self.nodes.contains_key(&edge.source) && self.nodes.contains_key(&edge.target) {
            self.edges.entry(edge.id.clone()).or_insert(edge);
        }
    }

    fn resolve_host(&self, value: &str) -> Option<String> {
        self.host_ids.get(value).cloned()
    }

    fn resolve_router(&self, value: &str) -> Option<String> {
        self.router_ids.get(value).cloned()
    }

    fn finish(self) -> TopologyResponse {
        let mut nodes = self.nodes.into_values().collect::<Vec<_>>();
        nodes.sort_by(|a, b| a.node_type.cmp(&b.node_type).then(a.label.cmp(&b.label)));
        let mut seen_edge_ids = BTreeSet::new();
        let mut edges = self
            .edges
            .into_values()
            .filter(|edge| seen_edge_ids.insert(edge.id.clone()))
            .collect::<Vec<_>>();
        edges.sort_by(|a, b| a.edge_type.cmp(&b.edge_type).then(a.id.cmp(&b.id)));
        TopologyResponse { nodes, edges }
    }
}

fn infer_ipv4_subnet(value: &str) -> Option<String> {
    let ip = value.split('/').next().unwrap_or(value);
    let parts = ip
        .split('.')
        .map(str::parse::<u8>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if parts.len() == 4 {
        Some(format!("{}.{}.{}.0/24", parts[0], parts[1], parts[2]))
    } else {
        None
    }
}

fn router_host_counts(inventory: &Inventory) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for router in &inventory.routers {
        let router_subnet = infer_ipv4_subnet(&router.hostname);
        let count = inventory
            .hosts
            .iter()
            .filter(|host| {
                let host_label = host
                    .aliases
                    .first()
                    .map(String::as_str)
                    .unwrap_or(host.name.as_str());
                if host.name == router.name || host_label == router.name {
                    return false;
                }
                let same_network =
                    router.network.is_some() && router.network.as_ref() == host.network.as_ref();
                let same_subnet = router_subnet.is_some()
                    && host.host_name.as_deref().and_then(infer_ipv4_subnet) == router_subnet;
                same_network || same_subnet
            })
            .count();
        counts.insert(router.name.clone(), count);
    }
    counts
}

fn router_identity_key(router: &Router) -> String {
    let hostname = normalize_endpoint(&router.hostname);
    if !hostname.is_empty() {
        return hostname;
    }
    normalize_endpoint(&router.name)
}

fn normalize_endpoint(value: &str) -> String {
    value
        .trim()
        .trim_start_matches("ssh://")
        .trim_start_matches("tcp://")
        .trim_start_matches("udp://")
        .trim_matches(['[', ']'])
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

fn append_json_string(
    metadata: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
    value: &str,
) {
    let mut values = metadata
        .get(key)
        .and_then(|item| item.as_array())
        .cloned()
        .unwrap_or_default();
    if !values.iter().any(|item| item.as_str() == Some(value)) {
        values.push(json!(value));
    }
    metadata.insert(key.to_string(), json!(values));
}

fn endpoint_host(endpoint: &str) -> Option<&str> {
    let value = endpoint
        .trim()
        .trim_start_matches("tcp://")
        .trim_start_matches("udp://");
    if value.is_empty() {
        return None;
    }
    if value.starts_with('[') {
        return value
            .split(']')
            .next()
            .map(|host| host.trim_start_matches('['));
    }
    value.split(':').next().filter(|host| !host.is_empty())
}

fn is_likely_default_gateway(hostname: &str) -> bool {
    hostname
        .split('/')
        .next()
        .and_then(|ip| ip.rsplit('.').next())
        .is_some_and(|last| last == "1")
}

fn vpn_status(profile: &VpnProfile) -> &'static str {
    match profile
        .last_status
        .as_deref()
        .unwrap_or(&profile.deployment_status)
        .to_lowercase()
        .as_str()
    {
        "ok" | "up" | "running" | "deployed" | "active" => "ok",
        "failed" | "down" | "error" => "error",
        "planned" | "pending" => "warning",
        _ => "unknown",
    }
}

fn slug(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '/' | ':') {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "unknown".to_string()
    } else {
        out
    }
}

fn plantuml_alias(value: &str) -> String {
    let alias = value
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect::<String>();
    format!("n_{alias}")
}
