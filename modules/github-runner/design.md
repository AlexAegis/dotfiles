# GitHub Runner Design

## Goal

Run GitHub Actions Linux x86_64 CI jobs for selected private repositories on an
Arch Linux workstation inside single-use Ubuntu 26.04 KVM virtual machines.

Scope:

- Linux x86_64 jobs on selected private repositories only.
- Ephemeral guest rootfs destroyed after every job.
- Host credentials isolated outside the VM runtime user and guest.
- Manual workflow toggle (`vars.USE_SELF_HOSTED`) for switching between the
  workstation runner and `ubuntu-latest`.

Out of scope:

- Public repositories and untrusted fork pull requests.
- Windows and macOS workflow matrix legs.

## Runtime Choice

The runner uses direct `qemu-system-x86_64` over `/dev/kvm`, `qcow2`
copy-on-write overlays, `edk2-ovmf` non-secboot UEFI firmware and unprivileged
`passt` user-mode networking filtered by host `nftables` `meta skuid`.

Reasons over a hypervisor daemon such as Incus:

- `qcow2` overlays work natively on `ext4` `/var` without a loopback btrfs pool.
- No persistent root daemon, IP forwarding, `dnsmasq` or changes to host `ufw`
  or `docker` `FORWARD` chains.
- Idle overhead is one Rust supervisor process.

## Privilege Separation

Two dedicated system users defined in `resources/sysusers.conf`:

1. `aegis-runner-ctl`: runs `aegis-runner.service` (`ProtectSystem=strict`,
   `ProtectHome=yes`, `PrivateDevices=yes`, `MemoryDenyWriteExecute=yes`,
   `RestrictNamespaces=yes`, `ReadWritePaths=/run/aegis-runner
   /var/lib/aegis-runner/slots`). Reads `/etc/aegis-runner/config.toml`,
   `/etc/aegis-runner/vm.env` and the GitHub credential provided through
   systemd `LoadCredentialEncrypted=`. Never shares a UID with QEMU or `passt`
   and has no `sudo` access.
2. `aegis-runner-vm` (supplementary group `kvm`): runs each per-slot VM unit
   `aegis-runner-vm@<slot>.service` with `TemporaryFileSystem=/run:ro`,
   `TemporaryFileSystem=/dev/shm:ro`,
   `TemporaryFileSystem=/var/lib/aegis-runner:ro`, per-slot
   `BindReadOnlyPaths=` (`base.qcow2` and `seed.iso`), `BindPaths=`
   (`overlay.qcow2`), `PrivateTmp=disconnected`, `PrivatePIDs=yes`,
   `PrivateIPC=yes`, `DevicePolicy=closed` and `DeviceAllow=/dev/kvm rw`. Has
   no access to GitHub App keys, host homes or sibling slots.

Directory ownership (`resources/tmpfiles.conf`):

| Path | Mode | Owner:Group | Role |
| --- | --- | --- | --- |
| `/run/aegis-runner` | `0755` | `aegis-runner-ctl:aegis-runner-ctl` | Supervisor lock and status snapshot |
| `/run/aegis-runner/slots` | `2750` | `aegis-runner-ctl:aegis-runner-vm` | Per-slot RAM-backed `seed.iso` files |
| `/var/lib/aegis-runner` | `0755` | `root:root` | Base directory, build and setup locks, setup draft |
| `/var/lib/aegis-runner/images` | `0755` | `root:root` | Verified read-only `base.qcow2` (`0644`), `recipe.sha256` with the checksums of its build scripts |
| `/var/lib/aegis-runner/slots` | `2750` | `aegis-runner-ctl:aegis-runner-vm` | Per-slot `overlay.qcow2` files |

The `2750` parents let per-slot directories created with `mkdir(..., 0o750)`
inherit group `aegis-runner-vm` and `S_ISGID` without calling `chmod` under
`RestrictSUIDSGID=yes`. The VM worker writes only its own bind-mounted
`overlay.qcow2` file (`0660`) and reads its own `seed.iso` (`0440`).

Polkit authorization (`resources/50-aegis-runner.rules`) allows
`aegis-runner-ctl` only:

- `org.freedesktop.login1.inhibit-block-sleep` for blocking idle suspend while
  a slot is active or a queued job waits for a VM.
- `org.freedesktop.systemd1.manage-units` for units matching
  `^aegis-runner-vm@[0-9]+\.service$` and verbs `start`, `stop`, `restart`,
  `kill` and `reset-failed`.

The owner rule (`resources/51-aegis-runner-owner.rules.in`) allows the
installing user `org.freedesktop.systemd1.manage-units` for
`aegis-runner.service` with the verbs `start`, `stop`, `restart` and `kill`,
while the subject is local and active. In every other case the default of
systemd applies: `auth_admin_keep` or `auth_admin`. A call without interactive
authorization, such as `systemctl --no-ask-password`, gets this default as a
refusal.

- Reach: polkit maps a process outside any login session, such as a user unit
  or a `systemd-run --user` call from SSH, to the display session of its user.
  Such a process passes while that session is active. A process inside an SSH
  login session is not local. The display session is not active while another
  session of the seat is, such as a login on a text console.
- `kill`: every signal. polkit gets the unit and the verb, not the signal.
- Name: `resources/render-owner-rule.sh` renders the rule for `SUDO_USER`, or
  for the user that runs it, and refuses a name outside `^[a-z_][a-z0-9_-]*$`.
  For `root` it prints nothing, and `2.root.sh` removes an installed rule. A
  refused name fails the condition. It also fails the step before the step
  writes a file, so the step installs nothing until the name is valid.

## Network Egress Isolation

Two independent layers block LAN, loopback, link-local, metadata and host
access:

1. `passt` user-mode flags passed by `aegis-runner-vm-launch` over a connected
   `socketpair(AF_UNIX, SOCK_STREAM)` file descriptor:
   `--foreground --fd <fd> --address 10.0.2.15/24 --gateway 10.0.2.2`
   `--ipv4-only --tcp-ports none --udp-ports none --map-host-loopback none`
   `--map-guest-addr none --no-map-gw --dns 1.1.1.1 --dns 9.9.9.9`
   `--search none`.
   The guest receives synthetic IPv4 addressing and public DNS without learning
   host LAN subnets or `/etc/resolv.conf`.
2. Host kernel `nftables` table `inet aegis_runner_egress`
   (`resources/firewall.nft`), managed by `aegis-runner-firewall.service`:
   - Declares `table inet aegis_runner_egress` then
     `delete table inet aegis_runner_egress` before defining rules so reloads
     (`ExecReload=/usr/bin/nft -f /etc/aegis-runner/firewall.nft`) swap the
     table atomically without calling `flush ruleset`, without stopping bound
     VMs and without touching `ufw` or `docker` tables.
   - Stops cleanly with `nft destroy table inet aegis_runner_egress`.
   - Matches `meta skuid "aegis-runner-vm"` on `hook output priority 0` and
     rejects with `icmpx admin-prohibited`:
     - All IPv6 traffic (`meta nfproto ipv6`).
     - Dynamic host addresses
       (`fib daddr type { local, broadcast, multicast, anycast }`).
     - Non-global IPv4 ranges (`0.0.0.0/8`, `10.0.0.0/8`, `100.64.0.0/10`,
       `127.0.0.0/8`, `169.254.0.0/16`, `172.16.0.0/12`, `192.0.0.0/24`,
       `192.0.2.0/24`, `192.168.0.0/16`, `198.18.0.0/15`, `198.51.100.0/24`,
       `203.0.113.0/24`, `224.0.0.0/3`).

`resources/check-firewall.sh` runs
`/usr/bin/nft -u list chain inet aegis_runner_egress output` and requires all
three `meta skuid` reject rules (IPv6, `fib daddr type` and `ip daddr`). VM
units bind to `aegis-runner-firewall.service` (`BindsTo=`, `After=`) and run
`ExecStartPre=+/usr/local/libexec/aegis-runner/check-firewall.sh` so stopping
or flushing the table terminates active VMs and blocks new launches.

## Resource Caps

- `aegis-runner-vm.slice`: aggregate caps across active CI VMs
  (`MemoryMax=22G`, `MemorySwapMax=0`, `CPUQuota=1600%`).
- `aegis.slice` drop-in `50-aegis-runner.conf`: `CPUWeight=40`. `aegis.slice`
  is a sibling of `user.slice`, `system.slice` and `machine.slice`, which have
  the default weight of 100. It contains only `aegis-runner.slice`, which
  contains `aegis-runner-vm.slice`. While the desktop keeps every CPU busy, the
  CI VMs together get at most 40 of 140 parts of the CPU time. While CPUs are
  free, the weight has no effect and `CPUQuota` is the cap. Reason for a number
  in place of `idle`: on a full host, `idle` leaves the VMs almost no CPU time,
  so their jobs fail at time limits.
- `aegis-runner-vm@.service`: per-VM caps (`MemoryMax=11G`, `MemorySwapMax=0`,
  `CPUQuota=800%`, `TasksMax=256`, `RuntimeMaxSec=22200`).
- `/etc/aegis-runner/vm.env`: single authoritative guest sizing file
  (`AEGIS_VM_VCPUS=8`, `AEGIS_VM_RAM_MIB=10240`, `AEGIS_VM_DISK_GIB=40`).
- `aegis-runner` validates `AEGIS_VM_RAM_MIB + 1024 <= unit MemoryMax` and
  `max_concurrent_vms * unit MemoryMax <= slice MemoryMax` via systemd
  `LoadUnit()` at startup and enforces `/proc/meminfo` `MemAvailable` and
  `statvfs` free-disk admission guards before launching each VM.
- `aegis-runner-image-refresh.service`: runs outside `aegis-runner-vm.slice`
  with `MemoryMax=4G`, `MemorySwapMax=0`, `CPUQuota=400%`, `IOWeight=50`,
  `Nice=19`, `IOSchedulingClass=idle` and `TimeoutStartSec=30min` so concurrent
  jobs never trigger slice OOM kills.

## Idle Admission

The CPU use outside the VMs limits how many VMs may run. The RAM and disk
admission checks of [Resource Caps](#resource-caps) apply to every start.

- CPU use outside the VMs: the `usage_usec` delta of `/sys/fs/cgroup/cpu.stat`
  minus the delta of the `aegis-runner-vm.slice` cgroup, divided by the elapsed
  time and the online CPUs (`/sys/devices/system/cpu/online`). A missing VM
  slice cgroup counts as `0`.
- Window: one sample every 5 s of awake time (`CLOCK_MONOTONIC`). Both a 1 s
  background thread and each observation sample when due, so slow supervisor
  steps do not cause gaps between samples. If the background thread panics while
  holding the sampler lock, the supervisor logs it once and reports `unreadable`
  until restart. The first interval already gives a state, approximately 5 s
  after the start of the supervisor. The window then grows to `idle_window_secs`
  (default `30`). A failed read, a counter that decreases, a gap of more than
  30 s between samples or a suspend of more than 1 s (`CLOCK_BOOTTIME` ahead of
  `CLOCK_MONOTONIC`) starts the window again. The first observation after such a
  suspend samples at once.
- Host state, from the average and the intervals of the window:

  | State | CPU use outside the VMs | VMs that may run |
  | --- | --- | --- |
  | `idle` | average below `idle_cpu_percent` (default `40`), no interval above `idle_cpu_peak_percent` (default `50`) | `max_concurrent_vms` |
  | `cpu_peak` | average below `idle_cpu_percent`, an interval above `idle_cpu_peak_percent` | 1 |
  | `first_vm_only` | average at or above `idle_cpu_percent`, below `first_vm_cpu_percent` | 1 |
  | `busy` | average at or above `first_vm_cpu_percent` | 0 |
  | `measuring` | no interval yet | 0 |
  | `unreadable` | failed read | 0 |

- First VM: one VM may start at any load, so the queue moves while other
  programs use every CPU. The CPU weight and the CPU quota of
  [Resource Caps](#resource-caps) limit what the VM takes from them.
  `first_vm_cpu_percent` in `config.toml` sets a limit. Without it, the state
  `busy` does not occur.
- Running VMs: a slot counts from its start until its VM has stopped. A rise of
  the load stops no VM.
- Deadline: a job whose `created_at` on GitHub is `queue_deadline_secs` (default
  `72000`, 20 h) or more in the past starts at any load, before GitHub cancels
  it after 24 h in the queue. The overdue jobs of all repositories start before
  the other jobs and count against the VMs that may run. A job without a valid
  `created_at` is never overdue.
- Waiting jobs: the queued jobs of a repository after its first `N` jobs,
  oldest first. `N` is the larger of two counts: its overdue jobs and the slots
  that the scheduler counts against its queue. A rate limit hides the queued
  jobs of a repository from scheduling, but they still count as waiting until
  the next refresh of the job list. While the host is `idle`, the count is `0`.
- Sleep: the supervisor blocks idle suspend while the host is not `idle` and a
  job counts as waiting, in `Active` mode only.
- Status: `status.json` and `aegis-runner status` show the host state, the CPU
  use outside the VMs, the number of waiting jobs and the age of the oldest
  waiting job. `status.json` also names the job of each running slot (job ID,
  run ID and the name as ASCII text) after the poller sees it, and the failed
  tries of the clean or the kill of each slot. `aegis-runner status` does not
  print them. `drain_only_signal` is `true` in a file of a supervisor that
  takes `SIGUSR2`. A file without the field reads `false`.

## Supervisor And Launcher Crate

`github-runner/` (Rust edition 2024, `unsafe_code = "forbid"`,
`clippy::pedantic`) builds three binaries:

- `aegis-runner` (`run`, `status`, `reconcile`, `setup`):
  - Private repositories only (`github/visibility.rs`): the startup preflight
    reads `GET /repos/{repo}`. Before each `generate-jitconfig` request,
    `GitHubRestClient` reads the visibility again. A public repository gets no
    runner. The supervisor removes it from the poller and logs it.
  - Single-writer non-blocking kernel `flock` on
    `/run/aegis-runner/supervisor.lock` (`runtime_state.rs`). Diagnostic
    `status.json` is written atomically and read without touching the lock.
    `status` checks systemd `ActiveState` and `MainPID` via D-Bus.
  - Explicit `SupervisorMode` (`Active`, `Draining`, `ShuttingDown`) and closed
    11-state `SlotState` machine (`slot/state.rs`, `slot/transition.rs`) with
    monotonic `Instant` deadlines, `ShutdownStuckUnit` terminal escape and
    local cleanup decoupled from background remote runner reaping (`reaper.rs`,
    `supervisor/`). `SIGUSR1` moves `Active` to `Draining` and `Draining` to
    `ShuttingDown`. `SIGUSR2` moves `Active` to `Draining` and never further
    (`supervisor/signals.rs`). `SIGUSR2` in the same step never turns a first
    `SIGUSR1` into a second: from `Active`, the pair drains. `status.json`
    shows the mode `starting` while the startup runs. The supervisor writes it
    at the start of the startup, after the host reconcile and after the
    preflight. `starting` is a value of the status file (`StatusMode`), not a
    mode of the supervisor.
  - Stable GitHub REST poller (`github/auth.rs`, `github/http.rs`,
    `github/rate_limit.rs`, `github/rest.rs`, `github/poller.rs`,
    `github/runner_lookup.rs`) with
    `If-None-Match` ETag caching, periodic `?status=queued` and
    `?status=in_progress` fallbacks, same-origin `Link: rel="next"` pagination,
    bounded 5 s connect / 10 s global HTTP timeouts, per-request `SIGTERM` abort
    checks and shared per-repo `Retry-After` backoff.
  - Poll times (`github/poll_schedule.rs`): the requests run one after the
    other, approximately 0.3 s each. With many repositories, a step that read
    all of them took up to 46 s. In that time the supervisor started no VM. A
    step therefore reads each of two groups for approximately 1 s, the longest
    due repository first, and then starts VMs. While a repository waits for its
    read, the next step starts without a pause.
    - First group: repositories in use (an active run now or in the last hour)
      and repositories with a due refresh, such as after an early or stopped VM
      exit. A due refresh comes before the others and holds new starts for that
      repository until the read completes.
    - Second group: all others. Its own time keeps long queues of the first
      group from stopping its reads.
    - Interval of the newest 30 runs: `poll_interval_secs`, a third of it for a
      repository in use. Job lists of active runs refresh at
      `poll_interval_secs`, or immediately on a run-list update or due refresh,
      so conditional `304` run checks do not multiply counted job-list requests.
    - Interval of the two fallbacks: `queued_fallback_secs` for a repository in
      use, four times as long for the others. There, only an older run that is
      not among the newest 30 needs them, such as after a rerun or an approval.
    - Limit: each active run of a repository in use costs one more request in
      each job refresh. In a simulation of 50 repositories, a VM started 5 s
      after the job on average, 18 s with an active run in each of 20 other
      repositories and 31 s with five in each of them.
    - The periodic scan for stale runners also ends after approximately 1 s of a
      step, visiting repositories longest due first. One-shot
      `aegis-runner reconcile` scans every repository without the 1 s limit.
  - Jobs of a long queue (`github/known_jobs.rs`): a read of the jobs of one run
    takes at least one request, so a poll reads the jobs of at most 30 runs in a
    repository.
    - 10 places go to the runs whose last read showed the oldest queued jobs for
      this runner, because the deadline applies to these jobs first. Without
      these places, a free slot could wait until a run with a queued job gets
      its turn. With more than 10 VM slots, a free slot can still wait. The
      other runs take turns, new ones first.
    - VM starts count only the queued jobs that the poll read, not the
      remembered ones, because a remembered job can be taken or cancelled by
      now.
    - The waiting jobs in `status.json` are those of every active run as last
      read. After a start with a long queue, their number is complete only after
      some polls.
    - When the read of a run fails, the poll keeps the counts of the poll before
      it. While further reads of this run fail, the polls count the other runs.
      The run then has no place among the 10.
    - The runs of the oldest jobs alternate with the runs in turn, each group
      least recently read first. A poll that passes the time of its group ends
      early, after two runs for each slot at the least. So it sees a queued job
      for each slot. The remaining runs move ahead in the next poll.
    - When a later page of a list fails, the runs of the pages before it join
      those of the last complete lists. When both lists fail at their first
      page, the known runs stay.
    - GitHub returns at most 1,000 runs for a status. The supervisor does not
      see more.
  - Round-robin scheduler (`scheduler.rs`) with bounded `lag_grace`
    anti-duplicate demand accounting and admission checks (`host_resources.rs`).
    A running VM without a known job covers one queued job of its repository
    until a poll that started `lag_grace` after the start of the job. The age of
    the poll decides, because the next one can come later than `lag_grace`.
  - Idle admission (`idle/`, `github/queued_demand.rs`), as
    [Idle Admission](#idle-admission) describes.
  - Systemd unit and `login1` sleep-inhibition control (`systemd_units.rs`) and
    setgid-preserving slot storage (`slot_files.rs`).
  - Resumable host setup (`setup/`), as [Setup State](#setup-state) describes.
- `aegis-runner-vm-launch` (`vm_launch.rs`):
  - Validates numeric slot `%i`, parses `VmSizing` from environment, copies
    `OVMF_VARS.4m.fd` into `PrivateTmp` `/tmp/ovmf_vars.fd` with mode `0600`
    and registers a `signal-hook` `SIGTERM`/`SIGINT` handler before spawning
    children (required when running as PID 1 under `PrivatePIDs=yes`).
  - Passes a safe `rustix::net::socketpair` directly to
    `passt --foreground --fd <fd>` and QEMU
    `-netdev stream,id=net0,server=off,addr.type=fd,addr.str=<fd>`, clears
    `FD_CLOEXEC` selectively per child, aborts on premature `passt` exit and
    reaps both children on exit or `SIGTERM`.
- `aegis-runner-tray` (`src/bin/aegis-runner-tray/`, `tray/`): the tray icon
  of the owner's Plasma session, as [Tray Icon](#tray-icon) describes. A user
  program: `2.root.sh` does not install it.

## Tray Icon

One loop thread owns the system bus connection. It reads the unit and the
status file, sends the unit calls and starts the children. ksni runs the
StatusNotifierItem on its own threads. Its menu handlers only send a command
to the channel of the loop.

- Unit read (`SystemdUnitControl::service_reading`):
  `Manager.ListUnitsByPatterns([], ["aegis-runner.service"])`. systemd
  answers it from the loaded units and loads none. A unit that is disabled
  and stopped is not loaded, so the call returns no row. A `LoadUnit` or a
  property read of such a unit each second would load it and the garbage
  collection of systemd would unload it again. The `Get` calls of `MainPID`,
  `NRestarts` and `ExecMainStartTimestampMonotonic` go only to a unit that is
  not `inactive` or `failed`, which systemd keeps loaded, on the object path
  of its row. Each call has a time limit of 2 s.
- Look (`tray/look.rs`): the first matching row of one table over the unit
  state, the trusted status file and two clocks. The age of the status file
  uses the wall clock (`updated_unix_secs`). The age of the main process uses
  the monotonic clock, which systemd uses for
  `ExecMainStartTimestampMonotonic`. A failure of the unit comes before every
  look of a running supervisor. A running job comes before a failure of the
  process or of a slot.
- Menu (`tray/view.rs`, `menu.rs`): one fixed structure with 64 job entries,
  the largest `max_concurrent_vms`. Only labels, `enabled` and `visible`
  change, so ksni keeps the item IDs. A click is checked against the current
  read (`tray/commands.rs`), because ksni runs the handler of a disabled item
  too.
- Children (`tray/children.rs`, `tray/launch.rs`): `systemd-run --user`
  starts the terminal and the browser as user units of their own, outside the
  `PrivateNetwork=yes` of the tray unit. `ExitType=cgroup` keeps the unit of a
  browser that `xdg-open` starts. The loop does not wait for a child and kills
  one after 10 s.
- Notices (`tray/notice.rs`): `Notify` without a wait for the answer, with
  the body escaped for servers with `body-markup`.

## Base Image Build And Ephemeral Boot

`resources/build-base-image.sh` builds
`/var/lib/aegis-runner/images/base.qcow2` using verified SHA-256 downloads for
the Ubuntu 26.04 cloud image, latest `actions/runner` Linux x64 tarball and
`rustup-init`, provisions via `resources/provision-guest.sh` under KVM +
`passt --runas aegis-runner-vm`, verifies `AEGIS_PROVISION_OK` on the serial
console and compacts with `qemu-img convert -O qcow2 -c` before atomic rename.
`recipe.sha256` beside the image records the checksums that the scripts of the
build had at its start, so that a later change of one of them outdates the
image. An image that is newer than this file, such as one of a builder that does
not write it, counts as outdated too.

The guest script replaces the uutils coreutils of Ubuntu 26.04 with the GNU
ones. The `timeout` of uutils sends the `SIGKILL` of `-k` only to the command,
not to its process group, so a child that ignores `SIGTERM` keeps running.

On each ephemeral job boot, `resources/aegis-runner-guest.sh` optionally grows
the root filesystem when `AEGIS_VM_DISK_GIB > 40`, mounts
`/dev/disk/by-label/AEGISJIT` read-only, reads `jitconfig`, unmounts it and
executes `./run.sh --jitconfig` as `runner` under a clean environment. Any exit
triggers `poweroff-force`.

## Setup State

`aegis-runner setup` stores no step counter. Each run probes the host and
derives the next step from these artifacts (`setup/state.rs`,
`setup/system_host.rs`):

| Artifact | Mode written | Valid when |
| --- | --- | --- |
| `/dev/kvm`, the supervisor binary, the two accounts, `aegis-runner-firewall.service` | - | present and active |
| `/etc/aegis-runner/config.toml` | `0640 root:aegis-runner-ctl` | regular file, parses, `credential_name = "github-auth"` |
| `/etc/credstore.encrypted` | `0700 root:root` | plain directory |
| `/etc/credstore.encrypted/aegis-runner-github` | `0400 root:root` | decrypts with `systemd-creds` to an RSA key (App) or a token (PAT) |
| `/var/lib/aegis-runner/setup-state.toml` | `0600 root:root` | `format_version = 1`, only `app_id` and `installation_id` |
| `/var/lib/aegis-runner/images/base.qcow2` | `0644 root:root` | non-empty regular file |
| `aegis-runner.service` | - | enabled, active, `status.json` from its `MainPID` with a mode other than `starting`, started after the last change of `config.toml` and the credential |

Rules:

- A missing prerequisite, an invalid `config.toml`, an invalid
  `setup-state.toml` without `config.toml` and an unusable PAT credential stop
  the setup with exit `1`. The setup never overwrites such a file.
- A valid `config.toml` takes precedence over `setup-state.toml`. An
  interactive run removes a leftover `setup-state.toml`. Such a file remains
  when the process dies between the write of `config.toml` and the removal of
  `setup-state.toml`.
- The credential name is fixed to `github-auth`, because
  `aegis-runner.service` loads `LoadCredentialEncrypted=github-auth:...`.
- An interactive run repairs a wrong mode or owner of `config.toml`, the
  credential and its directory through a file descriptor opened with
  `O_NOFOLLOW`. `--status` reports it as `[drift]` on a completed step.
  `--non-interactive` reports it only in the checklist that it prints for a
  pending or failed setup. An interactive run also removes the temporary files
  `.<name>.<pid>.tmp` that a killed run left next to the three files that the
  setup writes.
- Every write goes to a sibling temporary file that is created with
  `O_EXCL`, gets its owner and mode through the open descriptor and is synced
  before the rename. With an existing `config.toml`, `--reconfigure` and
  `--step` keep the new key and the new values in memory. They write the
  credential and `config.toml` only after a confirmation. A skip before that
  changes nothing on disk. A rejected lookup that sends the person back to
  an earlier question keeps the values entered so far.
- Before `config.toml` exists, a new App ID needs the key of that App when a
  key is stored. Without an App ID in `setup-state.toml`, Enter keeps a valid
  stored key.
- `aegis-runner.service` is `Type=simple`, so after `3.root.systemctl.sh`
  restarts it, its `status.json` can lag. The setup polls for up to 15 s before
  it treats the service as not ready. `Ctrl-C` during the poll pauses the
  setup.
- The service is outdated when the modification time of `config.toml` or of
  the credential is later than its `ExecMainStartTimestamp`, because it reads
  both only at start. A modification time later than the current time does not
  count. The setup asks before it restarts an outdated service. When the
  service runs but is disabled, the setup enables it without a restart.
- An interactive run and `--reset-draft` take the non-blocking `flock`
  `/var/lib/aegis-runner/.setup.lock`. `--status` and `--non-interactive` do
  not.
- The prompts read the file descriptor of stdin directly, with `poll(2)` in
  100 ms ticks, so `Ctrl-C` pauses the setup at any prompt. Each line of a
  pasted block answers one prompt. A line of 4096 bytes or more is dropped and
  the prompt is asked again.
- In the `installation-id` and `config` lookups, GitHub responses `401`,
  `403` and `404`, apart from rate limits, mean a wrong App ID, key or
  installation ID. The setup offers to enter that value again. Other failures,
  such as a network error, offer a manual entry or a retry. The `service`
  step checks each enrolled repository and offers a retry or a skip.

## Workflow Variable Pattern

Workflows switch between the workstation VM runner and GitHub-hosted
`ubuntu-latest` through a boolean repository variable `USE_SELF_HOSTED`:

```yaml
runs-on: ${{ vars.USE_SELF_HOSTED == 'true' && fromJSON('["self-hosted", "linux", "x64", "aegis-vm"]') || 'ubuntu-latest' }}
```
