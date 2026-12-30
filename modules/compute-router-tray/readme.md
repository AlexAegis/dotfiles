# Compute Router Tray

Shows the state of `compute-router` in the system tray of KDE Plasma and offers
its admin controls in the menu. The tray connects to `http://127.0.0.1:8004` and
opens the logs of the user `agent` in Ghostty.

## Install

`pont -ex compute-router-tray` builds `compute-router-tray`, `model-manager` and
`model-manager-window` from the `compute-router` submodule and installs them to
`$XDG_DATA_HOME/compute-router-tray`. It links `model-manager-window` into
`$XDG_BIN_HOME` and leaves `$XDG_BIN_HOME/model-manager` to the `compute-router`
module. It does not install the router. The module applies only to a systemd
machine with Plasma, the user `agent` and a checkout of the submodule that
contains those three packages.

Each installation of the module `compute-router`, such as by `pontupgrade` after
a change of the submodule, also installs the tray again. On a machine without
that module, run `pont -fx compute-router-tray` after a change of the submodule:
pont does not detect it. Before you remove the submodule, run
`pont -rr compute-router-tray`. Without the submodule, pont skips the removal
steps.

The tray needs a token at `$XDG_CONFIG_HOME/compute-router/tray.token`. The
section "KDE Plasma Taskbar Tray" of the readme of `compute-router` describes
how to create and register it.

## Check

```sh
systemctl --user status compute-router-tray.service
```
