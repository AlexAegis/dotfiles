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

The supervisor reads the visibility of each enrolled repository at startup and
again before each runner registration. It registers no runner for a public
repository: it logs the repository and stops serving it until the next restart.

See [design.md](design.md) for the architecture, privilege boundaries, egress
rules, state machine and crate layout.

## Requirements

- Linux `x86_64` host with `systemd` and `/dev/kvm`.
- Arch packages installed by `0.root.pacman.sh`: `qemu-base`, `qemu-img`,
  `edk2-ovmf`, `passt`, `libisoburn`, `nftables` and `jq`.
- Module dependencies: `xdg`, `rust`, `curl` and, on a host with
  `plasmashell`, `ghostty`.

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
  - `config.toml`, only when it exists: `idle_window_secs = 300` becomes `30`
    once, when the installed example still has this former default.
  - `setup-defaults.toml`: defaults of `aegis-runner setup`.
- System accounts, directories, polkit rules and systemd units:
  - `/etc/sysusers.d/aegis-runner.conf` (`aegis-runner-ctl` and
    `aegis-runner-vm` in group `kvm`).
  - `/etc/tmpfiles.d/aegis-runner.conf` (`/run/aegis-runner`,
    `/var/lib/aegis-runner/images` and `2750` `slots` directories).
  - `/etc/polkit-1/rules.d/50-aegis-runner.rules`, and a copy in
    `/usr/local/share/aegis-runner` for the condition below.
  - `/etc/polkit-1/rules.d/51-aegis-runner-owner.rules`, and a copy in
    `/usr/local/share/aegis-runner`: the rule of
    [Supervisor Control](#supervisor-control) for the installing user, which
    `resources/render-owner-rule.sh` renders. When the installing user is
    `root`, the step removes both.
  - `aegis-runner.service`, `aegis-runner-vm@.service`,
    `aegis-runner-firewall.service`, `aegis-runner-vm.slice`,
    `aegis-runner-image-refresh.service` and `aegis-runner-image-refresh.timer`.
  - `/etc/systemd/system/aegis.slice.d/50-aegis-runner.conf`: `CPUWeight=40`
    on `aegis.slice`, the top-level slice that contains `aegis-runner.slice`,
    which contains `aegis-runner-vm.slice`.

`2.root.sh.condition` skips `2.root.sh` when every installed binary, script,
unit, account, group and directory matches. Without sudo, the condition
cannot search `/etc/polkit-1/rules.d` (`0750 root:polkitd`). It compares
`resources/50-aegis-runner.rules` and the rendered owner rule with their copies
in `/usr/local/share/aegis-runner` instead, which `2.root.sh` installs after
each rule. Under `sudo pont`, or when the folder is missing, it also compares
the installed rules. Without sudo, an edit or a removal of an installed rule
shows only at the next `sudo pont`.

`3.root.systemctl.sh` enables and reloads or starts
`aegis-runner-firewall.service`, enables and starts
`aegis-runner-image-refresh.timer` and clears failed state before restarting
`aegis-runner.service` when it is enabled or active. When a base image exists,
it starts `aegis-runner-image-refresh.service` in the background, so that a
change of a build script reaches the image. pont does not wait for the build:
`journalctl -u aegis-runner-image-refresh.service` shows its result. When a VM
is active at that moment, the daily timer tries again.

`4.root.sh` runs `aegis-runner setup`, as [Setup](#setup) describes. On a
configured host it prints `aegis-runner setup: complete` without prompts.

## Setup

Run the setup at any time:

```sh
sudo aegis-runner setup
```

The setup derives its state from the host on each run, asks only for what is
missing and stops at any prompt on `skip`, `Ctrl-C` or `Ctrl-D`. Nothing that
it saved is lost, so the next run continues at the same step.

Under `pont -ex github-runner`, answer `skip` to stop. pont then records the
module as installed. While the files of the module stay unchanged, a later
`pont -ex github-runner` does not run the setup again: continue with
`sudo aegis-runner setup`. `Ctrl-C` also reaches pont, which can stop without
recording the module.

Steps:

1. `app-id`: the ID of the GitHub App that registers the runners. The default
   comes from `/etc/aegis-runner/setup-defaults.toml`.
2. `credential`: the path of the private key `.pem` of the App.
   `systemd-creds` encrypts it into
   `/etc/credstore.encrypted/aegis-runner-github` (`0400 root:root`). After
   that, the setup offers to delete the plaintext key. It does not delete a
   key through a symlink.
3. `installation-id`: found with `GET /app/installations`. Only an
   installation that is not suspended and that grants the permissions below
   counts.
4. `config`: the private repositories of the installation
   (`GET /installation/repositories`) and the `hostname_tag` of this host.
   The setup writes `/etc/aegis-runner/config.toml`
   (`0640 root:aegis-runner-ctl`).
5. `image`: builds `base.qcow2` after a confirmation, as
   [Base Image Build And Refresh](#base-image-build-and-refresh) describes.
6. `service`: checks that each enrolled repository is private, runs the
   supervisor preflight, enables and starts `aegis-runner.service`, then waits
   up to 15 s for its status snapshot. When `config.toml` or the credential
   changed after the running service started, the setup asks before it
   restarts the service, also in a later run after a declined restart.

Until `config.toml` exists, the App and installation IDs are kept in
`/var/lib/aegis-runner/setup-state.toml` (`0600 root:root`). The file never
contains a key or a token.

Flags:

- `--status`: prints each step as `[done]`, `[next]`, `[pending]`,
  `[starting]`, `[restart]`, `[drift]` or `[corrupt]`. Changes nothing.
- `--non-interactive`: never prompts, alone or with `--status`. `4.root.sh`
  passes it when stdin is not a terminal or `AEGIS_RUNNER_SKIP_SETUP=1` is set.
- `--reconfigure`: asks for every App value again, with the current values as
  defaults. It writes the key and `config.toml` after one confirmation and
  keeps the tuning values of `config.toml`. It needs an existing
  `config.toml`.
- `--step <name>`: runs one step, such as `--step image` to rebuild the base
  image or `--step service` to restart the supervisor.
- `--reset-draft`: deletes `setup-state.toml`.

`--reconfigure` and `--step` need a terminal.

Exit status:

- `0`: complete or paused. A paused setup prints
  `Resume any time with: sudo aegis-runner setup`.
- `1`: error, such as a missing prerequisite or an invalid `config.toml` or
  `setup-state.toml`.
- `2`: usage error.

### GitHub App

Register the App once at <https://github.com/settings/apps/new>:

- GitHub App name: `aegis-ci-runner`, as `app_slug` in
  `resources/setup-defaults.toml`.
- Homepage URL: any URL, such as the URL of this repository.
- Webhook: clear **Active**.
- Repository permissions: **Administration: Read and write** (runner
  registration) and **Actions: Read-only** (workflow runs and jobs).
- Where can this GitHub App be installed: **Only on this account**.

Then:

1. On the settings page of the App, under **About**, read the App ID. Under
   **Private keys**, generate a key. Each host can get its own key. Give its
   path to the `credential` step.
2. Install the App with **Only select repositories** and select the private
   repositories that this host serves. Add more repositories later on the
   installation page. Then run `sudo aegis-runner setup --step config`.
3. In each enrolled repository, set the Actions variable `USE_SELF_HOSTED` to
   `true` under **Settings**, **Secrets and variables**, **Actions**,
   **Variables**. See [design.md](design.md#workflow-variable-pattern).

`resources/setup-defaults.toml` contains the App ID and the installation ID of
the `aegis-ci-runner` App. It does not contain repository names, because the
enrolled repositories are private. The setup lists them from the API.

### Manual PAT Setup

The setup configures only GitHub App authentication. For a fine-grained
personal access token with the same two permissions and access to the enrolled
private repositories, write the configuration by hand:

1. Copy `/etc/aegis-runner/config.toml.example` to
   `/etc/aegis-runner/config.toml`, set `[auth]` to `kind = "pat"` and
   `credential_name = "github-auth"` and fill in `hostname_tag` and each
   private `[[repos]]` entry. Set its mode to `0640 root:aegis-runner-ctl`.
2. Encrypt the token:

   ```sh
   sudo install -d -m 0700 /etc/credstore.encrypted
   sudo systemd-creds encrypt --name=github-auth /path/to/token \
     /etc/credstore.encrypted/aegis-runner-github
   sudo chmod 0400 /etc/credstore.encrypted/aegis-runner-github
   ```

3. Run `sudo aegis-runner setup`. On a PAT host it counts the App steps as
   done and runs `image` and `service`. `--reconfigure` and `--step` for an
   App step refuse.

Before the token expires, encrypt its replacement with step 2 and run
`sudo aegis-runner setup --step service`.

## Supervisor Control

Send `SIGUSR1`
(`sudo systemctl kill --kill-whom=main -s SIGUSR1 aegis-runner.service`) to
drain active slots without accepting new jobs. Send `SIGUSR2`
(`sudo systemctl kill --kill-whom=main -s SIGUSR2 aegis-runner.service`) to
drain without a stop of the running jobs, also when it comes again. After
either drain, the supervisor exits when the last job ends.

A `SIGUSR1` during a drain, also one after a `SIGUSR2`, or `systemctl stop`
stops active slots immediately within `TimeoutStopSec=45`. The supervisor
can take two signals in one read, so send this `SIGUSR1` after
`aegis-runner status` shows `mode=draining`.

A supervisor that predates `SIGUSR2` support terminates on `SIGUSR2`, the
default action of the signal. Its restart (`Restart=on-failure`) then stops
the running jobs. Before you send `SIGUSR2`, check that
`/run/aegis-runner/status.json` contains `"drain_only_signal": true`.

The installing user starts, stops, restarts and signals `aegis-runner.service`
without a password while its local session is active, such as with
`systemctl restart aegis-runner.service`.
[Privilege Separation](design.md#privilege-separation) describes the reach of
this rule.

## Tray Icon

`aegis-runner-tray` shows the supervisor in the system tray of KDE Plasma. The
module installs its user unit `aegis-runner-tray.service` and the `ghostty`
module only on a host with `plasmashell`. `1.user.sh` builds the binary on
every host. After Plasma comes to a host, run `pont -fx github-runner` again.

The icon is the GitHub mark (Octicons, MIT,
`github-runner/src/tray/icons/LICENSE-octicons`):

| Look | Icon | When |
| --- | --- | --- |
| Stopped | grey, faded | unit not loaded, or `inactive` |
| Idle | grey | supervisor active, no slot busy |
| Holding | grey, clock badge | no slot busy, jobs wait for a VM |
| Busy | light blue | the unit or the supervisor starts; a slot starts, waits for its job, cleans or stops |
| Working | blue, turning arc | a job runs |
| Draining | blue, turning arc, pause badge | supervisor drains or stops |
| Failed | red, exclamation badge | unit failed, automatic restart, slot quarantined or with failed tries |
| Unknown | faded, question badge | no answer from systemd, unknown state, status file missing or older than 300 s |

A running job keeps the arc beside a failure of the process or of a slot. The
menu header and the tooltip then name the failure. A missing or masked unit
file of a stopped unit normally shows `Stopped`: nothing keeps an `inactive`,
disabled unit loaded. Such a unit shows `Unknown` with its load state only
while a job, a failed state or another unit keeps it loaded. `Start` is then
disabled.

Menu:

- header: the state, such as `running, 2 jobs`, with the automatic restarts
  of the supervisor, such as `running (3 restarts), 2 jobs`
- `Active jobs`: one entry for each slot with a job or waiting for one. An
  entry opens the job page, or the Actions page of the repository before the
  poller knows the job.
- `Start`, `Restart now`, `Stop after the running jobs`, `Stop now`:
  `Restart now` and `Stop now` name the running jobs that they cancel.
- `Show the log`: opens `ghostty` with
  `journalctl --follow --since=-1h` of the units of the runner.

The log shows the lines of the system units only to a member of `wheel`, `adm`
or `systemd-journal`. For other users, `journalctl` prints a hint that names
these groups.

The controls are D-Bus calls to systemd without a password dialog, under the
owner rule of [Supervisor Control](#supervisor-control). Outside the active
session, systemd refuses them and a notification shows the refusal.
`Stop after the running jobs` sends `SIGUSR2` and is safe to click again. It
is disabled for a supervisor that predates `SIGUSR2` support. A notification
shows each refused or failed click and each sent drain.

Limits:

- L1: a slow or stalled systemd shows `Unknown`. Each read without an answer
  takes 2 s. The next answered read restores the look.
- L2: one thread reads, sends the calls and turns the arc. A click waits for
  the read that runs and for the calls of earlier clicks, each up to 2 s.
- L3: a read is up to four calls. A change of the unit between them, such as
  a restart, can show a wrong look for one read.
- L4: the age of the status file uses the wall clock. A resume after a
  suspend of more than 300 s shows `Unknown` until the next status write,
  normally within 1 s.
- L5: two clicks are two calls. Two `Restart now` clicks can restart the
  supervisor twice. Two `Show the log` clicks open two terminals.
- L6: the connects at the start have no time limit. While the session bus
  does not answer, no icon shows. While the notification or system bus
  connect waits, the icon shows `Unknown` with `connecting`.
- L7: a job shows in the menu after the poller sees it, up to
  `poll_interval_secs` after its start. With many active repositories or more
  than 30 active runs in its repository, this can take longer. Until then its
  entry opens the Actions page.
- L8: the supervisor writes the status file at the end of each step. A step
  of more than 300 s shows `Unknown`. A sent drain shows as `Draining` at the
  end of the current step.
- L9: a job entry opens the page of the job that its slot has at the click.
  When the slot took another job since the menu showed the entry, the click
  opens the page of that job.
- L10: the loop waits for each icon update until the tray service of ksni
  has sent it. That service handles one event at a time. While a new
  StatusNotifierWatcher, such as after a restart of Plasma, does not answer
  the registration of the icon, or while the session bus does not take a
  message, the loop waits too: no read, no animation and no click.

## Base Image Build And Refresh

The `image` step of the setup builds the first
`/var/lib/aegis-runner/images/base.qcow2`. To build it by hand, as root:

```sh
sudo /usr/local/libexec/aegis-runner/build-base-image.sh
```

Pass `--force` to rebuild an image that is not outdated. The build takes
approximately 4 to 5 minutes. It prints stages `[1/7]` to `[7/7]` with the
time, the milestones of the guest provisioning and a line every 30 s while the
guest is quiet. On a terminal, `curl` and `qemu-img` also show their progress.

- Acquires an exclusive non-blocking `flock` on
  `/var/lib/aegis-runner/.build.lock` and sweeps any orphaned `.build-stage.*`
  directories and `.base.qcow2.tmp` files from prior interrupted runs.
- Skips with exit `0` when `base.qcow2` is under 25 days old and
  `build-base-image.sh`, `provision-guest.sh` and `aegis-runner-guest.sh` did
  not change since the start of its build (without `--force`). `recipe.sha256`
  beside the image has their checksums.
- Defers with exit `0` when any `aegis-runner-vm@*.service` slot is active.
- Requires at least `6 GiB` `MemAvailable` and `20 GiB` free space under
  `/var/lib/aegis-runner`.
- Verifies SHA-256 checksums for the Ubuntu 26.04 cloud image, the latest
  `actions/runner` Linux x64 release and `rustup-init` before booting the
  staging VM.
- Stages temporary files under `/var/lib/aegis-runner/.build-stage.*` on disk
  (not `/tmp` tmpfs) and runs `passt --runas aegis-runner-vm` so staging-VM
  egress stays under `firewall.nft`.
- Installs Git from `ppa:git-core/ppa` in the guest and fails the build if its
  version is below 2.56.
- Installs GNU Stow in the guest and fails the build if `stow --version` does
  not report GNU Stow.
- Replaces Ubuntu's uutils coreutils with GNU coreutils and fails the build if
  `timeout --version` does not report GNU coreutils.
- Replaces `base.qcow2` atomically only after QEMU exits `0` and the guest
  serial console emits `AEGIS_PROVISION_OK`.

`aegis-runner-image-refresh.timer` checks daily with `RandomizedDelaySec=1h` so
deferred ticks retry on the next idle day well inside GitHub's 63-day runner
version cutoff. The refresh service runs outside `aegis-runner-vm.slice` with
its own `MemoryMax=4G`, `MemorySwapMax=0`, `CPUQuota=400%` and `Nice=19` caps.

## Idle Admission

The supervisor starts queued jobs by the CPU use outside the VMs over a window,
as [design.md](design.md#idle-admission) describes: in every slot on an idle
host and in one slot at a higher load. A job that waited `queue_deadline_secs`
may start in every slot at any load. Set the thresholds in
`/etc/aegis-runner/config.toml`:

- `idle_cpu_percent`: limit of the average for more than one VM, `1` to `100`
  (default `40`).
- `idle_cpu_peak_percent`: limit of each 5 s interval for more than one VM,
  `idle_cpu_percent` to `100` (default `50`).
- `first_vm_cpu_percent`: limit of the average for the first VM,
  `idle_cpu_percent` to `100` (default: none, the first VM starts at any load).
- `idle_window_secs`: `10` to `3600` (default `30`). A longer window holds a
  second VM longer after a peak: with `300`, for 5 minutes after the last
  interval above `idle_cpu_peak_percent`. With `first_vm_cpu_percent` set, it
  also shows a rising load later. With `300` and a limit of `50`, the first VM
  can still start for up to 2.5 minutes after an idle host reaches full load.
- `queue_deadline_secs`: `3600` to `82800` (default `72000`).

`aegis-runner setup` writes these keys, except an unset `first_vm_cpu_percent`,
into `config.toml`. A later change of a default does not change that file,
except the former default of `idle_window_secs`, as the list of `2.root.sh`
describes. The service reads the file only at its start.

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
cat /sys/fs/cgroup/aegis.slice/cpu.weight # expect 40 after the first VM start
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

Verify the owner rule while `aegis-runner.service` is active:

```sh
systemctl --no-ask-password restart aegis-runner.service # in the desktop session: expect success
ssh localhost systemctl --no-ask-password start aegis-runner.service # expect refusal
```

## Removal

```sh
pont -rr github-runner
```

`r0.user.systemctl.sh` disables and stops the tray unit.
`r0.root.systemctl.sh` stops supervisor, VM slots and image refresh units
before stopping `aegis-runner-firewall.service`. `r1.root.sh` removes installed
binaries, scripts, unit files, polkit rules, example templates,
`setup-defaults.toml` and the setup lock while preserving
`/etc/aegis-runner/config.toml`, `/etc/aegis-runner/vm.env`,
`/var/lib/aegis-runner/setup-state.toml`, the encrypted credential and
`/var/lib/aegis-runner/images/`. `r2.user.sh` removes
`$XDG_DATA_HOME/github-runner` and `$XDG_CACHE_HOME/github-runner`.
