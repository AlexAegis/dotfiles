# [Forgejo](https://forgejo.org)

One Forgejo instance as a system service: the Arch package `forgejo` with its
unit and its user. This module generates the configuration. The instance
listens on `127.0.0.1` only, has no open registration and shows nothing
without a login.

See [design.md](design.md) for the reasons of the design.

## Requirements

- Arch Linux with `systemd`.
- Arch package installed by `0.root.pacman.sh`: `forgejo`.
- Module dependency: `curl`.

## Install

```sh
pont -ex forgejo
```

Steps:

1. `0.root.pacman.sh`: installs the package with `pacman -S --needed`, so it
   starts no system upgrade. Its condition file skips it when the package is
   installed.
2. `1.root.sh`: installs the files that `resources/manifest` lists. Its
   condition file skips it when no installed file differs.
3. `2.root.sh`: runs `aegis-forgejo configure`.
4. `3.root.systemctl.sh`: runs `aegis-forgejo service`.

pont runs the later steps also after a failed step. Each command therefore
checks its own conditions, as [Commands](#commands) describes.

Installed files:

| Path                                                | Content                                                                                |
| --------------------------------------------------- | -------------------------------------------------------------------------------------- |
| `/usr/local/bin/aegis-forgejo`                      | the command                                                                            |
| `/usr/local/libexec/aegis-forgejo/`                 | one script for each job of the command                                                 |
| `/usr/local/share/aegis-forgejo/`                   | `app.ini.in`, `instance.env.example`, `units`, a copy of `manifest`, `manifest.sha256` |
| `/etc/tmpfiles.d/aegis-forgejo.conf`                | state folder and lock file                                                             |
| `/etc/pacman.d/hooks/90-aegis-forgejo-restart.hook` | restart after a package upgrade                                                        |

A file that leaves `resources/manifest` leaves the host at the next install.

## Instance Values

`/etc/aegis-forgejo/instance.env` (`0644 root:root`) contains the values of
this instance. It contains no secret. `configure` creates it from
`instance.env.example` when it is missing.

| Key         | Default     | Value                                   |
| ----------- | ----------- | --------------------------------------- |
| `HOST_NAME` | `localhost` | name in the URL of the instance         |
| `HTTP_PORT` | `3300`      | port on `127.0.0.1`, from 1024 to 65535 |

Format:

- One `KEY=value` on each line, without quotes and without spaces around `=`.
- A line that starts with `#` is a comment.
- A key that the file lacks gets its default from the example.
- An empty value is an error.
- A key that the example lacks is an error.

`HOST_NAME`: a lockfile that names a package of the registry records the URL
of the registry, with its host name and port. A name other than `localhost`
stays valid when the instance moves to another machine. For such a name,
`configure` keeps the line `127.0.0.1 <name> # aegis-forgejo` in `/etc/hosts`.
That line maps the name to `127.0.0.1` for the whole machine. Use a name that
no other service of the machine needs, such as a name under a domain that you
own or a name with the reserved suffix `.internal`.

After an edit of the file:

```sh
sudo aegis-forgejo configure && sudo aegis-forgejo service
```

`pont -fx forgejo` runs the same commands. `pont -ex forgejo` does not,
because the file is outside the module.

## Commands

Each command needs root.

| Command             | Does                                                                                          | Exits with 1                                                          |
| ------------------- | --------------------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| `configure`         | the jobs below, in their order, until one fails                                               | when the template or the example is missing, when a job fails         |
| `configure --check` | changes nothing                                                                               | unless `app.ini` equals a new render and each secret file has content |
| `service`           | enables `forgejo.service`, starts it or restarts it, waits up to 2 minutes for `/api/healthz` | unless `configure --check` passes, when no answer comes in the limit  |
| `status`            | prints each artifact as `valid`, `invalid` or `unknown` and changes nothing                   | when one line is not `valid`                                          |

Exit status 2: usage error. `status` prints `unknown` for `app.ini` and for
the hosts line while the instance values are invalid.

Jobs of `configure`:

1. Creates `instance.env` when it is missing.
2. Validates each instance value.
3. Applies `/etc/tmpfiles.d/aegis-forgejo.conf`: `/var/lib/aegis-forgejo`
   (`0755 root:root`) and `/run/aegis-forgejo.lock` (`0600 root:root`).
4. Creates each missing or empty secret file in `/etc/forgejo/secrets`
   (folder `0750 root:forgejo`, files `0640 root:forgejo`) with
   `forgejo generate secret`. It never replaces a file with content.
5. Writes `/etc/forgejo/app.ini` (`0660 root:forgejo`) from `app.ini.in` and
   the instance values, only when the content differs.
6. Keeps or removes the line in `/etc/hosts`.

`configure` replaces the whole `app.ini` of the package. Do not edit that
file: the next `configure` removes the edit. Change `resources/app.ini.in`.

`service` restarts a running `forgejo.service` only when `app.ini`, a secret
file or `/usr/bin/forgejo` changed after the start of the service. It reads
the change time of each file, so a package upgrade counts.

Lines of `status`: instance values, state folder, lock file, secret files,
configuration, hosts line, installed files (the checksums of
`manifest.sha256`) and one line for each unit that the unit list enables
(valid when the unit is enabled and active). When the installed list is
missing, `status` prints one line `unit list` in their place.

`configure` and `service` take the lock `/run/aegis-forgejo.lock`. While one
of them runs, a second one exits with 1 and names the lock.

## Verification

After the install:

```sh
systemctl is-active forgejo
sudo aegis-forgejo status
curl --fail --noproxy '*' http://127.0.0.1:3300/api/healthz
ss -ltn 'sport = :3300'
```

Expected: `active`, the line `valid` for each artifact, an answer of `curl`
with the exit status 0 and the listening address `127.0.0.1`. `3300` is the
default port. Use the `HTTP_PORT` of `instance.env` when it differs.

## Package Upgrades

- `90-aegis-forgejo-restart.hook` runs `systemctl try-restart forgejo.service`
  after an upgrade of the `forgejo` package, so the new binary runs at once.
  It does nothing while the service is stopped.
- A new major version of Forgejo changes the database at its first start.
  With the hook, that start comes right after the upgrade. This module makes
  no backup before it.
- `app.ini` is a backup file of the package. On some upgrades, pacman writes
  `/etc/forgejo/app.ini.pacnew`. Compare it with `resources/app.ini.in` for
  new settings, then delete it.

## Removal

```sh
pont -rr forgejo
```

`r2.root.sh` runs `resources/remove.sh`, which does these steps and stops at
the first failure:

1. Stops and disables each unit of the installed unit list. It reads the list
   of the module when the installed one is missing.
2. Removes the line of the instance from `/etc/hosts`.
3. Removes the installed files and an empty `/var/lib/aegis-forgejo`.

It keeps and prints: `/var/lib/forgejo`, `/etc/forgejo`,
`/etc/aegis-forgejo/instance.env` and the `forgejo` package. The lock file
stays until the next boot.

## Tests

`make test` runs all shell tests, including `test/forgejo-*.test.sh`.
`make test-forgejo` runs only the Forgejo tests. The module tests install the
module into a scratch root with stubbed `systemctl`, `systemd-tmpfiles`, `curl`
and `forgejo`. They do not run as root.

`test/forgejo-binary.test.sh` starts a real Forgejo with the rendered
`app.ini`. Without a `forgejo` binary it prints `skipped` and passes. With
`CI` set it fails instead.
