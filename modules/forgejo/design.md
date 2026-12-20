# Forgejo Module Design

## Goal

One Forgejo instance on one machine, as the system service of the Arch package
`forgejo`. The module owns the configuration of the instance and no part of
the package: the unit, the user and the data folder stay as packaged.

Out of scope: access from other machines, TLS, SSH access and Forgejo Actions.

## Layout

- Step files: one call each, without a guard. The condition files of steps 0
  and 1 only skip work that is done.
- `resources/aegis-forgejo`: the command. It parses the arguments, takes the
  lock and runs the jobs.
- One script for each job: `instance-file.sh`, `secrets.sh`,
  `render-app-ini.sh`, `hosts-line.sh`, `service.sh`, `status.sh`.
  `secrets.sh`, `render-app-ini.sh` and `hosts-line.sh` also have a `--check`
  form that changes nothing.
- Sourced files: `library.sh` (loads the other sourced files), `paths.sh`
  (each path and limit), `messages.sh` (the one form of an error message),
  `pending-file.sh` (a new file next to its target, then a rename),
  `instance.sh` (the only loader and validator of the instance values) and
  `lock.sh`.
- Lists: `manifest` (installed files, read only by `manifest.sh`) and `units`
  (system units, read by `service.sh`, `status.sh` and `remove.sh`).
- `manifest.sh` and `remove.sh` run from the module folder. The other scripts
  run from their installed place.

## Guards In The Commands

pont runs the later steps of a module also after a failed step. A guard in a
step file therefore protects nothing. Each command checks its own conditions:

- `configure` stops at its first failed job.
- `service` runs only when `configure --check` passes: `app.ini` equals a new
  render and each secret file has content.

Without this guard, a failed `configure` would let the next step start Forgejo
with the packaged `app.ini`. That file has `INSTALL_LOCK = false` and listens
on each interface, so the install page would be open to the network.

## Configuration File

`render-app-ini.sh` writes the whole `app.ini` from `app.ini.in`. It does not
edit single keys of the packaged file.

- Reason: the output is deterministic. A merge with an example file of
  thousands of lines that changes with each release is not.
- The file is replaced through a temporary file and a rename, only when the
  render differs. The file time therefore changes only with the content.
- Forgejo writes a missing `WORK_PATH` into `app.ini` at run time. The
  template sets `WORK_PATH` and `RUN_USER`. `test/forgejo-binary.test.sh`
  checks that a start writes nothing into the file.
- A placeholder is replaced as literal text. A placeholder without a value
  fails the render.

Settings of the template:

| Setting                                                        | Reason                                                                     |
| -------------------------------------------------------------- | -------------------------------------------------------------------------- |
| `RUN_USER = forgejo`, `WORK_PATH`                              | a CLI call as root fails and creates no root-owned file in the data folder |
| `HTTP_ADDR = 127.0.0.1`                                        | no access from other machines                                              |
| `DISABLE_SSH = true`                                           | HTTP is the only protocol of the instance                                  |
| `LFS_START_SERVER = true`                                      | a repository with LFS objects needs the LFS server                         |
| `INSTALL_LOCK = true`                                          | no install page                                                            |
| `DISABLE_REGISTRATION = true`, `REQUIRE_SIGNIN_VIEW = true`    | each read needs an account or a token                                      |
| `[actions]` and `[cron.update_checker]` with `ENABLED = false` | no job runner and no call to a release server                              |
| `[log]` with `MODE = file` and `LEVEL = Info`                  | log files in `/var/log/forgejo`                                            |

The template has no `[migrations]` key. The default of Forgejo allows
external hosts and refuses loopback and private addresses.

The unit of the package has `LogsDirectory=forgejo`, so the service can write
`/var/log/forgejo`. The packaged `app.ini` uses the same `[log]` values.

## Secrets

- The four secrets of Forgejo are in files of their own in
  `/etc/forgejo/secrets`. `app.ini` contains only their paths
  (`SECRET_KEY_URI`, `INTERNAL_TOKEN_URI`, `JWT_SECRET_URI` and
  `LFS_JWT_SECRET_URI`), so the render needs no secret and `app.ini` can be
  compared and replaced.
- The list of the secret files is the list of these keys in the template.
- `secrets.sh` writes the output of `forgejo generate secret` to a temporary
  file with `umask 077`, sets its group and mode, then renames it. A failed
  generator leaves no file. `forgejo generate` needs no configuration, so it
  runs before `app.ini` exists.
- A file with content is never replaced, because Forgejo cannot read the
  data that it encrypted with an older secret.
- No secret is an argument of a command, because each local user can read the
  arguments of each process.

## Restart Decision

`service.sh` restarts a running service when the change time (`stat -c %Z`)
of `app.ini`, a secret file or `/usr/bin/forgejo` is not older than the start
time of the service (`ExecMainStartTimestamp`).

- The change time and not the modification time: pacman extracts a file with
  the modification time of the package build, so that time does not show an
  upgrade. A rename, `install`, `chmod` and `chown` each set the change time.
- The decision comes from the files and not from a result that one step
  passes to the next, so an interrupted apply does not lose it.
- A file with the time of the start counts as changed, which can cause one
  restart that was not needed.

## Lock

`configure`, `service` and `remove.sh` take one lock: `flock` on
`/run/aegis-forgejo.lock` (`0600 root:root`). Two of them never run at one
time. A command that a person starts does not wait. It exits with 1 and names
the lock. `tmpfiles.conf` creates the file at each boot. A command creates it
when it is missing. `configure --check` and `status` take no lock, because
they change nothing.

## Host Name

A lockfile that names a package of the registry records the URL of the
registry: scheme, host name, port and path. A host name stays the same after
a move of the instance. A loopback address does not.

`hosts-line.sh` keeps exactly one line with the tag `# aegis-forgejo` in
`/etc/hosts`. It removes each line with the tag, then adds the current one.
It adds none for `localhost`. It never deletes a range of lines, so a damaged
tag cannot remove other entries.

## Instance Values

No tracked file contains a value of an instance. The host name and the port
are in `/etc/aegis-forgejo/instance.env`.

- `instance.sh` loads the installed example first, then `instance.env`. A key
  that a later version adds gets its default without an edit of the installed
  file.
- The file is parsed and not sourced, so it cannot run code. An unknown key
  is an error.
- An empty value is an error.
- The port is at least 1024, because the unit of the package has no
  capability to bind a lower port.

## Installed Files

`manifest` has one line for each installed file: mode, source and target.
`manifest.sh` is its only reader, for the check, the install and the removal.

- The install first validates both manifests. Then it removes each target
  that the installed copy names and the new manifest lacks, installs the files
  and writes the new copy last.
- The removal reads the installed copy, so it removes what the last install
  put on the host.
- The install writes `manifest.sha256` last: the SHA-256 of each installed
  target and of the copy. `status` checks the list with `sha256sum --check`,
  so a missing or changed installed file is invalid. `status` parses no
  manifest.
- `status` cannot compare the host with the manifest of the module, because
  the installed command does not know the module folder. The condition file
  of `1.root.sh` makes that comparison at each apply. It also checks the
  list, so the next apply repairs a list that is missing or stale after an
  interrupted install.
- `remove.sh` reads the installed unit list, so it stops what the last
  install enabled. It reads the list of the module only when the installed
  one is missing.

## Package Upgrade Hook

The pacman hook runs `systemctl try-restart forgejo.service` after an upgrade
of the package. `try-restart` does nothing while the service is stopped, such
as in an offline update, where the next boot starts the new binary.

## Test Overrides

`paths.sh` reads two variables:

- `AEGIS_FORGEJO_TEST_ROOT`: a folder that replaces `/` for each path. With
  it, the current user owns the files in place of `root` and `forgejo`.
- `AEGIS_FORGEJO_TEST_HEALTH_WAIT_SECONDS`: the limit of the wait for
  `/api/healthz`. It applies only with a test root.

`paths.sh` ignores both variables when the effective user is root. pont passes
the exported variables of the calling shell to root steps, so without this
rule a variable could send a root command to another folder. For the same
reason, the tests do not run as root.
