#!/usr/bin/env python3
"""Read the packages of a release from Git, archives and the registry."""

import argparse
import contextlib
import functools
import json
import pathlib
import re
import subprocess
import sys
import types
import typing

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import release_crates
import release_npm
from release_common import ManifestFault

IDENTIFIER = r"(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)"
NUMBERS = r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
VERSION = re.compile(
    rf"{NUMBERS}(?:-({IDENTIFIER}(?:\.{IDENTIFIER})*))?", re.ASCII
)
RELEASE_TAG = re.compile(f"v{NUMBERS}", re.ASCII)
KINDS = {"npm": release_npm, "cargo": release_crates}


def version_key(version):
    match = VERSION.fullmatch(version)
    if match is None:
        raise ManifestFault(f"not a version for a release: {version}")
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


def git_lines(*arguments):
    return run_git(*arguments).decode("ascii", "replace").splitlines()


@functools.cache
def read_manifests(commit, manifest_name):
    listing = run_git("ls-tree", "-r", "-z", "--full-tree", commit)
    file_name = manifest_name.encode("ascii")
    paths, ids = [], []
    for entry in filter(None, listing.split(b"\0")):
        details, _, path = entry.partition(b"\t")
        _, kind, object_id = details.split(b" ")
        if kind == b"blob" and path.rsplit(b"/", 1)[-1] == file_name:
            paths.append(path.decode("utf-8", errors="surrogateescape"))
            ids.append(object_id)
    answer = run_git("cat-file", "--batch", data=b"".join(i + b"\n" for i in ids))
    manifests = {}
    offset = 0
    for path in paths:
        header_end = answer.index(b"\n", offset)
        header = answer[offset:header_end].split(b" ")
        if len(header) != 3:
            raise SystemExit(f"cannot read {path} of commit {commit}")
        size = int(header[2])
        start = header_end + 1
        manifests[path] = answer[start : start + size]
        offset = start + size + 1
    return manifests


class PackageKind(typing.NamedTuple):
    name: str
    module: types.ModuleType
    registry: str

    def manifests_of(self, commit):
        return read_manifests(commit, self.module.MANIFEST_NAME)

    def packages_of(self, commit):
        manifests = self.manifests_of(commit)
        return list(self.module.packages_in(manifests, self.registry))


def find_kind(args):
    registries = {"npm": args.npm_url, "cargo": args.cargo_registry}
    kinds = [
        PackageKind(name, module, registries[name])
        for name, module in KINDS.items()
    ]
    found, faults = [], []
    for kind in kinds:
        try:
            if kind.packages_of(args.commit):
                found.append(kind)
        except ManifestFault as fault:
            faults.append(fault)
    if len(found) > 1:
        raise SystemExit("npm packages and crates in one repository")
    if faults and not found:
        raise faults[0]
    return found[0] if found else None


def common_version(commit, kind):
    versions = {}
    for path, _, version in kind.packages_of(commit):
        versions.setdefault(version, path)
    if not versions:
        raise ManifestFault(f"no package for {kind.registry} in {commit}")
    if len(versions) > 1:
        found = ", ".join(f"{path} {v}" for v, path in versions.items())
        raise ManifestFault(f"packages with different versions: {found}")
    version = next(iter(versions))
    version_key(version)
    return version


def has_version(commit, kind, version):
    try:
        return {v for _, _, v in kind.packages_of(commit)} == {version}
    except ManifestFault:
        return False


def find_release_commit(commit, kind, version):
    history = git_lines(
        "rev-list",
        "--topo-order",
        "--parents",
        commit,
        "--",
        f":(top,glob)**/{kind.module.MANIFEST_NAME}",
    )
    parents = {}
    for line in history:
        child, *rest = line.split(" ")
        parents[child] = rest
    current = next(iter(parents))
    while True:
        older = next(
            (p for p in parents[current] if has_version(p, kind, version)),
            None,
        )
        if older is None:
            return current
        current = older


def build_folder(commit, kind):
    paths = [path for path, _, _ in kind.packages_of(commit)]
    for path in paths:
        if not path.isprintable():
            raise ManifestFault(f"unsupported path: {path!r}")
    return kind.module.build_folder(kind.manifests_of(commit), paths)


def print_packages(kind, version, commit, source, scope):
    folders = [build_folder(each, kind) for each in (commit, source)]
    print(kind.name, version, source, *folders, sep="\t")
    for path, name, _ in kind.packages_of(source):
        kind.module.refuse_name(path, name, scope)
        print(f"{name}\t{path}")


def print_release(args):
    kind = find_kind(args)
    if kind is None:
        return
    version = common_version(args.commit, kind)
    release_commit = find_release_commit(args.commit, kind, version)
    print_packages(kind, version, args.commit, release_commit, args.scope)


def print_last_release_tag(args):
    names = git_lines(
        "for-each-ref",
        f"--merged={args.commit}",
        "--format=%(refname:strip=2)",
        "refs/tags",
    )
    tags = list(filter(RELEASE_TAG.fullmatch, names))
    if not tags:
        return
    commits = git_lines(
        "rev-parse", *(f"refs/tags/{tag}^{{commit}}" for tag in tags)
    )
    latest_commits = git_lines("merge-base", "--independent", *commits)
    _, tag, commit = max(
        (version_key(tag[1:]), tag, commit)
        for tag, commit in zip(tags, commits, strict=True)
        if commit in latest_commits
    )
    print(tag, commit, sep="\t")


def merges_with_older_parents(last_commit, commit):
    history = git_lines(
        "rev-list",
        "--topo-order",
        "--reverse",
        "--parents",
        f"{last_commit}..{commit}",
    )
    later = {last_commit}
    merges = []
    for line in history:
        child, *parents = line.split(" ")
        later_parents = [parent for parent in parents if parent in later]
        if later_parents:
            later.add(child)
            if later_parents != parents:
                merges.append((child, *later_parents))
        elif len(parents) < 2:
            return None
    return merges


def print_comparable_crates(args):
    kind = PackageKind("cargo", release_crates, args.cargo_registry)
    commits = (args.last_commit, args.commit)
    merges = merges_with_older_parents(*commits)
    if merges is None:
        return
    try:
        versions = [common_version(each, kind) for each in commits]
        last_folder, folder = (build_folder(each, kind) for each in commits)
    except ManifestFault:
        return
    path_of = {name: path for path, name, _ in kind.packages_of(args.commit)}
    moved = any(
        path_of.get(name, path) != path
        for path, name, _ in kind.packages_of(args.last_commit)
    )
    if last_folder == folder and not moved:
        print(*versions, folder, next(iter(path_of.values())), sep="\t")
        for merge in merges:
            print(*merge)


def print_raised_version(args):
    kind = find_kind(args)
    before = common_version(args.commit, kind)
    after = common_version(args.tree, kind)
    if version_key(after) <= version_key(before):
        raise SystemExit(
            f"{after} is not above the current version {before}. The version "
            "tool found no change of a crate since the last release tag. For "
            "the first release, crates that were not compared or only new, "
            "renamed or removed crates, name the next version yourself"
        )
    print_packages(kind, after, args.commit, args.tree, args.scope)


def read_file_in(folder, path):
    file = pathlib.Path(folder, path)
    return file.read_bytes() if file.is_file() else None


def print_highest_version(args):
    read = functools.partial(read_file_in, args.folder)
    found = []
    for path in args.manifests:
        with contextlib.suppress(ManifestFault):
            version = KINDS[args.kind].version_at(read, path)
            if version is not None:
                found.append((version_key(version), version))
    if found:
        print(max(found)[1])


def refuse_lower_version(args):
    version, selected = version_key(args.version), version_key(args.selected)
    if version[0] < selected[0]:
        raise SystemExit(
            f"version {args.version} is lower than {args.selected}, the one "
            "that the version tool selects before the release commit. Run the "
            "tool again on the default branch and release its version"
        )


def refuse_other_sources(args):
    release_crates.refuse_other_sources(
        json.loads(args.metadata.read_bytes()),
        args.tree.read_text(encoding="utf-8"),
        args.registry,
        args.index_url,
    )


def print_packed_hash(args):
    module = KINDS[args.kind]
    print(module.hash_of_packed(args.archive, args.name, args.version))


def print_registry_state(args):
    published_hash = KINDS[args.kind].published_hash(
        args.registry_url, args.name, args.version, args.token_file
    )
    if published_hash is None:
        print("absent")
    elif args.hash in ("", published_hash):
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
    release.add_argument("cargo_registry")
    release.add_argument("scope")
    release.set_defaults(run=print_release)

    last_tag = commands.add_parser(
        "last-release-tag", help="print the last release tag and its commit"
    )
    last_tag.add_argument("commit")
    last_tag.set_defaults(run=print_last_release_tag)

    comparable = commands.add_parser(
        "comparable-crates",
        help="print the versions of the crates in two commits, their folder "
        "and one manifest, then each merge between them that has older "
        "parents, with its other parents. Print nothing when the version tool "
        "cannot compare the crates",
    )
    comparable.add_argument("last_commit")
    comparable.add_argument("commit")
    comparable.add_argument("cargo_registry")
    comparable.set_defaults(run=print_comparable_crates)

    raised = commands.add_parser(
        "raised-version", help="print the version and the packages of a tree"
    )
    raised.add_argument("commit")
    raised.add_argument("npm_url")
    raised.add_argument("cargo_registry")
    raised.add_argument("scope")
    raised.add_argument("tree")
    raised.set_defaults(run=print_raised_version)

    highest = commands.add_parser(
        "highest-version", help="print the highest version of the manifests"
    )
    highest.add_argument("kind", choices=KINDS)
    highest.add_argument("folder")
    highest.add_argument("manifests", nargs="+")
    highest.set_defaults(run=print_highest_version)

    refuse_lower = commands.add_parser(
        "refuse-lower", help="fail for a version below the selected one"
    )
    refuse_lower.add_argument("version")
    refuse_lower.add_argument("selected")
    refuse_lower.set_defaults(run=refuse_lower_version)

    refuse_sources = commands.add_parser(
        "refuse-other-sources",
        help="fail when the crates use one that consumers do not get. Read "
        "the output of cargo metadata and of cargo tree for the crates",
    )
    refuse_sources.add_argument("registry")
    refuse_sources.add_argument("index_url")
    refuse_sources.add_argument("metadata", type=pathlib.Path)
    refuse_sources.add_argument("tree", type=pathlib.Path)
    refuse_sources.set_defaults(run=refuse_other_sources)

    packed = commands.add_parser(
        "packed-hash", help="check a packed package and print its hash"
    )
    packed.add_argument("kind", choices=KINDS)
    packed.add_argument("archive")
    packed.add_argument("name")
    packed.add_argument("version")
    packed.set_defaults(run=print_packed_hash)

    state = commands.add_parser(
        "registry-state", help="print absent, published or different"
    )
    state.add_argument("--token-file", required=True)
    state.add_argument("--hash", default="")
    state.add_argument("kind", choices=KINDS)
    state.add_argument("registry_url")
    state.add_argument("name")
    state.add_argument("version")
    state.set_defaults(run=print_registry_state)
    return parser.parse_args(argv)


def main():
    args = parse_args(sys.argv[1:])
    args.run(args)


if __name__ == "__main__":
    main()
