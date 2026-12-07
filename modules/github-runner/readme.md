# GitHub Runner

Arch Linux host infrastructure and Rust supervisor for running GitHub Actions
Linux x86_64 jobs inside disposable Ubuntu 26.04 KVM virtual machines.

```text
GitHub Actions <-(HTTPS)- aegis-runner-ctl (aegis-runner supervisor)
                               | polkit: start/stop/kill/reset-failed
                               v
                     aegis-runner-vm@<slot>.service
                     (aegis-runner-vm-launch + QEMU/KVM + passt + nftables)
                               |
                               v
                     Ubuntu 26.04 guest (ephemeral qcow2 overlay)
                     mounts AEGISJIT -> ./run.sh --jitconfig -> poweroff
```

Never attach self-hosted runners to public repositories or untrusted fork pull
requests. Jobs run with `sudo` inside each ephemeral guest VM, isolated from
the host by KVM, systemd namespaces, `passt` and host `nftables`.

See [design.md](design.md) for the architecture, privilege boundaries, egress
rules, state machine and crate layout.

## Requirements

- Linux `x86_64` host with `systemd` and `/dev/kvm`.
- Arch packages installed by `0.root.pacman.sh`: `qemu-base`, `qemu-img`,
  `edk2-ovmf`, `passt`, `libisoburn`, `nftables` and `jq`.
- Module dependencies: `xdg`, `rust` and `curl`.

## Install

```sh
pont -ex github-runner
```

`1.user.sh` builds `aegis-runner` and `aegis-runner-vm-launch` with
`cargo install --locked --force` into `$XDG_DATA_HOME/github-runner`.

`2.root.sh` installs:

- Supervisor and launcher binaries plus host and guest scripts under
  `/usr/local/libexec/aegis-runner/` (with `/usr/local/bin/aegis-runner`
  linked to `/usr/local/libexec/aegis-runner/aegis-runner`):
  - `aegis-runner`: REST ETag supervisor, status inspector and reconciler.
  - `aegis-runner-vm-launch`: per-slot `passt` and QEMU launcher.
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
  - `aegis-runner.service`, `aegis-runner-vm@.service`,
    `aegis-runner-firewall.service`, `aegis-runner-vm.slice`,
    `aegis-runner-image-refresh.service` and `aegis-runner-image-refresh.timer`.

`2.root.sh.condition` skips `2.root.sh` when every installed binary, script,
unit, account, group and directory matches under `sudo pont`. Under non-sudo
`pont`, `/etc/polkit-1/rules.d` is `0750 root:polkitd`, so the condition fails
closed and runs `2.root.sh` idempotently.

`3.root.systemctl.sh` enables and reloads or starts
`aegis-runner-firewall.service`, enables and starts
`aegis-runner-image-refresh.timer` and restarts `aegis-runner.service` if it is
already enabled.

## Configuration And Credential Setup

1. Copy `/etc/aegis-runner/config.toml.example` to
   `/etc/aegis-runner/config.toml`, restrict permissions to
   `0640 root:aegis-runner-ctl` and fill in `hostname_tag`, `[auth]` and each
   enrolled private `[[repos]]` entry.
2. Encrypt the GitHub App private key PEM (or PAT) with `systemd-creds` so
   `aegis-runner.service` loads it via `LoadCredentialEncrypted=`:

   ```sh
   sudo install -d -m 0700 /etc/credstore.encrypted
   sudo systemd-creds encrypt --name=github-auth /path/to/github-app.pem \
     /etc/credstore.encrypted/aegis-runner-github
   sudo chmod 0400 /etc/credstore.encrypted/aegis-runner-github
   ```

3. Build the base image if absent, then enable and start the supervisor:

   ```sh
   sudo systemctl enable --now aegis-runner.service
   aegis-runner status
   ```

Send `SIGUSR1`
(`sudo systemctl kill --kill-whom=main -s SIGUSR1 aegis-runner.service`) to
drain active slots without accepting new jobs. A second `SIGUSR1` or
`systemctl stop` stops active slots immediately within `TimeoutStopSec=45`.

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
or higher so overlays never truncate the 40 GiB base filesystem. At startup,
`aegis-runner` validates `AEGIS_VM_RAM_MIB + 1024` against
`aegis-runner-vm@0.service` `MemoryMax` and
`max_concurrent_vms * unit MemoryMax` against `aegis-runner-vm.slice`.

## Verification

Run Rust crate tests and lints locally:

```sh
cargo test --locked --manifest-path modules/github-runner/github-runner/Cargo.toml
cargo clippy --manifest-path modules/github-runner/github-runner/Cargo.toml --all-targets -- -D warnings
```

Run host checks after installation:

```sh
sudo /usr/local/libexec/aegis-runner/check-firewall.sh
sudo systemctl reload aegis-runner-firewall.service
sudo nft -u list table inet aegis_runner_egress
aegis-runner status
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
binaries, scripts, unit files, polkit rules and example templates while
preserving `/etc/aegis-runner/config.toml`, `/etc/aegis-runner/vm.env` and
`/var/lib/aegis-runner/images/`. `r2.user.sh` removes
`$XDG_DATA_HOME/github-runner` and `$XDG_CACHE_HOME/github-runner`.
