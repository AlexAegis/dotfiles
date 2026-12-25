"""Read the npm packages of a release from manifests, archives and the registry."""

import base64
import hashlib
import json
import pathlib
import re
import tarfile
import urllib.parse

from release_common import ManifestFault, read_registry

MANIFEST_NAME = "package.json"
DEPENDENCY_TABLES = (
    "dependencies",
    "devDependencies",
    "optionalDependencies",
    "peerDependencies",
)
LOCAL_SPECS = ("link:", "file:", "workspace:", "portal:", ".", "/", "~/")
PACKAGE_NAME = re.compile(r"@[a-z0-9_-]+/[a-z0-9_-][a-z0-9._-]*", re.ASCII)


def packages_in(manifests, npm_url):
    instance_host = urllib.parse.urlsplit(npm_url).netloc
    for path, raw in manifests.items():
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


def version_at(read, path):
    raw = read(path)
    if raw is None:
        return None
    try:
        version = json.loads(raw).get("version")
    except (ValueError, AttributeError) as error:
        raise ManifestFault(f"cannot read {path}: {error}") from error
    if not isinstance(version, str):
        raise ManifestFault(f"no version in {path}")
    return version


def refuse_name(path, name, scope):
    if not isinstance(name, str) or not PACKAGE_NAME.fullmatch(name):
        raise SystemExit(f"{path}: not a package name with a scope: {name}")
    if not name.startswith(f"{scope}/"):
        raise SystemExit(f"{path}: {name} is outside the scope {scope}")


def build_folder(_manifests, _paths):
    return "."


def hash_of_packed(archive, name, version):
    raw = pathlib.Path(archive).read_bytes()
    try:
        with tarfile.open(archive, "r:gz") as package:
            member = package.extractfile("package/package.json")
            manifest = json.loads(member.read())
    except (KeyError, AttributeError, ValueError, tarfile.TarError) as error:
        raise SystemExit(f"cannot read the packed manifest: {error}") from error
    packed = (manifest.get("name"), manifest.get("version"))
    if packed != (name, version):
        raise SystemExit(
            f"packed manifest is {packed[0]} {packed[1]}, "
            f"expected {name} {version}"
        )
    for table in DEPENDENCY_TABLES:
        for dependency, spec in (manifest.get(table) or {}).items():
            if str(spec).startswith(LOCAL_SPECS):
                raise SystemExit(
                    f"{name}: {table} has a local dependency: "
                    f"{dependency} {spec}"
                )
    digest = base64.b64encode(hashlib.sha512(raw).digest()).decode("ascii")
    return f"sha512-{digest}"


def published_hash(npm_url, name, version, token_file):
    def integrity_in(raw):
        published = json.loads(raw)["versions"].get(version)
        return None if published is None else published["dist"]["integrity"]

    url = npm_url + urllib.parse.quote(name, safe="@")
    return read_registry(url, token_file, integrity_in)
