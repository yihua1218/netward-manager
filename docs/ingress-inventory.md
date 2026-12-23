# Read-only ingress inventory

The existing Netward session and administrator role protect `/api/ingress/snapshots` and `/api/ingress/diff?before=<id>&after=<id>`. The `/ingress` page loads those APIs. The browser bundle contains no inventory. Authentication, role decisions and the `no-store` policy use the existing API boundary.

Set `NETWARD_INGRESS_SNAPSHOT_FILE` to an absolute path outside the repository for a local, administrator-supplied JSON file. If the setting is absent, the page shows that the source is unconfigured. Use the collector below or provide an input capped at 2 MiB and update it with an atomic rename. Do not commit production snapshots, raw configuration, credentials, or private endpoints. The file is a curated export, not an adapter's raw response. Treat all displayed strings as administrator-visible.

The `netward.ingress/v1` contract groups routes by stable snapshot ID and network perspective. Each snapshot has an RFC 3339 timestamp. Rows specify domain, port (80 or 443), DNS, edge, SNI, method/path, backend, owner, health, confidence, last verification, optional TLS expiry, and typed observations with origin and revision. A route's ID must remain stable across snapshots for change tracking. Keep internal and external health as separate observations or rows. Use an explicit unknown value for facts not verified. Keep wildcard selectors literal. The conflict alert finds competing exact claims in the same network view; it does not infer overlaps between wildcard or prefix selectors.

The application accepts evidence tagged Cloudflare DNS, HE DDNS, HAProxy, nginx, Apache, Caddy, or HTTP/TLS probe. The standalone collector below implements the Cloudflare export, HE external resolution, curated HAProxy receipt and HTTP/TLS adapters. It does not run inside the web application.

## Collector

Run `python3 scripts/ingress-collect.py --config /absolute/private/config.json` for one pass, or add `--every 300` for a serial loop. An external scheduler can invoke one pass instead. Each invocation takes an exclusive lock on its private output, keeps the configured number of versions, and commits the new file using a same-directory atomic rename. Do not schedule multiple independent processes for the same output. The destination and all inputs must be outside a Git worktree. Keep them in a service-owned directory. Point `NETWARD_INGRESS_SNAPSHOT_FILE` at the output.

A configuration contains `output`, optional `retention` (default 20), and an explicit `routes` array. Each route contains `id`, `host`, `network`, `port`, `method`, `path`, `owner`, and `sources`. Configure a separate row per vantage. Missing or rejected evidence is recorded as unknown. Historical snapshots and the most recent successful value for an unchanged selector are retained. A failed probe reports unknown now, while its prior expiry and last verified timestamp remain visible. The API diff includes evidence state or revision changes and ignores routine timestamps.

| Source `kind` | Required settings | Checks |
| --- | --- | --- |
| `cloudflare-dns` | `zone`, `export`, `captured_at` | Local, captured Cloudflare read-only Records API JSON export. Match exact names and A, AAAA or CNAME only. Preserve the proxy flag. No API credential is read; stale or incomplete paginated exports become unknown. |
| `he-ddns` | `name` | Resolve A and AAAA through the configured implementation's public DoH resolver. Match the exact owner name. These values report external resolution, with no claim about HE authority or router WAN state. |
| `haproxy` | `agent`, `file` | One/DIR curated local receipt. Validate scope, identity label, age and exact route tuple. An optional configured `sha256` pins the file if supplied over a trusted channel. |
| `http-tls-probe` | `url` | Explicit HTTP 80 or HTTPS 443 HEAD only. Preserve the hostname for TLS and verify the certificate. Use optional `health_path` and `expected_status`. Non-public addresses require a configured `pinned_address` that matches DNS. Do not follow redirects, send credentials or read bodies. |

The `netward.host-receipt/v1` envelope includes `agent`, `source`, `observed_at`, and `routes`. A route matches `host`, `network`, `port`, `method` and `path` and exports just `edge`, `sni` and `backend`. An isolated producer can emit more fields, but the collector only copies the reviewed fields. The future nginx/Apache/Caddy adapters can use this same envelope with corresponding source values.

For unattended remote agents, verify a signed envelope before writing this local spool. Each agent needs its own provisioned verification key and allowlist of scopes. Bind signatures to the exact bytes, agent identity, sequence, capture time and intended inventory. Reject replay, expired, scope-mismatched or unsigned remote receipts. Local ownership and an optional digest pin in this MVP establish spool custody and integrity only. They do not authenticate a remote sender.

Run the isolated collector tests with `PYTHONDONTWRITEBYTECODE=1 python3 scripts/test-ingress-collect.py`. The tests use local synthetic exports and mock DNS/HTTP. They do not start a scheduler or call existing services.

## Controlled changes design

1. Build a proposed diff against the live version and limit it to a specific zone record, router vhost, method/path and backend as appropriate. Show impacted services, credential-free before/after values and the exact rollback.
2. Require the existing Auth role and separate approval for that one diff. Recheck the baseline and abort if it changed. Validate syntax in isolation, save the previous version, and write the approval and validation receipt to durable audit.
3. Apply through a narrowly scoped source adapter in an approved window. Audit the applied version and verify public and internal health, unauthorized denial, and adjacent services.
4. If verification fails, restore the saved version after checking its baseline and re-run health checks. Keep the proposal, applied version, health result and rollback result in the audit history. The current collector and API expose no apply or rollback operations.
