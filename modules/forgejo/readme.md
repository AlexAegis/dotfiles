# [Forgejo](https://forgejo.org)

Local Forgejo instance running as the Arch `forgejo` system service with its
packaged unit and user. This module generates `/etc/forgejo/app.ini` and secret
files so Forgejo binds only to `127.0.0.1`, disables open registration and
requires sign-in to view. It also manages nightly backups, archive verification,
restore and daily desktop health alerts.

See [design.md](design.md) for architecture and implementation notes.

## Requirements

- Arch Linux with `systemd`.
- Arch packages installed by `0.root.pacman.sh`: `forgejo` and `libnotify`.
- Module dependency: `curl`.

## Install

```sh
pont -ex forgejo
```

Steps:

1. `0.root.pacman.sh`: installs `forgejo` and `libnotify` with
   `pacman -S --needed` without upgrading the system. Skipped by its condition
   when both packages are already installed.
2. `1.root.sh`: installs all files listed in `resources/manifest`. Skipped by
   its condition when every installed file matches.
3. `2.root.sh`: runs `aegis-forgejo configure`.
4. `3.root.systemctl.sh`: runs `aegis-forgejo service`.
5. `4.user.systemctl.sh`: runs `resources/health-timer.sh enable` to enable and
   start `aegis-forgejo-health.timer` in the user systemd session.

Because `pont` continues running later steps after a failure, each command
verifies its own preconditions (see [Commands](#commands)).

Installed files:

| Path                                                       | Content                                                                                   |
| ---------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| `/usr/local/bin/aegis-forgejo`                             | Root CLI entrypoint                                                                       |
| `/usr/local/bin/aegis-forgejo-health`                      | Non-root health check CLI                                                                 |
| `/usr/local/libexec/aegis-forgejo/`                        | Task and helper scripts                                                                   |
| `/usr/local/share/aegis-forgejo/`                          | `app.ini.in`, `instance.env.example`, `units`, installed `manifest` and `manifest.sha256` |
| `/etc/tmpfiles.d/aegis-forgejo.conf`                       | State directory and lock file definition                                                  |
| `/etc/pacman.d/hooks/90-aegis-forgejo-restart.hook`        | Post-upgrade restart hook                                                                 |
| `/etc/systemd/system/aegis-forgejo-backup.{service,timer}` | Nightly backup oneshot unit and timer                                                     |
| `/etc/systemd/user/aegis-forgejo-health.{service,timer}`   | Daily desktop health check user unit and timer                                            |

Files removed from `resources/manifest` are deleted on the next install.

## Instance Configuration

`/etc/aegis-forgejo/instance.env` (`0644 root:root`) stores host-specific
settings (no secrets). `configure` copies it from `instance.env.example` when
absent.

| Key           | Default     | Value                                                                                  |
| ------------- | ----------- | -------------------------------------------------------------------------------------- |
| `HOST_NAME`   | `localhost` | Hostname used in instance URLs                                                         |
| `HTTP_PORT`   | `3300`      | Listen port on `127.0.0.1` (1024 to 65535)                                             |
| `BACKUP_KEEP` | `14`        | Number of `forgejo-<stamp>.tar.zst` archives to keep (1 to 999999)                     |
| `BACKUP_DIR`  | unset       | Dedicated existing absolute directory (set to `0700 root:root`; not `/` or targets)    |

Format:

- One `KEY=value` per line, with no quotes and no spaces around `=`.
- Lines starting with `#` are comments.
- Missing keys fall back to defaults from `instance.env.example`.
- Empty values for keys with defaults and unknown keys fail validation.
- Keys empty in `instance.env.example` (`BACKUP_DIR`) may remain unset for
  `configure` and `service`. `status` reports them as `not set` and exits 1.
  `backup` and `restore --verify` exit 1 until `BACKUP_DIR` is set.
- `BACKUP_DIR` must be a dedicated directory because backup sets it to
  `0700 root:root`. Paths equal to `/`, inside a backed-up directory or
  containing a backed-up directory are rejected.

`HOST_NAME`: package lockfiles record the registry hostname and port. A
hostname other than `localhost` stays valid if the instance moves to another
host. For non-localhost names, `configure` manages a
`127.0.0.1 <name> # aegis-forgejo` entry in `/etc/hosts`, mapping that name to
`127.0.0.1` system-wide. Pick a hostname not used by other services, such as a
subdomain you own or a `.internal` name.

After editing `/etc/aegis-forgejo/instance.env`:

```sh
sudo aegis-forgejo configure && sudo aegis-forgejo service
```

`pont -fx forgejo` runs the same commands. `pont -ex forgejo` skips them
because `instance.env` is outside the module.

## Commands

All `aegis-forgejo` commands require root. `aegis-forgejo-health` runs as an
unprivileged user.

| Command                                    | Action                                                                                        | Exits 1 when                                                                                       |
| ------------------------------------------ | --------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| `aegis-forgejo configure`                  | Runs the configuration steps below in order, stopping on first failure                        | Template or example file is missing, or any step fails                                             |
| `aegis-forgejo configure --check`          | Read-only check of rendered `app.ini` and secret files                                        | `app.ini` is missing or differs from the rendered template, or any secret file is missing or empty |
| `aegis-forgejo service`                    | Reloads units, starts or restarts `forgejo.service`, waits up to 2 minutes and enables timers | `configure --check` fails, `/api/healthz` times out or enabling a unit fails                       |
| `aegis-forgejo status`                     | Read-only check printing `valid`, `invalid`, `not set` or `unknown` for each managed item     | Any item is not `valid`                                                                            |
| `aegis-forgejo backup`                     | Starts `aegis-forgejo-backup.service`, waits for completion and prints its journal output     | Backup unit fails (prints run logs to stderr)                                                      |
| `aegis-forgejo restore <archive>`          | Validates archive, extracts beside targets, swaps directories, configures and starts services | Archive fails validation, target is a mount point or any restore step fails                        |
| `aegis-forgejo restore --verify <archive>` | Extracts archive into a temporary directory under `BACKUP_DIR` and checks DB, blobs and repos | Validation fails, `BACKUP_DIR` is unset or DB, package checksum or `git fsck` fails                |
| `aegis-forgejo-health [--notify]`          | Checks `forgejo.service` active state and 36-hour stamp freshness (`--notify` alerts desktop) | Service is inactive, unit list is missing or any timer stamp is missing, invalid or >= 36h old     |

Exit status 2 reports a usage error. When `instance.env` is invalid, `status`
reports `unknown` for `app.ini`, `hosts entry` and `archives`.

`configure` runs these steps:

1. Copies `instance.env.example` to `/etc/aegis-forgejo/instance.env` if
   missing.
2. Validates `instance.env` defaults and format.
3. Applies `/etc/tmpfiles.d/aegis-forgejo.conf` to create
   `/var/lib/aegis-forgejo` (`0755 root:root`) and `/run/aegis-forgejo.lock`
   (`0600 root:root`).
4. Generates any missing or empty secret file under `/etc/forgejo/secrets`
   (directory `0750 root:forgejo`, files `0640 root:forgejo`) using
   `forgejo generate secret`. Existing non-empty secrets are preserved.
5. Renders `/etc/forgejo/app.ini` (`0660 root:forgejo`) from `app.ini.in` and
   `instance.env`, writing it only when content changes.
6. Updates or removes the managed `# aegis-forgejo` entry in `/etc/hosts`.

Do not edit `/etc/forgejo/app.ini` directly: `configure` overwrites the whole
file from `resources/app.ini.in`.

`service` restarts a running `forgejo.service` only when `app.ini`, a secret
file or `/usr/bin/forgejo` changed since the service started (checked using file
`ctime` so package upgrades trigger a restart). When `forgejo.service` responds
on `/api/healthz`, `service` enables and starts the remaining enabled units
listed in `units` (`aegis-forgejo-backup.timer`).

`status` checks:

- `instance config` (plus any `not set` keys)
- `state directory` (`0755 root:root`) and `lock file` (`0600 root:root`)
- `secrets`, `app.ini` and `hosts entry`
- `archives` (`BACKUP_DIR` mode `0700 root:root`, at least one
  `forgejo-<stamp>.tar.zst` file and all matching archives `0600 root:root`)
- `installed files` (verified against `manifest.sha256`)
- each enabled unit in `units` (enabled and active)
- each timer stamp in `units` (`0644 root:root`, no more than 60 seconds in the
  future, less than 36 hours old)

If the installed `units` file is missing, `status` reports `invalid: unit list`
instead of per-unit and stamp lines.

`configure`, `service`, `restore` and `remove.sh` lock `/run/aegis-forgejo.lock`
without blocking. A concurrent run exits 1 immediately. Timer jobs (`backup.sh`)
wait up to 30 minutes for the same lock before exiting 1.

## Backup And Restore

`aegis-forgejo-backup.timer` runs `aegis-forgejo-backup.service` nightly at
`03:30` with `Persistent=true` (missed runs start after the next boot). Trigger
a manual backup at any time:

```sh
sudo aegis-forgejo backup
```

Backup behavior:

1. Validates `BACKUP_DIR` and `BACKUP_KEEP` before stopping Forgejo, sets
   `BACKUP_DIR` to `0700 root:root` and deletes stale
   `.forgejo-*.tar.zst.tmp.*` files.
2. Stops `forgejo.service`, archives `/var/lib/forgejo`, `/etc/forgejo` and
   `/etc/aegis-forgejo` into a `0600` temporary zstd tarball, checks it with
   `zstd -t` and archive structure validation and renames it to
   `forgejo-<UTC-stamp>.tar.zst`.
3. Restarts `forgejo.service` (if enabled) under the lock, then deletes oldest
   `forgejo-<stamp>.tar.zst` archives above `BACKUP_KEEP` only after the new
   archive and restart succeed. Foreign files in `BACKUP_DIR` are untouched.
4. On success, `ExecStartPost=` updates `/var/lib/aegis-forgejo/backup.ok`.
5. After every exit (success, failure, kill or timeout), `ExecStopPost=` runs
   `resume.sh`, which starts `forgejo.service` under the lock when enabled
   (exiting without waiting when disabled).

Verify an archive without touching the running instance:

```sh
sudo aegis-forgejo restore --verify /path/to/forgejo-20261221T033000Z.tar.zst
```

`--verify` checks archive structure and extracts into a temporary directory
under `BACKUP_DIR`. It checks `forgejo.db` with `PRAGMA integrity_check`, checks
every file under `data/packages/` (excluding `data/packages/tmp/`) against its
SHA-256 filename and runs `git fsck --full` on each `*.git` repository under
`data/forgejo-repositories/`. It removes the temporary directory on exit.

Restore an archive:

```sh
sudo aegis-forgejo restore /path/to/forgejo-20261221T033000Z.tar.zst
```

`restore` rejects corrupted archives, disallowed paths, mount-point targets and
archives located inside a restored directory before changing anything. While
Forgejo runs, it extracts each directory beside its target. It then stops and
disables `forgejo.service`, renames existing directories to
`<dir>.before-restore-<stamp>` and moves the staged directories into place. It
prints each preserved path immediately after renaming that directory, then runs
`configure` and `service`. Remove `.before-restore-*` directories manually
after confirming the restore.

Moving to a new host:

1. Install the module on the new host and copy the archive.
2. Run `sudo aegis-forgejo restore <archive>`.
3. Update `/etc/aegis-forgejo/instance.env` if values (such as `BACKUP_DIR`)
   changed.
4. Run `sudo aegis-forgejo configure` followed by `sudo aegis-forgejo service`
   (and `sudo aegis-forgejo setup` when setup is configured).

Health alerts: `aegis-forgejo-health.timer` runs `aegis-forgejo-health --notify`
daily in the user session (`Persistent=true`). On failure (inactive
`forgejo.service`, missing stamp, invalid stamp metadata or stamp at least 36
hours old), it sends a critical notification through `notify-send`.

## Verification

After installation and setting `BACKUP_DIR` in
`/etc/aegis-forgejo/instance.env`:

```sh
systemctl is-active forgejo
systemctl is-active aegis-forgejo-backup.timer
systemctl --user is-active aegis-forgejo-health.timer
sudo aegis-forgejo backup
sudo aegis-forgejo restore --verify <archive-path>
sudo aegis-forgejo status
curl --fail --noproxy '*' http://127.0.0.1:3300/api/healthz
ss -ltn 'sport = :3300'
```

Expected: `active` for all three units, backup and `--verify` exit 0, every
`status` line `valid`, `curl` exits 0 with a JSON health payload and `ss` lists
`127.0.0.1:3300`. Replace `3300` with `HTTP_PORT` from `instance.env` if
customized.

## Package Upgrades

- `90-aegis-forgejo-restart.hook` runs `systemctl try-restart forgejo.service`
  after `forgejo` upgrades so the new binary starts immediately. It does
  nothing if the service is stopped (such as during a backup or restore).
- Major Forgejo releases run database migrations on first start. With this hook
  the restart happens right after the upgrade, without taking a backup first.
- Pacman may write `/etc/forgejo/app.ini.pacnew` on upgrades. Check it for new
  upstream settings to reflect in `resources/app.ini.in`, then remove it.

## Removal

```sh
pont -rr forgejo
```

Removal runs two steps:

1. `r1.user.systemctl.sh`: runs `resources/health-timer.sh disable`, which stops
   and disables `aegis-forgejo-health.timer`, stops and resets
   `aegis-forgejo-health.service` and reloads user units.
2. `r2.root.sh`: runs `resources/remove.sh`, stopping on the first failure:
   - Stops and disables timers, then stops and disables enabled services, then
     stops static units listed in the installed `units` file (falling back to
     `resources/units` if the installed copy is missing).
   - Removes the `# aegis-forgejo` entry from `/etc/hosts`.
   - Removes all installed files (including system and user unit files), reloads
     systemd units and deletes `/var/lib/aegis-forgejo` if empty.

Preserved and printed on removal: `/var/lib/forgejo`, `/etc/forgejo`,
`/etc/aegis-forgejo/instance.env`, backup archives and the `forgejo` and
`libnotify` packages. `/run/aegis-forgejo.lock` remains on tmpfs until reboot.

## Tests

`make test` runs all shell tests, including `test/forgejo-*.test.sh`.
`make test-forgejo` runs only the Forgejo suite. Unit tests install the module
into a scratch root with stubbed `systemctl`, `systemd-tmpfiles`, `curl`,
`journalctl`, `notify-send` and `forgejo`. They must run as a non-root user.

`test/forgejo-binary.test.sh` runs a real `forgejo` binary against the rendered
`app.ini`. It uploads a generic package and pushes a Git repository over HTTP,
backs up the instance, runs `restore --verify` and restores over a second
instance. After restarting, it verifies HTTP package download and Git clone.
Without `forgejo` on `PATH` it prints `skipped` and passes locally. With `CI`
set it fails instead.
