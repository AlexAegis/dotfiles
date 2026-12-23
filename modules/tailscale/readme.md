# [Tailscale](https://tailscale.com/)

> [Arch Wiki](https://wiki.archlinux.org/title/Tailscale)

## Setup

1. Tailnet traffic bypasses `ufw`. Limit ports in
   [Access controls](https://login.tailscale.com/admin/acls):

   ```json
   {
     "grants": [
       {
         "src": ["autogroup:member"],
         "dst": ["autogroup:self"],
         "ip": ["tcp:443"]
       }
     ]
   }
   ```

2. Log in without replacing NetworkManager's `/etc/resolv.conf`:

   ```sh
   sudo tailscale up --accept-dns=false
   ```

3. Disable key expiry in [Machines](https://login.tailscale.com/admin/machines).
4. Choose a tailnet name in [DNS](https://login.tailscale.com/admin/dns), then
   enable HTTPS. The first certificate locks that name and makes it public,
   together with the machine name.

## Serve A Local Port

Allow the port in the access controls first.

```sh
sudo tailscale serve --bg --https=8443 http://127.0.0.1:5000
```

For a local server with its own certificate, pass the connection on unchanged:

```sh
sudo tailscale serve --bg --tcp=443 tcp://127.0.0.1:443
```

`--bg` keeps the proxy running across reboots.
