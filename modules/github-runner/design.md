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
| `/var/lib/aegis-runner` | `0755` | `root:root` | Base directory and build lock |
| `/var/lib/aegis-runner/images` | `0755` | `root:root` | Verified read-only `base.qcow2` (`0644`) |
| `/var/lib/aegis-runner/slots` | `2750` | `aegis-runner-ctl:aegis-runner-vm` | Per-slot `overlay.qcow2` files |

The `2750` parents let per-slot directories created with `mkdir(..., 0o750)`
inherit group `aegis-runner-vm` and `S_ISGID` without calling `chmod` under
`RestrictSUIDSGID=yes`. The VM worker writes only its own bind-mounted
`overlay.qcow2` file (`0660`) and reads its own `seed.iso` (`0440`).

Polkit authorization (`resources/50-aegis-runner.rules`) allows
`aegis-runner-ctl` only:

- `org.freedesktop.login1.inhibit-block-sleep` for blocking idle suspend while
  a slot is active.
- `org.freedesktop.systemd1.manage-units` for units matching
  `^aegis-runner-vm@[0-9]+\.service$` and verbs `start`, `stop`, `restart`,
  `kill` and `reset-failed`.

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
  (`MemoryMax=22G`, `MemorySwapMax=0`, `CPUQuota=1600%`, `IOWeight=50`).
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
  `Nice=19`, `IOSchedulingClass=idle` and `RuntimeMaxSec=30min` so concurrent
  jobs never trigger slice OOM kills.

## Supervisor And Launcher Crate

`github-runner/` (Rust edition 2024, `unsafe_code = "forbid"`,
`clippy::pedantic`) builds two binaries:

- `aegis-runner` (`run`, `status`, `reconcile`):
  - Single-writer non-blocking kernel `flock` on
    `/run/aegis-runner/supervisor.lock` (`runtime_state.rs`). Diagnostic
    `status.json` is written atomically and read without touching the lock.
    `status` checks systemd `ActiveState` and `MainPID` via D-Bus.
  - Explicit `SupervisorMode` (`Active`, `Draining`, `ShuttingDown`) and closed
    11-state `SlotState` machine (`slot/state.rs`, `slot/transition.rs`) with
    monotonic `Instant` deadlines, `ShutdownStuckUnit` terminal escape and
    local cleanup decoupled from background remote runner reaping (`reaper.rs`,
    `supervisor/`).
  - Stable GitHub REST poller (`github/auth.rs`, `github/http.rs`,
    `github/rate_limit.rs`, `github/rest.rs`, `github/poller.rs`) with
    `If-None-Match` ETag caching, periodic `?status=queued` and
    `?status=in_progress` fallbacks, same-origin `Link: rel="next"` pagination,
    bounded 5 s connect / 10 s global HTTP timeouts, per-request `SIGTERM` abort
    checks and shared per-repo `Retry-After` backoff.
  - Round-robin scheduler (`scheduler.rs`) with bounded `lag_grace`
    anti-duplicate demand accounting and admission checks (`host_resources.rs`).
  - Systemd unit and `login1` sleep-inhibition control (`systemd_units.rs`) and
    setgid-preserving slot storage (`slot_files.rs`).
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

## Base Image Build And Ephemeral Boot

`resources/build-base-image.sh` builds
`/var/lib/aegis-runner/images/base.qcow2` using verified SHA-256 downloads for
the Ubuntu 26.04 cloud image, latest `actions/runner` Linux x64 tarball and
`rustup-init`, provisions via `resources/provision-guest.sh` under KVM +
`passt --runas aegis-runner-vm`, verifies `AEGIS_PROVISION_OK` on the serial
console and compacts with `qemu-img convert -O qcow2 -c` before atomic rename.

On each ephemeral job boot, `resources/aegis-runner-guest.sh` optionally grows
the root filesystem when `AEGIS_VM_DISK_GIB > 40`, mounts
`/dev/disk/by-label/AEGISJIT` read-only, reads `jitconfig`, unmounts it and
executes `./run.sh --jitconfig` as `runner` under a clean environment. Any exit
triggers `poweroff-force`.

## Workflow Variable Pattern

Workflows switch between the workstation VM runner and GitHub-hosted
`ubuntu-latest` through a boolean repository variable `USE_SELF_HOSTED`:

```yaml
runs-on: ${{ vars.USE_SELF_HOSTED == 'true' && fromJSON('["self-hosted", "linux", "x64", "aegis-vm"]') || 'ubuntu-latest' }}
```
