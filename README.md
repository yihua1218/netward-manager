# Netward Manager / 網境管家

[SSH 中心操作指南](docs/SSH-CENTER.zh-TW.md) 提供 /center 集中管理、重複檢查、發布、netward auto 配對及背景同步、netward center 手動同步，以及原生 SSH 選路原型。

Netward Manager is a local-first network operations inventory for SSH Hosts, OpenWrt routers, VPN links, SSH keys, `authorized_keys` trust, and managed SSH config generation.

It is designed for teams that have SSH hosts spread across many routers, accounts, ports, and private networks, and need one place to import, inspect, merge, audit, and review and download tenant SSH configuration previews.

[桌面版、AI 整理與 Yihua 登入](docs/DESKTOP-SSO.zh-TW.md)

## Current Capabilities

- Passwordless email magic-link login with guest, user, and admin roles.
- Per-user isolated inventory and settings.
- SQLite primary database with optional PostgreSQL backup mirroring.
- SSH config import from the local machine, an initial host, and reachable SSH Hosts.
- SSH Host merge/archive tooling, duplicate detection, subnet filters, and probe progress.
- OpenWrt detection with router inventory, DHCP/ARP/neighbor client collection, interface and route discovery.
- Network topology grouping by subnet, default gateway IP, and default gateway MAC.
- OpenVPN server/client discovery on routers.
- SSH key inventory with usage counts, trust counts, source host tracking, and key archive support.
- Tenant SSH config preview, download, validation and versioned diff. Shared Web SSH apply and restore are disabled.
- About page with Netward Assistant and local problem report collection.
- Docker image build support through GitHub Actions.

## Quick Start

```bash
cp .env.example .env
cargo run -- init
cd frontend
npm install
npm run build
cd ..
cargo run -- server --bind 127.0.0.1:4173
```

Open:

```text
http://127.0.0.1:4173
```

For local development with Vite:

```bash
cargo run -- server --bind 127.0.0.1:4173
cd frontend
npm run dev
```

## Documentation

- [Setup and Configuration](docs/SETUP.md)
- [Architecture](docs/ARCHITECTURE.md)
- [SSH Config Backup, Restore, and Replacement](docs/SSH-CONFIG.md)
- [Inventory, Probe Login, OpenWrt, and VPN Discovery](docs/INVENTORY-PROBING.md)
- [Docker Image](docs/DOCKER.md)
- [GitHub Actions Workflow](docs/GITHUB-ACTIONS.md)

## CLI Basics

```bash
cargo run -- inventory
cargo run -- ssh validate
cargo run -- ssh preview
cargo run -- diff
cargo run -- apply --target ~/.ssh/config.d/netward.generated
```

Use `--dry-run` or omit `--yes` to review before writing. Existing target files are backed up before replacement.

## Data Safety

Runtime state is stored in local SQLite by default. Private keys are not copied into generated SSH config. OpenVPN inspection records only sanitized metadata (config existence, mode, protocol, interface type, port, and service status) without storing raw config previews or secret-bearing fields.

Web never replaces or restores a shared SSH configuration. See the [SSH config guide](docs/SSH-CONFIG.md).

## License

UNLICENSED unless a repository owner adds a license file.
