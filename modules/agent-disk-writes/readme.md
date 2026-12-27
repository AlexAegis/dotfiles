# Agent Disk Writes

Reduces the writes of the user `agent` to the SSD in two ways:

- [RAM drive](#ram-drive): throwaway copies of a repository and their builds
  stay in compressed RAM.
- [Metadata](#metadata): the btrfs file system of `/home/agent` stores its
  metadata once, not twice.

## RAM Drive

`/home/agent/.local/state/agent-work/ram`, 32 GiB, xfs on zram with zstd:

- Contents: gone after a restart of the computer.
- RAM use: only for stored data, approximately a third of its size for build
  files, up to 32 GiB for data that does not compress. It does not count toward
  the memory limit of the user.
- Start: with the computer, not at the installation. The folders above the drive
  belong to `agent`, so a running process could move them during the mount.
- Copies: `cp` shares the blocks of the original on the drive.

A program uses the drive while the file `has-room` exists on it:

```sh
base=/home/agent/.local/state/agent-work
[ -e "$base/ram/has-room" ] && base=$base/ram
mktemp -d "$base/copy-XXXXXX"
```

Each minute, `agent-disk-writes.service` does this as `agent`:

- Creates the folder `tmp`, and `.cargo/config.toml` with `tmp` as the `TMPDIR`
  of the programs that cargo starts on the drive.
- Deletes each other entry of the drive, and each entry of `tmp`, that had no
  change for 3 hours, also inside it. It keeps an entry in which a process of
  `agent` runs, has its working folder or has a file open, and a name with a
  line break. To check for recent changes, it restores read and search access
  for the owner of an old directory when needed. If the check fails, the entry
  stays.
- Creates `has-room` while all of these are true, else deletes it:
  - 8 GiB of the drive are free, and 1 GiB more for each folder of the last 15
    minutes.
  - The drive uses less than 10 GiB of RAM.
  - 12 GiB of the computer's RAM are available.

After a failed run, `has-room` is gone. The journal of the service names a
folder that it could not delete.

`zramctl` shows the RAM use of the drive. A changed size in
`resources/zram-generator.conf` applies after the next restart.

## Metadata

btrfs stores its metadata twice on a single device. A root step changes this to
once when `/home/agent` is a btrfs file system of its own. It can take some
minutes, while the file system stays in use.

btrfs still finds a damaged metadata block, but it has no second copy to repair
it. A damaged block can make the whole file system unreadable, so keep a backup
of what exists only there.

This stores the metadata twice again:

```sh
sudo btrfs balance start -mconvert=dup,soft /home/agent
```

It stays that way: the module changes each file system only once. A file in
`/var/lib/agent-disk-writes` records the change, also after a removal of the
module.

## Removal

`pont -rr agent-disk-writes` stops the drive, which deletes its contents, and
removes `zram-generator`. The metadata stays as it is.

While a program uses the drive, the removal fails and lists the program. A
program in a sandbox that started after the drive counts too, because the
sandbox keeps the drive mounted until it ends.
