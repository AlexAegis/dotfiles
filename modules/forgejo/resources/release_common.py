"""Read a package registry with a token."""

import urllib.error
import urllib.request


class ManifestFault(SystemExit):
    pass


class NoRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise SystemExit(f"refused HTTP {code} redirect to {newurl}")


def read_registry(url, token_file, parse):
    with open(token_file, encoding="ascii") as token_source:
        token = token_source.readline().strip()
    request = urllib.request.Request(
        url,
        headers={
            "Authorization": f"Bearer {token}",
            "Accept": "application/json",
        },
    )
    opener = urllib.request.build_opener(
        NoRedirectHandler(), urllib.request.ProxyHandler({})
    )
    try:
        with opener.open(request, timeout=60) as response:
            return parse(response.read())
    except urllib.error.HTTPError as error:
        if error.code != 404:
            raise SystemExit(f"cannot read {url}: HTTP {error.code}") from error
        return None
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        raise SystemExit(f"cannot read {url}: {error}") from error
