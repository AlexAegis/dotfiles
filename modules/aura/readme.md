# [aura](https://github.com/fosskers/aura)

> [Arch Wiki](https://wiki.archlinux.org/index.php/AUR_helpers)

AUR helper

## Install from AUR

```sh
aura -A <package-name>
```

## Build folders

`clean = true` in the config removes the build folder of a package after a
successful build. Otherwise, the files of an earlier version can break the next
build. Aura 4.2.0 ignores the `--clean` flag, so only the config setting works.
