use super::{observation, Section, Snapshot, Status};
use crate::network_observation::{network_cidr, ParsedInterface, ParsedRoute};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{btree_map::Entry, BTreeMap, BTreeSet},
    net::IpAddr,
};

const FRAME: &str = "NETWARD/WINDOWS/1";
const SCRIPT: &str = include_str!("windows.ps1");

pub(super) fn encoded_command() -> String {
    let script: Vec<_> = SCRIPT.encode_utf16().flat_map(u16::to_le_bytes).collect();
    format!(
        "powershell.exe -NoLogo -NoProfile -NonInteractive -EncodedCommand {}",
        STANDARD.encode(script)
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum QueryStatus {
    Ok,
    Denied,
    Unsupported,
    Error,
}

#[derive(Deserialize)]
struct Query {
    status: QueryStatus,
    rows: Vec<Value>,
}

impl Query {
    fn sections<T: DeserializeOwned>(query: Option<Self>) -> Section<Vec<T>> {
        match query {
            Some(Self {
                status: QueryStatus::Ok,
                rows,
            }) => {
                let count = rows.len();
                let items: Vec<_> = rows
                    .into_iter()
                    .filter_map(|row| serde_json::from_value(row).ok())
                    .collect();
                let invalid = count - items.len();
                observation(items, BTreeMap::from([("invalid_row", invalid)]))
            }
            Some(Self {
                status: QueryStatus::Denied,
                ..
            }) => Section::unavailable(Status::Denied),
            Some(Self {
                status: QueryStatus::Unsupported,
                ..
            }) => Section::unavailable(Status::Unsupported),
            Some(Self {
                status: QueryStatus::Error,
                ..
            }) => Section::unavailable(Status::Error),
            None => Section::unavailable(Status::Missing),
        }
    }
}

#[derive(Deserialize)]
struct Report {
    hostname: Option<String>,
    user: Option<String>,
    ip_interfaces: Option<Query>,
    addresses: Option<Query>,
    adapters: Option<Query>,
    visible_adapters: Option<Query>,
    ipv4: Option<Query>,
    ipv6: Option<Query>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Interface {
    interface_index: u32,
    interface_alias: String,
    #[serde(rename = "family")]
    family: Family,
    #[serde(rename = "state")]
    state: String,
    interface_metric: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Address {
    interface_index: u32,
    interface_alias: String,
    #[serde(rename = "family")]
    family: Family,
    #[serde(rename = "IPAddress")]
    ip_address: String,
    prefix_length: u8,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Adapter {
    interface_index: Option<u32>,
    #[serde(rename = "state")]
    state: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Route {
    interface_index: u32,
    interface_alias: Option<String>,
    destination_prefix: String,
    next_hop: String,
    route_metric: u32,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Family {
    V4,
    V6,
}

impl<'de> Deserialize<'de> for Family {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match u8::deserialize(deserializer)? {
            2 => Ok(Self::V4),
            23 => Ok(Self::V6),
            _ => Err(serde::de::Error::custom("unsupported address family")),
        }
    }
}

impl Family {
    fn name(self) -> &'static str {
        match self {
            Self::V4 => "ipv4",
            Self::V6 => "ipv6",
        }
    }

    fn ip(self, value: &str) -> Option<IpAddr> {
        let ip: IpAddr = value.parse().ok()?;
        (ip.is_ipv4() == (self == Self::V4)).then_some(ip)
    }
}

#[derive(Serialize)]
pub(super) struct Details {
    route_store: &'static str,
    ip_interfaces: Status,
    ip_interface_indices: Option<usize>,
    ip_addresses: Status,
    adapters: Status,
    visible_adapters: Status,
    adapter_count_including_hidden: Option<usize>,
    visible_adapter_count: Option<usize>,
    hidden_adapter_count: Option<usize>,
}

impl Details {
    pub(super) fn complete(&self) -> bool {
        [
            self.ip_interfaces,
            self.ip_addresses,
            self.adapters,
            self.visible_adapters,
        ]
        .into_iter()
        .all(Status::successful)
            && self.hidden_adapter_count.is_some()
    }

    pub(super) fn print(&self) {
        println!("  Windows route store {}", self.route_store);
        println!(
            "  IP interface indices {:?} ({:?}), IP addresses {:?}",
            self.ip_interface_indices, self.ip_interfaces, self.ip_addresses
        );
        println!(
            "  Adapters including hidden {:?} ({:?}), visible {:?} ({:?}), hidden {:?}",
            self.adapter_count_including_hidden,
            self.adapters,
            self.visible_adapter_count,
            self.visible_adapters,
            self.hidden_adapter_count
        );
    }
}

type InterfaceKey = (u32, Family);

fn text(value: Option<&str>) -> Option<String> {
    value
        .filter(|value| !value.trim().is_empty() && !value.chars().any(char::is_control))
        .map(str::to_string)
}

fn identity(value: Option<String>) -> Section<String> {
    match value {
        Some(value) => text(Some(&value)).map_or_else(
            || Section::unavailable(Status::InvalidOutput),
            |value| Section::observed(value, Status::Ok),
        ),
        None => Section::unavailable(Status::Missing),
    }
}

pub(super) fn decode(snapshot: &mut Snapshot, output: &str) {
    let mut lines = output
        .lines()
        .skip_while(|line| line.trim_start_matches('\u{feff}') != FRAME);
    if lines.next().is_none() {
        snapshot.execution = Status::InvalidOutput;
        return;
    }
    let json = lines.collect::<Vec<_>>().join("\n");
    let Ok(report) = serde_json::from_str::<Report>(&json) else {
        snapshot.execution = Status::InvalidOutput;
        return;
    };
    snapshot.execution = Status::Ok;
    snapshot.platform = Section::observed("windows", Status::Ok);
    snapshot.hostname = identity(report.hostname);
    snapshot.execution_user = identity(report.user);
    snapshot.os_release_id = Section::unavailable(Status::Unsupported);
    let interfaces = Query::sections::<Interface>(report.ip_interfaces);
    let addresses = Query::sections::<Address>(report.addresses);
    let adapters = Query::sections::<Adapter>(report.adapters);
    let visible = Query::sections::<Value>(report.visible_adapters);
    let adapter_count = row_count(&adapters);
    let visible_count = row_count(&visible);
    snapshot.windows = Some(Details {
        route_store: "ActiveStore",
        ip_interfaces: interfaces.status,
        ip_interface_indices: interfaces
            .data
            .as_ref()
            .filter(|_| interfaces.status.successful())
            .map(|rows| {
                rows.iter()
                    .map(|row| row.interface_index)
                    .collect::<BTreeSet<_>>()
                    .len()
            }),
        ip_addresses: addresses.status,
        adapters: adapters.status,
        visible_adapters: visible.status,
        adapter_count_including_hidden: adapter_count,
        visible_adapter_count: visible_count,
        hidden_adapter_count: adapter_count
            .zip(visible_count)
            .and_then(|(total, visible)| total.checked_sub(visible)),
    });
    let (items, index) = join_interfaces(interfaces, addresses, &adapters);
    snapshot.interfaces = items;
    snapshot.ipv4_routes = routes(report.ipv4, Family::V4, &index);
    snapshot.ipv6_routes = routes(report.ipv6, Family::V6, &index);
}

fn row_count<T>(section: &Section<Vec<T>>) -> Option<usize> {
    section
        .data
        .as_ref()
        .filter(|_| section.status.successful())
        .map(Vec::len)
}

fn join_interfaces(
    interfaces: Section<Vec<Interface>>,
    addresses: Section<Vec<Address>>,
    adapters: &Section<Vec<Adapter>>,
) -> (
    Section<Vec<ParsedInterface>>,
    BTreeMap<InterfaceKey, ParsedInterface>,
) {
    let mut adapter_states = BTreeMap::new();
    for adapter in adapters.data.iter().flatten() {
        if let Some(index) = adapter.interface_index.filter(|index| *index != 0) {
            let state = text(Some(&adapter.state));
            adapter_states
                .entry(index)
                .and_modify(|current| {
                    if *current != state {
                        *current = None;
                    }
                })
                .or_insert(state);
        }
    }
    let mut index = BTreeMap::new();
    let mut excluded = BTreeMap::new();
    let mut items = Vec::new();
    let mut addressed = BTreeSet::new();
    for row in interfaces.data.into_iter().flatten() {
        let key = (row.interface_index, row.family);
        let mut iface = interface(key, &row.interface_alias, &adapter_states);
        iface.interface_metric = row.interface_metric;
        iface.link_state = text(Some(&row.state));
        match index.entry(key) {
            Entry::Vacant(entry) => {
                entry.insert(iface);
            }
            Entry::Occupied(mut entry) => {
                *excluded.entry("duplicate_interface_key").or_default() += 1;
                entry.get_mut().interface_metric = None;
                entry.get_mut().link_state = None;
            }
        }
    }
    for row in addresses.data.into_iter().flatten() {
        let Some(ip) = row
            .family
            .ip(row.ip_address.split('%').next().unwrap_or_default())
        else {
            *excluded.entry("invalid_address").or_default() += 1;
            continue;
        };
        let cidr = format!("{ip}/{}", row.prefix_length);
        let Some(network) = network_cidr(&cidr) else {
            *excluded.entry("invalid_address").or_default() += 1;
            continue;
        };
        let key = (row.interface_index, row.family);
        let iface = index
            .get(&key)
            .cloned()
            .unwrap_or_else(|| interface(key, &row.interface_alias, &adapter_states));
        addressed.insert(key);
        items.push(ParsedInterface {
            ip_cidr: Some(cidr),
            network_cidr: Some(network),
            ..iface
        });
    }
    items.extend(
        index
            .iter()
            .filter(|(key, _)| !addressed.contains(key))
            .map(|(_, row)| row.clone()),
    );
    let incomplete = [interfaces.status, addresses.status]
        .into_iter()
        .find(|status| !status.successful());
    let mut section = observation(items, excluded);
    if let Some(status) = incomplete {
        section.status = if section.data.as_ref().is_some_and(|data| !data.is_empty()) {
            Status::Partial
        } else {
            section.data = None;
            status
        };
    }
    (section, index)
}

fn interface(
    key: InterfaceKey,
    alias: &str,
    adapter_states: &BTreeMap<u32, Option<String>>,
) -> ParsedInterface {
    ParsedInterface {
        interface_name: text(Some(alias)).unwrap_or_else(|| format!("ifIndex {}", key.0)),
        interface_index: Some(key.0),
        interface_metric: None,
        adapter_status: adapter_states.get(&key.0).cloned().flatten(),
        ip_cidr: None,
        peer_cidr: None,
        mac_address: None,
        ip_family: Some(key.1.name().into()),
        network_cidr: None,
        address_source: None,
        interface_kind: None,
        admin_up: None,
        link_state: None,
    }
}

fn routes(
    query: Option<Query>,
    family: Family,
    index: &BTreeMap<InterfaceKey, ParsedInterface>,
) -> Section<Vec<ParsedRoute>> {
    let input = Query::sections::<Route>(query);
    let Some(rows) = input.data else {
        return Section {
            data: None,
            status: input.status,
            excluded_rows: input.excluded_rows,
            route_view: None,
        };
    };
    let mut excluded = input.excluded_rows;
    let routes = rows
        .into_iter()
        .filter_map(|row| {
            let route = route(row, family, index);
            if route.is_none() {
                *excluded.entry("invalid_route").or_default() += 1;
            }
            route
        })
        .collect();
    observation(routes, excluded)
}

fn route(
    row: Route,
    family: Family,
    index: &BTreeMap<InterfaceKey, ParsedInterface>,
) -> Option<ParsedRoute> {
    let (base, _) = row.destination_prefix.split_once('/')?;
    family.ip(base)?;
    network_cidr(&row.destination_prefix)?;
    let (next_hop, zone) = row
        .next_hop
        .split_once('%')
        .map_or((row.next_hop.as_str(), None), |(ip, zone)| {
            (ip, text(Some(zone)))
        });
    let gateway = family.ip(next_hop)?;
    let interface = index.get(&(row.interface_index, family));
    Some(ParsedRoute {
        route_scope: None,
        table_name: Some("ActiveStore".into()),
        metric: Some(row.route_metric),
        interface_name: interface
            .map(|iface| iface.interface_name.clone())
            .or_else(|| text(row.interface_alias.as_deref())),
        interface_index: Some(row.interface_index),
        interface_metric: interface.and_then(|iface| iface.interface_metric),
        ip_family: family.name().into(),
        is_default: matches!(row.destination_prefix.as_str(), "0.0.0.0/0" | "::/0"),
        destination: row.destination_prefix,
        gateway_ip: Some(gateway.to_string()),
        gateway_zone: zone,
        gateway_link: None,
        gateway_mac: None,
        route_kind: None,
        flags: None,
        row_class: None,
        expires_in_seconds: None,
        source_selector: None,
        raw_line: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workstation::Target;
    use serde_json::json;

    #[test]
    fn command_encodes_only_the_checked_in_script_and_fits_cmd() {
        let command = encoded_command();
        let encoded = command
            .strip_prefix("powershell.exe -NoLogo -NoProfile -NonInteractive -EncodedCommand ")
            .unwrap();
        let bytes = STANDARD.decode(encoded).unwrap();
        let utf16: Vec<_> = bytes
            .chunks_exact(2)
            .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
            .collect();
        assert_eq!(String::from_utf16(&utf16).unwrap(), SCRIPT);
        assert!(command.len() < 7900);
    }

    #[test]
    fn joins_by_index_and_family_and_counts_adapters_separately() {
        let mut snapshot = Snapshot::new(Target::Local);
        let fixture = json!({
            "hostname":"範例主機","user":"DOMAIN\\測試者",
            "ip_interfaces":{"status":"ok","rows":[
                {"InterfaceIndex":4,"InterfaceAlias":"乙太網路","family":2,"state":"Connected","InterfaceMetric":15},
                {"InterfaceIndex":4,"InterfaceAlias":"乙太網路","family":23,"state":"Disconnected","InterfaceMetric":45},
                {"InterfaceIndex":7,"InterfaceAlias":"乙太網路","family":2,"state":"Connected","InterfaceMetric":5}
            ]},
            "addresses":{"status":"ok","rows":[
                {"InterfaceIndex":4,"InterfaceAlias":"乙太網路","family":2,"IPAddress":"192.0.2.10","PrefixLength":24},
                {"InterfaceIndex":4,"InterfaceAlias":"乙太網路","family":23,"IPAddress":"fe80::1%4","PrefixLength":64}
            ]},
            "adapters":{"status":"ok","rows":[
                {"InterfaceIndex":4,"state":"Up"},{"InterfaceIndex":7,"state":"Up"},{"InterfaceIndex":44,"state":"Not Present"}
            ]},
            "visible_adapters":{"status":"ok","rows":[{"InterfaceIndex":4},{"InterfaceIndex":7}]},
            "ipv4":{"status":"ok","rows":[
                {"InterfaceIndex":4,"DestinationPrefix":"0.0.0.0/0","NextHop":"192.0.2.1","RouteMetric":10},
                {"InterfaceIndex":7,"DestinationPrefix":"0.0.0.0/0","NextHop":"192.0.2.2","RouteMetric":15},
                {"InterfaceIndex":7,"DestinationPrefix":"192.0.2.0/24","NextHop":"0.0.0.0","RouteMetric":25}
            ]},
            "ipv6":{"status":"ok","rows":[
                {"InterfaceIndex":4,"DestinationPrefix":"::/0","NextHop":"fe80::ff%4","RouteMetric":512},
                {"InterfaceIndex":9,"InterfaceAlias":"未對應介面","DestinationPrefix":"2001:db8::/32","NextHop":"::","RouteMetric":1}
            ]}
        });
        decode(
            &mut snapshot,
            &format!("banner\r\n\u{feff}{FRAME}\r\n{fixture}\r\n"),
        );
        assert!(snapshot.complete());
        let encoded = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(encoded["hostname"]["data"], "範例主機");
        assert_eq!(encoded["windows"]["ip_interface_indices"], 2);
        assert_eq!(encoded["windows"]["adapter_count_including_hidden"], 3);
        assert_eq!(encoded["windows"]["hidden_adapter_count"], 1);
        let interfaces = snapshot.interfaces.data.unwrap();
        assert_eq!(interfaces.len(), 3);
        assert_eq!(interfaces[1].ip_cidr.as_deref(), Some("fe80::1/64"));
        assert_eq!(interfaces[1].link_state.as_deref(), Some("Disconnected"));
        assert_eq!(interfaces[2].interface_index, Some(7));
        assert!(interfaces[2].ip_cidr.is_none());
        let ipv4 = snapshot.ipv4_routes.data.unwrap();
        assert_eq!(ipv4.iter().filter(|route| route.is_default).count(), 2);
        assert_eq!(ipv4[0].interface_metric, Some(15));
        assert_eq!(ipv4[1].interface_metric, Some(5));
        assert_eq!(ipv4[1].metric, Some(15));
        assert_eq!(ipv4[2].gateway_ip.as_deref(), Some("0.0.0.0"));
        let ipv6 = snapshot.ipv6_routes.data.unwrap();
        assert_eq!(ipv6[0].interface_metric, Some(45));
        assert_eq!(ipv6[0].gateway_zone.as_deref(), Some("4"));
        assert_eq!(ipv6[1].interface_metric, None);
        assert_eq!(ipv6[1].interface_name.as_deref(), Some("未對應介面"));
    }

    #[test]
    fn preserves_empty_denied_error_unsupported_and_partial() {
        let mut snapshot = Snapshot::new(Target::Local);
        let fixture = json!({
            "ip_interfaces":{"status":"ok","rows":[
                {"InterfaceIndex":4,"InterfaceAlias":"Ethernet","family":2,"state":"Connected","InterfaceMetric":15}
            ]},
            "addresses":{"status":"denied","rows":[]},
            "adapters":{"status":"unsupported","rows":[]},
            "visible_adapters":{"status":"error","rows":[]},
            "ipv4":{"status":"ok","rows":[]},
            "ipv6":{"status":"ok","rows":[
                {"InterfaceIndex":4,"DestinationPrefix":"::/0","NextHop":"fe80::1","RouteMetric":1},
                {"InterfaceIndex":4,"DestinationPrefix":"bad","NextHop":"::","RouteMetric":1}
            ]}
        });
        decode(&mut snapshot, &format!("{FRAME}\n{fixture}"));
        assert!(!snapshot.complete());
        assert_eq!(snapshot.interfaces.status, Status::Partial);
        assert_eq!(snapshot.ipv4_routes.status, Status::Empty);
        assert_eq!(snapshot.ipv6_routes.status, Status::Partial);
        assert_eq!(snapshot.ipv6_routes.excluded_rows["invalid_route"], 1);
        let details = snapshot.windows.unwrap();
        assert_eq!(details.ip_addresses, Status::Denied);
        assert_eq!(details.adapters, Status::Unsupported);
        assert_eq!(details.visible_adapters, Status::Error);
        assert_eq!(details.hidden_adapter_count, None);
    }
}
