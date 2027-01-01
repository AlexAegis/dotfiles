# Agent OOM Score

When the whole machine runs out of memory, the kernel ends programs of the user
`agent` before programs of the desktop. It ends the process with the highest
score: its memory use plus its OOM score adjustment. An adjustment of 100 counts
like 10% of the machine's RAM and swap.

| Processes                   | Adjustment |
| --------------------------- | ---------: |
| sessions of `agent`         |        400 |
| user services of `agent`    |        400 |
| service manager of `agent`  |        300 |
| browser tabs                |        300 |
| most other desktop programs |        200 |

The root step writes two files with the name `50-agent-oom-score.conf` below
`/etc/systemd/system`:

- `container-shell@.service.d`: 400 for the sessions that `machinectl shell`
  opens. It applies to every user that `machinectl shell` opens a session for.
- `user@<uid>.service.d`: 300 for the service manager of `agent`. Its services
  then get 400. A unit with an `OOMScoreAdjust` below 300, such as 0, gets 300.

A process without root rights can raise its adjustment, but not lower it below
the last value that root set: 400 in a session, 300 in a user service.

- When the whole machine runs out of memory: a browser tab ends before a process
  of `agent` with 400 only when it uses more memory by over 10% of the machine's
  RAM and swap. This also applies when the desktop causes the shortage. Between
  a tab and a process of `agent` with 300, the larger one ends first.
- At the memory limit of `agent`: 100 counts like 10% of that limit. Sessions
  and services have the same value, so the largest process ends first. A program
  that raises its own adjustment to 500 ends before a session of the same size.

New sessions get their value at once. Sessions that run keep theirs. Services
get theirs from the next start of the service manager, such as after a restart
of the computer. These print 400 and, after that start, 300:

```sh
machinectl shell -q agent@ /bin/cat /proc/self/oom_score_adj
cat "/proc/$(systemctl show -P MainPID "user@$(id -u agent).service")/oom_score_adj"
```

Remove the module before the user `agent`. For a new user with another UID,
apply it again with `pont -fx agent-oom-score`.
