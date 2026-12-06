# [pacman-offline](https://github.com/eworm-de/pacman-offline)

Holds back the kernel and the NVIDIA driver during `pacman -Syu` and installs
them at the next reboot or shutdown, through
[systemd offline updates](https://www.freedesktop.org/software/systemd/man/systemd.offline-updates.html).

Without the hold, an upgrade of `nvidia-utils` while the old kernel module is
loaded makes every new process lose the NVIDIA GPU (`nvidia-smi` fails, mpv
cannot open a video output) until the next reboot.

## Use

- After each pacman transaction that installs or upgrades a package,
  `pacman-offline-schedule.hook` starts `pacman-offline-schedule.service`.
  `pacman-offline-schedule.timer` also starts it 2 minutes after boot. The
  service waits until the pacman database is unlocked and pacman, Aura,
  makepkg and `paku` have not run for 30 seconds. Then it downloads the held
  packages and links `/system-update`. When the link already exists, it does
  nothing: the update mode installs the newest versions.
- The next reboot or shutdown soft-reboots into the update mode. The update
  mode brings up the network and runs `pacman -Su` once. That installs the
  held packages and any other pending upgrade. Then it reboots or powers off.
- `pacman -Qu` lists the held packages with `[ignored]`.
- `journalctl -u pacman-offline-schedule` shows the last scheduling.
- `sudo bash /usr/bin/pacman-offline -a` cancels a pending update.

## Changes To The Package Defaults

- `resources/offline.conf`: the package defaults (kernels) plus the NVIDIA
  driver packages. `nvidia-open` needs `nvidia-utils` of the same version, so
  the driver packages are held together.
- `/etc/pacman.d/hooks/99-pacman-offline.hook` links to `/dev/null`. The
  package hook cancels the pending update at every pacman transaction. With the
  mask, a pending update stays until it is installed, also when `pacman -Syu`
  runs again before the reboot.
- `pacman-offline-schedule`: runs `pacman-offline`, then `pacman-offline -a`
  when no update is pending but the soft-reboot overrides of the package are
  in `/run`. Without that, a run that finds nothing to schedule leaves them in
  place. Every reboot is then a soft reboot.
- `run-with-bash.conf` and the `bash` calls: the scripts of the package start
  with `#!/bin/sh` but need bash. With dash as `/bin/sh` they fail with a
  syntax error. Only `pacman-offline.service` and this module's scripts invoke
  the package scripts with `bash`. The prepare services, the timers and the
  desktop entry of the package stay unchanged and fail with dash.
- `network.conf`: the update mode waits for `network-online.target`, so pacman
  can download a package that is missing from the cache.
- `full-reboot.conf`: after the install, the package soft-reboots when the
  running kernel is still installed. A soft reboot keeps the old NVIDIA kernel
  module, so the drop-in makes it a full reboot.

## Limits

- A pacman command that starts while the service downloads fails with
  `unable to lock database`. Run it again.
- A reboot before the service has linked `/system-update`, that is before its
  download ends, installs nothing. The service schedules the held packages
  after that boot, for the next reboot.
- Without network in the update mode, a package that is missing from the cache
  makes the install fail. The system then boots with the old, matching
  packages. The service schedules them again after that boot.
- `pacman -S` with the whole held set installs it at once. Installing
  `nvidia-open` or `nvidia-utils` alone fails on the exact version pin.
  Installing `linux` alone skips the matching driver and headers.
- When `pacman -Syu` finds updates only for held packages, no package
  transaction runs so the hook does not fire. The boot timer schedules them
  after the next boot. Run `systemctl start pacman-offline-schedule.service`
  to schedule them now.
