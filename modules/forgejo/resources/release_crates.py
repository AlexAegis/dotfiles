"""Read the crates of a release from manifests, cargo and the index."""

import functools
import hashlib
import json
import pathlib
import posixpath
import re
import tomllib

from release_common import ManifestFault, read_registry

MANIFEST_NAME = "Cargo.toml"
CRATE_NAME = re.compile(r"[A-Za-z][A-Za-z0-9_-]*", re.ASCII)
TREE_LINE = re.compile(
    r"(\d+)([\w-]+) v[\w.+-]+(?: \(proc-macro\))?(?: \((.+)\))?"
)
SOURCE_ADVICE = (
    "Release each crate of this repository that consumers need, and name its "
    "version and this registry in the dependency. Depend on a published "
    "version of each other crate, without [patch] or [replace]"
)


def as_table(value):
    return value if isinstance(value, dict) else {}


@functools.cache
def parse_manifest(raw):
    return tomllib.loads(raw.decode("utf-8"))


def read_manifest(read, path):
    raw = read(path)
    if raw is None:
        return {}
    try:
        return parse_manifest(raw)
    except ValueError as error:
        raise ManifestFault(f"cannot read {path}: {error}") from error


def workspace_manifest(read, path):
    manifest = read_manifest(read, path)
    if "workspace" in manifest:
        return path
    folder = posixpath.dirname(path)
    named_folder = as_table(manifest.get("package")).get("workspace")
    if isinstance(named_folder, str):
        return posixpath.normpath(
            posixpath.join(folder, named_folder, MANIFEST_NAME)
        )
    while folder:
        folder = posixpath.dirname(folder)
        candidate = posixpath.join(folder, MANIFEST_NAME)
        if "workspace" in read_manifest(read, candidate):
            return candidate
    return path


def package_value(read, path, key):
    value = as_table(read_manifest(read, path).get("package")).get(key)
    if as_table(value).get("workspace") is not True:
        return value
    root = read_manifest(read, workspace_manifest(read, path))
    inherited = as_table(as_table(root.get("workspace")).get("package"))
    return inherited.get(key)


def version_at(read, path):
    if read(path) is None:
        return None
    version = package_value(read, path, "version")
    if not isinstance(version, str):
        raise ManifestFault(f"no version in {path}")
    return version


def refuse_version_beside_others(read, path):
    root = read_manifest(read, workspace_manifest(read, path))
    package = as_table(read_manifest(read, path).get("package"))
    if "workspace" in root and isinstance(package.get("version"), str):
        raise ManifestFault(
            f"{path}: a version of its own. All crates of a repository take "
            "it from one workspace: version.workspace = true"
        )


def packages_in(manifests, registry):
    for path, raw in manifests.items():
        if b"publish" not in raw:
            continue
        publish = package_value(manifests.get, path, "publish")
        if not isinstance(publish, list) or registry not in publish:
            continue
        if publish != [registry]:
            raise ManifestFault(f"{path}: publish names more than {registry}")
        refuse_version_beside_others(manifests.get, path)
        name = package_value(manifests.get, path, "name")
        yield path, name, version_at(manifests.get, path)


def refuse_name(path, name, _scope):
    if not isinstance(name, str) or not CRATE_NAME.fullmatch(name):
        raise SystemExit(f"{path}: not a crate name: {name}")


def build_folder(manifests, paths):
    roots = {workspace_manifest(manifests.get, path) for path in paths}
    if len(roots) > 1:
        found = ", ".join(sorted(roots))
        raise ManifestFault(f"crates in different workspaces: {found}")
    return posixpath.dirname(roots.pop()) or "."


def refuse_source(user, used, source):
    place = "a path" if source.startswith("/") else source
    raise SystemExit(
        f"{user} uses {used} from {place}, but consumers get the published "
        f"crate of that name. {SOURCE_ADVICE}"
    )


def refuse_siblings_without_registry(package, index_url, released_folders):
    for each in package["dependencies"]:
        is_sibling = each.get("path") in released_folders
        if (
            is_sibling
            and each["kind"] != "dev"
            and each["registry"] != index_url
        ):
            refuse_source(package["name"], each["name"], each["path"])


def read_tree(tree):
    for line in filter(None, tree.splitlines()):
        entry = TREE_LINE.fullmatch(line.removesuffix(" (*)"))
        if entry is None:
            raise SystemExit(
                f"unknown line in the output of cargo tree: {line}"
            )
        yield int(entry[1]), entry[2], entry[3]


def refuse_unpublished_crates(crates, released_folders):
    users = {}
    for depth, name, source in crates:
        users[depth] = name
        is_published = source is None or source.startswith("registry `")
        if not is_published and source not in released_folders:
            refuse_source(users[depth - 1], name, source)


def refuse_hidden_patches(root, own_registry, crate_names, released_folders):
    manifest = parse_manifest(root.read_bytes())
    tables = {**as_table(manifest.get("patch")), None: manifest.get("replace")}
    for patched_source, patches in tables.items():
        for key, value in as_table(patches).items():
            patch = as_table(value)
            name = patch.get("package", key)
            if "path" in patch:
                folder = posixpath.normpath(root.parent / patch["path"])
                is_hidden = (
                    folder in released_folders
                    and patched_source not in own_registry
                )
            else:
                is_hidden = "git" not in patch and name in crate_names
            if is_hidden:
                refuse_source("the workspace", name, "[patch] or [replace]")


def refuse_other_sources(metadata, tree, registry, index_url):
    packages = [
        each for each in metadata["packages"] if each["publish"] == [registry]
    ]
    folders = {posixpath.dirname(each["manifest_path"]) for each in packages}
    for package in packages:
        refuse_siblings_without_registry(package, index_url, folders)
    crates = list(read_tree(tree))
    if {source for depth, _, source in crates if depth == 0} != folders:
        raise SystemExit("cannot find the crates in the output of cargo tree")
    refuse_unpublished_crates(crates, folders)
    root = pathlib.Path(metadata["workspace_root"], MANIFEST_NAME)
    names = {name for _, name, _ in crates}
    refuse_hidden_patches(root, {registry, index_url}, names, folders)


def hash_of_packed(archive, _name, _version):
    return hashlib.sha256(pathlib.Path(archive).read_bytes()).hexdigest()


def index_path(name):
    lower = name.lower()
    if len(lower) < 3:
        return f"{len(lower)}/{lower}"
    if len(lower) == 3:
        return f"3/{lower[0]}/{lower}"
    return f"{lower[:2]}/{lower[2:4]}/{lower}"


def published_hash(index_url, name, version, token_file):
    def checksum_in(raw):
        entries = (json.loads(line) for line in raw.splitlines() if line)
        return next(
            (entry["cksum"] for entry in entries if entry["vers"] == version),
            None,
        )

    url = index_url.removeprefix("sparse+") + index_path(name)
    return read_registry(url, token_file, checksum_in)
