use anyhow::{anyhow, Result};
use serde::Serialize;
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub(crate) const LINUX_NETWORK: [&str; 3] = [
    "command -v ip >/dev/null || exit 69; ip address",
    "ip -4 -o route show table all 2>/dev/null || ip -4 route show table all",
    "ip -6 -o route show table all 2>/dev/null || ip -6 route show table all",
];

pub(crate) const MACOS_NETWORK: [&str; 3] =
    ["ifconfig -a", "netstat -rn -f inet", "netstat -rn -f inet6"];
pub(crate) const LINUX_ADDRESS_FALLBACK: &str = "ip -o address show";

#[derive(Debug, Clone, Serialize)]
pub(crate) struct ParsedInterface {
    pub(crate) interface_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) interface_index: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) interface_metric: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) adapter_status: Option<String>,
    pub(crate) ip_cidr: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) peer_cidr: Option<String>,
    pub(crate) mac_address: Option<String>,
    pub(crate) ip_family: Option<String>,
    pub(crate) network_cidr: Option<String>,
    pub(crate) address_source: Option<String>,
    pub(crate) interface_kind: Option<String>,
    pub(crate) admin_up: Option<bool>,
    pub(crate) link_state: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct ParsedRoute {
    pub(crate) route_scope: Option<String>,
    pub(crate) table_name: Option<String>,
    pub(crate) metric: Option<u32>,
    pub(crate) interface_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) interface_index: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) interface_metric: Option<u32>,
    pub(crate) ip_family: String,
    pub(crate) destination: String,
    pub(crate) is_default: bool,
    pub(crate) gateway_ip: Option<String>,
    pub(crate) gateway_zone: Option<String>,
    pub(crate) gateway_link: Option<String>,
    #[serde(skip)]
    pub(crate) gateway_mac: Option<String>,
    pub(crate) route_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) flags: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) row_class: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) expires_in_seconds: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) source_selector: Option<String>,
    #[serde(skip)]
    pub(crate) raw_line: String,
}

pub(crate) fn parse_os_release_id(content: &str) -> Option<String> {
    for line in content.lines() {
        if let Some(value) = line.strip_prefix("ID=") {
            return Some(value.trim_matches('"').to_ascii_lowercase());
        }
    }
    None
}

pub(crate) fn looks_like_mac(value: &str) -> bool {
    let parts = value.split(':').collect::<Vec<_>>();
    parts.len() == 6
        && parts
            .iter()
            .all(|part| part.len() == 2 && part.chars().all(|ch| ch.is_ascii_hexdigit()))
}

pub(crate) fn parse_network(
    platform: &str,
    interfaces: &str,
    ipv4: &str,
    ipv6: &str,
) -> Result<(Vec<ParsedInterface>, Vec<ParsedRoute>)> {
    let macos = match platform {
        "macos" => true,
        "linux" | "openwrt" => false,
        _ => return Err(anyhow!("unsupported")),
    };
    let interfaces = parse_interfaces(interfaces, macos)?;
    let mut routes = Vec::new();
    for (family, output) in [("ipv4", ipv4), ("ipv6", ipv6)] {
        routes.extend(parse_routes(output, family, macos)?);
    }
    Ok((interfaces, routes))
}

pub(crate) fn parse_interfaces(output: &str, macos: bool) -> Result<Vec<ParsedInterface>> {
    let (interfaces, invalid) = parse_interface_observation(output, macos, "");
    if invalid > 0 || interfaces.is_empty() {
        return Err(anyhow!("unsupported"));
    }
    Ok(interfaces)
}

pub(crate) fn parse_interface_observation(
    output: &str,
    macos: bool,
    fallback: &str,
) -> (Vec<ParsedInterface>, usize) {
    struct Address {
        cidr: String,
        peer: Option<String>,
        family: String,
        source: String,
    }

    let mut result = Vec::new();
    let mut invalid = 0;
    let mut current: Option<ParsedInterface> = None;
    let mut addresses = Vec::new();
    fn flush(
        result: &mut Vec<ParsedInterface>,
        current: &mut Option<ParsedInterface>,
        addresses: &mut Vec<Address>,
    ) {
        if let Some(iface) = current.take() {
            if addresses.is_empty() {
                result.push(iface);
                return;
            }
            for address in addresses.drain(..) {
                result.push(ParsedInterface {
                    network_cidr: network_cidr(&address.cidr),
                    ip_cidr: Some(address.cidr),
                    peer_cidr: address.peer,
                    ip_family: Some(address.family),
                    address_source: Some(address.source),
                    ..iface.clone()
                });
            }
        }
    }
    for line in output.lines() {
        let trimmed = line.trim();
        let header = if macos {
            line.split_once(": flags=").map(|(name, _)| name)
        } else {
            line.split_once(": ")
                .filter(|(index, _)| !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|(_, rest)| rest.split(':').next())
                .map(|name| name.split('@').next().unwrap_or(name))
        };
        if let Some(name) = header {
            flush(&mut result, &mut current, &mut addresses);
            let flags = line
                .split_once('<')
                .and_then(|(_, v)| v.split_once('>'))
                .map(|(v, _)| v);
            let link_state = if macos {
                None
            } else {
                match token_after(&line.split_whitespace().collect::<Vec<_>>(), "state") {
                    Some("UP") => Some("active".into()),
                    Some("DOWN") => Some("inactive".into()),
                    _ => None,
                }
            };
            current = Some(ParsedInterface {
                interface_name: name.into(),
                interface_index: None,
                interface_metric: None,
                adapter_status: None,
                interface_kind: Some(interface_kind(name)),
                ip_cidr: None,
                peer_cidr: None,
                mac_address: None,
                ip_family: None,
                network_cidr: None,
                address_source: None,
                admin_up: flags.map(|flags| flags.split(',').any(|flag| flag == "UP")),
                link_state,
            });
            continue;
        }
        let Some(iface) = current.as_mut() else {
            continue;
        };
        let parts = trimmed.split_whitespace().collect::<Vec<_>>();
        match parts.first().copied() {
            Some("ether" | "link/ether") => {
                iface.mac_address = parts
                    .get(1)
                    .filter(|mac| looks_like_mac(mac))
                    .map(|mac| (*mac).to_string())
            }
            Some("status:") if macos => {
                iface.link_state = parts
                    .get(1)
                    .filter(|state| matches!(**state, "active" | "inactive"))
                    .map(|state| (*state).to_string())
            }
            Some("inet" | "inet6") => {
                let family = if parts[0] == "inet" { "ipv4" } else { "ipv6" };
                let parsed = address_cidr(&parts, macos).or_else(|| {
                    let local = address_host(parts.get(1)?);
                    let mut candidates = fallback.lines().filter_map(|line| {
                        let (name, address) =
                            line.split_once(": ")?.1.split_once(char::is_whitespace)?;
                        let fields = address.split_whitespace().collect::<Vec<_>>();
                        (name.split('@').next()? == iface.interface_name
                            && fields.first() == parts.first()
                            && address_host(fields.get(1)?) == local)
                            .then(|| address_cidr(&fields, false))
                            .flatten()
                    });
                    let value = candidates.next()?;
                    candidates
                        .all(|candidate| candidate == value)
                        .then_some(value)
                });
                let Some((cidr, peer)) = parsed else {
                    invalid += 1;
                    continue;
                };
                addresses.push(Address {
                    cidr,
                    peer,
                    family: family.into(),
                    source: if macos {
                        "unknown".into()
                    } else {
                        address_source(trimmed)
                    },
                });
            }
            _ => {}
        }
    }
    flush(&mut result, &mut current, &mut addresses);
    (result, invalid)
}

fn address_host(value: &str) -> &str {
    value.split(['%', '/']).next().unwrap_or_default()
}

fn address_cidr(parts: &[&str], macos: bool) -> Option<(String, Option<String>)> {
    let value = *parts.get(1)?;
    let host = address_host(value);
    let mut peer = None;
    let prefix = if macos && parts[0] == "inet" {
        let mask = token_after(parts, "netmask")?.strip_prefix("0x")?;
        let mask = u32::from_str_radix(mask, 16).ok()?;
        (mask.trailing_zeros() + mask.count_ones() == 32).then(|| mask.count_ones())?
    } else if macos {
        token_after(parts, "prefixlen")?.parse().ok()?
    } else if let Some((_, prefix)) = value.split_once('/') {
        prefix.split('%').next()?.parse().ok()?
    } else {
        let peer_address = token_after(parts, "peer")?;
        let (_, peer_prefix) = peer_address.split_once('/')?;
        let peer_address = format!("{}/{}", address_host(peer_address), peer_prefix);
        network_cidr(&peer_address)?;
        peer = Some(peer_address);
        match host.parse::<IpAddr>().ok()? {
            IpAddr::V4(_) => 32,
            IpAddr::V6(_) => 128,
        }
    };
    let cidr = format!("{host}/{prefix}");
    network_cidr(&cidr)?;
    Some((cidr, peer))
}

fn linux_route_lines(output: &str) -> Vec<String> {
    let mut combined = Vec::<String>::new();
    for raw in output.lines() {
        let line = raw.trim();
        if line.starts_with("nexthop ") {
            if let Some(previous) = combined.last_mut() {
                previous.push(' ');
                previous.push_str(line);
            }
        } else if !line.is_empty() {
            combined.push(line.into());
        }
    }
    combined
        .into_iter()
        .flat_map(|line| {
            let mut parts = line
                .split("nexthop ")
                .map(|part| part.trim().trim_end_matches(char::from(92)).trim());
            let base = parts.next().unwrap_or_default();
            let multipath = parts
                .filter(|path| !path.is_empty())
                .map(|path| format!("{base} {path}"))
                .collect::<Vec<_>>();
            if multipath.is_empty() {
                vec![line]
            } else {
                multipath
            }
        })
        .collect()
}

pub(crate) fn parse_routes(output: &str, family: &str, macos: bool) -> Result<Vec<ParsedRoute>> {
    let (routes, excluded) = parse_route_observation(output, family, macos)?;
    if !excluded.is_empty() {
        return Err(anyhow!("unsupported"));
    }
    Ok(routes)
}

pub(crate) type ExcludedRows = BTreeMap<&'static str, usize>;

pub(crate) fn parse_route_observation(
    output: &str,
    family: &str,
    macos: bool,
) -> Result<(Vec<ParsedRoute>, ExcludedRows)> {
    let mut routes = Vec::new();
    let mut excluded = BTreeMap::new();
    let mut iface_col = None;
    let mut expires_col = None;
    let lines = if macos {
        output.lines().map(str::to_string).collect()
    } else {
        linux_route_lines(output)
    };
    for raw in &lines {
        let fields = raw.split_whitespace().collect::<Vec<_>>();
        let Some(&first) = fields.first() else {
            continue;
        };
        if macos && first == "Destination" {
            iface_col = fields.iter().position(|field| *field == "Netif");
            expires_col = fields.iter().position(|field| *field == "Expire");
            continue;
        }
        if macos && matches!(raw.trim(), "Routing tables" | "Internet:" | "Internet6:") {
            continue;
        }
        let (destination, gateway, interface, scope, metric, kind) = if macos {
            let Some(iface) = iface_col.and_then(|column| fields.get(column)) else {
                *excluded.entry("missing_route_columns").or_default() += 1;
                continue;
            };
            let Some(gateway) = fields.get(1) else {
                *excluded.entry("missing_route_columns").or_default() += 1;
                continue;
            };
            let scoped = fields.get(2).is_some_and(|flags| flags.contains('I'))
                || gateway.contains('%')
                || first.contains('%');
            (
                first,
                Some(*gateway),
                Some(*iface),
                scoped.then_some(*iface),
                None,
                Some("observed"),
            )
        } else {
            let typ = matches!(
                first,
                "unreachable"
                    | "blackhole"
                    | "prohibit"
                    | "throw"
                    | "local"
                    | "broadcast"
                    | "multicast"
                    | "anycast"
                    | "unicast"
            );
            let destination = if typ {
                fields.get(1).copied().unwrap_or_default()
            } else {
                first
            };
            (
                destination,
                route_gateway(&fields),
                token_after(&fields, "dev"),
                token_after(&fields, "scope"),
                token_after(&fields, "metric").and_then(|v| v.parse::<u32>().ok()),
                Some(if typ { first } else { "unicast" }),
            )
        };
        let base = destination
            .split('/')
            .next()
            .unwrap_or_default()
            .split('%')
            .next()
            .unwrap_or_default();
        let legacy_macos_v4 =
            macos && !base.is_empty() && base.split('.').all(|part| part.parse::<u8>().is_ok());
        if destination != "default" && base.parse::<IpAddr>().is_err() && !legacy_macos_v4 {
            *excluded.entry("unrecognized_destination").or_default() += 1;
            continue;
        }
        let gateway_ip = gateway
            .and_then(|value| value.split('%').next())
            .and_then(|value| value.parse::<IpAddr>().ok())
            .map(|v| v.to_string());
        let gateway_zone = gateway_ip
            .as_ref()
            .and_then(|_| gateway?.split_once('%'))
            .map(|(_, zone)| zone.to_string());
        let gateway_link = if macos && gateway_ip.is_none() {
            gateway.map(str::to_string)
        } else {
            None
        };
        let flags = if macos { fields.get(2).copied() } else { None };
        routes.push(ParsedRoute {
            interface_name: interface.map(str::to_string),
            interface_index: None,
            interface_metric: None,
            ip_family: family.into(),
            destination: destination.into(),
            is_default: kind != Some("anycast")
                && matches!(destination, "default" | "0.0.0.0/0" | "::/0"),
            gateway_ip,
            gateway_zone,
            gateway_link,
            gateway_mac: None,
            route_kind: kind.map(str::to_string),
            flags: flags.map(str::to_string),
            row_class: flags.map(macos_route_class),
            expires_in_seconds: expires_col.and_then(|col| fields.get(col)?.parse().ok()),
            source_selector: if macos {
                None
            } else {
                token_after(&fields, "from").map(str::to_string)
            },
            raw_line: raw.clone(),
            route_scope: scope.map(str::to_string),
            table_name: if macos {
                None
            } else {
                Some(token_after(&fields, "table").unwrap_or("main").into())
            },
            metric,
        });
    }
    if macos && iface_col.is_none() {
        return Err(anyhow!("unsupported"));
    }
    Ok((routes, excluded))
}

fn macos_route_class(flags: &str) -> &'static str {
    match (
        flags.contains('L'),
        flags.contains('W'),
        flags.contains('H'),
    ) {
        (true, true, _) => "cloned_link_layer_cache",
        (true, false, _) => "link_layer_cache",
        (false, true, _) => "cloned_route",
        (false, false, true) => "host_route",
        (false, false, false) => "route",
    }
}

fn route_gateway<'a>(fields: &[&'a str]) -> Option<&'a str> {
    let (_, via) = fields.split_at(fields.iter().position(|field| *field == "via")? + 1);
    match via {
        ["inet" | "inet6", gateway, ..] | [gateway, ..] => Some(gateway),
        [] => None,
    }
}

pub(crate) fn token_after<'a>(parts: &'a [&str], key: &str) -> Option<&'a str> {
    parts
        .iter()
        .position(|part| *part == key)
        .and_then(|idx| parts.get(idx + 1).copied())
}

fn address_source(line: &str) -> String {
    if line.split_whitespace().any(|value| value == "dynamic") {
        "dynamic".into()
    } else if line.split_whitespace().any(|value| value == "temporary") {
        "temporary".into()
    } else {
        "unknown".into()
    }
}

fn interface_kind(interface_name: &str) -> String {
    let name = interface_name.to_ascii_lowercase();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|prefix| name.starts_with(prefix));
    if starts(&["lo"]) {
        "loopback"
    } else if starts(&["ppp"]) {
        "ppp"
    } else if starts(&["utun", "tun", "tap", "wg", "vpn", "tailscale", "zt"]) {
        "tunnel (name hint)"
    } else if starts(&["br", "bridge"]) {
        "bridge (name hint)"
    } else if starts(&["vlan"]) || name.contains('.') {
        "vlan (name hint)"
    } else if starts(&["veth", "vet", "docker", "virbr", "vmnet", "awdl"]) {
        "virtual (name hint)"
    } else if starts(&["wl", "wifi"]) {
        "wifi (name hint)"
    } else if starts(&["eth", "en"]) {
        "ethernet-like (name hint)"
    } else {
        "unknown"
    }
    .into()
}

pub(crate) fn network_cidr(ip_cidr: &str) -> Option<String> {
    let (ip, prefix) = ip_cidr.split_once('/')?;
    let prefix = prefix.parse::<u8>().ok()?;
    let ip = ip.parse::<IpAddr>().ok()?;
    match ip {
        IpAddr::V4(ip) => ipv4_network_cidr(ip, prefix),
        IpAddr::V6(ip) => ipv6_network_cidr(ip, prefix),
    }
}

fn ipv4_network_cidr(ip: Ipv4Addr, prefix: u8) -> Option<String> {
    if prefix > 32 {
        return None;
    }
    let raw = u32::from(ip);
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    Some(format!("{}/{}", Ipv4Addr::from(raw & mask), prefix))
}

fn ipv6_network_cidr(ip: Ipv6Addr, prefix: u8) -> Option<String> {
    if prefix > 128 {
        return None;
    }
    let raw = u128::from(ip);
    let mask = if prefix == 0 {
        0
    } else {
        u128::MAX << (128 - prefix)
    };
    Some(format!("{}/{}", Ipv6Addr::from(raw & mask), prefix))
}
