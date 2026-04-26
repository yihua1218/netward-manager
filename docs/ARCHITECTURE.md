# Architecture

Netward Manager is a Rust Axum backend with a Vite React frontend.

## Backend

- `src/web.rs`: HTTP API, SPA serving, background probe/import jobs.
- `src/db.rs`: SQLite migration and connection setup.
- `src/ssh_import.rs`: SSH config and public key import.
- `src/ssh_config.rs`: Inventory validation and SSH config rendering.
- `src/backup.rs`: Optional PostgreSQL backup mirroring.
- `src/inventory.rs`: Shared inventory data model.

## Frontend

- `frontend/src/App.tsx`: Main dashboard and views.
- `frontend/src/AuthContext.tsx`: Magic-link user session handling.
- `frontend/src/i18n.ts`: English and Traditional Chinese labels.

## Storage

SQLite is the source of truth for runtime data. PostgreSQL backup is optional and mirrors tables on a schedule when `POSTGRES_BACKUP_URL` is configured.

Major data areas:

- users and user settings
- SSH import sources
- SSH hosts and keys
- authorized_keys audit records
- network interface, route, VPN, and OpenWrt client probe data
- SSH config backup/remote config analysis
- local problem reports and assistant logs
