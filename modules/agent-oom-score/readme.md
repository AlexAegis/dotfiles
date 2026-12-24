# Agent OOM Score

Lets a small service of the user `agent` outlive larger programs when the memory
limit of that user is used up. The kernel ends the process with the highest
score: its memory use plus its OOM score adjustment. An adjustment of 100 counts
like 10% of the limit of RAM and swap. systemd starts the service manager of a
user with 100 and its services with 200. So a small service can end before a
large build.

The root step sets 0 for the service manager of `agent`, in
`/etc/systemd/system/user@<uid>.service.d/50-agent-oom-score.conf`. Its services
then get 100. A unit with `OOMScoreAdjust=0` gets 0. Without this module, it
gets 100.

- At the limit of `agent`: the kernel compares single processes. A small service
  with 100 still ends before a process of a login session, which has 0, when
  that process uses less than 10% of the limit. This also applies to a build of
  many such processes.
- When the whole machine runs out of memory: user services of other users keep
  200. A service of `agent` ends before one of them only when it uses more
  memory by over 10% of the machine's RAM and swap.

The setting applies from the next start of that service manager, such as after a
restart of the computer. This prints 0 then:

```sh
cat "/proc/$(systemctl show -P MainPID "user@$(id -u agent).service")/oom_score_adj"
```

Remove the module before the user `agent`. For a new user with another UID,
apply it again with `pont -fx agent-oom-score`.
