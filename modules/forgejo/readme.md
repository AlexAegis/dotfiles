# [Forgejo](https://forgejo.org)

Local Forgejo instance running as the Arch `forgejo` system service with its
packaged unit and user. This module generates `/etc/forgejo/app.ini` and secret
files so Forgejo binds only to `127.0.0.1`, disables open registration and
requires sign-in to view.

See [design.md](design.md) for architecture and implementation notes.

## Requirements

- Arch Linux with `systemd`.
- Arch package installed by `0.root.pacman.sh`: `forgejo`.
- Module dependency: `curl`.

## Install

```sh
pont -ex forgejo
```

Steps:

1. `0.root.pacman.sh`: installs `forgejo` with `pacman -S --needed` without
   upgrading the system. Skipped by its condition when already installed.
2. `1.root.sh`: installs all files listed in `resources/manifest`. Skipped by
   its condition when every installed file matches.
3. `2.root.sh`: runs `aegis-forgejo configure`.
4. `3.root.systemctl.sh`: runs `aegis-forgejo service`.

Because `pont` continues running later steps after a failure, each subcommand
verifies its own preconditions (see [Commands](#commands)).

Installed files:

| Path                                                | Content                                                                                  |
| --------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| `/usr/local/bin/aegis-forgejo`                      | CLI entrypoint                                                                           |
| `/usr/local/libexec/aegis-forgejo/`                 | Task and helper scripts                                                                  |
| `/usr/local/share/aegis-forgejo/`                   | `app.ini.in`, `instance.env.example`, `units`, installed `manifest` and `manifest.sha256` |
| `/etc/tmpfiles.d/aegis-forgejo.conf`                | State directory and lock file definition                                                 |
| `/etc/pacman.d/hooks/90-aegis-forgejo-restart.hook` | Post-upgrade restart hook                                                                |

Files removed from `resources/manifest` are deleted on the next install.

## Instance Configuration

`/etc/aegis-forgejo/instance.env` (`0644 root:root`) stores host-specific
settings (no secrets). `configure` copies it from `instance.env.example` when
absent.

| Key         | Default     | Value                                      |
| ----------- | ----------- | ------------------------------------------ |
| `HOST_NAME` | `localhost` | Hostname used in instance URLs             |
| `HTTP_PORT` | `3300`      | Listen port on `127.0.0.1` (1024 to 65535) |

Format:

- One `KEY=value` per line, with no quotes and no spaces around `=`.
- Lines starting with `#` are comments.
- Missing keys fall back to defaults from `instance.env.example`.
- Empty values and unknown keys fail validation.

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

All commands require root.

| Command             | Action                                                                                        | Exits 1 when                                                                                       |
| ------------------- | --------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| `configure`         | Runs the configuration steps below in order, stopping on first failure                        | Template or example file is missing, or any step fails                                             |
| `configure --check` | Read-only check of rendered `app.ini` and secret files                                        | `app.ini` is missing or differs from the rendered template, or any secret file is missing or empty |
| `service`           | Enables `forgejo.service`, starts or restarts it and waits up to 2 minutes for `/api/healthz` | `configure --check` fails or `/api/healthz` times out                                              |
| `status`            | Read-only check printing `valid`, `invalid` or `unknown` for each managed item                | Any item is not `valid`                                                                            |

Exit status 2 reports a usage error. When `instance.env` is invalid, `status`
reports `unknown` for `app.ini` and `hosts entry`.

`configure` runs these steps:

1. Copies `instance.env.example` to `/etc/aegis-forgejo/instance.env` if
   missing.
2. Validates `instance.env`.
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
`ctime` so package upgrades trigger a restart).

`status` checks: `instance config`, `state directory`, `lock file`, `secrets`,
`app.ini`, `hosts entry`, `installed files` (verified against
`manifest.sha256`) and each enabled unit in `units` (valid when enabled and
active). If the installed `units` file is missing, `status` reports
`invalid: unit list` instead of per-unit lines.

`configure` and `service` lock `/run/aegis-forgejo.lock` without blocking. A
concurrent run exits 1 and prints the lock path.

## Verification

After installation:

```sh
systemctl is-active forgejo
sudo aegis-forgejo status
curl --fail --noproxy '*' http://127.0.0.1:3300/api/healthz
ss -ltn 'sport = :3300'
```

Expected: `active`, every `status` line `valid`, `curl` exits 0 with a JSON
health payload and `ss` lists `127.0.0.1:3300`. Replace `3300` with `HTTP_PORT`
from `instance.env` if customized.

## Package Upgrades

- `90-aegis-forgejo-restart.hook` runs `systemctl try-restart forgejo.service`
  after `forgejo` upgrades so the new binary starts immediately. It does
  nothing if the service is stopped.
- Major Forgejo releases run database migrations on first start. With this hook
  the restart happens right after the upgrade, without taking a backup first.
- Pacman may write `/etc/forgejo/app.ini.pacnew` on upgrades. Check it for new
  upstream settings to reflect in `resources/app.ini.in`, then remove it.

## Removal

```sh
pont -rr forgejo
```

`r2.root.sh` runs `resources/remove.sh`, stopping on the first failure:

1. Stops and disables every unit listed in the installed `units` file (falling
   back to `resources/units` if the installed copy is missing).
2. Removes the `# aegis-forgejo` entry from `/etc/hosts`.
3. Removes all installed files and `/var/lib/aegis-forgejo` if empty.

Preserved and printed on removal: `/var/lib/forgejo`, `/etc/forgejo`,
`/etc/aegis-forgejo/instance.env` and the `forgejo` package.
`/run/aegis-forgejo.lock` remains on tmpfs until reboot.

## Tests

`make test` runs all shell tests, including `test/forgejo-*.test.sh`.
`make test-forgejo` runs only the Forgejo suite. Unit tests install the module
into a scratch root with stubbed `systemctl`, `systemd-tmpfiles`, `curl` and
`forgejo`. They must run as a non-root user.

`test/forgejo-binary.test.sh` launches a real `forgejo` binary against the
rendered `app.ini`. Without `forgejo` on `PATH` it prints `skipped` and passes
locally. With `CI` set it fails instead.
