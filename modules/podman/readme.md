# [Podman](https://podman.io/)

> [Arch Wiki](https://wiki.archlinux.org/title/Podman)

Daemonless OCI container engine installed with `crun` for rootless container
execution without extra group membership.

## Subordinate IDs

Rootless containers require subordinate UID and GID ranges for the invoking
user in `/etc/subuid` and `/etc/subgid`.

Inspect existing allocations:

```sh
cat /etc/subuid /etc/subgid
```

If `$USER` has no entries, allocate non-overlapping ranges from
`/etc/login.defs` defaults:

```sh
sudo touch /etc/subuid /etc/subgid
sudo usermod --add-subids "$USER"
```

If rootless Podman has already run for `$USER`, restart its pause process so
the new mappings take effect:

```sh
podman system migrate
```
