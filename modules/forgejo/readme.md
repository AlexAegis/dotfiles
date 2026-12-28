# [Forgejo](https://forgejo.org)

Local Forgejo instance running as the Arch `forgejo` system service with its
packaged unit and user. This module generates `/etc/forgejo/app.ini` and secret
files so Forgejo binds only to `127.0.0.1`, disables open registration and
requires sign-in to view. [Traefik](../traefik/readme.md) opens it at
`https://code.alexaegis.hu`. The module manages instance setup, personal tokens,
web passwords, the account that releases packages, user client configuration,
releases of npm packages and crates, package exports, mirrors of GitHub
repositories, nightly backups, archive verification, restore and daily desktop
health alerts.

- [guide.md](guide.md): publish and use private packages.
- [design.md](design.md): architecture and implementation notes.

## Requirements

- Arch Linux with `systemd`.
- Arch packages installed by `0.root.pacman.sh`: `forgejo`, `libnotify` and
  `jq`. Also `cocogitto` and `release-plz`, which select the next version of a
  repository and check its commits.
- Module dependencies: `curl`, `xdg`, `python`, `traefik`, `full-check` and
  `rust`. `release-plz` needs `cargo`, and pacman would install the package
  `rust` for it, which conflicts with `rustup` of the module `rust`.
- Only for `aegis-forgejo-client release`: `git` and a `gh` that is logged in.
  For npm packages also `bun` and `npm`, for crates `cargo-semver-checks`, which
  pacman installs with `release-plz`.

## Install

```sh
pont -ex forgejo
```

Steps:

1. `0.root.pacman.sh`: installs the Arch packages above with
   `pacman -S --needed` without upgrading the system. Skipped by its condition
   when all of them are already installed.
2. `1.root.sh`: installs all files listed in `resources/manifest`. Skipped by
   its condition when every installed file matches.
3. `2.root.sh`: runs `aegis-forgejo configure`.
4. `3.root.systemctl.sh`: runs `aegis-forgejo service`.
5. `4.user.systemctl.sh`: runs `resources/health-timer.sh enable` to enable and
   start `aegis-forgejo-health.timer` in the user systemd session.
6. `5.root.sh`: runs `aegis-forgejo setup` (interactive on a terminal, prompting
   for an optional admin web password when creating the admin user and for a
   missing or rejected GitHub token. Falls back to non-interactive mode without
   a terminal or when `AEGIS_FORGEJO_NO_PROMPT=1`). Its last part makes the
   [release account](#release-account).
7. `6.user.sh`: runs `aegis-forgejo-client apply --auto-login`.

Because `pont` continues running later steps after a failure, each command
verifies its own preconditions (see [Commands](#commands)).

Installed files:

| Path                                                       | Content                                                                                   |
| ---------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| `/usr/local/bin/aegis-forgejo`                             | Root CLI entrypoint                                                                       |
| `/usr/local/bin/aegis-forgejo-client`                      | Non-root user client CLI (see [Commands](#commands))                                      |
| `/usr/local/bin/aegis-forgejo-health`                      | Non-root health check CLI                                                                 |
| `/usr/local/libexec/aegis-forgejo/`                        | Task scripts, shared helpers and the Python programs of the export and the release        |
| `/usr/local/share/aegis-forgejo/`                          | `app.ini.in`, `instance.env.example`, `units`, installed `manifest` and `manifest.sha256` |
| `/etc/tmpfiles.d/aegis-forgejo.conf`                       | State directory and lock file definition                                                  |
| `/etc/pacman.d/hooks/90-aegis-forgejo-restart.hook`        | Post-upgrade restart hook                                                                 |
| `/etc/systemd/system/aegis-forgejo-*.{service,timer}`      | Nightly backup and daily mirror sync oneshot units and timers                             |
| `/etc/systemd/user/aegis-forgejo-health.{service,timer}`   | Daily desktop health check user unit and timer                                            |

Files removed from `resources/manifest` are deleted on the next install.

## Instance Configuration

`/etc/aegis-forgejo/instance.env` (`0644 root:root`) stores the module's
managed non-secret instance defaults. `configure` keeps it synchronized with
`instance.env.example` (rewriting only when content, mode or owner differs).
Put host-specific overrides in `/etc/aegis-forgejo/instance.local.env` (`0644
root:root`, optional, never overwritten by `configure` or deleted by removal).

| Key              | Default                     | Value                                                                                      |
| ---------------- | --------------------------- | ------------------------------------------------------------------------------------------ |
| `INSTANCE_URL`   | `https://code.alexaegis.hu` | Address of the instance: `https://<host>` or `http://<host>:<HTTP_PORT>`                   |
| `HTTP_PORT`      | `3300`                      | Listen port on `127.0.0.1` (1024 to 65535)                                                 |
| `BACKUP_KEEP`    | `14`                        | Number of `forgejo-<stamp>.tar.zst` archives to keep (1 to 999999)                         |
| `ADMIN_NAME`     | `AlexAegis`                 | Admin username (letters, digits, `-` and `_`, 1 to 40 chars)                               |
| `ADMIN_EMAIL`    | `alexaegis@pm.me`           | Admin account email address                                                                |
| `PACKAGE_OWNER`  | `packages`                  | Private Forgejo organization owning npm and cargo packages                                 |
| `RELEASE_USER`   | `agent`                     | Linux user that releases packages, also the name of its Forgejo account                    |
| `MIRROR_OWNER`   | `mirrors`                   | Private Forgejo organization owning mirrored repositories                                  |
| `CARGO_REGISTRY` | `aegis`                     | Cargo registry name configured in user `environment.d`, without `-` for releases           |
| `NPM_SCOPE`      | `@alexaegis-private`        | Private npm scope starting with `@` (lowercase letters, digits, `-` and `_`)               |
| `BACKUP_DIR`     | `/var/backups/forgejo`      | Dedicated absolute directory (created by `configure` at `0700 root:root`, not `/` or data) |

Format:

- One `KEY=value` per line, with no quotes and no spaces around `=`.
- Lines starting with `#` are comments.
- Values in `/etc/aegis-forgejo/instance.local.env` (`0644 root:root`, no
  symlinks) override `instance.env`.
- Clearing core keys (`INSTANCE_URL`, `HTTP_PORT`, `BACKUP_KEEP`) or setting
  unknown keys fails validation.
- Clearing non-core keys (`KEY=`) in `instance.local.env` leaves them `not set`.
  `setup` and `aegis-forgejo-client apply` print `pending: set <KEY> in ...`,
  skip steps needing those keys and exit 0. Other commands exit 1 when a
  required key is unset. `status` reports unset keys as `not set` and exits 1.
- `BACKUP_DIR` must be a dedicated directory because `configure` and `backup`
  set it to `0700 root:root`. Symlinks, `.` and `..` path segments, `/` and
  paths inside or containing a backed-up directory are rejected.

`INSTANCE_URL`: package lockfiles record this address, so keep it when the
instance moves to another host.

- `https://<host>`: address through Traefik, also for other devices. The host
  has to be directly under the domain of Traefik. `configure` sets the route
  `forgejo` to `HTTP_PORT`.
- `http://<host>:<HTTP_PORT>`: address without Traefik, only on this machine.
  `configure` removes the route.

For a host other than `localhost`, `configure` manages a
`127.0.0.1 <host> # aegis-forgejo` entry in `/etc/hosts`, so this machine
reaches the instance without Tailscale.

After editing `/etc/aegis-forgejo/instance.local.env`:

```sh
sudo aegis-forgejo configure
sudo aegis-forgejo service
sudo aegis-forgejo setup
aegis-forgejo-client apply --auto-login
```

`pont -fx forgejo` runs the same commands. `pont -ex forgejo` skips them
because `instance.local.env` is outside the module.

## Commands

All `aegis-forgejo` commands require root. `aegis-forgejo-client` and
`aegis-forgejo-health` run as an unprivileged user.

| Command                                                | Action                                                                                        | Exits 1 when                                                                                       |
| ------------------------------------------------------ | --------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| `aegis-forgejo configure`                              | Runs the configuration steps below in order, stopping on first failure                        | Template or example file is missing, or any step fails                                             |
| `aegis-forgejo configure --check`                      | Read-only check of `instance.env`, rendered `app.ini` and secret files                        | `instance.env` or `app.ini` is missing or outdated, or any secret file is missing or empty         |
| `aegis-forgejo service`                                | Reloads units, starts or restarts `forgejo.service`, waits up to 2 minutes and enables timers | `configure --check` fails, `/api/healthz` times out or enabling a unit fails                       |
| `aegis-forgejo setup [--no-prompt]`                    | Creates missing admin user, credentials, private orgs, release account and optional password  | `configure --check` fails, `/api/healthz` times out, a check is `unknown` or creation fails        |
| `aegis-forgejo token <publish\|read>`                  | Generates a personal access token (`write:package` or `read:package`) on stdout               | Configuration or admin account is invalid, or token generation fails                               |
| `aegis-forgejo password`                               | Prompts twice without echo at a terminal and updates the admin password through the admin API | Stdin is not a terminal, entries differ or are empty, API credential is invalid or request fails   |
| `aegis-forgejo status`                                 | Read-only check printing `valid`, `invalid`, `not set` or `unknown` for each managed item     | Any item is not `valid`                                                                            |
| `aegis-forgejo backup`                                 | Starts `aegis-forgejo-backup.service` and prints its log until it ends                        | Backup unit fails                                                                                  |
| `aegis-forgejo restore <archive>`                      | Validates archive, extracts beside targets, swaps directories, configures and starts services | Archive fails validation, target is a mount point or any restore step fails                        |
| `aegis-forgejo restore --verify <archive>`             | Extracts archive into a temporary directory under `BACKUP_DIR` and checks DB, blobs and repos | Validation fails, `BACKUP_DIR` is unset or DB, package checksum or `git fsck` fails                |
| `aegis-forgejo mirror-sync`                            | Starts `aegis-forgejo-mirror-sync.service` and prints its log until it ends                   | A credential file is missing or the unit fails (see [GitHub Mirrors](#github-mirrors))             |
| `aegis-forgejo mirror-sync --only <name>`              | Creates or checks the mirror of one GitHub repository without the unit                        | The repository is not owned by the token's account or its mirror has a fault                       |
| `aegis-forgejo export <directory>`                     | Exports all npm and cargo package files of `PACKAGE_OWNER` with `manifest.json`               | `ADMIN_NAME`, `PACKAGE_OWNER` or API credential is invalid, or download/checksum fails             |
| `aegis-forgejo-client apply [--auto-login]`            | Writes `environment.d/60-aegis-forgejo.conf`, scoped npm registry and optional missing tokens | `instance.env` is invalid, guard trips, `npmrc` is a symlink or auto-login token minting fails     |
| `aegis-forgejo-client login`                           | Reads a token on stdin and configures `cargo login` and `0600` npm `_authToken`               | Required keys or `60-aegis-forgejo.conf` are missing/outdated, token is invalid or login fails     |
| `aegis-forgejo-client remove`                          | Deletes `60-aegis-forgejo.conf` and managed npm scope lines, keeping user tokens              | `NPM_CONFIG_USERCONFIG` guard trips or `npmrc` is a symlink                                        |
| `aegis-forgejo-client check`                           | Checks `environment.d`, `npm`, `pnpm`, `bun` and `cargo` registry resolution                  | Environment file or any installed package manager resolves to the wrong URL                        |
| `aegis-forgejo-client release [-C <dir>]`              | Publishes the packages of the repository (see [Releases](#releases))                          | Another user than `RELEASE_USER` runs it, or a step refuses or fails                               |
| `aegis-forgejo-client next-version [-C <dir>] [<ver>]` | Raises the version of the crates (see [Next Version Of Crates](#next-version-of-crates))      | No crate changed since the last release, or a step refuses or fails                                |
| `aegis-forgejo-health [--notify]`                      | Checks `forgejo.service`, the route and 36-hour stamp freshness (`--notify` alerts desktop)   | Service is inactive, the route fails, unit list is missing or a stamp is missing, invalid or old   |

Exit status 2 reports a usage error. When `instance.env` is invalid, `status`
reports `unknown` for dependent items (`app.ini`, `hosts entry`, `route`,
`admin user`, `api credential`, `package owner`, `mirror owner`,
`release account` and `archives`).

`configure` runs these steps:

1. Synchronizes `/etc/aegis-forgejo/instance.env` (`0644 root:root`) from
   `instance.env.example`, preserving `/etc/aegis-forgejo/instance.local.env`.
2. Validates core configuration defaults and file syntax.
3. Validates `BACKUP_DIR` (when non-empty) and creates or sets it to
   `0700 root:root` (skipped during `restore` for cross-host moves).
4. Applies `/etc/tmpfiles.d/aegis-forgejo.conf` to create
   `/var/lib/aegis-forgejo` (`0755 root:root`) and `/run/aegis-forgejo.lock`
   (`0600 root:root`).
5. Generates any missing or empty secret file under `/etc/forgejo/secrets`
   (directory `0750 root:forgejo`, files `0640 root:forgejo`) using
   `forgejo generate secret`. Existing non-empty secrets are preserved.
6. Renders `/etc/forgejo/app.ini` (`0660 root:forgejo`) from `app.ini.in` and
   effective instance settings, writing it only when content changes.
7. Updates or removes the managed `# aegis-forgejo` entry in `/etc/hosts`.
8. Sets the Traefik route `forgejo`, or removes it for an `http` address
   (skipped during `restore`). When this step fails, `service` still starts
   Forgejo on `127.0.0.1`. Backups and mirrors do not need the route. Browsers,
   Git, npm and cargo do. On a first install, this step warns that nothing
   listens on `HTTP_PORT`, because `service` starts Forgejo later.

Do not edit `/etc/forgejo/app.ini` directly: `configure` overwrites the whole
file from `resources/app.ini.in`.

`service` restarts a running `forgejo.service` only when `app.ini`, a secret
file or `/usr/bin/forgejo` changed since the service started (checked using file
`ctime` so package upgrades trigger a restart). When `forgejo.service` responds
on `/api/healthz`, `service` enables and starts the remaining enabled units
listed in `units` (`aegis-forgejo-backup.timer` and
`aegis-forgejo-mirror-sync.timer`).

`setup` checks each item before creating it:

1. Admin account (`ADMIN_NAME`, `ADMIN_EMAIL`): created with a random password
   (discarded) through the Forgejo CLI running as `forgejo`.
2. API credential (`/etc/credstore.encrypted/aegis-forgejo-api`, `0400 root`):
   generated with scopes
   `write:organization,write:repository,read:package,read:user,write:admin` and
   encrypted with `systemd-creds encrypt --name=forgejo-api`.
3. Private organizations (`PACKAGE_OWNER`, `MIRROR_OWNER`): created through the
   API only after `BACKUP_DIR` is set and `aegis-forgejo-backup.timer` is
   enabled.
4. Initial web password (interactive terminal only, unless `--no-prompt` or
   `AEGIS_FORGEJO_NO_PROMPT=1`): when step 1 created the admin account, prompts
   without echo for a web password (press Enter to keep the random password) and
   applies it through the admin API. If Forgejo rejects the password (HTTP 400
   or 422), `setup` prints the reason and prompts again. Repeat runs skip the
   prompt.
5. GitHub credential (`/etc/credstore.encrypted/aegis-forgejo-github`,
   `0400 root`): when it is missing, cannot be decrypted or is rejected by
   GitHub (HTTP 401 or 403), an interactive `setup` prompts without echo for a
   token, verifies it with GitHub and encrypts it with
   `systemd-creds encrypt --name=forgejo-github`. Pressing Enter or running
   without a prompt prints a `pending:` line and exits 0. When GitHub does not
   answer, `setup` keeps the stored credential, does step 6 and exits 1.
6. [Release account](#release-account) (`RELEASE_USER`): needs the credential of
   step 2 and the organization `PACKAGE_OWNER`. As step 3, it waits for
   `BACKUP_DIR` and the enabled backup timer.

`status` checks:

- `instance config` (plus any `not set` keys)
- `state directory` (`0755 root:root`) and `lock file` (`0600 root:root`)
- `secrets`, `app.ini` and `hosts entry`
- `route` (host and port as in the settings, certificate and answer of
  `aegis-route check forgejo`, or no route for an `http` address)
- `admin user`, `api credential`, `package owner` and `mirror owner`
- `release account` (account, team, both tokens and the rights of their files),
  without a line when this machine has no such Linux user
- `github credential` (decrypts and is accepted by GitHub)
- `archives` (`BACKUP_DIR` mode `0700 root:root`, at least one
  `forgejo-<stamp>.tar.zst` file and all matching archives `0600 root:root`)
- `installed files` (verified against `manifest.sha256`)
- each enabled unit in `units` (enabled and active)
- each timer stamp in `units` (`0644 root:root`, no more than 60 seconds in the
  future, less than 36 hours old)

If the installed `units` file is missing, `status` reports `invalid: unit list`
instead of per-unit and stamp lines.

`configure`, `service`, `setup`, `token`, `password`, `restore`,
`mirror-sync --only` and `remove.sh` lock `/run/aegis-forgejo.lock` without
blocking. A concurrent run exits 1 immediately. Timer jobs (`backup.sh` and
`mirror-sync.sh`) wait up to 30 minutes for the same lock before exiting 1.

## Tokens, Client Setup And Web Login

`pont -ex forgejo` runs `aegis-forgejo-client apply --auto-login` in step 6.
When npm or cargo credentials for the instance are missing, `--auto-login`
mints a `publish` token via `sudo aegis-forgejo token publish` and stores only
the missing credentials, leaving existing tokens untouched. When run without a
terminal (or with `AEGIS_FORGEJO_NO_PROMPT=1`) and without cached `sudo`, it
prints the manual command below and exits 0.

To configure or rotate tokens manually (piped so the token never appears in
command arguments):

```sh
aegis-forgejo-client apply
sudo aegis-forgejo token publish | aegis-forgejo-client login
aegis-forgejo-client check
```

Use `sudo aegis-forgejo token read | aegis-forgejo-client login` for read-only
consumers.

- `apply` writes `$XDG_CONFIG_HOME/environment.d/60-aegis-forgejo.conf` with
  `AEGIS_FORGEJO_URL`, `AEGIS_FORGEJO_CARGO_REGISTRY`,
  `CARGO_REGISTRIES_<NAME>_INDEX` and
  `CARGO_REGISTRIES_<NAME>_CREDENTIAL_PROVIDER=cargo:token`. It also sets
  `<NPM_SCOPE>:registry` in the active user `npmrc`. Start a new login session
  for `environment.d` variables to enter your shell. `login` and `check` load
  `60-aegis-forgejo.conf` directly so they work immediately.
- If `NPM_CONFIG_USERCONFIG` is unset while `$XDG_CONFIG_HOME/node/npmrc`
  exists, `aegis-forgejo-client` exits 1 instead of writing `$HOME/.npmrc`.
- Re-running `apply` after changing `INSTANCE_URL`, `PACKAGE_OWNER` or
  `NPM_SCOPE` removes old scope lines pointing to the previous URL. After a
  change of `INSTANCE_URL` with the same `PACKAGE_OWNER`, it also moves the npm
  token to the new address. The cargo token belongs to the registry name and
  stays valid.

Web login: interactive `setup` prompts once when creating the admin account
(press Enter to keep the random password). Set or change the password at any
time:

```sh
sudo aegis-forgejo password
```

## Release Account

One Linux user of the machine releases packages: `RELEASE_USER`. `setup` makes
what this user needs in Forgejo:

- Account with the name of the Linux user: restricted, no administrator, mail
  address `<name>@release-account.invalid`. It has a random password that nobody
  gets.
- Team `releases` of `PACKAGE_OWNER` with this account: write access to packages
  and to nothing else.
- Two tokens:

  | File                                           | Scope           | Use                            |
  | ---------------------------------------------- | --------------- | ------------------------------ |
  | `/var/lib/aegis-forgejo/release-read/token`    | `read:package`  | `aegis-forgejo-client login`   |
  | `/var/lib/aegis-forgejo/release-publish/token` | `write:package` | `aegis-forgejo-client release` |

The files (`0640`) and their folders (`0750`) belong to root and to the primary
group of the Linux user. This group must have the name of the user and no other
user in it, because its members can read the tokens. Otherwise `setup` removes
both token folders and fails.

A repeated `setup` changes only what is missing or wrong:

- Token file without a valid token of its scope: gets a new token. Forgejo keeps
  the old one. After a failed write, it also keeps the new one, whose value
  nobody has.
- Token file or folder with other rights: gets the rights above.
- Account or organization of this name without the properties above, or a team
  `releases` with other rights: error, no change.
- Suspended or inactive account: one line, no change.
- No such Linux user on this machine, or no `RELEASE_USER`: removes both token
  folders.

After a leak of a token:

1. In the web UI, open Site administration, User accounts, the account. Choose
   Delete user account with "Purge user". Forgejo refuses both tokens at once.
   The published packages stay.
2. Run `pont -fx forgejo`. It makes the account and both tokens again.
3. After a restore of a backup from before step 1, repeat both steps. The
   restored database can contain the leaked token.

"Suspended account" on the same page refuses the tokens without a deletion.

After `RELEASE_USER` gets another name or no value, the tokens of the old
account stay valid. Delete this account as in step 1.

The token files are not in the backup. After a restore, run
`sudo aegis-forgejo setup`. It replaces each token that the restored database
does not have.

## Releases

`aegis-forgejo-client release [-C <dir>]` publishes the version on the default
branch of `origin` when the registry does not have it. It works in any folder of
the repository, or from outside it with `-C <dir>`. [guide.md](guide.md)
describes the setup of a repository.

Steps:

1. Wait up to 30 minutes for another release of the same clone. Fetch the
   default branch and the tags. Local commits, tags, edits and Git hooks have no
   effect.
2. Read the packages for this registry: npm packages with this address in
   `publishConfig.registry`, or crates with `publish = ["<CARGO_REGISTRY>"]`.
   When their version is published and tagged, print the tagged commit with the
   number of later commits and exit 0. These commits are in no release.
3. Find the release commit: the last commit that changed the version. Later
   commits are not released.
4. Check the repository and the version, as the table below describes.
5. Run `aegis-full-check commit <release commit>`.
6. Pack the release commit in a new folder: npm packages with `bun install` and
   `bun pm pack`, crates with `cargo package`, which also builds each of them.
7. Upload the packed files. Distribution tag of npm packages: `latest`, for a
   prerelease `next`. A version that the registry already has with the same
   bytes counts as uploaded.
8. Push the annotated tag `v<version>` on the release commit.

| Refused                                                        | Repair                                                                                                                 |
| -------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------- |
| Packages with different versions, no package for this registry | Set one version and `publishConfig.registry` or `publish`                                                              |
| Crate of a workspace with a version of its own                 | Set the version in `[workspace.package]` and `version.workspace = true` in each crate                                  |
| Prerelease of crates                                           | Use a version of three numbers                                                                                         |
| Crate manifest with a table in `{ }` over more than one line   | Write it on one line. Python 3.14 reads TOML 1.0                                                                       |
| npm packages and crates, or crates of two workspaces           | Use one repository for each of them                                                                                    |
| Crate whose `publish` names another registry too               | Name only this registry                                                                                                |
| Shallow clone                                                  | `git fetch --unshallow`                                                                                                |
| npm package outside `NPM_SCOPE`                                | Rename the package                                                                                                     |
| Repository on GitHub that is not private or cannot be read     | Public packages belong in a public registry                                                                            |
| `origin` with another or a second push address                 | Set one push address, that of the same GitHub repository                                                               |
| `.github/workflows` in the release commit                      | Remove the workflows, because the pushed tag can start them                                                            |
| Tag `v<version>` on another commit                             | Release the next version                                                                                               |
| Tag `v<version>` without each package in the registry          | Release the next version. The old one was deleted or tagged by hand, or the registry was restored from an older backup |
| Version below the one that the version tool selects            | Run `bun run release` or `next-version` again on the default branch                                                    |
| Failed full check                                              | Cause in the release commit: fix it, then release the next version. Cause on the machine: repeat the command           |
| npm dependency with `link:`, `file:` or another local path     | Depend on a published version                                                                                          |
| Dependency on a crate of the release without its `registry`    | Name this registry in the dependency                                                                                   |
| Other crate from Git, a path, `[patch]` or `[replace]`         | Depend on a published version of the crate, or release it too when it is a crate of this repository                    |
| No `Cargo.lock` in the release commit                          | Commit it, also when `.gitignore` names it, then release the next version                                              |
| `Cargo.lock` that does not match the manifests                 | Release the next version with `next-version`, which also updates the lockfile                                          |
| Other bytes for this version in the registry                   | Release the next version                                                                                               |

- A failure prints its step and the command that repeats the release. After an
  error of the network, of GitHub or of the registry, the same command
  continues.
- User: only `RELEASE_USER`, because its [release account](#release-account)
  has the publish token. The command never reads a token from `npmrc`.
- `--after-merge` is for the hook `post-merge`: it exits 0 without output in a
  linked worktree and for each other user.
- Time limits: 5 minutes for each network call, 1 hour for the check, the
  version tool and each packing step.

### Next Version Of Crates

`aegis-forgejo-client next-version [-C <dir>] [<version>]` prepares the release
commit of a repository with crates. npm packages have the version tool of their
repository. It works in any folder of a worktree, or from outside it with
`-C <dir>`, for each user and without the publish token. cargo reads the
registry with its own login and the proxy settings of the caller.

Steps:

1. Refuse uncommitted changes. Ignore untracked files. In a partial clone, fetch
   the missing files from `origin`.
2. Run `release-plz update` on a copy of `HEAD`. It compares the crates with the
   last release tag, selects the version from the commit messages and from
   `cargo-semver-checks` and writes the changelogs. With `<version>`, the copy
   gets that version first, so `release-plz` only writes the changelogs.
3. Refuse a version that is not above the current one.
4. Pack the crates as the release does.
5. Change the manifests, `Cargo.lock` and the changelogs in the worktree and
   print their names. The command makes no commit.

Limits of the selected version:

- `cargo-semver-checks` does not find every breaking change, such as another
  return type or another interface of a procedural macro. Mark each breaking
  change in the commit message.
- Only a change in a crate raises the version, not a new `rust-version` in
  `[workspace.package]` alone. For a crate with a program, a change of
  `Cargo.lock` counts too.
- New, renamed or removed crates alone raise no version: `next-version` needs
  `<version>`.
- A commit whose manifests cargo cannot read is skipped.
- The last release tag is the tag `v<major>.<minor>.<patch>` in the history of
  the commit that no other release tag has in its own history. After a merge of
  two released branches, it is the highest one. Nothing is compared without such
  a tag, and in these cases:
  - A crate or its workspace moved to another folder after the tag.
  - A commit after the tag is not based on it, such as one from a branch that
    started before the tag and was merged later, or one that was on the default
    branch before the merge of the release commit.
  - The crates of the tag or of the commit have different versions, no version
    or a manifest that cannot be read.
- Without a comparison, `next-version` needs `<version>` and writes no
  changelog. The release accepts each version. With a tag, both print
  `Not compared with <tag>`. The next version is compared with the tag of this
  release, except in the same cases.

## GitHub Mirrors

`aegis-forgejo-mirror-sync.timer` runs `aegis-forgejo-mirror-sync.service` daily
at `05:00` with `Persistent=true` (missed runs start after the next boot). The
service waits up to 5 minutes for GitHub, such as after a resume from suspend.
It keeps one private pull mirror under `MIRROR_OWNER` for each repository owned
by the GitHub account, with wiki and LFS objects. Archived repositories and
forks are included. Forgejo itself syncs each mirror every 8 hours.

Set up:

1. Create a fine-grained personal access token on GitHub with these settings:
   - Resource owner: the account whose repositories are mirrored
   - Expiration: none
   - Repository access: `All repositories`. The sync cannot detect private
     repositories that the token does not cover.
   - Permissions: read-only `Contents` and `Metadata`
2. Run `sudo aegis-forgejo setup` in a terminal and paste the token.
3. Create the mirror of one public repository, then all others:

   ```sh
   sudo aegis-forgejo mirror-sync --only <name>
   sudo aegis-forgejo mirror-sync
   ```

The first full run downloads every repository, four at a time. `mirror-sync`
prints the log of the service while it runs, with a line such as
`Mirroring 12/96: <name>` at the start of each download. Ctrl+C ends only the
display. The service continues. For a run that the timer started,
`journalctl -fu aegis-forgejo-mirror-sync.service` shows the same log.

Until the token is stored, the service fails each day, `status` reports the
`mirror-sync` stamp as invalid and `aegis-forgejo-health` sends its alert.

Each run lists all GitHub repositories, stops without changes when that list is
incomplete or contains an unexpected name, creates missing mirrors and compares
the default branch of each mirror with GitHub. It never deletes a repository.
Report lines:

| Line                                         | Exit | Meaning and repair                                                                                                                                                         |
| -------------------------------------------- | ---- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Created mirror`                             | 0    | New mirror                                                                                                                                                                 |
| `Requested sync`                             | 0    | Mirror with an old head, synced and checked again for up to 5 minutes                                                                                                      |
| `Source gone`                                | 0    | GitHub no longer lists the repository, such as after a deletion or rename. The mirror stays until it is deleted in Forgejo                                                 |
| `missing mirror`                             | 1    | Migration failed. The `cannot mirror` line contains the reason. The next run tries again                                                                                   |
| `not a mirror`                               | 1    | Regular repository under `MIRROR_OWNER`, which blocks a mirror of that name. Rename, move or delete it                                                                     |
| `behind`                                     | 1    | Default branch differs from GitHub although the last push is older than 12 hours. Check the token and the mirror settings of the repository                                |
| `behind: ... (incomplete migration)`         | 1    | Interrupted migration or a clone that still runs after one hour. When the next run reports it again, delete the repository in Forgejo. The run after that creates it again |
| `organization repositories are not mirrored` | 1    | The account is a member of an organization. The sync covers only repositories owned by the account                                                                         |

Limits:

- Forgejo stores the token in each mirror at creation. After a token is revoked,
  the private mirrors fall behind. Enter the new token with
  `aegis-forgejo setup`, then set it in the mirror settings of each affected
  repository (username `oauth2`) or delete those mirrors and run `mirror-sync`.
- A branch or tag deleted on GitHub also leaves the mirror at its next sync.
  Earlier states exist only in the backup archives.
- Only the default branch is compared. Issues, pull requests and release files
  are not mirrored.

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
`configure`, which skips the route, and `service`. Remove `.before-restore-*`
directories manually after confirming the restore.

Moving to a new host:

1. Install the module on the new host and copy the archive.
2. Run `sudo aegis-forgejo restore <archive>`.
3. Update `/etc/aegis-forgejo/instance.local.env` if values (such as
   `BACKUP_DIR`) differ on the new host.
4. Run `sudo aegis-forgejo configure`, `sudo aegis-forgejo service`,
   `sudo aegis-forgejo setup` (creates a new host-encrypted API credential and
   asks for the GitHub token again) and
   `aegis-forgejo-client apply --auto-login`.

Health alerts: `aegis-forgejo-health.timer` runs `aegis-forgejo-health --notify`
daily in the user session (`Persistent=true`). It sends a critical notification
through `notify-send` in these cases:

- `forgejo.service` is inactive.
- The instance file or a core key is invalid.
- The `route` check of `status` fails, such as for a certificate that ends in
  less than 14 days.
- The unit list or a stamp is missing, the metadata of a stamp is invalid or a
  stamp is at least 36 hours old.

## Move To Another Product

Export all hosted npm `.tgz` and cargo `.crate` files with a `manifest.json`
checksum index:

```sh
sudo aegis-forgejo export /path/to/export-dir
```

Upload exported packages to another registry:

- npm: `npm publish /path/to/export-dir/npm/<scope>/<pkg>/<file>.tgz`
- cargo: pipe the target `Authorization` header value (or pass `--token-file`)
  into `/usr/local/libexec/aegis-forgejo/crate-publish.py`:

```sh
/usr/local/libexec/aegis-forgejo/crate-publish.py \
  --token-file /path/to/target-auth-header \
  http://new-registry.example/index \
  <INSTANCE_URL>/api/packages/<owner>/cargo/ \
  /path/to/export-dir/cargo/*.crate
```

- Git repositories: copy with `git clone --mirror`.

## Verification

After `pont -ex forgejo` (and a first backup):

```sh
systemctl is-active forgejo
systemctl is-active aegis-forgejo-backup.timer
systemctl --user is-active aegis-forgejo-health.timer
sudo aegis-forgejo backup
sudo aegis-forgejo restore --verify <archive-path>
sudo aegis-forgejo status
aegis-forgejo-client check
aegis-route check forgejo
curl --fail --noproxy '*' http://127.0.0.1:3300/api/healthz
ss -ltn 'sport = :3300'
```

Expected: `active` for all three units, backup and `--verify` exit 0, every
`status` and `aegis-forgejo-client check` line `valid`, `aegis-route` prints
`Answer from https://code.alexaegis.hu`, `curl` exits 0 with a JSON health
payload and `ss` lists `127.0.0.1:3300`. Replace `3300` with `HTTP_PORT` from
`instance.local.env` if customized.

To verify publishing, authenticated installation across all four clients and
anonymous refusal end-to-end (after starting a session that loaded
`60-aegis-forgejo.conf`), use a disposable timestamped version
`0.0.0-<YYYYMMDDHHMMSS>` and package name `registry-check`:

1. Mint a publish token (`sudo aegis-forgejo token publish`), log in with
   `aegis-forgejo-client login` and publish `<NPM_SCOPE>/registry-check`
   (`npm publish`) and the `registry-check` crate
   (`cargo publish --registry <CARGO_REGISTRY>`).
2. Mint a read token (`sudo aegis-forgejo token read`), log in with
   `aegis-forgejo-client login` and install `<NPM_SCOPE>/registry-check` in
   fresh scratch directories with `npm install`, `pnpm install` and
   `bun install`. Build a fresh scratch crate depending on `registry-check`
   with `cargo build`.
3. Confirm anonymous access fails with HTTP 401 in fresh empty directories:
   - Run direct anonymous HTTP checks expecting `401` for both published
     versions:

     ```sh
     curl -s -o /dev/null -w '%{http_code}\n' --noproxy '*' \
       http://127.0.0.1:3300/api/packages/<PACKAGE_OWNER>/npm/<NPM_SCOPE>/registry-check
     curl -s -o /dev/null -w '%{http_code}\n' --noproxy '*' \
       http://127.0.0.1:3300/api/packages/<PACKAGE_OWNER>/cargo/api/v1/crates/registry-check/0.0.0-<YYYYMMDDHHMMSS>/download
     ```

   - Run `npm install` in a fresh scratch directory with an empty
     `NPM_CONFIG_CACHE` and an `NPM_CONFIG_USERCONFIG` file containing only the
     scoped registry line.
   - Run `cargo build` in a fresh scratch crate with an empty temporary
     `CARGO_HOME`.
4. Delete both disposable `0.0.0-<YYYYMMDDHHMMSS>` test versions in Forgejo
   (web UI or `DELETE` against
   `/api/v1/packages/<PACKAGE_OWNER>/<type>/<name>/<version>`) and revoke the
   disposable tokens.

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

Removal runs three steps:

1. `r0.user.sh`: runs `aegis-forgejo-client remove`, deleting
   `$XDG_CONFIG_HOME/environment.d/60-aegis-forgejo.conf` and managed npm scope
   lines while keeping user token entries.
2. `r1.user.systemctl.sh`: runs `resources/health-timer.sh disable`, which stops
   and disables `aegis-forgejo-health.timer`, stops and resets
   `aegis-forgejo-health.service` and reloads user units.
3. `r2.root.sh`: runs `resources/remove.sh`, stopping on the first failure:
   - Stops and disables timers, then stops and disables enabled services, then
     stops static units listed in the installed `units` file (falling back to
     `resources/units` if the installed copy is missing).
   - Removes the `# aegis-forgejo` entry from `/etc/hosts` and the route
     `forgejo`.
   - Removes all installed files (including system and user unit files), reloads
     systemd units and deletes `/var/lib/aegis-forgejo` if empty.

Preserved and printed on removal: `/var/lib/forgejo`, `/etc/forgejo`,
`/etc/aegis-forgejo/instance.env`, `/etc/aegis-forgejo/instance.local.env` (if
present), `/etc/credstore.encrypted/aegis-forgejo-api`,
`/etc/credstore.encrypted/aegis-forgejo-github`, backup archives, user npm and
cargo tokens and the packages that step 1 of [Install](#install) installs. The
token folders of the [release account](#release-account) stay too. To end their
access, delete the account in Forgejo with "Purge user", then the folders.
`/run/aegis-forgejo.lock` remains on tmpfs until reboot.

## Tests

`make test` runs all shell tests, including `test/forgejo-*.test.sh`.
`make test-forgejo` runs only the Forgejo suite, one file after the other.
`make -j"$(nproc)" --output-sync=target test-forgejo` runs a file on each CPU at
the same time. CI does the same and stops a file after 10 minutes.

Unit tests install the module into a scratch root with stubbed `systemctl`,
`systemd-tmpfiles`, `systemd-creds`, `curl`, `notify-send`, `aegis-route`,
`forgejo`, `npm`, `pnpm`, `bun` and `cargo`. They must run as a non-root user.

Tests with a real server reserve its port until they end (`pick_free_port`): a
bound socket with `SO_REUSEADDR` that never listens. The system then gives this
port of `127.0.0.1` to no program that asks for any free port. The server binds
it by number.

`test/forgejo-binary.test.sh` runs a real `forgejo` binary against the rendered
`app.ini`. It runs interactive `setup` over a PTY (setting the initial admin
password), re-runs interactive `setup` over a PTY (confirming no prompt),
updates the admin password over a PTY, verifies `apply --auto-login` and manual
tokens, publishes and installs npm (and cargo when `cargo` is usable) packages,
exports them and verifies byte-for-byte equality, backs up the instance, runs
`restore --verify`, restores over a second instance and confirms post-restore
setup and HTTP serving.

`test/forgejo-mirror-binary.test.sh` runs two real instances. The first one
stands in for GitHub. The test creates mirrors in the second one, repeats the
sync, deletes a branch at the source, kills the server during a migration and
recreates the incomplete mirror.

`test/forgejo-release-binary.test.sh` releases a package to a real instance with
the release account that `setup` makes. It installs the release with the read
token and checks what the account cannot do: publish in another organization,
change accounts, teams or the organization, read repositories. It repeats
`setup`, also with a suspended and with a purged account. The
`test/forgejo-release-account*.test.sh` files use a small Forgejo API in Python.
The `test/forgejo-release-crates*.test.sh` files release crates to a real
instance with the real `cargo` and `release-plz`. Without a registry,
`test/forgejo-release-crate-files.test.sh` reads manifests,
`test/forgejo-release-crate-history.test.sh` commits and
`test/forgejo-release-crate-sources.test.sh` the output of the real `cargo`.
The other `test/forgejo-release*.test.sh` files use a small registry in Python
and the real `git`, `bun` and `npm`.

`test/forgejo-traefik.test.sh` opens a real instance through a real Traefik at
the `https` address: npm and cargo publish and install, and a Git push whose
upload takes more than 60 seconds. The same push has to fail with the default
time limit of Traefik.

Without `forgejo` on `PATH` these tests print `skipped` and pass locally. With
`CI` set they fail instead. The Traefik test also needs `traefik`, `npm` and
`cargo`. The release tests need `bun` and `npm`, those of crates also `cargo`,
`cargo-semver-checks` and `release-plz`.
