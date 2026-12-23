# [Traefik](https://traefik.io/traefik/)

Opens services of this machine by name, such as `https://notes.alexaegis.hu`, on
this machine and on the devices of its tailnet. Nothing is open to the internet.

```text
this machine or a tailnet device
  --> tailscaled, port 443
  --> Traefik, 127.0.0.1:443
  --> 127.0.0.1:<port>
```

Traefik has one [Let's Encrypt](https://letsencrypt.org/) certificate for
`*.alexaegis.hu`. The domain is in `resources/domain`. To change it, follow
[Removal](#removal), edit the file, then repeat the setup and set the routes
again.

## Setup

1. Create a [DuckDNS](https://www.duckdns.org/) account with one name. Use the
   account for nothing else: its token covers all names of the account.
2. Add two records in the DNS editor of the domain:

   | Name              | Type  | Value                                        |
   | ----------------- | ----- | -------------------------------------------- |
   | `*`               | A     | Tailscale IPv4 address of this machine       |
   | `_acme-challenge` | CNAME | `_acme-challenge.<DuckDNS name>.duckdns.org` |

   Names with a record of their own, such as `www`, keep it. Do not use them for
   routes: `aegis-route set` refuses only `ping`, `www` and `mail`.

3. Install the module and paste the DuckDNS token. The last step waits for the
   certificate:

   ```sh
   pont -ex traefik
   ```

4. Pass port 443 of the tailnet to Traefik and allow `tcp:443` in the
   [access controls](../tailscale/readme.md#setup):

   ```sh
   sudo tailscale serve --bg --tcp=443 tcp://127.0.0.1:443
   ```

## Routes

```sh
sudo aegis-route set notes 5000    # https://notes.alexaegis.hu -> 127.0.0.1:5000
sudo aegis-route remove notes
aegis-route list
aegis-route check [--wait] [notes] # certificate, and the service behind a route
```

- `set` takes a third argument for a host other than `<route>.alexaegis.hu`.
- A route is one file in `/etc/traefik/routes`. Traefik loads a change without a
  restart. Do not edit the files by hand: at the next start, one invalid file
  stops the loading of all routes.
- Every device that the access controls allow on port 443 reaches every route.
  Do not add a route for a service without a login unless each of these devices
  may use it.
- Set `server.host` of a Vite server to `127.0.0.1` and add `.alexaegis.hu` to
  `server.allowedHosts`.

## Certificate

At each renewal, Traefik proves the control of the domain with a value that it
writes to DuckDNS. The CNAME record leads Let's Encrypt to it. The token cannot
change a record of the domain. Whoever has it can get certificates for the
domain.

- Test address: `https://ping.alexaegis.hu`. It answers with status 418 and no
  content, which a browser shows as `HTTP ERROR 418`.
- Errors: the command below. When DuckDNS refuses a request, Traefik logs the
  token with the error.

  ```sh
  sudo journalctl --unit=traefik.service --grep='(error|unable).*certificate'
  ```

- Alert: none. `aegis-route check` fails 14 days before the certificate ends.
- Retry after a failed first request: `sudo systemctl restart traefik.service`.
- New token: delete the stored one, then paste the new one:

  ```sh
  sudo rm /etc/credstore.encrypted/aegis-traefik-dns-token
  pont -fx traefik
  ```

  A stored token that cannot be decrypted needs no deletion. Traefik uses the
  new token at the next renewal. To use it at once, also delete
  `/etc/traefik/acme.json` before the installation.

## Removal

`pont -rr traefik` also removes the certificate, the token and all routes. Then
delete both DNS records and turn off the Tailscale entry:

```sh
sudo tailscale serve --tcp=443 off
```

Delete the CNAME record before you give up the DuckDNS name. Its next owner
could otherwise get certificates for the domain.
