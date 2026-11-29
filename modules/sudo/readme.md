# [sudo](https://www.sudo.ws/)

> [Arch Wiki](https://wiki.archlinux.org/index.php/sudo)\
> [Gentoo Wiki](https://wiki.gentoo.org/wiki/Sudo)

This module installs custom sudoers config in `/etc/sudoers.d/`.

The module does not apply on FreeBSD. There, set up sudo by hand before the
first pont run, as
[sys-freebsd](../sys-freebsd/readme.md#before-pont) describes.

The install script checks the syntax of `./resources/10-wheel` with `visudo`
and installs it to `/etc/sudoers.d/10-wheel` owned by `root:root` on Linux
(`root:wheel` on macOS) with mode `440`, matching `/etc/sudoers`.

## Note

`sudo` will read each file in `/etc/sudoers.d`, skipping file names that
end in `~` or contain a `.` character to avoid causing problems with
package managers or the editors temporary/backup files.
