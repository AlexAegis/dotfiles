# Full Check Module Design

## Language

bash, not POSIX `sh`:

- `exec {name}<file` picks a free descriptor. `sh` needs a fixed number, which
  the caller can already use.
- `wait` returns at once when a trapped signal arrives and still has the exit
  status of the command in a later call.
- `-p` in the first line ignores `SHELLOPTS`, `BASH_ENV` and functions of the
  environment. With job control from `SHELLOPTS`, the check would get another
  process ID than the one that the command waits for, and its failure would be
  lost. `setsid --wait` covers the same case a second time.

`flock`, `setsid`, `waitpid`, `pkill` and `pidwait` do the rest, so the module
needs no build step.

## Export

- The objects of the source repository are an alternate of the export. Nothing
  is copied except the files of the tree.
- `git count-objects -v` lists the alternates of the source, also those of the
  environment, with absolute paths and quoted like the alternates file expects.
- `git checkout-index --index` stores the file times in the index of the export.
  Without it, `git diff-files` reports each file as changed.
- The source repository is read before the Git variables are cleared. For a
  commit of single paths, `GIT_INDEX_FILE` names a temporary index, and only
  that one has the tree of the commit.

## Merge Detection

`MERGE_HEAD` exists only for a merge that `git commit` concludes. During
`pre-merge-commit` the file is missing, but `git merge` exports one
`GITHEAD_<commit>` variable for each merged commit. Both count as a merge.

## Processes

- Session in place of a process group: a test runner or `timeout` moves its
  children to other groups of the same session. `pkill -s` reaches them all.
- End of the session: `pidwait` blocks until each process exited, with a limit
  of 10 seconds after `TERM`. It knows only the processes that exist at its
  start, so it runs again while the session has a process. When it cannot wait,
  `KILL` follows at once.
- A nested `aegis-full-check` uses half of the limit of the outer one, which it
  reads from `AEGIS_FULL_CHECK_GRACE_SECONDS`. So it finishes its own cleanup
  before the outer one sends `KILL`.
- A closed terminal sends `HUP` twice, from the kernel and from the shell. The
  first signal that ends the script therefore makes it ignore the next ones
  before it does anything else.
- A lone `INT` can get lost because bash drops it during a command substitution
  whose program ends normally (6 of 400 tries in a loop, `TERM` 0 of 400).
- `queue` inside a check starts no session for its command. The outer cleanup
  then reaches the command also after a `KILL` of `queue`.
  `AEGIS_FULL_CHECK_SESSION` names the session of the check, and `queue`
  compares it with its own.
- Signals that arrive while a child process or the export folder is created are
  held until the script knows the process ID or the path.
- A shell without job control starts background commands with `INT` and `QUIT`
  ignored, and Git starts hooks with `PIPE` ignored. `env --default-signal`
  resets the three, so a check behaves the same in a hook and in a terminal.

## Lock

- `flock` needs only read access, so the file belongs to root and each user can
  open it. A user cannot replace or remove it.
- A user can keep the lock on purpose. The limit of the wait bounds the effect.
- A `waitpid` in a session of its own also has the descriptor of the lock and
  waits for the process of the queued command. The lock therefore lasts as long
  as the command, also after a `KILL` of `aegis-full-check`, and not as long as
  a process that the command leaves behind.
- The command starts after the session of this `waitpid` exists: it waits for
  the end of a pipe, which only that session closes. So no signal to the command
  or to the group of the caller ends the `waitpid` alone.
- When this `waitpid` cannot run, the command runs without it. The lock then
  ends with `aegis-full-check`, also after a `KILL`.
- This `waitpid` is no child of the command, so a command that waits for all its
  children does not wait for it.
- After the command ended, `aegis-full-check` unlocks the file itself, so the
  next command does not depend on the end of the `waitpid`.

## Test Overrides

`AEGIS_FULL_CHECK_TEST_LOCK`, `AEGIS_FULL_CHECK_TEST_WAIT_SECONDS` and
`AEGIS_FULL_CHECK_TEST_GRACE_SECONDS` replace the lock file and the two limits.
They are ignored for root.
