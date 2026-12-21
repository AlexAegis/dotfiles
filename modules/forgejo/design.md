# Forgejo Module Design

## Goal

Run one local Forgejo instance using the Arch `forgejo` package, systemd unit,
service user and data directory as packaged. This module manages only the
instance configuration, backup, restore and health scripts.

Out of scope: remote access, TLS, SSH and Forgejo Actions.

## Layout

- Step scripts (`0.root.pacman.sh` through `4.user.systemctl.sh`,
  `r1.user.systemctl.sh`, `r2.root.sh`): single-command entrypoints with no
  inline guards. Condition scripts for steps 0 and 1 skip already-complete work.
- CLI dispatchers: `resources/aegis-forgejo` (root commands, argument parsing
  and non-blocking locking) and `resources/aegis-forgejo-health` (non-root
  service and stamp check with optional `notify-send`).
- Task scripts: `configure.sh`, `instance-file.sh`, `secrets.sh`,
  `render-app-ini.sh`, `hosts-line.sh`, `service.sh`, `status.sh`, `backup.sh`,
  `resume.sh`, `restore.sh` and `write-stamp.sh`. `secrets.sh`,
  `render-app-ini.sh` and `hosts-line.sh` accept `--check` for read-only
  verification.
- Shared helpers: `library.sh` (sources the rest), `paths.sh` (paths and
  timeouts), `messages.sh` (error formatting), `pending-file.sh` (atomic temp
  file and rename), `instance.sh` (`instance.env` parser and validator),
  `lock.sh` (non-blocking, waiting and passed-FD `flock`) and `stamp.sh`
  (36-hour stamp freshness).
- Data lists and units: `manifest` (installed files, read exclusively by
  `manifest.sh`), `units` (managed system units and stamp names, read by
  `service.sh`, `status.sh`, `remove.sh` and `aegis-forgejo-health`), system
  units (`aegis-forgejo-backup.{service,timer}`) and user units under
  `resources/user/` (`aegis-forgejo-health.{service,timer}`).
- `resources/manifest.sh` (invoked by `1.root.sh`, `1.root.sh.condition` and
  `remove.sh`), `resources/remove.sh` (invoked by `r2.root.sh`) and
  `resources/health-timer.sh` (invoked by `4.user.systemctl.sh` and
  `r1.user.systemctl.sh`) run from `resources/` and source
  `resources/library.sh`. `remove.sh` also runs
  `resources/hosts-line.sh --remove`, which sources `resources/library.sh`.
  `aegis-forgejo` and `aegis-forgejo-health` run from `/usr/local/bin/`,
  sourcing `library.sh` and invoking task scripts from
  `/usr/local/libexec/aegis-forgejo/`.

## Command Preconditions

`pont` continues running later module steps after a step fails, so guards
inside step scripts cannot stop a bad state from propagating. Each command
validates its own preconditions:

- `configure` aborts on the first failing step.
- `service` refuses to run unless `configure --check` passes (`app.ini` matches
  the rendered template and every secret file exists and is non-empty).
- `health-timer.sh enable` refuses to run if either installed user unit file
  (`aegis-forgejo-health.service` or `.timer`) is missing.

Without the `service` check, a failed `configure` would let
`3.root.systemctl.sh` start Forgejo with the upstream packaged `app.ini`. That
file ships with `INSTALL_LOCK = false` and binds all interfaces, which exposes
the web installer to the network.

## Configuration File

`render-app-ini.sh` writes all of `/etc/forgejo/app.ini` from `app.ini.in`
instead of patching individual keys in the packaged file.

- Full rendering is deterministic. Patching a multi-thousand-line upstream
  sample across releases is brittle.
- When rendered content differs, `render-app-ini.sh` writes to a sibling
  temporary file and replaces `app.ini` atomically. Unchanged runs skip writing
  and leave timestamps unchanged.
- Forgejo appends `WORK_PATH` to `app.ini` at startup if omitted. The template
  sets both `WORK_PATH` and `RUN_USER`. `test/forgejo-binary.test.sh` verifies
  that starting Forgejo does not modify `app.ini`.
- Placeholders (`@KEY@`) are replaced as literal text. Undefined placeholders
  fail the render.

Template settings:

| Setting                                                        | Purpose                                                                     |
| -------------------------------------------------------------- | --------------------------------------------------------------------------- |
| `RUN_USER = forgejo`, `WORK_PATH`                              | Prevents root CLI runs from creating root-owned files in `/var/lib/forgejo` |
| `HTTP_ADDR = 127.0.0.1`                                        | Restricts access to loopback                                                |
| `DISABLE_SSH = true`                                           | HTTP-only instance                                                          |
| `LFS_START_SERVER = true`                                      | Enables Git LFS storage for hosted repositories                             |
| `INSTALL_LOCK = true`                                          | Disables the web setup wizard                                               |
| `DISABLE_REGISTRATION = true`, `REQUIRE_SIGNIN_VIEW = true`    | Blocks anonymous reads and self-registration                                |
| `[actions]` and `[cron.update_checker]` with `ENABLED = false` | Disables Actions and outbound update checks                                 |
| `[log]` with `MODE = file` and `LEVEL = Info`                  | Writes logs under `/var/log/forgejo`                                        |

`[migrations]` is omitted so Forgejo keeps its default policy of allowing
external hosts while blocking loopback and private network ranges.

The packaged `forgejo.service` sets `LogsDirectory=forgejo`, so the service can
write `/var/log/forgejo` with the same `[log]` settings as the packaged
`app.ini`.

## Secrets

- Forgejo's four secrets are stored in separate files under
  `/etc/forgejo/secrets`. `app.ini` references them by path (`SECRET_KEY_URI`,
  `INTERNAL_TOKEN_URI`, `JWT_SECRET_URI` and `LFS_JWT_SECRET_URI`), keeping
  `app.ini` free of secret material so it can be diffed and re-rendered safely.
- Secret filenames are parsed directly from those `*_URI` entries in
  `app.ini.in`.
- `secrets.sh` writes `forgejo generate secret` output into a temp file under
  `umask 077`, sets ownership and mode `0640`, then renames it into place. A
  failed or empty generation leaves no file. `forgejo generate` needs no
  `app.ini` and runs before template rendering.
- Existing non-empty secret files are never overwritten because Forgejo cannot
  decrypt existing database entries after a secret rotates.
- Secrets are never passed as command-line arguments (process `argv` is visible
  to local users).

## Restart Decision

`service.sh` reloads systemd units, enables `forgejo.service` and restarts an
active `forgejo.service` when the `ctime` (`stat -c %Z`) of `app.ini`, any
secret file or `/usr/bin/forgejo` is greater than or equal to the unit start
timestamp (`ExecMainStartTimestamp`). After `/api/healthz` responds, it enables
and starts the remaining enabled units listed in `units`.

- `ctime` over `mtime`: pacman preserves package build timestamps in `mtime`,
  which would miss upgrades. `install`, `mv`, `chmod` and `chown` all update
  `ctime`.
- Deriving the restart decision from file metadata avoids passing state between
  steps, so an interrupted apply still triggers the restart on the next run.
- Comparing with `>=` treats same-second changes as modified, which may cause
  at most one extra restart.

## Lock

Mutating operations share one `flock` on `/run/aegis-forgejo.lock`
(`0600 root:root`):

- Interactive CLI commands (`configure`, `service`, `restore` and `remove.sh`)
  use non-blocking `flock -n` and exit 1 immediately when busy.
- Timer jobs (`backup.sh` and `resume.sh`) use a 30-minute lock wait so a
  nightly run waits for administrative commands instead of failing right away.
  `backup.sh` restarts an enabled `forgejo.service` before pruning or releasing
  the lock, and `ExecStopPost=resume.sh` (`TimeoutStopSec=35min`) checks
  enablement before and during 1-second `flock` ticks so it exits immediately
  when `forgejo.service` is disabled (such as during `remove.sh`).
- `aegis-forgejo backup` starts `aegis-forgejo-backup.service` without taking
  the lock itself so it cannot deadlock with `backup.sh`. It compares
  `InvocationID` before and after `systemctl start` (tracking lookup failure
  separately) so it never prints stale logs on failure and emits an explicit
  result on success.
- `restore.sh` invokes `configure.sh` and `service.sh` directly under the
  dispatcher's lock instead of re-invoking `aegis-forgejo`.
- `lock.sh` honors a systemd `OpenFile=` descriptor (`LISTEN_PID`, `LISTEN_FDS`
  and `LISTEN_FDNAMES`) so unprivileged `DynamicUser=` timer units can acquire
  the root-only lock file without direct filesystem open rights.
- `tmpfiles.conf` creates the lock file at boot. Commands create it on demand
  if missing. Read-only commands (`configure --check`, `status`,
  `restore --verify` and `aegis-forgejo-health`) do not lock.

## Hostname

Package lockfiles embed the full registry URL (scheme, host, port and path). A
dedicated hostname survives moving the registry to another machine, whereas a
raw loopback IP does not.

`hosts-line.sh` manages a single `# aegis-forgejo`-tagged line in `/etc/hosts`
by stripping all tagged lines and appending the current entry (or none when
`HOST_NAME=localhost`). Avoiding block-range deletion prevents a corrupted
marker from deleting unrelated `/etc/hosts` entries.

## Instance Configuration

No instance-specific values are committed to the repository. Hostname, port,
backup directory and retention count are stored in
`/etc/aegis-forgejo/instance.env`.

- `instance.sh` reads `instance.env.example` first, then overlays
  `instance.env`. New keys added in later versions inherit defaults without
  editing existing host files.
- Keys with non-empty defaults (`HOST_NAME`, `HTTP_PORT`, `BACKUP_KEEP`) fail
  validation if cleared. Keys empty in `instance.env.example` (`BACKUP_DIR`)
  record as `not set` when empty.
- `configure.sh`, `render-app-ini.sh`, `hosts-line.sh` and `service.sh` validate
  format, unknown keys and defaulted keys only
  (`aegis_forgejo_load_core_instance`). Host moves therefore complete `restore`
  even when archived `BACKUP_DIR` points to an old-host path not yet created on
  the new host. `status`, `backup.sh` and `restore --verify` validate every key
  (`aegis_forgejo_load_instance`).
- The file is parsed line by line instead of sourced, preventing code
  execution. Unknown keys fail validation.
- Ports below 1024 are rejected because the packaged systemd unit has no
  capability to bind privileged ports.
- `BACKUP_DIR` resolves through `readlink -e` so non-root readers can validate
  a `0700 root:root` directory. It must be an existing absolute directory other
  than `/` that is neither inside nor a parent of `/var/lib/forgejo`,
  `/etc/forgejo` or `/etc/aegis-forgejo`. Rejecting parents prevents `chmod 700`
  from breaking system directories such as `/etc` or `/var/lib`.

## Backup, Restore And Health

Backup runs only through `aegis-forgejo-backup.service` (`Type=oneshot`, root).
Before stopping `forgejo.service`, `backup.sh` validates `BACKUP_DIR` and
`BACKUP_KEEP`, sets `BACKUP_DIR` to `0700 root:root` and removes stale
`.forgejo-*.tar.zst.tmp.*` files. Under `umask 077`, it archives
`var/lib/forgejo`, `etc/forgejo` and `etc/aegis-forgejo` with
`tar --force-local -I zstd`, validates it with `restore.sh --check-archive`
(`zstd -t` and archive structure) and renames it to `forgejo-<stamp>.tar.zst`.
It restarts `forgejo.service` (if enabled) under the lock before pruning older
matching archives above `BACKUP_KEEP`.

Restart without a marker file: `backup.sh` restarts an enabled `forgejo.service`
before releasing the lock on both normal and error exits. `ExecStopPost=` also
runs `resume.sh` on every job exit (including `SIGKILL` or timeout), which
exits immediately if `forgejo.service` is disabled and otherwise waits for the
lock in 1-second ticks before rechecking enablement and starting
`forgejo.service`. Disabling `forgejo.service` keeps it stopped across nightly
runs, removals and mid-restore failures.

Stamp files: `ExecStartPost=` runs `write-stamp.sh backup` only after
`backup.sh` succeeds, atomically writing `/var/lib/aegis-forgejo/backup.ok`
(`0644 root:root`). Stamp files persist across reboots, unlike `systemctl show`
unit result state. `stamp.sh` verifies regular-file type, mode `0644`, owner
`root:root`, clock sanity (rejecting timestamps more than 60 seconds in the
future) and the 36-hour age limit.

Restore validation and swap: `restore.sh` checks the archive with `zstd -t` and
validates `tar -tf` against `tar --numeric-owner -tvf` in lockstep. It allows
only regular files, directories, symlinks and same-subtree hardlinks under the
three required roots. It also requires real directories at those roots and
rejects absolute paths, `..` traversal, mount-point targets and archives inside
target directories before changing anything. While Forgejo runs, it extracts
each subtree onto its target's own filesystem. It stops and disables
`forgejo.service`, renames existing directories to
`<dir>.before-restore-<stamp>` without deleting data (printing each preserved
path immediately) and moves staged directories into place. It then runs
`configure.sh` and `service.sh`. If a failure interrupts the swap,
`forgejo.service` stays disabled so neither a boot nor `resume.sh` starts
Forgejo on mixed directories. Re-running `restore` repairs the state.

Archive verification: `restore --verify` extracts into a `0700` temporary
directory inside `BACKUP_DIR` and removes it on exit (making extracted
directories owner-writable before removal). It checks `forgejo.db` with
`PRAGMA integrity_check` and hashes every file under `data/packages/` (pruning
`data/packages/tmp/`) from stdin with `sha256sum` against its 64-hex filename.
It then runs `git -c safe.directory='*' fsck --full` on each pruned `*.git`
repository under `data/forgejo-repositories/`.

Health alerts: `aegis-forgejo-health` checks `systemctl is-active` for
`forgejo.service` and validates every stamp listed in `units` through
`stamp.sh`. `aegis-forgejo-health.timer` runs it daily with `--notify` in the
user session (`After=graphical-session.target`) so `notify-send` reaches the
desktop notification daemon.

## Installed Files

`manifest` lists one installed file per line as `mode source target`.
`manifest.sh` is its sole reader for check, install and removal.

- Installs validate both the module manifest and any existing installed
  manifest before modifying files. Targets dropped from the new manifest are
  deleted, current targets are installed, the installed manifest copy is
  updated and `manifest.sha256` is written last.
- Removal reads the installed manifest copy so it deletes the files placed by
  the last install.
- `manifest.sha256` hashes every target plus the installed manifest copy.
  `status` verifies it with `sha256sum --check` without parsing `manifest`.
- `status` does not know the module source tree. `1.root.sh.condition` compares
  the host against the module manifest on each apply and checks
  `manifest.sha256` so an interrupted install repairs on the next run.
- `remove.sh` disables and stops timers first, then enabled services and finally
  stops static `-` units using the installed `units` file (falling back to
  `resources/units` when absent), then reloads systemd units after
  `manifest.sh remove`.

## Package Upgrade Hook

The pacman hook runs `systemctl try-restart forgejo.service` after `forgejo`
upgrades. `try-restart` is a no-op while the service is stopped, such as during
backups, restores or offline updates where the next boot loads the new binary.

## Test Overrides

`paths.sh` honors four environment overrides:

- `AEGIS_FORGEJO_TEST_ROOT`: prefixes all managed paths and substitutes the
  current user and group for `root` and `forgejo`.
- `AEGIS_FORGEJO_TEST_HEALTH_WAIT_SECONDS`: overrides the `/api/healthz`
  timeout (effective only alongside `AEGIS_FORGEJO_TEST_ROOT`).
- `AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS`: overrides the backup and resume lock
  wait timeouts (effective only alongside `AEGIS_FORGEJO_TEST_ROOT`).
- `AEGIS_FORGEJO_TEST_STAMP_MAX_AGE_SECONDS`: overrides the stamp freshness
  threshold (effective only alongside `AEGIS_FORGEJO_TEST_ROOT`).

All four variables are ignored when effective UID is 0. Because `pont` forwards
caller environment variables into root steps, ignoring test overrides as root
prevents redirecting live system operations into a test path. Tests therefore
refuse to run as root.
