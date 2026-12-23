# pont-extra

Shell aliases and helpers for [pont](https://github.com/AlexAegis/pont).

## Commands

- `pontupgrade`: runs `pont -p` to pull the dotfiles repository and update its
  submodules, then runs `pont -ox` to reinstall outdated installed modules. It
  stops at the first step that fails and refuses to run as root.
- `PONT_UPGRADE_PRESET`: optional name of a preset, without the `+`. After
  `pont -ox`, `pontupgrade` installs the missing modules of the preset and their
  dependencies. An unknown name fails with status 1. A removed module comes back
  at the next run while the preset contains it.
- `PONT_POST_UPGRADE`: optional name of an executable on `PATH` (ASCII letters,
  digits, `.`, `_` and `-`, not starting with `-` and not `.` or `..`) that
  `pontupgrade` runs last, after the other steps succeed. Its exit status becomes
  the status of `pontupgrade`. An invalid name fails with status 1 before
  `pont -p`. A valid name that resolves to no executable file on `PATH`
  (including shell builtins) fails with status 1 after the other steps.

## Inspecting upgrades

`pontupgrade` can advance a submodule past the commit recorded in dotfiles.
For submodules with `ignore = all` in `.gitmodules`, `git status` in dotfiles
hides unstaged changes by default, including local edits. It still shows
staged revision changes.

- `pont --list-sources`: list submodule paths, repositories, tracked branches,
  checkout revisions and the installation status of each owning module.
- `git status --ignore-submodules=none`: show changed revisions and local edits
  in dotfiles.
- `git diff --cached --ignore-submodules=none`: check staged revisions before
  committing.
- `git status` inside a submodule: list changed files.
