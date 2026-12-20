# pont-extra

Shell aliases and helpers for [pont](https://github.com/AlexAegis/pont).

## Commands

- `pontupgrade`: runs `pont -p` to pull the dotfiles repository and update its
  submodules, then runs `pont -ox` to reinstall outdated installed modules. It
  refuses to run as root.
- `PONT_POST_UPGRADE`: optional name of an executable on `PATH` (ASCII letters,
  digits, `.`, `_` and `-`, not starting with `-` and not `.` or `..`) that
  `pontupgrade` runs after `pont -ox` succeeds. Its exit status becomes the
  status of `pontupgrade`. An invalid name fails with status 1 before `pont -p`.
  A valid name that resolves to no executable file on `PATH` (including shell
  builtins) fails with status 1 after `pont -ox`.
