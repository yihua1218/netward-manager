# Setup and Configuration

## Requirements

- Rust stable toolchain
- Node.js 24 or newer
- SQLite
- Optional PostgreSQL server for backup mirroring

## Environment

Copy `.env.example`:

```bash
cp .env.example .env
```

Important settings:

- `PUBLIC_URL`: Base URL used in magic-login links.
- `ADMIN_EMAIL`: Email address that receives the admin role.
- `DATABASE_URL`: SQLite URL, default `sqlite:data/netward.sqlite`.
- `POSTGRES_BACKUP_URL`: Optional PostgreSQL backup target.
- `NETWARD_INITIAL_SSH_*`: Optional initial SSH config import source.

## Build and Run

```bash
cd frontend
npm install
npm run build
cd ..
cargo run -- server --bind 127.0.0.1:4173
```

Magic links are emailed when SMTP is configured. Without SMTP, the login URL is printed in the server log for local development.

## User Isolation

Each authenticated user has an isolated inventory namespace. Imported hosts and keys are stored with:

- owner email
- source label
- source host
- source user
- source SSH port

This prevents data imported from different machines or accounts from overwriting one another.
