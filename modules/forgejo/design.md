# Forgejo Module Design

## Goal

Run one local Forgejo instance using the Arch `forgejo` package, systemd unit,
service user and data directory as packaged. This module manages only the
instance configuration and management scripts.

Out of scope: remote access, TLS, SSH and Forgejo Actions.

## Layout

- Step scripts (`0.root.pacman.sh` through `3.root.systemctl.sh`,
  `r2.root.sh`): single-command entrypoints with no inline guards. Condition
  scripts for steps 0 and 1 skip already-complete work.
- `resources/aegis-forgejo`: CLI dispatcher that parses arguments, acquires the
  lock and invokes task scripts.
- Task scripts: `instance-file.sh`, `secrets.sh`, `render-app-ini.sh`,
  `hosts-line.sh`, `service.sh` and `status.sh`. `secrets.sh`,
  `render-app-ini.sh` and `hosts-line.sh` accept `--check` for read-only
  verification.
- Shared helpers: `library.sh` (sources the rest), `paths.sh` (paths and
  timeouts), `messages.sh` (error formatting), `pending-file.sh` (atomic temp
  file and rename), `instance.sh` (`instance.env` parser and validator) and
  `lock.sh`.
- Data lists: `manifest` (installed files, read exclusively by `manifest.sh`)
  and `units` (managed systemd units, read by `service.sh`, `status.sh` and
  `remove.sh`).
- `resources/manifest.sh` (invoked by `1.root.sh`, `1.root.sh.condition` and
  `remove.sh`) and `resources/remove.sh` (invoked by `r2.root.sh`) run from
  `resources/` and source `resources/library.sh`. `remove.sh` also runs
  `resources/hosts-line.sh --remove`, which sources `resources/library.sh`.
  `aegis-forgejo` runs from `/usr/local/bin/aegis-forgejo`, sourcing
  `library.sh` and invoking task scripts from
  `/usr/local/libexec/aegis-forgejo/`.

## Command Preconditions

`pont` continues running later module steps after a step fails, so guards
inside step scripts cannot stop a bad state from propagating. Each command
validates its own preconditions:

- `configure` aborts on the first failing step.
- `service` refuses to run unless `configure --check` passes (`app.ini` matches
  the rendered template and every secret file exists and is non-empty).

Without that check, a failed `configure` would let `3.root.systemctl.sh` start
Forgejo with the upstream packaged `app.ini`. That file ships with
`INSTALL_LOCK = false` and binds all interfaces, which exposes the web
installer to the network.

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
- Secrets are never passed as command-line arguments (process `argv` is
  visible to local users).

## Restart Decision

`service.sh` restarts an active `forgejo.service` when the `ctime`
(`stat -c %Z`) of `app.ini`, any secret file or `/usr/bin/forgejo` is greater
than or equal to the unit start timestamp (`ExecMainStartTimestamp`).

- `ctime` over `mtime`: pacman preserves package build timestamps in `mtime`,
  which would miss upgrades. `install`, `mv`, `chmod` and `chown` all update
  `ctime`.
- Deriving the restart decision from file metadata avoids passing state between
  steps, so an interrupted apply still triggers the restart on the next run.
- Comparing with `>=` treats same-second changes as modified, which may cause
  at most one extra restart.

## Lock

`configure`, `service` and `remove.sh` share a non-blocking `flock` on
`/run/aegis-forgejo.lock` (`0600 root:root`) so mutating commands cannot
overlap. Contending invocations exit 1 immediately and report the lock path.
`tmpfiles.conf` creates the lock file at boot. Commands create it on demand if
missing. Read-only commands (`configure --check` and `status`) do not lock.

## Hostname

Package lockfiles embed the full registry URL (scheme, host, port and path). A
dedicated hostname survives moving the registry to another machine, whereas a
raw loopback IP does not.

`hosts-line.sh` manages a single `# aegis-forgejo`-tagged line in `/etc/hosts`
by stripping all tagged lines and appending the current entry (or none when
`HOST_NAME=localhost`). Avoiding block-range deletion prevents a corrupted
marker from deleting unrelated `/etc/hosts` entries.

## Instance Configuration

No instance-specific values are committed to the repository. Hostname and port
are stored in `/etc/aegis-forgejo/instance.env`.

- `instance.sh` reads `instance.env.example` first, then overlays
  `instance.env`. New keys added in later versions inherit defaults without
  editing existing host files.
- The file is parsed line by line instead of sourced, preventing code
  execution. Unknown keys and empty values fail validation.
- Ports below 1024 are rejected because the packaged systemd unit has no
  capability to bind privileged ports.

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
- `remove.sh` stops and disables units listed in the installed `units` file and
  falls back to `resources/units` only when the installed copy is absent.

## Package Upgrade Hook

The pacman hook runs `systemctl try-restart forgejo.service` after `forgejo`
upgrades. `try-restart` is a no-op while the service is stopped, such as during
offline updates where the next boot loads the new binary.

## Test Overrides

`paths.sh` honors two environment overrides:

- `AEGIS_FORGEJO_TEST_ROOT`: prefixes all managed paths and substitutes the
  current user and group for `root` and `forgejo`.
- `AEGIS_FORGEJO_TEST_HEALTH_WAIT_SECONDS`: overrides the `/api/healthz`
  timeout (effective only alongside `AEGIS_FORGEJO_TEST_ROOT`).

Both variables are ignored when effective UID is 0. Because `pont` forwards
caller environment variables into root steps, ignoring test overrides as root
prevents redirecting live system operations into a test path. Tests therefore
refuse to run as root.
