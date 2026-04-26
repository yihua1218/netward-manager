# SSH Config Backup, Restore, and Replacement

The SSH Config page supports four safe operations:

1. Preview generated SSH config.
2. Inspect diff-like output.
3. Back up the current `~/.ssh/config`.
4. Replace or restore `~/.ssh/config` with confirmation.

## Backup Naming

Backups are written next to the current config:

```text
~/.ssh/config-<timestamp>
```

Netward uses a high-resolution timestamp to avoid collisions when multiple backups happen quickly.

## Current Backup Behavior

When the user clicks **Backup Now**:

- Netward ensures `~/.ssh/` exists.
- If `~/.ssh/config` is missing, Netward creates a small baseline file first.
- Netward copies the current config to a timestamped backup.
- Netward analyzes the backup for host count and issues.
- Storing the analysis in SQLite is best-effort and does not invalidate a successfully written backup file.

## Backup Inspection

The backup tab lists each `~/.ssh/config-*` file with:

- path
- host count
- detected issues
- suggested action
- restore button

## Restore

Restore creates a fresh backup of the current `~/.ssh/config` first, then copies the chosen backup into place.

## Remote SSH Configs

When importing from reachable hosts, Netward stores each remote `~/.ssh/config` as a document with host count and issue analysis. This lets users decide whether to merge useful entries, archive stale hosts, or ignore problematic remote configs.
