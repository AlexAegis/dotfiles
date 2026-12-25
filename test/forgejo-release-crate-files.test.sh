#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-release-files-helpers.sh
. "$(dirname -- "$0")/forgejo-release-files-helpers.sh"

read_project() {
	release_files release "$project_commit" "$npm_url" "${1-private}" @priv
}

expect_packages() {
	expect_status 0 "$1 is read" read_project
	expect "$1: packages" test "$(tr '\t' ' ' <"$command_output" |
		paste -sd ,)" = "$2"
}

expect_fault() {
	expect_status 1 "$1 is refused" read_project
	expect "$1: reason" output_has "$2"
}

test_single_crate() {
	start_project
	write_manifest Cargo.toml <<'EOF'
[package]
name = "single"
version = "0.1.0"
publish = ["private"]
EOF
	commit_project
	expect_packages 'a single crate' \
		"cargo 0.1.0 $project_commit . .,single Cargo.toml"
	for publish in 'false' 'true' '[]' '["crates-io"]' '["privates"]'; do
		sed "s/^publish = .*/publish = $publish/" "$project/Cargo.toml" \
			>"$scratch/manifest"
		cp -- "$scratch/manifest" "$project/Cargo.toml" || exit 1
		commit_project
		expect_packages "a crate with publish = $publish" ''
	done
	sed '/^publish/d' "$project/Cargo.toml" >"$scratch/manifest"
	cp -- "$scratch/manifest" "$project/Cargo.toml" || exit 1
	commit_project
	expect_packages 'a crate without publish' ''
	printf 'publish = [""]\n' >>"$project/Cargo.toml"
	commit_project
	expect_status 0 'a machine without a cargo registry reads a crate' \
		read_project ''
}

test_workspace() {
	start_project
	write_workspace '' 0.1.0
	write_member crates/one
	write_member crates/deep/er/two
	write_manifest crates/helper/Cargo.toml <<'EOF'
[package]
name = "helper"
version = "9.0.0"
publish = false
EOF
	commit_project
	raising_commit=$project_commit
	expect_packages 'a workspace' \
		"cargo 0.1.0 $raising_commit . .,two crates/deep/er/two/Cargo.toml,one crates/one/Cargo.toml"
	printf '[dependencies]\n' >>"$project/crates/one/Cargo.toml"
	commit_project
	mkdir -p "$project/rust" || exit 1
	mv -- "$project/Cargo.toml" "$project/crates" "$project/rust/" || exit 1
	commit_project
	expect_packages 'a workspace that moved after its release commit' \
		"cargo 0.1.0 $raising_commit rust .,two crates/deep/er/two/Cargo.toml,one crates/one/Cargo.toml"
	write_workspace rust/ 0.2.0
	commit_project
	expect_packages 'a version raised in the root manifest' \
		"cargo 0.2.0 $project_commit rust rust,two rust/crates/deep/er/two/Cargo.toml,one rust/crates/one/Cargo.toml"

	start_project
	write_manifest root/Cargo.toml <<'EOF'
[workspace]
members = ["../beside"]

[workspace.package]
version = "0.3.0"
publish = ["private"]

[package]
name = "root"
version.workspace = true
publish.workspace = true
EOF
	write_member beside
	printf 'workspace = "../root"\n' >>"$project/beside/Cargo.toml"
	commit_project
	expect_packages 'a workspace whose root is a crate beside its member' \
		"cargo 0.3.0 $project_commit root root,beside beside/Cargo.toml,root root/Cargo.toml"
}

test_faults() {
	start_project
	write_workspace '' 0.1.0
	write_member crates/one
	write_manifest crates/two/Cargo.toml <<'EOF'
[package]
name = "two"
version = "0.2.0"
publish = ["private"]
EOF
	commit_project
	expect_fault 'a crate of a workspace with a version of its own' \
		'crates/two/Cargo.toml: a version of its own. All crates of a repository take it from one workspace: version.workspace = true'
	mkdir -p "$project/crates/three" || exit 1
	sed 's/two/three/; s/0\.2\.0/0.1.0/' "$project/crates/two/Cargo.toml" \
		>"$project/crates/three/Cargo.toml"
	mv -- "$project/Cargo.toml" "$scratch/workspace.toml" || exit 1
	rm -r -- "$project/crates/one" || exit 1
	commit_project
	expect_fault 'two crates with different versions' \
		'packages with different versions: crates/three/Cargo.toml 0.1.0, crates/two/Cargo.toml 0.2.0'
	mv -- "$scratch/workspace.toml" "$project/Cargo.toml" || exit 1
	rm -r -- "$project/crates/three" || exit 1
	write_member crates/one
	write_manifest crates/two/Cargo.toml <<'EOF'
[package]
name = "two"
version = "0.1.0"
publish = ["private", "crates-io"]
EOF
	commit_project
	expect_fault 'a crate for two registries' \
		'crates/two/Cargo.toml: publish names more than private'
	write_manifest crates/two/Cargo.toml <<'EOF'
[package]
name = "two"
publish = ["private"]
EOF
	commit_project
	expect_fault 'a crate without a version' 'no version in crates/two/Cargo.toml'
	write_member crates/two
	sed -i 's#^name = .*#name = "t/wo"#' "$project/crates/two/Cargo.toml"
	commit_project
	expect_fault 'a crate with a slash in its name' \
		'crates/two/Cargo.toml: not a crate name: t/wo'
	mv -- "$project/crates/two" "$project/crates/t	wo" || exit 1
	commit_project
	expect_fault 'a folder with a tab in its name' \
		"unsupported path: 'crates/t\\two/Cargo.toml'"
	mv -- "$project/crates/t	wo" "$project/crates/two" || exit 1
	printf '[package\npublish = ["private"]\n' |
		write_manifest crates/two/Cargo.toml
	commit_project
	expect_fault 'a manifest that is no TOML' \
		'cannot read crates/two/Cargo.toml'
	printf '[package\n' | write_manifest crates/two/Cargo.toml
	commit_project
	expect_status 0 'a broken manifest without publish is skipped' read_project
	write_workspace crates/two/ 0.1.0
	write_member crates/two/crates/two
	commit_project
	expect_fault 'crates of two workspaces' \
		'crates in different workspaces: Cargo.toml, crates/two/Cargo.toml'
	rm -r -- "$project/crates/two" || exit 1
	write_manifest web/package.json <<EOF
{ "name": "@priv/web", "version": "0.1.0",
	"publishConfig": { "registry": "$npm_url" } }
EOF
	commit_project
	expect_fault 'a repository with crates and npm packages' \
		'npm packages and crates in one repository'
	npm_commit=$project_commit
	printf '[package\npublish = ["private"]\n' |
		write_manifest crates/one/Cargo.toml
	commit_project
	expect_packages 'npm packages beside a broken template of a crate' \
		"npm 0.1.0 $npm_commit . .,@priv/web web/package.json"
	write_member crates/one
	printf '{ "registry": "%s"\n' "$npm_url" | write_manifest web/package.json
	commit_project
	expect_status 0 'crates beside a broken template of an npm package' \
		read_project
	expect 'crates beside a broken template: kind' output_has 'cargo	0.1.0'
	printf '[package\npublish = ["private"]\n' |
		write_manifest crates/one/Cargo.toml
	commit_project
	expect_fault 'only broken manifests' 'cannot read web/package.json'
}

test_raised_version() {
	start_project
	write_workspace '' 0.2.0
	write_member crates/one
	commit_project
	before_commit=$project_commit
	for raised_version in 0.1.9 0.2.0 0.2.0-beta.1; do
		write_workspace '' "$raised_version"
		commit_project
		expect_status 1 "$raised_version after 0.2.0 is refused" release_files \
			raised-version "$before_commit" "$npm_url" private @priv \
			"$project_commit^{tree}"
		expect "$raised_version after 0.2.0: reason" output_has \
			"$raised_version is not above the current version 0.2.0"
	done
	write_workspace '' 0.3.0-beta.1
	write_member crates/new
	commit_project
	project_tree=$(run_isolated_git -C "$project" rev-parse 'HEAD^{tree}') ||
		exit 1
	expect_status 0 'a version above the current one is read' release_files \
		raised-version "$before_commit" "$npm_url" private @priv "$project_tree"
	expect 'the raised version has the packages of the tree' test \
		"$(tr '\t' ' ' <"$command_output" | paste -sd ,)" = \
		"cargo 0.3.0-beta.1 $project_tree . .,new crates/new/Cargo.toml,one crates/one/Cargo.toml"

	expect 'the highest version of the crates in a folder' test \
		"$(release_files highest-version cargo "$project" \
			crates/one/Cargo.toml crates/missing/Cargo.toml)" = 0.3.0-beta.1
	printf '[package]\nname = "new"\n' | write_manifest crates/new/Cargo.toml
	printf '[package\n' | write_manifest crates/broken/Cargo.toml
	printf '[package]\nversion = "0.1"\n' | write_manifest crates/odd/Cargo.toml
	expect_status 0 'manifests without a version are read' release_files \
		highest-version cargo "$project" crates/missing/Cargo.toml \
		crates/new/Cargo.toml crates/broken/Cargo.toml crates/odd/Cargo.toml
	expect 'manifests without a version have no highest one' test \
		! -s "$command_output"
	expect_status 1 'no version after the version tool is refused' \
		release_files refuse-lower 0.1.0 ''
}

test_index_path() {
	for crate in a:1/a ab:2/ab abc:3/a/abc Abcd:ab/cd/abcd \
		long-name:lo/ng/long-name; do
		expect "the index path of ${crate%%:*}" test "$(python3 -I -B -c '
import sys
sys.path.insert(0, sys.argv[1])
import release_crates
print(release_crates.index_path(sys.argv[2]))
' "$forgejo_resources" "${crate%%:*}")" = "${crate#*:}"
	done
}

test_single_crate
test_workspace
test_faults
test_raised_version
test_index_path
finish_tests
