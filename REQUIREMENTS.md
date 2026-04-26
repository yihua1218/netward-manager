# Netward Manager Requirements

## Project Identity

- Repository name: `netward`
- English name: Netward Manager
- Chinese name: 網境管家

## 1. Overview

Netward Manager is a network management project designed to help operators manage OpenWrt routers, maintain OpenVPN and WireGuard VPN connectivity, and coordinate SSH access information across trusted hosts.

The system should provide a structured way to inventory network devices, track VPN endpoints and tunnels, manage SSH keys and trust relationships, and synchronize well-organized `.ssh/config` entries across multiple machines.

## 2. Goals

- Provide a central source of truth for routers, VPN endpoints, SSH hosts, SSH identities, and trust relationships.
- Help configure and maintain OpenWrt routers in a repeatable and auditable way.
- Manage OpenVPN and WireGuard connection profiles, status, metadata, and deployment targets.
- Organize SSH host aliases, connection settings, identity files, jump hosts, and trusted keys.
- Generate and synchronize clean `.ssh/config` files for each managed host.
- Reduce configuration drift between machines.
- Make network access easier to understand, review, back up, and restore.

## 3. Non-Goals

- Netward Manager is not intended to replace OpenWrt LuCI.
- It is not a full enterprise network monitoring platform.
- It is not a password manager.
- It should not store private SSH keys or VPN private keys in plain text.
- It should not silently modify remote systems without explicit operator approval.

## 4. Target Users

- Homelab operators managing multiple routers, VPNs, and hosts.
- Network administrators maintaining OpenWrt-based environments.
- Developers or operators who use SSH heavily across local, remote, and VPN-connected machines.
- Small teams that need a consistent SSH and VPN access inventory.

## 5. Core Concepts

### 5.1 Managed Network

A managed network represents a logical environment, such as:

- Home network
- Lab network
- Office network
- Cloud/VPS environment
- VPN-only environment

Each managed network may contain routers, hosts, VPN peers, SSH identities, and access policies.

### 5.2 Router

A router is a managed OpenWrt device. Netward Manager should track:

- Device name
- Hostname or management IP
- OpenWrt version
- Model or board information
- LAN/WAN interfaces
- Wireless interfaces, when available
- Firewall zones
- DHCP and DNS settings
- Installed packages relevant to VPN, SSH, and network management

### 5.3 Host

A host is any machine that can be reached or managed through SSH.

Host metadata should include:

- Canonical host name
- SSH aliases
- IP addresses and DNS names
- Network membership
- User names
- Port
- Identity file references
- ProxyJump or bastion settings
- Tags
- Notes
- Trust status

### 5.4 SSH Identity

An SSH identity represents a public/private key pair reference. Netward Manager should track metadata without requiring private key storage.

Identity metadata should include:

- Identity name
- Public key fingerprint
- Public key material
- Key type
- Owner
- Local identity file path
- Intended usage
- Expiration or rotation metadata, when applicable

### 5.5 Trust Relationship

A trust relationship describes which SSH public keys are trusted by which hosts, users, or services.

The project should help answer:

- Which key can log in to which host?
- Which host trusts a given key?
- Which keys are unknown, stale, duplicated, or unused?
- Which hosts have missing or unexpected authorized keys?

### 5.6 VPN Profile

A VPN profile represents either an OpenVPN or WireGuard connection.

VPN metadata should include:

- VPN type: OpenVPN or WireGuard
- Profile name
- Endpoint
- Peer identity
- Allowed IPs or routed subnets
- DNS settings
- Target router or host
- Deployment status
- Last known connection status
- Configuration source
- Secret storage reference

## 6. Functional Requirements

### 6.1 OpenWrt Router Management

The system should:

- Register OpenWrt routers as managed devices.
- Connect to routers through SSH.
- Detect basic OpenWrt system information.
- Read selected router configuration from UCI.
- Support configuration snapshots before changes.
- Track router configuration history.
- Generate planned router changes before applying them.
- Support dry-run mode where possible.
- Apply selected OpenWrt settings through controlled operations.
- Validate required packages for OpenVPN, WireGuard, SSH, and firewall features.
- Report configuration drift between expected and actual router state.

Initial OpenWrt management areas:

- Network interfaces
- Static DHCP leases
- DNS host entries
- Firewall zones and forwarding rules
- WireGuard interfaces and peers
- OpenVPN service profiles
- Dropbear or OpenSSH access settings

### 6.2 OpenVPN Management

The system should:

- Import existing OpenVPN client and server profiles.
- Track OpenVPN configuration files and deployment targets.
- Validate basic OpenVPN profile structure.
- Detect referenced certificates, keys, and auth files without exposing secrets.
- Track connection intent, such as client, server, site-to-site, or remote access.
- Support profile deployment to OpenWrt routers or local hosts.
- Show service status when connected to a managed host.
- Record profile notes, tags, and related hosts.

### 6.3 WireGuard Management

The system should:

- Register WireGuard interfaces and peers.
- Track public keys, endpoints, allowed IPs, keepalive settings, and routes.
- Generate peer configuration templates.
- Support router-side and host-side WireGuard deployment metadata.
- Detect duplicate public keys or overlapping allowed IPs.
- Report missing peers or configuration drift.
- Support QR-code export for client profiles when appropriate.
- Keep private keys outside the default project database unless an encrypted secret backend is explicitly configured.

### 6.4 SSH Host Inventory

The system should:

- Maintain a structured inventory of SSH hosts.
- Support multiple aliases per host.
- Support multiple users per host.
- Support different identity files for different aliases or users.
- Support ProxyJump and bastion host definitions.
- Support per-host SSH options such as:
  - `HostName`
  - `User`
  - `Port`
  - `IdentityFile`
  - `IdentitiesOnly`
  - `ProxyJump`
  - `ForwardAgent`
  - `LocalForward`
  - `RemoteForward`
  - `ServerAliveInterval`
  - `StrictHostKeyChecking`
  - `UserKnownHostsFile`
- Validate generated SSH config entries.
- Detect duplicate aliases and conflicting definitions.

### 6.5 SSH Key and Trust Management

The system should:

- Import SSH public keys from local files.
- Discover local SSH public keys.
- Track public key fingerprints.
- Associate keys with owners, hosts, and usage purposes.
- Read remote `authorized_keys` files after explicit approval.
- Compare expected trusted keys with actual remote trusted keys.
- Detect unknown, stale, duplicated, or missing keys.
- Generate planned changes for `authorized_keys`.
- Support manual approval before modifying remote trust.
- Avoid storing private key material by default.

### 6.6 `.ssh/config` Coordination and Synchronization

The system should:

- Generate `.ssh/config` files from structured host inventory.
- Support machine-specific config rendering.
- Support shared config blocks and local overrides.
- Preserve manually managed sections when configured to do so.
- Sort and group host entries by network, role, tag, or user preference.
- Detect unmanaged entries in existing config files.
- Detect conflicts between generated and existing config entries.
- Support backup before writing config files.
- Support preview, diff, and apply workflow.
- Support include-based organization, such as:
  - `~/.ssh/config`
  - `~/.ssh/config.d/netward.generated`
  - `~/.ssh/config.d/local`
- Support syncing generated config to multiple managed machines.

### 6.7 Configuration Repository

The system should store structured configuration in a repository-friendly format.

Preferred characteristics:

- Human-readable
- Diff-friendly
- Validatable
- Suitable for Git version control
- Separable from secrets

Potential formats:

- YAML for inventory and desired state
- JSON Schema for validation
- Markdown for human documentation
- Encrypted external secret references for sensitive material

### 6.8 CLI

The project should provide a command-line interface.

Initial command groups:

- `netward init`
- `netward inventory`
- `netward router`
- `netward vpn`
- `netward ssh`
- `netward keys`
- `netward trust`
- `netward config`
- `netward diff`
- `netward apply`

The CLI should support:

- Dry-run mode
- Verbose output
- JSON output for automation
- Clear error messages
- Confirmation prompts before remote changes

### 6.9 Optional Web UI

A web UI may be added after the CLI and data model stabilize.

Potential UI areas:

- Network inventory dashboard
- Router detail view
- VPN profile and peer view
- SSH host catalog
- Key trust graph
- Pending change review
- `.ssh/config` preview and diff

## 7. Data Requirements

### 7.1 Inventory Data

The system should model:

- Networks
- Routers
- Hosts
- Users
- SSH identities
- Trusted keys
- VPN profiles
- VPN peers
- Tags
- Notes
- Machine-specific rendering rules

### 7.2 Secret Handling

Secrets should be handled carefully.

The system should:

- Avoid storing private keys, passwords, and VPN secrets in plain text.
- Support references to external secret locations.
- Clearly mark fields that may contain sensitive data.
- Prevent accidental display of secrets in logs.
- Support redacted output.
- Make secret storage pluggable in the future.

Potential secret backends:

- Local file paths
- macOS Keychain
- 1Password CLI
- Bitwarden CLI
- SOPS-encrypted files
- age-encrypted files

## 8. Security Requirements

- Remote changes must require explicit operator approval by default.
- Generated changes must be previewable before apply.
- Backups must be created before modifying local SSH config files.
- Private keys must never be printed in logs.
- Sensitive values must be redacted from terminal and UI output.
- The project should distinguish between public key material and private secrets.
- SSH host key verification behavior must be explicit.
- Risky SSH options such as disabled strict host key checking should be flagged.
- Trust relationship changes should be auditable.
- Configuration files should have appropriate filesystem permissions.

## 9. Reliability Requirements

- Failed operations should be recoverable.
- Local config writes should be atomic where possible.
- Backups should include timestamps.
- Remote changes should be applied in small, reviewable steps.
- Network timeouts should be configurable.
- The system should provide clear diagnostics when SSH, OpenWrt, OpenVPN, or WireGuard commands fail.
- Drift detection should not require applying changes.

## 10. Validation Requirements

The system should validate:

- Inventory schema
- Duplicate host aliases
- Invalid SSH option names
- Missing identity references
- Missing host references
- Invalid IP addresses and CIDR ranges
- Overlapping VPN allowed IPs
- Invalid WireGuard public keys
- Missing OpenVPN referenced files
- Unsafe generated `.ssh/config` output
- Unknown trust relationships

## 11. Suggested MVP Scope

The first usable version should focus on local inventory and SSH config generation.

MVP features:

- Repository initialization
- YAML-based network and host inventory
- SSH identity metadata
- SSH host alias management
- `.ssh/config` generation
- Config preview and diff
- Backup and apply to the local machine
- Duplicate alias detection
- Basic WireGuard profile inventory
- Basic OpenVPN profile inventory
- Basic OpenWrt router inventory

MVP exclusions:

- Automatic remote router configuration changes
- Automatic `authorized_keys` modification
- Full web UI
- Secret backend integration
- Continuous monitoring

## 12. Future Scope

Potential future features:

- OpenWrt UCI read and apply support
- OpenWrt package validation
- Remote SSH config synchronization
- Authorized keys audit and reconciliation
- VPN status checks
- WireGuard peer generation and deployment
- OpenVPN profile deployment
- Trust graph visualization
- Web UI
- Scheduled drift checks
- Git-backed change approval workflow
- Team-based access policies
- Plugin system for additional router platforms

## 13. Example User Stories

- As a homelab operator, I want to define all SSH hosts in one inventory so that my `.ssh/config` stays clean and consistent.
- As a network administrator, I want to see which keys are trusted by each host so that I can remove stale access.
- As a router maintainer, I want to snapshot OpenWrt configuration before applying changes so that I can recover from mistakes.
- As a VPN user, I want to track WireGuard peers and allowed IPs so that I can avoid conflicting routes.
- As a developer using multiple machines, I want machine-specific SSH config rendering so that each workstation gets the right local identity paths.
- As an operator, I want every proposed remote change to show a diff before it is applied.

## 14. Success Criteria

The project is successful when:

- A user can define routers, hosts, VPN profiles, and SSH identities in structured files.
- A user can generate a clean `.ssh/config` from inventory data.
- The generated SSH config can be previewed, diffed, backed up, and applied safely.
- Duplicate or conflicting SSH host definitions are detected before apply.
- SSH key trust relationships can be represented and reviewed.
- OpenWrt, OpenVPN, and WireGuard objects can be tracked consistently even before full automation is implemented.
- Sensitive information is kept out of normal logs and repository files by default.

## 15. Open Questions

- Should the first implementation be written in Go, Rust, Python, or TypeScript?
- Should the inventory schema prioritize human editing or generated machine precision?
- Should the project use a single monolithic YAML file or a directory-based inventory layout?
- Which secret backend should be supported first?
- Should remote synchronization be push-based, pull-based, or Git-based?
- Should `.ssh/config` generation use a fully managed file or an include-based model by default?
- How much OpenWrt configuration should be managed in the first router automation milestone?
