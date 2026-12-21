#!/usr/bin/env python3
"""Export npm and cargo package files of one Forgejo owner."""

import argparse
import hashlib
import json
import os
import pathlib
import sys
import tempfile
import urllib.error
import urllib.parse
import urllib.request

PACKAGE_TYPES = ("npm", "cargo")
LOOPBACK_HOSTS = {"127.0.0.1", "localhost", "::1"}
PAGE_LIMIT = 50


class NoRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise SystemExit(f"Refused HTTP {code} redirect to {newurl}")


def build_opener(base_url):
    parsed = urllib.parse.urlparse(base_url)
    if parsed.scheme not in ("http", "https") or not parsed.hostname:
        raise SystemExit(f"Invalid base URL: {base_url}")
    handlers = [NoRedirectHandler()]
    if parsed.hostname in LOOPBACK_HOSTS:
        handlers.append(urllib.request.ProxyHandler({}))
    return urllib.request.build_opener(*handlers)


def read_token(source_path):
    try:
        if source_path is None or source_path == "-":
            raw = sys.stdin.read()
        else:
            raw = pathlib.Path(source_path).read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as error:
        raise SystemExit(f"Cannot read token: {error}") from error
    token = raw.strip("\r\n")
    if not token or "\n" in token or "\r" in token:
        raise SystemExit("Token must be a single non-empty line")
    return token


def fetch(opener, url, token):
    parsed = urllib.parse.urlparse(url)
    if parsed.scheme not in ("http", "https"):
        raise SystemExit(f"Refused non-HTTP URL: {url}")
    request = urllib.request.Request(
        url, headers={"Authorization": f"token {token}"}
    )
    try:
        with opener.open(request, timeout=60) as response:
            return response.read()
    except urllib.error.HTTPError as error:
        raise SystemExit(f"Request failed ({error.code}): {url}") from error
    except urllib.error.URLError as error:
        raise SystemExit(f"Request failed ({error.reason}): {url}") from error


def fetch_json_list(opener, url, token):
    try:
        data = json.loads(fetch(opener, url, token).decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        raise SystemExit(f"Invalid JSON from {url}: {error}") from error
    if not isinstance(data, list):
        raise SystemExit(f"Expected JSON list from {url}")
    return data


def list_packages(opener, base_url, owner, package_type, token):
    quoted_owner = urllib.parse.quote(owner, safe="")
    page = 1
    while True:
        url = (
            f"{base_url}/api/v1/packages/{quoted_owner}"
            f"?type={package_type}&page={page}&limit={PAGE_LIMIT}"
        )
        batch = fetch_json_list(opener, url, token)
        if not batch:
            return
        yield from batch
        if len(batch) < PAGE_LIMIT:
            return
        page += 1


def list_files(opener, base_url, owner, package_type, package, token):
    quoted_owner = urllib.parse.quote(owner, safe="")
    name = urllib.parse.quote(package["name"], safe="")
    version = urllib.parse.quote(package["version"], safe="")
    url = (
        f"{base_url}/api/v1/packages/{quoted_owner}/"
        f"{package_type}/{name}/{version}/files"
    )
    return fetch_json_list(opener, url, token)


def download_url(base_url, owner, package_type, package, file_name):
    quoted_owner = urllib.parse.quote(owner, safe="")
    name = urllib.parse.quote(package["name"], safe="@/")
    version = urllib.parse.quote(package["version"], safe="")
    registry = f"{base_url}/api/packages/{quoted_owner}/{package_type}"
    if package_type == "npm":
        quoted_file = urllib.parse.quote(file_name, safe="")
        return f"{registry}/{name}/-/{version}/{quoted_file}"
    return f"{registry}/api/v1/crates/{name}/{version}/download"


def safe_relative_parts(value, allow_slash):
    if not isinstance(value, str) or not value or "\x00" in value:
        raise SystemExit(f"Unsafe package path component: {value!r}")
    if "\\" in value:
        raise SystemExit(f"Unsafe package path component: {value!r}")
    parts = value.split("/") if allow_slash else [value]
    if any(part in ("", ".", "..") or "/" in part for part in parts):
        raise SystemExit(f"Unsafe package path component: {value!r}")
    return parts


def reject_symlinks_under(base_dir, rel_parts):
    current = base_dir
    for part in rel_parts:
        current = current / part
        if current.is_symlink():
            raise SystemExit(f"Refusing symlink path: {current}")


def target_path(output_dir, package_type, package, file_name):
    if package_type not in PACKAGE_TYPES:
        raise SystemExit(f"Unsupported package type: {package_type!r}")
    file_parts = safe_relative_parts(file_name, allow_slash=False)
    if package_type == "npm":
        name_parts = safe_relative_parts(package["name"], allow_slash=True)
        rel_parts = [package_type, *name_parts, *file_parts]
    else:
        rel_parts = [package_type, *file_parts]
    reject_symlinks_under(output_dir, rel_parts)
    type_root = (output_dir / package_type).resolve()
    candidate = output_dir.joinpath(*rel_parts).resolve()
    if (
        output_dir not in candidate.parents
        or type_root not in candidate.parents
    ):
        raise SystemExit(f"Target escapes output directory: {candidate}")
    return candidate


def write_atomic_bytes(dest, content):
    if dest.is_symlink():
        raise SystemExit(f"Refusing symlink path: {dest}")
    dest.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=f".{dest.name}.", dir=dest.parent)
    try:
        with os.fdopen(fd, "wb") as handle:
            handle.write(content)
        os.replace(tmp_name, dest)
    except Exception:
        if os.path.exists(tmp_name):
            os.unlink(tmp_name)
        raise


def parse_args(argv):
    parser = argparse.ArgumentParser(
        description="Export npm and cargo package files of one Forgejo owner."
    )
    parser.add_argument(
        "--token-file",
        default=None,
        help="File containing the Forgejo API token (defaults to stdin).",
    )
    parser.add_argument("base_url")
    parser.add_argument("owner")
    parser.add_argument("output_dir")
    return parser.parse_args(argv)


def main(argv=None):
    args = parse_args(argv)
    base_url = args.base_url.rstrip("/")
    opener = build_opener(base_url)
    token = read_token(args.token_file)
    raw_out = pathlib.Path(args.output_dir)
    if raw_out.is_symlink():
        raise SystemExit(f"Refusing symlink output directory: {raw_out}")
    output_dir = raw_out.resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    manifest_path = output_dir / "manifest.json"
    if manifest_path.is_symlink():
        raise SystemExit(f"Refusing symlink manifest path: {manifest_path}")
    exported = []
    written = set()
    for package_type in PACKAGE_TYPES:
        for package in list_packages(
            opener, base_url, args.owner, package_type, token
        ):
            if not isinstance(package, dict):
                raise SystemExit("Invalid package entry from API")
            if package.get("type") != package_type:
                raise SystemExit(
                    f"Unexpected package type {package.get('type')!r}"
                )
            pkg_name = package.get("name")
            pkg_version = package.get("version")
            if (
                not isinstance(pkg_name, str)
                or not pkg_name
                or not isinstance(pkg_version, str)
                or not pkg_version
            ):
                raise SystemExit("Invalid package metadata from API")
            for package_file in list_files(
                opener, base_url, args.owner, package_type, package, token
            ):
                if not isinstance(package_file, dict):
                    raise SystemExit("Invalid package file entry from API")
                file_name = package_file.get("name")
                expected_sha = package_file.get("sha256")
                if not isinstance(expected_sha, str) or not expected_sha:
                    raise SystemExit("Missing file sha256 in API response")
                dest = target_path(output_dir, package_type, package, file_name)
                if dest in written:
                    raise SystemExit(f"Duplicate export path: {dest}")
                url = download_url(
                    base_url, args.owner, package_type, package, file_name
                )
                content = fetch(opener, url, token)
                digest = hashlib.sha256(content).hexdigest()
                if digest != expected_sha:
                    raise SystemExit(
                        f"Checksum mismatch for {file_name}: {digest}"
                    )
                write_atomic_bytes(dest, content)
                written.add(dest)
                exported.append(
                    {
                        "type": package_type,
                        "name": package["name"],
                        "version": package["version"],
                        "file": str(dest.relative_to(output_dir)),
                        "sha256": digest,
                    }
                )
    manifest_bytes = (json.dumps(exported, indent=2) + "\n").encode("utf-8")
    write_atomic_bytes(manifest_path, manifest_bytes)
    for entry in exported:
        print(
            f"{entry['type']}\t{entry['name']}@{entry['version']}\t"
            f"{entry['sha256']}\t{entry['file']}"
        )


if __name__ == "__main__":
    main()
