#!/usr/bin/env python3
"""Read the packages of a release from Git, archives and the npm registry."""

import argparse
import base64
import hashlib
import json
import pathlib
import re
import subprocess
import sys
import tarfile
import urllib.error
import urllib.parse
import urllib.request

DEPENDENCY_TABLES = (
    "dependencies",
    "devDependencies",
    "optionalDependencies",
    "peerDependencies",
)
LOCAL_SPECS = ("link:", "file:", "workspace:", "portal:", ".", "/", "~/")
IDENTIFIER = r"(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)"
VERSION = re.compile(
    r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    rf"(?:-({IDENTIFIER}(?:\.{IDENTIFIER})*))?",
    re.ASCII,
)
PACKAGE_NAME = re.compile(r"@[a-z0-9_-]+/[a-z0-9_-][a-z0-9._-]*", re.ASCII)


class ManifestFault(SystemExit):
    pass


class NoRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise SystemExit(f"refused HTTP {code} redirect to {newurl}")


def version_key(version):
    match = VERSION.fullmatch(version)
    if match is None:
        raise SystemExit(f"not a version for a release: {version}")
    numbers = tuple(int(part) for part in match.group(1, 2, 3))
    if match.group(4) is None:
        return numbers, 1, ()
    identifiers = tuple(
        (0, int(part), "") if part.isdigit() else (1, 0, part)
        for part in match.group(4).split(".")
    )
    return numbers, 0, identifiers


def run_git(*arguments, data=None):
    result = subprocess.run(
        ("git", *arguments), input=data, capture_output=True, check=False
    )
    if result.returncode != 0:
        detail = result.stderr.decode("utf-8", errors="replace").strip()
        raise SystemExit(f"git {arguments[0]} failed: {detail}")
    return result.stdout


def read_manifests(commit):
    listing = run_git("ls-tree", "-r", "-z", "--full-tree", commit)
    paths, ids = [], []
    for entry in filter(None, listing.split(b"\0")):
        details, _, path = entry.partition(b"\t")
        _, kind, object_id = details.split(b" ")
        if kind == b"blob" and path.rsplit(b"/", 1)[-1] == b"package.json":
            paths.append(path.decode("utf-8", errors="surrogateescape"))
            ids.append(object_id)
    answer = run_git("cat-file", "--batch", data=b"".join(i + b"\n" for i in ids))
    offset = 0
    for path in paths:
        header_end = answer.index(b"\n", offset)
        header = answer[offset:header_end].split(b" ")
        if len(header) != 3:
            raise SystemExit(f"cannot read {path} of commit {commit}")
        size = int(header[2])
        start = header_end + 1
        yield path, answer[start : start + size]
        offset = start + size + 1


def packages_of(commit, npm_url):
    instance_host = urllib.parse.urlsplit(npm_url).netloc
    for path, raw in read_manifests(commit):
        if instance_host.encode() not in raw:
            continue
        try:
            manifest = json.loads(raw)
        except ValueError as error:
            raise ManifestFault(f"cannot read {path}: {error}") from error
        if not isinstance(manifest, dict) or manifest.get("private") is True:
            continue
        publish_config = manifest.get("publishConfig")
        if not isinstance(publish_config, dict):
            continue
        registry = publish_config.get("registry")
        if not isinstance(registry, str):
            continue
        if registry.rstrip("/") == npm_url.rstrip("/"):
            version = manifest.get("version")
            if not isinstance(version, str):
                raise ManifestFault(f"no version in {path}")
            yield path, manifest.get("name"), version
        elif urllib.parse.urlsplit(registry).netloc == instance_host:
            raise ManifestFault(f"{path}: publishConfig.registry is not {npm_url}")


def common_version(commit, npm_url):
    versions = {}
    for path, _, version in packages_of(commit, npm_url):
        versions.setdefault(version, path)
    if not versions:
        raise SystemExit(f"no npm package for {npm_url} in commit {commit}")
    if len(versions) > 1:
        found = ", ".join(f"{path} {v}" for v, path in versions.items())
        raise SystemExit(f"packages with different versions: {found}")
    version = next(iter(versions))
    version_key(version)
    return version


def has_version(commit, npm_url, version):
    try:
        return {v for _, _, v in packages_of(commit, npm_url)} == {version}
    except ManifestFault:
        return False


def find_release_commit(commit, npm_url, version):
    history = run_git(
        "rev-list",
        "--topo-order",
        "--parents",
        commit,
        "--",
        ":(top,glob)**/package.json",
    ).decode("ascii")
    parents = {}
    for line in history.splitlines():
        child, *rest = line.split(" ")
        parents[child] = rest
    current = next(iter(parents))
    while True:
        older = next(
            (p for p in parents[current] if has_version(p, npm_url, version)),
            None,
        )
        if older is None:
            return current
        current = older


def print_release(args):
    version = common_version(args.commit, args.npm_url)
    release_commit = find_release_commit(args.commit, args.npm_url, version)
    print(f"{version}\t{release_commit}")
    for path, name, _ in packages_of(release_commit, args.npm_url):
        if not isinstance(name, str) or not PACKAGE_NAME.fullmatch(name):
            raise SystemExit(f"{path}: not a package name with a scope: {name}")
        if not name.startswith(f"{args.scope}/"):
            raise SystemExit(f"{path}: {name} is outside the scope {args.scope}")
        if not path.isprintable():
            raise SystemExit(f"unsupported path: {path!r}")
        print(f"{name}\t{path}")


def print_highest_version(args):
    versions = []
    for path in args.manifests:
        manifest_path = pathlib.Path(args.folder, path)
        if not manifest_path.is_file():
            continue
        try:
            version = json.loads(manifest_path.read_bytes()).get("version")
        except (ValueError, AttributeError) as error:
            raise SystemExit(f"cannot read {path}: {error}") from error
        if not isinstance(version, str):
            raise SystemExit(f"no version in {path}")
        versions.append(version)
    if versions:
        print(max(versions, key=version_key))


def refuse_lower_version(args):
    version, selected = version_key(args.version), version_key(args.selected)
    if version[0] < selected[0]:
        raise SystemExit(
            f"version {args.version} is lower than {args.selected}, the one "
            "that the version tool selects before the release commit. Run the "
            "tool again on the default branch and release its version"
        )


def print_integrity(args):
    raw = pathlib.Path(args.archive).read_bytes()
    try:
        with tarfile.open(args.archive, "r:gz") as archive:
            member = archive.extractfile("package/package.json")
            manifest = json.loads(member.read())
    except (KeyError, AttributeError, ValueError, tarfile.TarError) as error:
        raise SystemExit(f"cannot read the packed manifest: {error}") from error
    packed = (manifest.get("name"), manifest.get("version"))
    if packed != (args.name, args.version):
        raise SystemExit(
            f"packed manifest is {packed[0]} {packed[1]}, "
            f"expected {args.name} {args.version}"
        )
    for table in DEPENDENCY_TABLES:
        for dependency, spec in (manifest.get(table) or {}).items():
            if str(spec).startswith(LOCAL_SPECS):
                raise SystemExit(
                    f"{args.name}: {table} has a local dependency: "
                    f"{dependency} {spec}"
                )
    digest = base64.b64encode(hashlib.sha512(raw).digest()).decode("ascii")
    print(f"sha512-{digest}")


def print_registry_state(args):
    with open(args.token_file, encoding="ascii") as token_file:
        token = token_file.readline().strip()
    url = args.npm_url + urllib.parse.quote(args.name, safe="@")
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
            versions = json.loads(response.read())["versions"]
            published = versions.get(args.version)
            integrity = published and published["dist"]["integrity"]
    except urllib.error.HTTPError as error:
        if error.code != 404:
            raise SystemExit(f"cannot read {url}: HTTP {error.code}") from error
        published = None
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        raise SystemExit(f"cannot read {url}: {error}") from error
    if published is None:
        print("absent")
    elif args.integrity in (None, integrity):
        print("published")
    else:
        print("different")


def parse_args(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(required=True)

    release = commands.add_parser(
        "release", help="print the version, its commit and its packages"
    )
    release.add_argument("commit")
    release.add_argument("npm_url")
    release.add_argument("scope")
    release.set_defaults(run=print_release)

    highest = commands.add_parser(
        "highest-version", help="print the highest version of the manifests"
    )
    highest.add_argument("folder")
    highest.add_argument("manifests", nargs="+")
    highest.set_defaults(run=print_highest_version)

    refuse_lower = commands.add_parser(
        "refuse-lower", help="fail for a version below the selected one"
    )
    refuse_lower.add_argument("version")
    refuse_lower.add_argument("selected")
    refuse_lower.set_defaults(run=refuse_lower_version)

    integrity = commands.add_parser(
        "integrity", help="check a packed archive and print its hash"
    )
    integrity.add_argument("archive")
    integrity.add_argument("name")
    integrity.add_argument("version")
    integrity.set_defaults(run=print_integrity)

    state = commands.add_parser(
        "registry-state", help="print absent, published or different"
    )
    state.add_argument("--token-file", required=True)
    state.add_argument("--integrity")
    state.add_argument("npm_url")
    state.add_argument("name")
    state.add_argument("version")
    state.set_defaults(run=print_registry_state)
    return parser.parse_args(argv)


def main():
    args = parse_args(sys.argv[1:])
    args.run(args)


if __name__ == "__main__":
    main()
