# Forgejo Module Design

## Goal

Run one local Forgejo instance using the Arch `forgejo` package, systemd unit,
service user and data directory as packaged. This module manages instance
configuration, setup, tokens, passwords, the release account, user client
configuration, npm releases, package exports, GitHub mirrors, backups, restores
and health checks.

Out of scope: SSH and Forgejo Actions. The `traefik` module provides HTTPS and
the access from other devices.

## Layout

- Step scripts (`0.root.pacman.sh` through `6.user.sh`, `r0.user.sh`,
  `r1.user.systemctl.sh`, `r2.root.sh`): single-command entrypoints with no
  inline guards. Condition scripts for steps 0 and 1 skip already-complete work.
- CLI dispatchers: `resources/aegis-forgejo` (root commands, argument parsing
  and non-blocking locking), `resources/aegis-forgejo-client` (non-root user
  registry configuration, login, removal, checks, versions and releases) and
  `resources/aegis-forgejo-health` (non-root service and stamp check with
  optional `notify-send`).
- Task scripts: `configure.sh`, `instance-file.sh`, `secrets.sh`,
  `render-app-ini.sh`, `hosts-line.sh`, `route.sh`, `service.sh`, `setup.sh`,
  `token.sh`, `password.sh`, `status.sh`, `backup.sh`, `resume.sh`,
  `restore.sh`, `mirror-sync.sh`, `export.sh` and `write-stamp.sh`.
  `instance-file.sh`, `secrets.sh`, `render-app-ini.sh`, `hosts-line.sh` and
  `route.sh` accept `--check` for read-only verification.
- Python tools: `resources/export.py` (exports npm and cargo package files with
  SHA-256 verification and `manifest.json`), `resources/crate-publish.py`
  (uploads `.crate` archives through the cargo web API) and
  `resources/release-files.py` (reads the packages of a release from commits,
  archives and the registry). It uses `release_npm.py` and `release_crates.py`
  for the kind of the packages and `release_common.py` for requests.
- Shared helpers: `library.sh` (sources the rest), `paths.sh` (paths and
  timeouts), `messages.sh` (error formatting), `pending-file.sh` (atomic temp
  file and rename), `instance.sh` (`instance.env` and `instance.local.env`
  parser and validator), `instance-url.sh` (validator,
  host and scheme of `INSTANCE_URL`), `lock.sh` (non-blocking, waiting and
  passed-FD `flock`), `stamp.sh` (36-hour stamp freshness), `api.sh` (Forgejo
  CLI runner, `systemd-creds` reader and writer, authenticated `curl` calls and
  three-state checks), `github-lib.sh` (GitHub API calls and GitHub credential
  checks), `password-lib.sh` (hidden TTY input, password prompting and admin API
  password updates), `client-lib.sh` (user `npmrc`, `environment.d` and
  `bunfig.toml` helpers), `client-auth.sh` (user npm and cargo credential
  detection, the move of the npm token to a new address and publish token
  minting), `release-account-lib.sh` (states, creation and check of the release
  account), `release.sh` (steps of a release and the npm part),
  `release-version.sh` (private repositories and the check of the version),
  `release-crates.sh` (version, packing and upload of crates) and
  `release-runner.sh` (runs one step with its time limit, output and signals,
  reports failures and removes the temporary folder).
- Data lists and units: `manifest` (installed files, read exclusively by
  `manifest.sh`), `units` (managed system units and stamp names, read by
  `service.sh`, `status.sh`, `remove.sh` and `aegis-forgejo-health`), system
  units (`aegis-forgejo-backup.{service,timer}` and
  `aegis-forgejo-mirror-sync.{service,timer}`) and user units under
  `resources/user/` (`aegis-forgejo-health.{service,timer}`).
- `resources/manifest.sh` (invoked by `1.root.sh`, `1.root.sh.condition` and
  `remove.sh`), `resources/remove.sh` (invoked by `r2.root.sh`) and
  `resources/health-timer.sh` (invoked by `4.user.systemctl.sh` and
  `r1.user.systemctl.sh`) run from `resources/` and source
  `resources/library.sh`. `remove.sh` also runs `resources/hosts-line.sh` and
  `resources/route.sh` with `--remove`, which source `resources/library.sh`.
  `aegis-forgejo`, `aegis-forgejo-client` and `aegis-forgejo-health` run from
  `/usr/local/bin/`, sourcing `library.sh` and invoking task scripts from
  `/usr/local/libexec/aegis-forgejo/`.

## Command Preconditions

`pont` continues running later module steps after a step fails, so guards
inside step scripts cannot stop a bad state from propagating. Each command
validates its own preconditions:

- `configure` aborts on the first failing step.
- `service`, `setup` and `token` refuse to run unless `configure --check`
  passes (`instance.env` matches `instance.env.example`, `app.ini` matches the
  rendered template and every secret file exists and is non-empty).
- `setup` waits for `/api/healthz` before creating any account, credential or
  organization.
- `password` refuses to run without a terminal, when the API credential is not
  valid or when the two entered passwords differ.
- `mirror-sync` refuses to start its unit while a credential file is missing,
  because systemd reports that failure outside the journal of the run.
  `mirror-sync.sh` waits for `/api/healthz` and requires both credentials to be
  `valid`.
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
  that starting Forgejo and running setup do not modify `app.ini`.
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

## Secrets And Credentials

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
- No secret, token or password is ever passed in process `argv` (readable in
  `/proc`). Tokens pass to `curl` through `--config -` on stdin, to
  `systemd-creds` on stdin, to `cargo login` on stdin and to `export.py` and
  `crate-publish.py` on stdin or through `--token-file`. `password-lib.sh`
  encodes new admin passwords with `jq --rawfile` from a `0600` temp file in a
  `0700` directory and sends them through the admin API with
  `curl --data-binary @file` (shared by `password.sh` and interactive
  `setup.sh`). `setup.sh` always creates the admin user with
  `--random-password` first and applies an optional interactive password
  afterward through the admin API so the password never appears in `argv`.
- `mirror-sync.sh` puts the GitHub token into the body of the migrate request
  with `jq --rawfile` and withholds any Forgejo error message that contains it.
- The Forgejo API credential is stored host-encrypted at
  `/etc/credstore.encrypted/aegis-forgejo-api` (`0400 root:root`, credential
  name `forgejo-api`). Root CLI commands (`setup`, `status`, `password`,
  `export` and `mirror-sync --only`) pass the default `credstore` source to
  `api.sh`, decrypting only the on-disk credential with `systemd-creds decrypt`
  so ambient `CREDENTIALS_DIRECTORY` values cannot override them. Systemd
  services using `LoadCredentialEncrypted=` select the explicit `unit` source to
  read `$CREDENTIALS_DIRECTORY/<name>`.
- The tokens of the release account are plain files for one group, because the
  release runs without root. Each one has a folder of its own, so a rule for the
  folder also covers a temporary file that a stopped `setup` left. `setup` makes
  folder and file under another name with their final rights, then renames them.
  It opens no path in a home folder, where the user could put a link.
- The GitHub token follows the same scheme as the API credential at
  `/etc/credstore.encrypted/aegis-forgejo-github` (credential name
  `forgejo-github`). A read-only fine-grained token without expiration needs no
  rotation code. The content check of the mirror sync reports the private
  mirrors after a revocation.

## Three-State Checks And Setup

Remote and CLI checks in `api.sh` return one of three states:

- `valid`: the server, database or CLI confirmed the artifact exists and
  matches expected state (`200` matching `ADMIN_NAME` for the API credential,
  `200` with `visibility: "private"` for an organization, numeric ID row
  matching `ADMIN_NAME` in `forgejo admin user list --admin` during locked
  operations, or `is_admin: true` from `/api/v1/user` / read-only SQLite copy
  in `status`).
- `invalid`: the server, database or CLI confirmed the artifact is missing or
  rejected (`401`/`403` or decrypt failure for the API credential, `404` for an
  organization, absent database or admin row, `401`/`403` or decrypt failure
  for the GitHub credential). Organizations present with
  non-private visibility report `not_private` (`invalid` in `status`, explicit
  error in `setup`).
- `unknown`: transport failure, timeout, `5xx`, non-JSON body, unreadable
  database or CLI error.

`setup.sh` creates a replacement artifact only on `invalid`. It stops on an
`unknown` result, keeping artifacts created by earlier steps. An `unknown`
result for an existing credential does not trigger replacement.

An unreachable GitHub does not keep `setup` from creating the local artifacts
and setting the initial password: `setup` goes on and exits 1 at its end. An
entered token is stored only after GitHub accepted it.

The release account is the last step, because its errors need a decision of a
person, such as an account that already has the name. They do not keep `setup`
from the prompts. Only the lookup of the Linux user is before the first request
to Forgejo, so the removal of token files that nobody may read does not wait for
it. `release-account-lib.sh` splits `invalid` into three states:

- `missing`: `setup` creates the item, then checks it again.
- `foreign`: an item of the same name with other properties. It can belong to a
  person, so it stays unchanged.
- `blocked`: a suspended or inactive account. `setup` passes and changes
  nothing, so it never lifts a suspension.

A token in a file is compared by its last eight characters and its exact scope
with the list that Forgejo has for the account. A request with the token would
show that Forgejo accepts it, but not its scope.

`status.sh` runs without holding the lock and never invokes `forgejo` CLI
commands that initialize or write SQLite state. When `/api/v1/user` confirms
`is_admin: true` for `ADMIN_NAME`, `status.sh` accepts that directly. Otherwise
it copies `data/forgejo.db` (and `data/forgejo.db-wal` if present) into a
private scratch directory and queries the copy read-only, leaving
`/var/lib/forgejo` untouched before first startup and after shutdown.

Setup creates private organizations only after `BACKUP_DIR` is configured and
`aegis-forgejo-backup.timer` is enabled so hosted data never accumulates before
backups are active. When non-core keys are cleared in `instance.local.env`,
`setup` prints `pending: set <KEY> in ...` and
`Continue with: sudo aegis-forgejo setup` and exits 0 so `pont` finishes
installation cleanly.

When `setup` creates the admin account (`admin_created=1`) on an interactive
terminal (`[ -t 0 ]`) without `--no-prompt` or `AEGIS_FORGEJO_NO_PROMPT=1`, it
prompts without echo for an optional web password after organization setup.
Pressing Enter skips the change and keeps the random password. Mismatched
entries or HTTP 400/422 rejections from Forgejo print the reason and re-prompt.
Repeat `setup` runs skip the prompt because the admin account already exists.

API token names include the sanitized short hostname, UTC timestamp and a
random hex suffix (`aegis-api-<host>-<stamp>-<hex>`). Restoring an older
database onto a new host causes decryption of the old host's credential to
report `invalid`. `setup` then mints a fresh token without colliding with
earlier token names.

## Client Configuration

`aegis-forgejo-client` is the sole user-space reader of `instance.env` and
`instance.local.env`.

- `apply` reads any previous `AEGIS_FORGEJO_URL` from
  `$XDG_CONFIG_HOME/environment.d/60-aegis-forgejo.conf`, removes npm scope
  lines targeting that URL (preserving unrelated scopes, `_authToken` lines and
  existing file permissions), writes the current `<NPM_SCOPE>:registry` entry
  (through `npm config set` when `npm` is installed, or directly when only
  `pnpm` or `bun` is present) and atomically writes `60-aegis-forgejo.conf`
  with `AEGIS_FORGEJO_URL`, `AEGIS_FORGEJO_CARGO_REGISTRY`,
  `CARGO_REGISTRIES_<NAME>_INDEX` and
  `CARGO_REGISTRIES_<NAME>_CREDENTIAL_PROVIDER=cargo:token`.
- Cargo requires `CREDENTIAL_PROVIDER=cargo:token` alongside `INDEX` when a
  registry returns HTTP 401 on anonymous requests (`REQUIRE_SIGNIN_VIEW = true`
  on a private organization). Registry names normalize `-` to `_` and lowercase
  to uppercase for Cargo environment variables. Recording
  `AEGIS_FORGEJO_CARGO_REGISTRY` preserves the original case and underscores so
  `remove` prints the exact `cargo logout --registry` name even after
  `instance.env` changes or disappears.
- If `NPM_CONFIG_USERCONFIG` is unset while `$XDG_CONFIG_HOME/node/npmrc`
  exists, the client refuses to act instead of writing `$HOME/.npmrc`. Symlink
  and non-regular targets for both `npmrc` and `60-aegis-forgejo.conf` are
  rejected before reading or modifying either file.
- Mutating client commands (`apply`, `login`, `remove`) serialize on a per-user
  `flock` file at `$XDG_CONFIG_HOME/aegis-forgejo/client.lock` from read
  through final replacement so concurrent invocations cannot restore removed
  scopes or lose token updates.
- `login` loads `60-aegis-forgejo.conf` itself so it works before starting a
  new login session, pipes `Bearer <token>` on stdin to `cargo login` and
  atomically replaces the matching `//.../npm/:_authToken=` line in `0600`
  `npmrc`.
- `apply --auto-login` checks user npm (`_authToken` in `npmrc`, only when
  `npm`, `pnpm` or `bun` is installed) and cargo (`credentials.toml` and
  `credentials`, parsed with Python `tomllib` using `os.lstat`, failing closed
  on symlink, non-regular, unreadable or malformed files) credentials under
  `client.lock`. When all active credentials exist, it returns without invoking
  `sudo`. When `ADMIN_NAME` or `ADMIN_EMAIL` is cleared in `instance.local.env`,
  it prints `pending:` and exits 0 without invoking `sudo`. Otherwise it
  releases `client.lock` while minting a `publish` token via
  `sudo aegis-forgejo token publish`: non-interactive runs invoke `sudo -n` once
  (returning `pending:` with exit 0 on sudo auth refusal) and interactive
  terminal runs invoke `sudo` directly. After minting, it re-acquires
  `client.lock`, verifies `60-aegis-forgejo.conf` and reloaded client settings
  still match the pre-lock state and re-checks missing entries before storing
  only the credentials still missing so existing tokens are never overwritten.
- `check` verifies `60-aegis-forgejo.conf`, `npm config get`, `pnpm config get`,
  `bun` effective scope resolution (applying user `npmrc`, project-root
  `.npmrc`, user `.bunfig.toml` and project-root `bunfig.toml` in Bun's
  precedence order, honoring `.npmrc` whitespace and quotes and parsing TOML
  with Python `tomllib`) and Cargo's resolved index and credential provider
  variables.
- `60-aegis-forgejo.conf` is the sole state record of prior `apply` runs. When
  its URL differs from `INSTANCE_URL`, `apply` renames the key of the npm token
  before it writes the new URL, so a failed run repeats the move. A token that
  the new address already has stays. Cargo stores its token under the registry
  name, so it needs no move.

## Releases

`release.sh` runs the steps that the readme lists.

Input:

- Commits and tags come from `git ls-remote origin`. Only those IDs are used
  afterwards, because the remote-tracking branch and the local tags can be old
  or changed. The fetch does not write `FETCH_HEAD`, which another fetch could
  overwrite.
- The version tool and the packing run in private repositories. They borrow the
  objects of the clone and have only the tags of `origin`. The clone gets no
  tag, no other branch and no files.
- `next-version` works the same way, because `release-plz` moves `HEAD` when it
  runs in a linked worktree. Its result comes back as a patch, which leaves a
  changed or an untracked file alone.
- `origin` has to name one GitHub repository, for the fetch and for the push.
  GitHub is asked whether this repository is private, so another push address
  would send the tag to a repository that nobody checked.
- `-C <dir>` enters the target directory before disabling hooks and reading Git
  state, so callers outside the repository need no `cd`.
- No Git hook runs, neither from `core.hooksPath` nor from a `hook.<name>`
  setting. A hook file of the checkout can be uncommitted, and it would run with
  the access of the release. A `pre-push` hook that fails would leave a
  published version without its tag. The full check of the release commit
  replaces these hooks. `aegis-full-check` clears the Git variables that turn
  them off, so a check can test its own hooks.
- Tag creation reads `user.name` and `user.email` from the repository's Git
  configuration. Signing settings (`user.signingKey`, `gpg.format`,
  `gpg.program`, `gpg.ssh.program` and `tag.gpgSign`) come only from global and
  system configuration, so a clone's local `.git/config` cannot inject a signing
  program.
- A shallow clone is refused: its oldest commit looks like the first commit of
  the repository, so a later commit could be released without a comparison of
  its version. For the same reason, a failed Git call ends the release and never
  counts as an older version.

Version:

- The release commit is found by the common version of the packages, not by its
  message or by the last change of a manifest. A package that is added with the
  current version therefore waits for the next release.
- The version tool, `bun run release` or `release-plz update`, runs again on the
  parent of the release commit, in place of a second implementation of its
  rules. A release commit that was rebased over a breaking change keeps its old
  version without a conflict. This run finds it.
- A higher version than the selected one passes. It comes from a release whose
  tag arrived after the tool ran, or from an explicit choice.
- The tool of npm packages selects no prerelease by itself, so only the three
  numbers of a prerelease are compared: `1.4.0-beta.2` passes when the tool
  selects `1.4.0`.
- Crates have no prereleases. After one, `release-plz` only raises its last
  number, so a breaking change before the final version would be lost.
- Without a parent, or when no `package.json` of the parent has a version, there
  is no earlier version to compare with.
- Crates are compared with a checkout of the last release tag
  (`--registry-manifest-path`), so `release-plz` needs no login. The last
  version commit is no base for the comparison: when its release was refused,
  its changes have to count again for the next version.
  - The checkout gets the version of `HEAD` when that version has no tag.
    `release-plz` otherwise changes nothing, because `HEAD` is above the last
    release.
  - The history of the tool has only the commits since the last release. With an
    untagged version, `release-plz` otherwise counts the breaking changes before
    it too. `.git/shallow` ends the history there.
  - A merge after the last release can have a parent from before it, such as the
    default branch when the release commit is on a merged branch. The history of
    a crate can then lead through this parent to released commits. The tool
    therefore gets a replacement of the merge without it
    (`git replace --graft`). No change is lost: a commit after the last release
    that only this parent leads to is itself a merge of released commits. Its
    own change counts as one of the later merge.
  - A commit that is not based on the last release, such as one from a branch
    that started before it, would bring older commits back. Without its parent,
    `release-plz` would take each file as changed by it, so the crates are not
    compared. The next release tag with this commit in its history ends this
    state.
  - A crate in another folder than at the last release is not compared, because
    `release-plz` reads only the history of the current folder.
  - The repository of the tool has no tags. With one tag for all crates,
    `release-plz` otherwise fails for a new crate.
  - In a partial clone, the files of all commits since the last release are
    fetched, because `release-plz` skips a commit that it cannot read.
- The tag is pushed only after the upload. A tag without its packages in the
  registry therefore means that the version was deleted there, that the registry
  is an older backup or that the tag was made by hand. The version is refused,
  so a pull never brings back a deleted version.

Package:

- The folder of the package is created after the full check, so a test cannot
  write into it.
- npm packages: it is no Git repository. `bun install --ignore-scripts` runs
  there, because install scripts such as `git config core.hooksPath` fail
  outside a repository. `bun pm pack` still runs `prepack` and `prepare` of the
  package.
- Crates: it is a Git repository, because cargo leaves out hidden files without
  one. The packed crate names the release commit in `.cargo_vcs_info.json`.
- One call of `cargo package` packs all crates and builds each against its
  packed siblings, which the registry does not have yet. `cargo publish` is no
  alternative: it packs again and needs the publish token as the login of cargo.
- cargo removes the path or the Git address of a dependency when it packs. The
  rest names crates.io, unless the dependency names another registry. A foreign
  crate with the same name and interface builds without an error.
- The crates that consumers get therefore have to be crates of the release or
  published ones:
  - A dependency with the path of a released crate has to name the registry of
    the release. `cargo metadata --no-deps` has the dependencies as the
    manifests declare them.
  - Each other crate has to come from a registry. `cargo tree` has the source of
    each crate, also below a dependency. A path or a Git address there comes
    from a manifest, from `[patch]` or from `[replace]`.
  - `cargo tree` does not show two kinds of patches, so the root manifest is
    read for them: one that takes a crate of the tree from another registry, and
    one that puts a crate of the release in the place of one from elsewhere. The
    manifest does not say who uses a patch, so one that only the tests need can
    be refused too.
  - Limit: such a change in a configuration file of cargo, with `[patch]` or
    `[source]`, is not found.
- The declared source of a dependency is not compared with the crate that cargo
  selected for it. The outputs of cargo have no direct link between both, and a
  manifest can use two crates of one name.
- `cargo tree` leaves out what only the tests or unreleased members need, such
  as a feature of a shared crate. The complete `cargo metadata` includes it.
  With `resolver = "1"`, `cargo tree` counts the features of the tests too.
- `cargo tree` gets each name with its first letter in brackets, such as
  `[b]ase`. Such a pattern selects only members of the workspace. A plain name,
  also with a version, is ambiguous when a crate below them has it too.
- `cargo tree` downloads the crates of all targets, also those that the build
  does not need.
- `cargo package --locked` accepts a missing `Cargo.lock` and selects the newest
  dependencies. A repeated release could then pack other bytes, so the commit
  needs the file.
- cargo gets a target folder of its own. Limit: each run leaves a new folder
  with the unpacked siblings in `$CARGO_HOME/registry/src`.
- The release sets umask 022, because the archive contains the file modes. The
  same commit then gives the same bytes, so a repeated run recognizes its own
  upload. Another version of `bun` or `cargo` can give other bytes.
- `git read-tree -u` or `git checkout` writes the files in place of
  `git archive`, which leaves out paths with the attribute `export-ignore`.
- In a partial clone, the missing files of the release commit, of its parent and
  of the last release are fetched first, with one connection for each commit.
  The private repositories and the full check cannot fetch them. This fetch
  names no local commits (`fetch.negotiationAlgorithm=noop`), like the lazy
  fetch of Git: a server with reachability bitmaps takes the files of a named
  commit as present and leaves them out.

Upload:

- `npm publish` starts with an empty environment, a folder of its own and a user
  configuration that contains only the token. The scope and its registry are
  command options. A line `@scope:registry` in another `npmrc`, in
  `publishConfig` or in the environment would otherwise decide where the package
  goes, also against `--registry`.
- All packages are compared with the registry before the first upload. After
  each upload, the registry has to return the same hash before the tag is
  pushed.
- The registry is asked before the full check too, so an unreachable registry or
  a rejected token fails early.
- Requests of a release to the instance use no proxy. Its name is added to
  `NO_PROXY` for the installs. `next-version` keeps the proxy settings of its
  caller, who can need the proxy to reach the instance.

Token:

- The file is separate from `npmrc`, so a token for installs never publishes.
- Only `RELEASE_USER` releases. For each other user, the hook `post-merge` does
  nothing after a pull.
- The release puts the token into no argument, no environment variable and no
  file of its own, because other programs of the user can read its temporary
  folder. npm reads the token from a pipe (`/dev/fd/3` as its user
  configuration), which opens after the last package script ended. A wrapper
  script that reads the configuration before `npm` does leaves it empty, so the
  upload fails. `crate-publish.py` reads it from its standard input.
- npm writes no debug log. A registry that answers with the token still puts it
  into the captured output, which is in the temporary folder until the release
  removes that folder.
- Limit: a test or a build script of the released commit runs as the same user
  and can read the token file.

Processes:

- Each long step runs in a session of its own without a terminal and with an
  empty standard input, and the password windows of Git and SSH are off, so no
  program can ask a question. A signal ends the group of the running step. Then
  the temporary folder is removed.
- A child without a group of its own gets KILL, such as a step that just started
  or the wait for the lock: a forked shell loses a TERM that arrives before it
  resets the traps of its parent. The release then waited for the end of the
  step.
- The temporary folder is in `TMPDIR` or, without one, in `/var/tmp`. `/tmp` is
  often in memory, which the build folder of cargo could fill.
- The lock is a file in the common Git folder, so linked worktrees share it. The
  steps do not inherit its descriptor. A server that a test leaves behind cannot
  keep it.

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

- Interactive CLI commands (`configure`, `service`, `setup`, `token`,
  `password`, `restore`, `mirror-sync --only` and `remove.sh`) use non-blocking
  `flock -n` and exit 1 immediately when busy. `token` locks because the Forgejo
  CLI writes directly to the SQLite database that backup archives as files.
- Timer jobs (`backup.sh`, `resume.sh` and `mirror-sync.sh`) use a 30-minute
  lock wait so a scheduled run waits for administrative commands instead of
  failing right away. `backup.sh` restarts an enabled `forgejo.service` before
  pruning or releasing the lock. `ExecStopPost=resume.sh`
  (`TimeoutStopSec=35min`) checks enablement before and during 1-second `flock`
  ticks so it exits immediately when `forgejo.service` is disabled (such as
  during `remove.sh`).
- `aegis-forgejo backup` and `aegis-forgejo mirror-sync` start their unit
  without taking the lock themselves so they cannot deadlock with its script.
  Both use `systemctl start --verbose`, which prints the log of the unit from
  the start of the job to its end.
- `restore.sh` invokes `configure.sh` and `service.sh` directly under the
  dispatcher's lock instead of re-invoking `aegis-forgejo`.
- `lock.sh` honors a systemd `OpenFile=` descriptor (`LISTEN_PID`, `LISTEN_FDS`
  and `LISTEN_FDNAMES`) so unprivileged `DynamicUser=` timer units can acquire
  the root-only lock file without direct filesystem open rights.
- `tmpfiles.conf` creates the lock file at boot. Commands create it on demand
  if missing. Read-only commands (`configure --check`, `status`,
  `restore --verify`, `export`, `aegis-forgejo-client` and
  `aegis-forgejo-health`) do not take the root lock.

## Address

Package lockfiles embed the full registry URL (scheme, host, port and path). One
setting, `INSTANCE_URL`, contains the address. `ROOT_URL`, the `/etc/hosts`
entry, the route and the client configuration come from it. The host name says
what the service is for and not which program runs, so another program can take
over the name.

- Local callers (`api.sh`, backup, mirror sync and export) use
  `http://127.0.0.1:<HTTP_PORT>` directly and do not depend on the address.
- An `http` address repeats `HTTP_PORT`, because browsers and package managers
  need the port. Validation refuses a different port.
- The host has to be lowercase: npm looks up its token under the lowercase name.

`hosts-line.sh` manages a single `# aegis-forgejo`-tagged line in `/etc/hosts`
by stripping all tagged lines and appending the current entry (or none for
`localhost`). Avoiding block-range deletion prevents a corrupted marker from
deleting unrelated `/etc/hosts` entries. The entry leads this machine to
`127.0.0.1`, where Traefik listens too, so it needs neither DNS nor Tailscale.

`route.sh` calls `aegis-route` of the `traefik` module. The route name is always
`forgejo`, so a new host name replaces the route of the old one.

- It is the last step of `configure`: a missing Traefik fails the step after
  everything that `service` needs is in place.
- `configure --check` does not include it, so `service` and `setup` run without
  Traefik.
- `restore` skips it, so a restore finishes on a machine without Traefik.
- `--check` compares the route with the settings before it asks Traefik, because
  a failed or skipped step leaves the route of the old address.
- `--remove` reads no settings, so a removal works when they are invalid.

## Instance Configuration

Stable non-secret defaults are committed in `instance.env.example` and
synchronized to `/etc/aegis-forgejo/instance.env` (`0644 root:root`) by
`instance-file.sh` during `configure` (skipping rewrites when content, mode and
owner already match). Host-specific overrides belong in
`/etc/aegis-forgejo/instance.local.env` (`0644 root:root`, optional, never
overwritten by `configure` or deleted by `remove.sh`).

- `instance.sh` reads `instance.env.example` first, overlays `instance.env`,
  then overlays `instance.local.env` (refusing symlinks, non-regular, unreadable
  or non-`0644 root:root` files) and records each key's source file for
  validation errors. New keys added in later versions inherit defaults without
  editing host override files.
- Core keys (`INSTANCE_URL`, `HTTP_PORT`, `BACKUP_KEEP`) fail validation if
  cleared. Non-core keys (`ADMIN_NAME`, `ADMIN_EMAIL`, `PACKAGE_OWNER`,
  `RELEASE_USER`, `MIRROR_OWNER`, `CARGO_REGISTRY`, `NPM_SCOPE` and
  `BACKUP_DIR`) inherit
  defaults from `instance.env` and record as `not set` if explicitly cleared in
  `instance.local.env`.
- `configure.sh`, `render-app-ini.sh`, `hosts-line.sh`, `route.sh` and
  `service.sh` validate format, unknown keys and core keys
  (`aegis_forgejo_load_core_instance`). Unless called with `--restore`,
  `configure.sh` also validates a non-empty `BACKUP_DIR` and creates or enforces
  it as `0700 root:root` (creating missing parents without tightening their
  permissions). `restore.sh` invokes `configure.sh --restore` so host moves
  complete even when an archived `BACKUP_DIR` points to an old-host path not yet
  updated for the new host. `aegis-forgejo-client` validates core and client
  keys (`aegis_forgejo_load_client_instance`) and `mirror-sync.sh` validates
  core and mirror keys (`aegis_forgejo_load_mirror_instance`) so root-only
  parent directories on `BACKUP_DIR` do not block unprivileged readers.
  `status`, `setup`, `token`, `password`, `export`, `backup.sh` and `restore
  --verify` validate every key (`aegis_forgejo_load_instance`).
- Configuration files are parsed line by line instead of sourced, preventing
  code execution. Unknown keys fail validation.
- Ports below 1024 are rejected because the packaged systemd unit has no
  capability to bind privileged ports.
- `BACKUP_DIR` must be an absolute path without `.` or `..` segments, other than
  `/`, not a symlink (even with trailing slashes) and neither inside nor a
  parent of `/var/lib/forgejo`, `/etc/forgejo` or `/etc/aegis-forgejo`.
  Rejecting parents prevents `chmod 700` from breaking system directories such
  as `/etc` or `/var/lib`. `instance.sh` strips trailing slashes and resolves
  existing paths through `readlink -e` so non-root readers can validate a
  `0700 root:root` directory. `configure.sh` validates the normalized path with
  `readlink -m` before creating missing parents under `umask 022` and
  `BACKUP_DIR` as `0700 root:root`.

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
`configure.sh --restore` and `service.sh`. If a failure interrupts the swap,
`forgejo.service` stays disabled so neither a boot nor `resume.sh` starts
Forgejo on mixed directories. Re-running `restore` repairs the state.

Archive verification: `restore --verify` extracts into a `0700` temporary
directory inside `BACKUP_DIR` and removes it on exit (making extracted
directories owner-writable before removal). It checks `forgejo.db` with
`PRAGMA integrity_check` and hashes every file under `data/packages/` (pruning
`data/packages/tmp/`) from stdin with `sha256sum` against its 64-hex filename.
It then runs `git -c safe.directory='*' fsck --full` on each pruned `*.git`
repository under `data/forgejo-repositories/`.

Health alerts: `aegis-forgejo-health` checks that `forgejo.service` is active,
validates each stamp in `units` through `stamp.sh` and runs `route.sh --check`.
The route check also fails for invalid settings. It is the only alert for a
certificate that Traefik could not renew. `aegis-forgejo-health.timer` runs the
command daily with `--notify` in the user session
(`After=graphical-session.target`) so `notify-send` reaches the desktop
notification daemon.

## GitHub Mirrors

`mirror-sync.sh` runs in `aegis-forgejo-mirror-sync.service` (`Type=oneshot`).
`mirror-sync.sh --only <name>` runs the same script as root under the
dispatcher's lock for one repository. The two runs differ in the credential
source, in who takes the lock and in the wait for GitHub. `--only` also skips
the reports about organizations and other repositories.

Service identity: the script talks to the network and parses remote responses,
so the unit uses `DynamicUser=`. systemd passes both credentials through
`LoadCredentialEncrypted=` and the open lock file through `OpenFile=`.
`ExecStartPost=` has the `+` prefix because only root can write the stamp
directory.

Lists:

- Both lists are read page by page until an empty page. A page shorter than the
  requested size does not end the list.
- The GitHub list is complete and validated before the first change. An
  unexpected name, owner or clone URL stops the run, because these values become
  parts of URLs.
- Names are compared without regard to case, as both servers treat them.
- Organization memberships come from `GET /user/memberships/orgs`.
  `GET /user/orgs` returns an empty list for every fine-grained token.

Migration: up to four workers run at the same time. Each worker reads the whole
list of missing mirrors and takes the next unclaimed entry, so one large
repository does not stop the others. A claim is a file that the worker creates
under `set -C`, which fails if the file exists. `mkdir` of uutils 0.8 is not a
safe claim, because it can succeed for two workers. A worker with a failed
migration exits 1, which the script counts as a fault.

`POST /api/v1/repos/migrate` blocks until the clone is complete, so its timeout
is one hour. Forgejo continues the clone when the client disconnects, so the
result of the call does not show the final state. The script therefore reads the
Forgejo list again after the migrations and reports each repository that is
still absent. A failed call counts as a fault in any case. The request has no
prune setting, which keeps the Forgejo default of pruning deleted refs.

Unreachable GitHub: a run of the unit repeats the credential check every 5
seconds for up to 5 minutes while its result is `unknown`.
`network-online.target` covers only the boot. After a resume from suspend, the
timer can fire before the network is back. `--only` does not wait.

Killed migration: a server that stops during a migration leaves a repository
with `mirror: true` and an empty `mirror_interval`, because Forgejo inserts the
mirror record last. The sync reports it at once, also after a recent push and
when the branches are already complete.

Content check:

- Compared value: head commit of the default branch on both servers.
  `mirror_updated` is not used because Forgejo also sets it after a failed sync.
  An absent branch on both servers counts as equal (empty repository). A head
  that is not a SHA-1 or SHA-256 commit ID counts as unreadable.
- Only repositories whose last push is older than 12 hours are compared. The
  limit is the 8-hour sync interval of Forgejo plus a margin.
- A powered-off host or the nightly backup can delay a scheduled sync beyond
  that limit. The script therefore requests a sync for each differing mirror and
  compares again for up to 5 minutes before it reports the mirror as behind.
  While it waits, it reads only the mirrors. GitHub heads are read again once at
  the end, so a push during the wait causes no false report.

The sync never deletes a repository. A mirror whose source is gone is the copy
that the mirror exists for, so it is reported without a failure.

## Package Export And Migration

`export.py` reads the API token from stdin or `--token-file`, paginates
`/api/v1/packages/<owner>?type=npm` and `type=cargo`, validates each package's
type and destination path before downloading, checks SHA-256 against Forgejo
metadata, rejects symlinks, path traversal or duplicate destination paths and
writes files and `manifest.json` atomically.

`crate-publish.py` reads the target `Authorization` header from stdin or
`--token-file`, fetches `<index>/config.json` with that header (supporting
auth-required registries), unpacks each `.crate` archive's `Cargo.toml`, maps
dependencies referencing the old registry index to the target registry (`null`)
and sends Cargo's binary `PUT /api/v1/crates/new` payload. Both tools refuse
HTTP redirects, bypass system proxies for this machine and accept only `http`
and `https` URLs. `crate-publish.py` looks up the host for this, because the
name of the instance leads to a loopback address.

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

`paths.sh` honors these environment overrides:

- `AEGIS_FORGEJO_TEST_ROOT`: prefixes all managed paths and substitutes the
  current user and group for `root` and `forgejo`.
- `AEGIS_FORGEJO_TEST_HEALTH_WAIT_SECONDS`: overrides the `/api/healthz`
  timeout (effective only alongside `AEGIS_FORGEJO_TEST_ROOT`).
- `AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS`: overrides the backup, resume, mirror
  sync and client lock wait timeouts (effective only with
  `AEGIS_FORGEJO_TEST_ROOT`).
- `AEGIS_FORGEJO_TEST_RELEASE_LOCK_WAIT_SECONDS`,
  `AEGIS_FORGEJO_TEST_RELEASE_NETWORK_SECONDS` and
  `AEGIS_FORGEJO_TEST_RELEASE_WORK_SECONDS`: override the wait for another
  release and the time limits of its steps (effective only alongside
  `AEGIS_FORGEJO_TEST_ROOT`).
- `AEGIS_FORGEJO_TEST_STAMP_MAX_AGE_SECONDS`: overrides the stamp freshness
  threshold (effective only alongside `AEGIS_FORGEJO_TEST_ROOT`).
- `AEGIS_FORGEJO_TEST_API_TIMEOUT_SECONDS`: overrides the API `curl` timeout
  (effective only alongside `AEGIS_FORGEJO_TEST_ROOT`).
- `AEGIS_FORGEJO_TEST_API_URL`: overrides the local Forgejo API base URL
  (effective only alongside `AEGIS_FORGEJO_TEST_ROOT`).
- `AEGIS_FORGEJO_TEST_PAGE_SIZE`, `AEGIS_FORGEJO_TEST_GITHUB_PAGE_SIZE`,
  `AEGIS_FORGEJO_TEST_GITHUB_API_URL`, `AEGIS_FORGEJO_TEST_MIGRATE_SERVICE`,
  `AEGIS_FORGEJO_TEST_MIRROR_WAIT_SECONDS` and
  `AEGIS_FORGEJO_TEST_GITHUB_WAIT_SECONDS`: override the page sizes, the GitHub
  API base URL, the `service` value of the migrate request, the wait for a
  requested sync and the wait for GitHub (effective only alongside
  `AEGIS_FORGEJO_TEST_ROOT`).

All variables are ignored when effective UID is 0. Because `pont` forwards
caller environment variables into root steps, ignoring test overrides as root
prevents redirecting live system operations into a test path. Tests therefore
refuse to run as root.
