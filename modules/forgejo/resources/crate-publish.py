#!/usr/bin/env python3
"""Upload .crate files to a cargo registry through its web API."""

import argparse
import ipaddress
import json
import pathlib
import socket
import struct
import sys
import tarfile
import tomllib
import urllib.error
import urllib.parse
import urllib.request

CRATES_IO_INDEX = "https://github.com/rust-lang/crates.io-index"
DEPENDENCY_TABLES = (
    ("dependencies", "normal"),
    ("dev-dependencies", "dev"),
    ("build-dependencies", "build"),
)


class NoRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise SystemExit(f"Refused HTTP {code} redirect to {newurl}")


def normalize_index_url(raw_url):
    cleaned = raw_url[7:] if raw_url.startswith("sparse+") else raw_url
    cleaned = cleaned.rstrip("/")
    parsed = urllib.parse.urlparse(cleaned)
    if parsed.scheme not in ("http", "https") or not parsed.hostname:
        raise SystemExit(f"Invalid registry URL: {raw_url}")
    return cleaned


def is_this_machine(hostname):
    try:
        found = socket.getaddrinfo(hostname, None)
    except OSError:
        return False
    return all(ipaddress.ip_address(entry[4][0]).is_loopback for entry in found)


def build_opener(url):
    parsed = urllib.parse.urlparse(url)
    handlers = [NoRedirectHandler()]
    if is_this_machine(parsed.hostname):
        handlers.append(urllib.request.ProxyHandler({}))
    return urllib.request.build_opener(*handlers)


def read_token(source_path):
    try:
        if source_path is None or source_path == "-":
            raw = sys.stdin.read()
        else:
            raw = pathlib.Path(source_path).read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as error:
        raise SystemExit(f"Cannot read authorization token: {error}") from error
    token = raw.strip("\r\n")
    if not token or "\n" in token or "\r" in token:
        raise SystemExit("Authorization token must be a single non-empty line")
    return token


def read_manifest(crate_path):
    try:
        with tarfile.open(crate_path, "r:gz") as archive:
            for member in archive:
                parts = member.name.split("/")
                if len(parts) == 2 and parts[1] == "Cargo.toml":
                    if not member.isfile():
                        break
                    extracted = archive.extractfile(member)
                    if extracted is None:
                        break
                    return tomllib.load(extracted)
    except (
        OSError,
        tarfile.TarError,
        tomllib.TOMLDecodeError,
        UnicodeDecodeError,
    ) as error:
        raise SystemExit(
            f"Cannot read Cargo.toml in {crate_path}: {error}"
        ) from error
    raise SystemExit(f"No Cargo.toml in {crate_path}")


def dependency_entries(tables, target, old_indexes):
    if not isinstance(tables, dict):
        raise SystemExit("Invalid Cargo.toml dependency section")
    entries = []
    for table_name, kind in DEPENDENCY_TABLES:
        section = tables.get(table_name, {})
        if not isinstance(section, dict):
            raise SystemExit(f"Invalid {table_name} table in Cargo.toml")
        for key, spec in section.items():
            if isinstance(spec, str):
                spec = {"version": spec}
            elif not isinstance(spec, dict):
                raise SystemExit(
                    f"Invalid dependency entry {key!r} in {table_name}"
                )
            index = spec.get("registry-index")
            if index is not None and not isinstance(index, str):
                raise SystemExit(f"Invalid registry-index for {key!r}")
            if index is None:
                registry = CRATES_IO_INDEX
            elif index in old_indexes:
                registry = None
            else:
                registry = index
            pkg_dep_name = spec.get("package", key)
            dep_ver = spec.get("version", "*")
            dep_feats = spec.get("features", [])
            if (
                not isinstance(pkg_dep_name, str)
                or not isinstance(dep_ver, str)
                or not isinstance(dep_feats, list)
            ):
                raise SystemExit(f"Invalid dependency fields for {key!r}")
            entries.append(
                {
                    "name": pkg_dep_name,
                    "version_req": dep_ver,
                    "features": dep_feats,
                    "optional": bool(spec.get("optional", False)),
                    "default_features": bool(
                        spec.get("default-features", True)
                    ),
                    "target": target,
                    "kind": kind,
                    "registry": registry,
                    "explicit_name_in_toml": (
                        key if "package" in spec else None
                    ),
                }
            )
    return entries


def publish_metadata(manifest, old_indexes):
    if not isinstance(manifest, dict):
        raise SystemExit("Invalid Cargo.toml root table")
    package = manifest.get("package")
    if not isinstance(package, dict):
        raise SystemExit("Missing [package] table in Cargo.toml")
    pkg_name = package.get("name")
    pkg_version = package.get("version")
    if (
        not isinstance(pkg_name, str)
        or not pkg_name
        or not isinstance(pkg_version, str)
        or not pkg_version
    ):
        raise SystemExit("Missing package name or version in Cargo.toml")
    targets = manifest.get("target", {})
    if not isinstance(targets, dict):
        raise SystemExit("Invalid [target] table in Cargo.toml")
    features = manifest.get("features", {})
    if not isinstance(features, dict):
        raise SystemExit("Invalid [features] table in Cargo.toml")
    dependencies = dependency_entries(manifest, None, old_indexes)
    for target, tables in targets.items():
        dependencies += dependency_entries(tables, target, old_indexes)
    readme_value = package.get("readme")
    return {
        "name": pkg_name,
        "vers": pkg_version,
        "deps": dependencies,
        "features": features,
        "authors": package.get("authors", []),
        "description": package.get("description"),
        "documentation": package.get("documentation"),
        "homepage": package.get("homepage"),
        "readme": None,
        "readme_file": (
            readme_value if isinstance(readme_value, str) else None
        ),
        "keywords": package.get("keywords", []),
        "categories": package.get("categories", []),
        "license": package.get("license"),
        "license_file": package.get("license-file"),
        "repository": package.get("repository"),
        "badges": {},
        "links": package.get("links"),
        "rust_version": package.get("rust-version"),
    }


def fetch_api_url(index_url, authorization):
    opener = build_opener(index_url)
    config_url = f"{index_url}/config.json"
    request = urllib.request.Request(
        config_url,
        headers={
            "Authorization": authorization,
            "Accept": "application/json",
        },
    )
    try:
        with opener.open(request, timeout=60) as response:
            payload = json.loads(response.read().decode("utf-8"))
    except urllib.error.HTTPError as error:
        raise SystemExit(
            f"Cannot read {config_url}: HTTP {error.code}"
        ) from error
    except urllib.error.URLError as error:
        raise SystemExit(
            f"Cannot read {config_url}: {error.reason}"
        ) from error
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        raise SystemExit(
            f"Invalid JSON in {config_url}: {error}"
        ) from error
    if not isinstance(payload, dict):
        raise SystemExit(f"Expected JSON object in {config_url}")
    api_url = payload.get("api")
    if not isinstance(api_url, str) or not api_url:
        raise SystemExit(f"Missing api URL in {config_url}")
    return normalize_index_url(api_url)


def upload(api_url, authorization, metadata, crate_bytes):
    opener = build_opener(api_url)
    metadata_bytes = json.dumps(metadata).encode("utf-8")
    body = (
        struct.pack("<I", len(metadata_bytes))
        + metadata_bytes
        + struct.pack("<I", len(crate_bytes))
        + crate_bytes
    )
    request = urllib.request.Request(
        f"{api_url}/api/v1/crates/new",
        data=body,
        method="PUT",
        headers={
            "Authorization": authorization,
            "Content-Type": "application/octet-stream",
            "Accept": "application/json",
        },
    )
    try:
        with opener.open(request, timeout=60) as response:
            status = response.status
            raw_answer = response.read().decode("utf-8", errors="replace")
    except urllib.error.HTTPError as error:
        detail = error.read().decode("utf-8", errors="replace").strip()[:200]
        raise SystemExit(
            f"Upload of {metadata['name']} failed: HTTP {error.code} {detail}"
        ) from error
    except urllib.error.URLError as error:
        raise SystemExit(
            f"Upload of {metadata['name']} failed: {error.reason}"
        ) from error
    if raw_answer.strip():
        try:
            payload = json.loads(raw_answer)
        except json.JSONDecodeError as error:
            raise SystemExit(
                f"Upload of {metadata['name']} returned invalid JSON: {error}"
            ) from error
        if isinstance(payload, dict) and payload.get("errors"):
            errors = payload["errors"]
            if isinstance(errors, list):
                parts = [
                    str(item.get("detail", item))
                    if isinstance(item, dict)
                    else str(item)
                    for item in errors
                ]
                detail = "; ".join(parts)[:200]
            else:
                detail = str(errors)[:200]
            raise SystemExit(
                f"Upload of {metadata['name']} rejected: {detail}"
            )
    return status, raw_answer


def parse_args(argv):
    parser = argparse.ArgumentParser(
        description=(
            "Upload .crate files to a cargo registry through its web API."
        )
    )
    parser.add_argument(
        "--token-file",
        default=None,
        help="File with Authorization header value (defaults to stdin).",
    )
    parser.add_argument("index_url")
    parser.add_argument("old_index_url")
    parser.add_argument("crates", nargs="+")
    return parser.parse_args(argv)


def main(argv=None):
    args = parse_args(argv)
    index_url = normalize_index_url(args.index_url)
    authorization = read_token(args.token_file)
    old_clean = args.old_index_url.rstrip("/")
    old_plain = old_clean[7:] if old_clean.startswith("sparse+") else old_clean
    old_indexes = {
        args.old_index_url,
        old_clean,
        f"{old_clean}/",
        old_plain,
        f"{old_plain}/",
        f"sparse+{old_plain}",
        f"sparse+{old_plain}/",
    }
    api_url = fetch_api_url(index_url, authorization)
    for crate_arg in args.crates:
        crate_path = pathlib.Path(crate_arg)
        metadata = publish_metadata(read_manifest(crate_path), old_indexes)
        try:
            crate_bytes = crate_path.read_bytes()
        except OSError as error:
            raise SystemExit(f"Cannot read {crate_path}: {error}") from error
        status, answer = upload(api_url, authorization, metadata, crate_bytes)
        print(
            f"{metadata['name']} {metadata['vers']}: "
            f"{status} {answer.strip()[:120]}"
        )


if __name__ == "__main__":
    main()
