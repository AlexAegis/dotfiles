# GitHub Runner

Arch Linux host infrastructure for running GitHub Actions Linux x86_64 jobs
inside disposable Ubuntu 26.04 KVM virtual machines.

```text
GitHub Actions <-(HTTPS)- aegis-runner-ctl (supervisor, planned)
                               | polkit: start/stop/kill/reset-failed
                               v
                     aegis-runner-vm@<slot>.service
                     (QEMU/KVM + passt + nftables skuid block)
                               |
                               v
                     Ubuntu 26.04 guest (ephemeral qcow2 overlay)
                     mounts AEGISJIT -> ./run.sh --jitconfig -> poweroff
```

Never attach self-hosted runners to public repositories or untrusted fork pull
requests. Jobs run with `sudo` inside each ephemeral guest VM, isolated from
the host by KVM, systemd namespaces, `passt` and host `nftables`.

See [design.md](design.md) for the architecture, privilege boundaries, egress
rules and planned supervisor crate design.

## Requirements

- Linux `x86_64` host with `systemd` and `/dev/kvm`.
- Arch packages installed by `0.root.pacman.sh`: `qemu-base`, `qemu-img`,
  `edk2-ovmf`, `passt`, `libisoburn`, `nftables` and `jq`.
- Module dependencies: `xdg`, `rust` and `curl`.

## Install

```sh
pont -ex github-runner
```

`2.root.sh` installs:

- Host and guest scripts under `/usr/local/libexec/aegis-runner/`:
  - `build-base-image.sh`: builds and refreshes the Ubuntu 26.04 base image.
  - `provision-guest.sh`: cloud-init guest provisioning script packed into the
    temporary `cidata` ISO.
  - `aegis-runner-guest.sh`: ephemeral job entrypoint installed inside the
    guest image.
  - `check-firewall.sh`: fail-closed `nftables` check invoked before VM launch.
- Configuration templates and defaults under `/etc/aegis-runner/`:
  - `firewall.nft`: `inet aegis_runner_egress` output filter.
  - `vm.env.example` and `/etc/aegis-runner/vm.env` (seeded only when absent so
    later runs preserve local sizing edits).
  - `config.toml.example`: reference supervisor configuration.
- System accounts, directories, polkit rule and systemd units:
  - `/etc/sysusers.d/aegis-runner.conf` (`aegis-runner-ctl` and
    `aegis-runner-vm` in group `kvm`).
  - `/etc/tmpfiles.d/aegis-runner.conf` (`/run/aegis-runner`,
    `/var/lib/aegis-runner/images` and `2750` `slots` directories).
  - `/etc/polkit-1/rules.d/50-aegis-runner.rules`.
  - `aegis-runner-firewall.service`, `aegis-runner-vm.slice`,
    `aegis-runner-image-refresh.service` and `aegis-runner-image-refresh.timer`.

`2.root.sh.condition` skips `2.root.sh` when every installed file, account,
group and directory matches under `sudo pont`. Under non-sudo `pont`,
`/etc/polkit-1/rules.d` is `0750 root:polkitd`, so the condition fails closed
and runs `2.root.sh` idempotently.

`3.root.systemctl.sh` enables and reloads or starts
`aegis-runner-firewall.service` and enables and starts
`aegis-runner-image-refresh.timer`.

## Base Image Build And Refresh

Build the initial `/var/lib/aegis-runner/images/base.qcow2` image as root:

```sh
sudo /usr/local/libexec/aegis-runner/build-base-image.sh
```

Pass `--force` to rebuild an image younger than 25 days.

- Acquires an exclusive non-blocking `flock` on
  `/var/lib/aegis-runner/.build.lock` and sweeps any orphaned `.build-stage.*`
  directories and `.base.qcow2.tmp` files from prior interrupted runs.
- Skips with exit `0` when `base.qcow2` is under 25 days old (without
  `--force`).
- Defers with exit `0` when any `aegis-runner-vm@*.service` slot is active.
- Requires at least `6 GiB` `MemAvailable` and `20 GiB` free space under
  `/var/lib/aegis-runner`.
- Verifies SHA-256 checksums for the Ubuntu 26.04 cloud image, the latest
  `actions/runner` Linux x64 release and `rustup-init` before booting the
  staging VM.
- Stages temporary files under `/var/lib/aegis-runner/.build-stage.*` on disk
  (not `/tmp` tmpfs) and runs `passt --runas aegis-runner-vm` so staging-VM
  egress stays under `firewall.nft`.
- Replaces `base.qcow2` atomically only after QEMU exits `0` and the guest
  serial console emits `AEGIS_PROVISION_OK`.

`aegis-runner-image-refresh.timer` checks daily with `RandomizedDelaySec=1h` so
deferred ticks retry on the next idle day well inside GitHub's 63-day runner
version cutoff. The refresh service runs outside `aegis-runner-vm.slice` with
its own `MemoryMax=4G`, `MemorySwapMax=0`, `CPUQuota=400%` and `Nice=19` caps.

## Sizing

Edit `/etc/aegis-runner/vm.env` to adjust guest limits (defaults: `8` vCPUs,
`10240` MiB RAM and `40` GiB virtual disk). Keep `AEGIS_VM_DISK_GIB` at `40`
or higher so overlays never truncate the 40 GiB base filesystem.

## Verification

Run host checks after installation:

```sh
sudo /usr/local/libexec/aegis-runner/check-firewall.sh
sudo systemctl reload aegis-runner-firewall.service
sudo nft -u list table inet aegis_runner_egress
```

Verify fail-closed firewall detection:

```sh
sudo nft flush table inet aegis_runner_egress
sudo /usr/local/libexec/aegis-runner/check-firewall.sh # expect exit 1
sudo systemctl reload aegis-runner-firewall.service
sudo /usr/local/libexec/aegis-runner/check-firewall.sh # expect exit 0
```

Verify idempotent stop when the table is removed externally:

```sh
sudo nft delete table inet aegis_runner_egress
sudo systemctl stop aegis-runner-firewall.service # expect exit 0
sudo systemctl start aegis-runner-firewall.service
```

Verify polkit authorization as `aegis-runner-ctl`:

```sh
sudo -u aegis-runner-ctl systemd-inhibit --what=sleep --mode=block --who=test --why=test true
sudo -u aegis-runner-ctl systemctl --no-ask-password stop aegis-runner-firewall.service # expect refusal
```

## Removal

```sh
pont -rr github-runner
```

`r0.root.systemctl.sh` stops supervisor, VM slots and image refresh units
before stopping `aegis-runner-firewall.service`. `r1.root.sh` removes installed
scripts, unit files, polkit rules and example templates while preserving
`/etc/aegis-runner/config.toml`, `/etc/aegis-runner/vm.env` and
`/var/lib/aegis-runner/images/`.
