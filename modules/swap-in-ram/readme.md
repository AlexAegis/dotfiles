# Swap In RAM

Keeps the swap of all users compressed in RAM. On Arch, the kernel compresses a
page that it swaps out and keeps it in RAM (zswap). Later, it writes the pages
that nothing uses to the swap disk. This module stops the second step for the
sessions and services of the users. System services keep the default.

- The SSD gets no swap writes from the users.
- An idle program gets its swapped memory back from RAM, not from the disk.
- Price: the compressed pages stay in RAM. They take approximately a quarter to
  a half of their size, depending on the data.
- Data that does not compress is not swapped. It stays in the memory of its
  program.
- All compressed pages together take at most 20% of the RAM, the default of
  zswap. At that limit, the users cannot swap more, also when the swap disk has
  room. The kernel then ends programs earlier than without this module.
- Compressed pages count toward the memory limit of a user that has one.

The root step writes
`/etc/systemd/system/user.slice.d/50-swap-in-ram.conf`. It applies at once,
without a restart. Pages that are already on the disk stay there until a program
uses them. After the installation, this prints 0:

```sh
cat /sys/fs/cgroup/user.slice/memory.zswap.writeback
```

The same file of a group below `user.slice` still prints 1. The kernel uses the
value of the group above it. If zswap is off, the setting has no effect.

## Removal

`pont -rr swap-in-ram` brings the default back, also at once. While the preset
that `pontupgrade` installs selects the module, its next run installs it again.
To keep the default, also remove the module from that preset.

Remove the module before the user `agent`. Without that user, pont skips the
removal step and the setting stays.
