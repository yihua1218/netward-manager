use crate::topology::TopologyResponse;

pub fn export_plantuml(topology: &TopologyResponse) -> String {
    let mut output = String::from("@startuml\n");
    output.push_str("title Netward Manager Network Topology\n");
    output.push_str(&format!(
        "{} snapshot {}\n",
        char::from(39),
        topology.snapshot_version
    ));
    for node in &topology.nodes {
        let alias = plantuml_alias(&node.id);
        let label = plantuml_text(&node.label);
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
            plantuml_text(edge.label.as_deref().unwrap_or(&edge.edge_type))
        ));
    }
    output.push_str("@enduml\n");
    output
}

fn plantuml_alias(value: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("n_{:x}", Sha256::digest(value.as_bytes()))
}

fn plantuml_text(text: &str) -> String {
    text.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || " ._:-/()".contains(ch) {
                ch
            } else {
                '_'
            }
        })
        .collect()
}
