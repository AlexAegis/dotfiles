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
- Idle overhead is one supervisor process (planned).

## Privilege Separation

Two dedicated system users defined in `resources/sysusers.conf`:

1. `aegis-runner-ctl`: runs the host supervisor service (planned). Reads
   `/etc/aegis-runner/config.toml`, `/etc/aegis-runner/vm.env` and the GitHub
   credential provided through systemd `LoadCredentialEncrypted=`. Never shares
   a UID with QEMU or `passt` and has no `sudo` access.
2. `aegis-runner-vm` (supplementary group `kvm`): runs each per-slot VM unit
   `aegis-runner-vm@<slot>.service` (planned). Has no access to GitHub App keys
   or host home directories.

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

1. `passt` user-mode flags:
   `--address 10.0.2.15/24 --gateway 10.0.2.2 --ipv4-only --tcp-ports none`
   `--udp-ports none --map-host-loopback none --map-guest-addr none`
   `--no-map-gw --dns 1.1.1.1 --dns 9.9.9.9 --search none`.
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
- `/etc/aegis-runner/vm.env`: single authoritative guest sizing file
  (`AEGIS_VM_VCPUS=8`, `AEGIS_VM_RAM_MIB=10240`, `AEGIS_VM_DISK_GIB=40`).
- `aegis-runner-image-refresh.service`: runs outside `aegis-runner-vm.slice`
  with `MemoryMax=4G`, `MemorySwapMax=0`, `CPUQuota=400%`, `IOWeight=50`,
  `Nice=19`, `IOSchedulingClass=idle` and `RuntimeMaxSec=30min` so concurrent
  jobs never trigger slice OOM kills.

## Base Image Build And Ephemeral Boot

`resources/build-base-image.sh` builds
`/var/lib/aegis-runner/images/base.qcow2`:

1. Creates `/var/lib/aegis-runner` if absent, acquires an exclusive
   non-blocking `flock` on `/var/lib/aegis-runner/.build.lock` (closed via
   `9>&-` in background children) and sweeps stale `.build-stage.*` folders and
   `.base.qcow2.tmp` files from prior interrupted runs.
2. Skips if `base.qcow2` exists and is younger than 25 days (unless `--force`).
3. Defers if any `aegis-runner-vm@*.service` unit is active (propagating
   `systemctl` failures instead of swallowing them).
4. Checks `MemAvailable >= 6 GiB` and free disk `>= 20 GiB` under
   `/var/lib/aegis-runner`, then stages files on disk under
   `/var/lib/aegis-runner/.build-stage.*` (avoiding tmpfs charges against
   `MemoryMax=4G`).
5. Validates checksum metadata before each payload download (with bounded
   `curl` timeouts) and verifies SHA-256 digests after fetching:
   - Official Ubuntu 26.04 server cloud image (`SHA256SUMS`).
   - Latest `actions/runner` Linux x64 release (`https://` URL and `digest`
     from GitHub API).
   - `rustup-init` for `x86_64-unknown-linux-gnu` (`rustup-init.sha256`).
6. Copies the cloud image to `staging.qcow2`, resizes it to `40G` and packs
   `meta-data`, `user-data`, `provision-guest.sh`, `aegis-runner-guest.sh`,
   `actions-runner.tar.gz` and `rustup-init` into a `cidata` ISO with `xorriso`.
7. Boots the staging VM (`-m 2048` inside the `MemoryMax=4G` refresh cgroup)
   once under KVM + `passt` (`--one-off`, `--runas aegis-runner-vm` when run as
   root so socket permissions and `firewall.nft` apply, bounded socket
   readiness wait, `timeout -k 15 1500` on QEMU and bounded `SIGTERM`/`SIGKILL`
   shutdown of `passt` and QEMU on exit or signal).
8. Inside the guest, `resources/provision-guest.sh`:
   - Creates user `runner` with passwordless `sudo` (validated by `visudo`).
   - Writes `/etc/apt/apt.conf.d/99aegis-dpkg-lock`
     (`DPkg::Lock::Timeout "120"`) before running
     `/opt/actions-runner/bin/installdependencies.sh` and `apt-get`.
   - Extracts `actions/runner` into `/opt/actions-runner` and runs
     `bin/installdependencies.sh`.
   - Installs common CI tools (`gh`, `git`, `git-lfs`, `jq`, `curl`, `unzip`,
     `xz-utils`, `zstd`, `cloud-guest-utils`, `bubblewrap`, `build-essential`,
     `pkg-config`, `mold`, `clang`, `libasound2-dev`, `libudev-dev`).
   - Installs `rustup` (`stable`, `minimal` profile) as `runner`.
   - Removes `/etc/netplan/50-cloud-init.yaml` and installs wildcard
     `/etc/systemd/network/10-aegis-eth.network` (`Name=en*`, `DHCP=ipv4`,
     `IPv6AcceptRA=no`, `LinkLocalAddressing=no`, `RequiredForOnline=routable`).
   - Installs `/usr/local/libexec/aegis-runner-guest.sh` and enables
     `aegis-runner-job.service` (`SuccessAction=poweroff-force`,
     `FailureAction=poweroff-force`).
   - Writes `/etc/cloud/cloud-init.disabled`, truncates `/etc/machine-id`,
     cleans apt/temp caches, emits `AEGIS_PROVISION_OK` to `/dev/ttyS0` and
     powers off.
9. Requires QEMU exit `0` and CRLF-normalized `AEGIS_PROVISION_OK` in the
   serial log before compacting with `qemu-img convert -O qcow2 -c` into
   `.base.qcow2.tmp` (`0644`) and atomically renaming to `base.qcow2`.

On each ephemeral job boot, `resources/aegis-runner-guest.sh`:

1. Expands the root partition and ext4 filesystem if the overlay exceeds 40 GiB
   (`growpart` exit `0` triggers `resize2fs`, exit `1` is non-fatal, any other
   exit aborts).
2. Mounts `/dev/disk/by-label/AEGISJIT` read-only, reads `jitconfig`, unmounts
   the volume and cleans up on error via an `EXIT` trap.
3. Executes `./run.sh --jitconfig` under `runuser -u runner -- env -i` with a
   clean environment (`HOME`, `USER`, `LOGNAME`, `LANG=C.UTF-8`,
   `SHELL=/bin/bash` and `PATH` including `/home/runner/.cargo/bin`). Any exit
   triggers `poweroff-force`.

## Components

- Host infrastructure (installed): Arch packages, host/guest scripts, `nftables`
  egress filter, `sysusers.d`, `tmpfiles.d`, polkit rule,
  `aegis-runner-vm.slice`, firewall and daily base-image refresh units, plus
  POSIX shell unit tests.
- Supervisor and VM launcher crate (planned): `github-runner/` Rust crate
  (`aegis-runner` and `aegis-runner-vm-launch`, edition 2024,
  `unsafe_code = "forbid"`), `1.user.sh`, `r2.user.sh`, `aegis-runner.service`,
  `aegis-runner-vm@.service` (`TemporaryFileSystem=/run:ro`,
  `TemporaryFileSystem=/dev/shm:ro`,
  `TemporaryFileSystem=/var/lib/aegis-runner:ro`, `PrivatePIDs=yes`,
  `PrivateIPC=yes`), REST ETag job poller, private GitHub App token exchange,
  explicit `SupervisorMode` / `SlotState` state machine and `socketpair` fd
  handoff to `passt --fd`.

## Workflow Variable Pattern

Workflows switch between the workstation VM runner and GitHub-hosted
`ubuntu-latest` through a boolean repository variable `USE_SELF_HOSTED`:

```yaml
runs-on: ${{ vars.USE_SELF_HOSTED == 'true' && fromJSON('["self-hosted", "linux", "x64", "aegis-vm"]') || 'ubuntu-latest' }}
```
