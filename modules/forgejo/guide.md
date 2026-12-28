# Private Packages

How to publish npm packages and cargo crates to the local registry and how to
use them.

The addresses below are the defaults of the module. The
[settings](readme.md#instance-configuration) `NPM_SCOPE`, `PACKAGE_OWNER` and
`CARGO_REGISTRY` change them.

## How It Works

- The registry is a private organization in Forgejo. Every read needs a token.
- npm scope `@alexaegis-private`: npm maps a scope to one registry, so public
  packages use another scope.
- cargo registry `aegis`: each dependency on a private crate names it. Without
  the name, cargo takes the crate from crates.io.
- A release is a commit on the default branch that raises the version. After the
  pull of this commit, the hook `post-merge` publishes the version and sets the
  tag `v<version>`.
- One Linux user of the machine releases: `RELEASE_USER` in the settings. For
  each other user, the hook does nothing.
- A version is published once. After a mistake, release the next version. Do not
  delete a published version: the registry then accepts other bytes for it,
  which every lockfile with the old hash refuses.

## Release A Version

1. Update the work branch to the latest default branch and fetch the tags:
   `git fetch --tags`.
2. Raise the version. The tool selects the next version from the commit messages
   since the last tag, for crates also from the code. Mark each breaking change
   in its message, such as `feat!:`. The tool does not find all of them in the
   code.
   - npm packages: `bun run release`
   - crates: `aegis-forgejo-client next-version` (pass `-C <dir>` from outside
     the worktree). It also packs the crates, so a crate that cannot be
     published fails here.
3. Commit the result as the last commit of the branch:
   `chore(release): <version>`. After a rebase or a new commit behind it, remove
   this commit and start again at step 2.
4. Bring the branch to the default branch on GitHub.
5. Update the main clone: `git pull --ff-only`. The hook releases the version.
   No other Git hook of the clone runs during the release. The full check of the
   release commit replaces them.
6. Run `aegis-forgejo-client release` in the repository, or
   `aegis-forgejo-client release -C <dir>` from outside it. It exits 0 when the
   version is published and tagged, and otherwise releases it. This step finds a
   failed hook, because Git ignores the exit status of `post-merge`.

For crates, name the next version yourself in these cases, with
`aegis-forgejo-client next-version <version>`:

- no release tag yet, such as after a refused first release
- a crate in another folder than at the last release
- a commit that is neither in the last release nor based on it, such as from a
  merged branch that started earlier
- no other change than a new, a renamed or a removed crate

A version of crates has three numbers. There are no prereleases of crates, such
as `0.2.0-beta.1`.

After a failure:

- Error of the network, of GitHub or of the registry, or a failed check whose
  cause is on the machine, such as load: run `aegis-forgejo-client release`
  again.
- Refused version, or a failed check whose cause is in the release commit: fix
  the cause, then release the next version. The old number stays unused.

[Releases](readme.md#releases) lists each step and what it refuses.

## Use A Package

npm, pnpm and bun:

1. Add an `.npmrc` without a token to the root of the project and commit it. bun
   ignores one in the folder of a workspace package. Without this line, a
   machine that is not set up asks the public registry for the package:

   ```ini
   @alexaegis-private:registry=https://code.alexaegis.hu/api/packages/packages/npm/
   ```

2. Install: `bun add @alexaegis-private/<name>`, in a workspace in the folder of
   the package that uses the dependency.
3. Update: `bun update -r --latest @alexaegis-private/<name>` in the root of the
   project. With `-r`, bun updates each package of a workspace. Without
   `--latest`, bun stays in the range of the manifest. A breaking release below
   1.0.0, such as 0.3.0 after 0.2.1, is outside this range, and bun exits 0
   without the update. A `catalog:` entry does not change: raise its range in
   the root manifest, then run `bun install`.

cargo:

1. Add `.cargo/config.toml` to the root of the project and commit it. Without
   it, cargo commands fail on a machine that is not set up:

   ```toml
   [registries.aegis]
   index = "sparse+https://code.alexaegis.hu/api/packages/packages/cargo/"
   credential-provider = "cargo:token"
   ```

2. Add the crate: `cargo add <name> --registry aegis`.
3. Update: raise the version of the crate in each manifest that sets it. Then
   run `cargo update --workspace` in the root of the project, which updates
   `Cargo.lock`. `cargo update <name>` alone stays in the range of the manifest.
   A breaking release, such as 0.3.0 after 0.2.1, is outside this range, and
   cargo exits 0 without the update. Use it only for a crate that no manifest of
   the project names.

When a project uses several packages of one repository, update all of them
together.

A public project must not depend on a private package. Nobody else can install
the project, and its manifest makes the name of the package public.

## Set Up A Repository

The repository has to be private on GitHub and must not have a
`.github/workflows` folder. It has npm packages or crates for this registry, not
both.

### npm Packages

1. Manifest of each package:

   ```json
   {
     "name": "@alexaegis-private/<name>",
     "version": "0.1.0",
     "files": ["src"],
     "publishConfig": {
       "registry": "https://code.alexaegis.hu/api/packages/packages/npm/"
     }
   }
   ```

   - No `"private": true`: such a package is skipped.
   - One version for all packages of the repository.
   - Build step: `prepack`. It runs in a folder that is no Git repository. The
     `prepare` script of the package runs there too.
   - Dependencies between the packages: `workspace:`. Packing replaces it with
     the version.

2. Version tool as the script `release` in the root `package.json`, such as
   `commit-and-tag-version`. It has to set the version in every manifest and in
   `bun.lock`, without a commit and without a tag. Its `.versionrc.json`:

   ```json
   {
     "bumpFiles": [
       { "filename": "package.json", "type": "json" },
       { "filename": "packages/<name>/package.json", "type": "json" }
     ],
     "scripts": { "postbump": "bun install" },
     "skip": { "commit": true, "tag": true }
   }
   ```

### Crates

1. Root manifest of the workspace:

   ```toml
   [workspace]
   resolver = "3"
   members = ["crates/*"]

   [workspace.package]
   version = "0.1.0"
   edition = "2024"
   publish = ["aegis"]

   [workspace.dependencies]
   example_core = { path = "crates/example_core", version = "0.1.0", registry = "aegis" }
   ```

   Manifest of each crate:

   ```toml
   [package]
   name = "example_app"
   version.workspace = true
   edition.workspace = true
   publish.workspace = true

   [dependencies]
   example_core.workspace = true
   ```

   - A crate without `publish` or with `publish = false` is skipped.
   - One version for all crates of the repository: `version.workspace = true` in
     each of them.
   - Dependencies between the crates: `path`, `version` and `registry`. The
     release refuses one without `registry`, because consumers would get a crate
     of that name from crates.io.
   - Other dependencies: published versions. The release refuses a crate from
     `[patch]`, from Git or from a path outside the release, because consumers
     would get another one. With `resolver = "2"` or later, the tests and the
     unreleased members can use crates from Git or from a path outside the
     release.
   - Dev-dependencies from a path: only `path`, without `version`. Packing then
     leaves them out.
   - A repository with one crate has these values in its `[package]`.

2. `.cargo/config.toml` of [Use A Package](#use-a-package).
3. `release-plz.toml` beside the root manifest. The changelogs then link the tag
   of the release:

   ```toml
   [workspace]
   git_tag_name = "v{{ version }}"
   ```

4. `Cargo.lock` is committed, also in a repository that only has libraries.

### Hooks

1. Executable `.githooks/full-check` that installs the dependencies and runs
   every check. The release runs it through `aegis-full-check` on a clean export
   of the release commit.
2. Executable `.githooks/post-merge`:

   ```sh
   #!/bin/sh
   exec aegis-forgejo-client release --after-merge
   ```

3. In the main clone: `git config core.hooksPath .githooks`.

The first pull after this setup:

- A manifest that the setup commit adds: releases its version.
- A `package.json` that exists before: refused when its version is below the one
  that the version tool selects. Make the first release of such a package with
  that tool.
- A `Cargo.toml` that exists before: releases its version. Nothing is compared
  before the first release tag.

A release of the setup commit does not contain later commits. Put the whole
setup into one commit at the end of the branch.

## Tokens

| Token   | Scope           | Place                                                                |
| ------- | --------------- | -------------------------------------------------------------------- |
| read    | `read:package`  | `npmrc` of the user, `credentials.toml` or a variable of cargo       |
| publish | `write:package` | `/var/lib/aegis-forgejo/release-publish/token`, only for the release |

The module makes the [release account](readme.md#release-account) in Forgejo and
both tokens for `RELEASE_USER`. Nobody has to create or paste one.

- Installs of this user:
  `aegis-forgejo-client login </var/lib/aegis-forgejo/release-read/token` puts
  the read token in the `npmrc` and in `credentials.toml` of cargo.
- cargo prefers the variable `CARGO_REGISTRIES_AEGIS_TOKEN`, whose value is
  `Bearer <token>`. It fails when `credentials.toml` exists and it cannot open
  the file, also with this variable.
- Installs of the user who applies the module: its last step stores a token.
- Leaked token: [readme.md](readme.md#release-account) has the steps.
