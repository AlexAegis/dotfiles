# Full Check

`aegis-full-check` runs the whole check of a Git repository on a clean export of
a commit, in place of the checkout. Commit hooks and release scripts call it, so
the export, the cleanup and the queue for long parts exist once on the machine.

See [design.md](design.md) for the reasons behind the implementation.

## Calls

| Call                                          | Effect                                                                            |
| --------------------------------------------- | --------------------------------------------------------------------------------- |
| `aegis-full-check staged`                     | Exports the staged tree of the current repository, then runs its check            |
| `aegis-full-check commit <commit>`            | The same for a commit or tag, such as before a release or after a rebase          |
| `aegis-full-check queue <command> [<arg>...]` | Runs a long command with `nice -n 19`, one at a time for all users of the machine |

Exit status of `staged` and `commit`:

- that of the check
- 1: `.githooks/full-check` missing or not executable, unmerged index, unknown
  commit or failed export
- 2: wrong call
- 129, 130 or 143: ended by `HUP`, `INT` or `TERM`

`queue` returns the status of its command.

## Use In A Repository

1. Add an executable `.githooks/full-check`.
2. Add `.githooks/pre-commit` and `.githooks/pre-merge-commit`, both executable:

   ```sh
   #!/bin/sh
   if ! command -v aegis-full-check >/dev/null 2>&1; then
     printf 'aegis-full-check is not installed\n' >&2
     exit 1
   fi
   exec aegis-full-check staged
   ```

3. Run `git config core.hooksPath .githooks` in each clone.

`full-check` starts without arguments and with an empty standard input. Its
working directory is a new repository without a commit:

- It has only the files of the exported tree, all staged. Submodules are empty
  folders.
- It has no installed dependencies and no build output. `full-check` installs
  what it needs.
- It is in the `TMPDIR` of the caller, or in `/var/tmp` without one. `/tmp` is
  often in memory, which the build output of a check can fill.
- Its Git configuration has nothing of the source repository, such as filters or
  remotes.

`full-check` exits with 0 only when every part passed.

## Environment Of The Check

- `TMPDIR`: empty folder next to the exported files. It is removed together with
  them, so `full-check` does not have to remove its temporary files.
  [Cleanup](#cleanup) lists the limits.
- Not passed on: `CDPATH` and all variables whose names start with `GIT_` or
  `GITHEAD_`, `GIT_SSH_COMMAND` and `GIT_CONFIG_GLOBAL` included.
- `FULL_CHECK_CHANGED`: file with the paths that differ from `HEAD`, one per
  line, not quoted. A moved file is listed with both names. Only `staged` sets
  it. It is not set when no path differs, during a merge and in a repository
  without a commit. Skip a part only when the variable is set:

  ```sh
  if [ -z "${FULL_CHECK_CHANGED:-}" ] ||
    grep -qv '^docs/' "$FULL_CHECK_CHANGED"; then
    aegis-full-check queue ./run-slow-tests
  fi
  ```

- An amended commit is compared with the commit that it replaces, so a part that
  was skipped there stays skipped. `commit` always runs everything.

## Queue

- Lock: `/run/aegis-full-check/lock`, made at boot by `tmpfiles.d`. Each user
  can lock it.
- Use it for parts longer than approximately 30 s. Short parts would wait for
  long ones.
- After a wait of 10 minutes or without the lock file, the command prints a line
  and runs without the lock. The queue limits the load and decides no result.
- A queued command has `AEGIS_FULL_CHECK_QUEUED=1`. A `queue` call inside it
  does not wait.
- The lock lasts until the command ends, also when `KILL` ends
  `aegis-full-check` before it.
- The command does not get the descriptor of the lock, so a process that it
  leaves behind does not keep the queue closed.

## Cleanup

The check runs in a session of its own. When it ends, fails or is stopped by
`HUP`, `INT` or `TERM`, every process left in that session gets `TERM`, after 10
seconds `KILL`. A line on the error output names the processes that got `KILL`.
Then the export is removed. `queue` ends the session of its command in the same
way. Inside a check, it passes the signal on to its command, and the check ends
the rest.

Limits:

- An `INT` can get lost while the export is prepared: one that reaches only
  `aegis-full-check`, such as from `kill -INT`, or a Ctrl-C at the moment when
  the folder is created. A second one ends the check. `TERM` does not get lost
  there.
- `queue` inside a check can lose a signal that reaches only `aegis-full-check`
  while its command starts.
- In a partial clone, `staged` and `commit` fail when a file of the tree was
  never fetched. The export cannot fetch it.
- `kill -9` of `aegis-full-check` leaves the check or the queued command
  running. The export of a check stays in the `TMPDIR` of the caller or
  `/var/tmp` (`aegis-full-check.*`).
- A process that starts a session of its own, such as with `setsid` or as a
  daemon, is not ended. It does not keep the lock. Its `TMPDIR` is removed, and
  files that it writes there later can stay.

## Install

```sh
pont -ex full-check
```

- `0.root.sh` installs `/usr/local/bin/aegis-full-check` and
  `/etc/tmpfiles.d/aegis-full-check.conf`, then creates the lock file. Skipped
  by its condition when all three are up to date.
- Requirements: systemd, `git`, `bash`, `util-linux` 2.39 with `waitpid`,
  `procps-ng` 4 and `coreutils`.

`pont -rr full-check` removes the three files.
