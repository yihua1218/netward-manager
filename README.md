# Netward Manager / 網境管家

Netward Manager is a local-first inventory and configuration tool for OpenWrt routers, VPN profiles, SSH hosts, SSH identities, and trust relationships.

The current implementation focuses on the MVP from `REQUIREMENTS.md`:

- YAML-based inventory in `inventory/netward.yaml`
- SSH host and identity metadata
- duplicate alias and missing reference validation
- generated `.ssh/config` preview
- diff and safe local apply with backup
- optional web UI backed by the same inventory model

## Quick Start

```bash
cp .env.example .env
cargo run -- init
cargo run -- inventory
cargo run -- ssh validate
cargo run -- ssh preview
cargo run -- diff
```

To write the generated config:

```bash
cargo run -- apply --target ~/.ssh/config.d/netward.generated
```

Use `--dry-run` or omit `--yes` to review before writing. Existing target files are backed up before replacement.

## Web UI

```bash
cd frontend
npm install
npm run build
cd ..
cargo run -- server
```

Then open `http://127.0.0.1:4173`.

Guests can only see aggregate statistics. Login is passwordless: enter an email address and Netward will send a magic link if SMTP is configured, or log the link on the server during local development. `ADMIN_EMAIL` receives the admin role; other authenticated users receive the user role.

Netward stores runtime data in local SQLite by default. Set `POSTGRES_BACKUP_URL` to enable periodic PostgreSQL backup mirroring.

For frontend development:

```bash
cargo run -- server
cd frontend
npm run dev
```

The Vite dev server proxies `/api` to the Rust server.

## Inventory

The default inventory file is `inventory/netward.yaml`. It is designed to be human-readable, diff-friendly, and safe for Git. Private SSH keys, VPN private keys, passwords, and other secrets should be referenced through external secret locations rather than stored directly in the file.
