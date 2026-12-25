#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

real_cargo=$(command -v cargo) || {
	if [ -n "${CI:-}" ]; then
		printf 'FAIL: cargo missing (required in CI)\n'
		exit 1
	fi
	printf 'skipped: no cargo\n'
	exit 0
}

crate_index=sparse+http://localhost:3300/api/packages/packages/cargo/
other_index=sparse+https://other.test/index/
cargo_home=$scratch/cargo-home
workspace=$scratch/workspace
step_folder=$scratch/step
cargo_calls=$scratch/cargo-calls
published='but consumers get the published crate of that name'
patched_helper='[patch.crates-io]
helper = { path = "vendor/helper" }'

write_crate() {
	mkdir -p "$1/src" || exit 1
	printf '[package]\nname = "%s"\nversion = "%s"\nedition = "2024"\n%s\n' \
		"$2" "$3" "$4" >"$1/Cargo.toml"
	: >"$1/src/${5:-lib.rs}"
}

write_published_crate() {
	write_crate "$cargo_home/published/$1-$2" "$1" "$2" "$3"
	printf '{"files":{},"package":"%064d"}\n' 0 \
		>"$cargo_home/published/$1-$2/.cargo-checksum.json"
}

write_registries() {
	mkdir -p "$cargo_home" || exit 1
	cat >"$cargo_home/config.toml" <<EOF || exit 1
[registries.private]
index = "$crate_index"
[registries.other]
index = "$other_index"
[source.crates-io]
replace-with = "published"
[source.private]
registry = "$crate_index"
replace-with = "published"
[source.other]
registry = "$other_index"
replace-with = "published"
[source.published]
directory = "$cargo_home/published"
EOF
	write_published_crate base 0.9.0 ''
	write_published_crate base 1.0.0 ''
	write_published_crate helper 0.1.0 ''
	write_published_crate helper 0.1.5+fixed ''
	write_published_crate user_of_base 0.1.0 '[dependencies]
base = "1.0"'
	write_published_crate user_of_helper 0.1.0 '[features]
more = ["dep:helper"]
[dependencies]
helper = { version = "0.1.0", optional = true }'
	write_published_crate private_user 0.1.0 "[dependencies]
base = { version = \"0.9\", registry-index = \"$crate_index\" }"
	write_published_crate other-name 0.1.0 '[lib]
name = "name_in_code"
proc-macro = true'
}

write_cargo_without_packing() {
	mkdir "$scratch/bin" || exit 1
	cat >"$scratch/bin/cargo" <<EOF || exit 1
#!/bin/sh
printf '%s\\n' "\$*" >>"$cargo_calls"
[ "\$1" = package ] || exec "$real_cargo" "\$@"
EOF
	chmod +x "$scratch/bin/cargo" || exit 1
}

write_member() {
	write_crate "$workspace/crates/$1" "$1" 1.0.0 "publish = [\"private\"]
$2"
}

write_unreleased_member() {
	write_crate "$workspace/crates/tool" tool 1.0.0 "$1"
}

start_workspace() {
	rm -rf -- "${workspace:?}"
	mkdir -p "$workspace" || exit 1
	printf '[workspace]\nresolver = "3"\nmembers = ["crates/*"]\n%s\n%s\n' \
		'exclude = ["vendor"]' "${1:-}" >"$workspace/Cargo.toml"
	write_crate "$workspace/vendor/helper" helper 0.1.0 ''
	write_crate "$workspace/vendor/program" program 0.1.0 '' main.rs
	write_member base ''
}

pack_workspace() (
	aegis_forgejo_library_dir=$forgejo_resources
	aegis_forgejo_release_network_seconds=60
	aegis_forgejo_release_work_seconds=600
	client_error() {
		printf '%s\n' "$1" >&2
	}
	# shellcheck source=../modules/forgejo/resources/release-runner.sh
	. "$forgejo_resources/release-runner.sh"
	# shellcheck source=../modules/forgejo/resources/release-crates.sh
	. "$forgejo_resources/release-crates.sh"
	record_archive() {
		:
	}
	release_dir=$step_folder
	version=1.0.0
	cargo_registry=private
	cargo_index_url=$crate_index
	export "CARGO_HOME=$cargo_home" "PATH=$scratch/bin:$PATH"
	pack_crates_in "$workspace" "$@"
)

commit_fork() {
	fork=$workspace/vendor/helper
	run_isolated_git -C "$fork" init -q -b main || exit 1
	run_isolated_git -C "$fork" add --all || exit 1
	run_isolated_git -C "$fork" commit -q -m fork || exit 1
}

lock_workspace() {
	rm -rf -- "${step_folder:?}"
	mkdir "$step_folder" || exit 1
	printf '%s\tcrates/%s/Cargo.toml\n' base base user user \
		>"$step_folder/packages"
	run_in_dir "$workspace" env "CARGO_HOME=$cargo_home" \
		"$real_cargo" generate-lockfile --quiet || exit 1
	run_isolated_git -C "$workspace" init -q || exit 1
	run_isolated_git -C "$workspace" add Cargo.lock || exit 1
}

expect_accepted() {
	lock_workspace
	expect_status 0 "$1: accepted" pack_workspace
}

expect_refused() {
	lock_workspace
	expect_status 1 "$1: refused" pack_workspace
	expect "$1: reason" output_has "$2"
}

test_published_dependencies() {
	start_workspace '[workspace.dependencies]
base = { path = "./crates/base/", version = "1.0.0", registry = "private" }'
	write_member base '[dependencies]
helper = "0.1"
[dev-dependencies]
user = { path = "../user" }'
	write_member user '[features]
more = ["dep:rarely"]
[dependencies]
base = { workspace = true }
new-name = { package = "helper", version = "0.1.0", registry = "private" }
other-name = "0.1"
other-macro = { package = "other-name", version = "0.1", registry = "private" }
private_user = { version = "0.1", registry = "private" }
rarely = { package = "user_of_helper", version = "0.1", optional = true }
[build-dependencies]
for-builds = { package = "helper", version = "0.1", registry = "other" }
[target."cfg(windows)".dependencies]
helper = "=0.1.0"
[dev-dependencies]
base = { path = "../base" }
public-base = { package = "base", version = "=1.0.0" }'
	expect_accepted 'dependencies from three registries and a sibling'
	expect 'each crate is packed' test "$(tail -n 1 "$cargo_calls")" = \
		'package --locked -p base -p user'
	expect_status 0 'the options of the caller are accepted' \
		pack_workspace --allow-dirty
	expect 'the crates are packed with the options of the caller' test \
		"$(tail -n 1 "$cargo_calls")" = \
		'package --locked --allow-dirty -p base -p user'
}

test_siblings() {
	start_workspace
	write_member user '[dependencies]
base = { path = "../base", version = "1.0.0" }'
	expect_refused 'a sibling without a registry' \
		"user uses base from a path, $published. Release each crate of this repository"
	write_member user '[dependencies]
base = { path = "../base", version = "1.0.0", registry = "other" }'
	expect_refused 'a sibling with another registry' \
		"user uses base from a path, $published"
	write_member user '[dependencies]
base = { path = "../base", version = "1.0.0", registry = "private" }
[build-dependencies]
base = { path = "../base", version = "1.0.0" }'
	expect_refused 'a sibling without a registry in one of two tables' \
		"user uses base from a path, $published"
	write_unreleased_member ''
	write_member user '[dependencies]
tool = { path = "../tool", version = "1.0.0", registry = "private" }'
	expect_refused 'a member that is not released' \
		"user uses tool from a path, $published"
}

test_forks() {
	fork='path = "../../vendor/helper", version = "0.1.0"'
	from_a_path="user uses helper from a path, $published"
	start_workspace
	for table in dependencies build-dependencies \
		'target."cfg(windows)".dependencies'; do
		write_member user "[$table]
helper = { $fork }"
		expect_refused "a fork in [$table]" "$from_a_path"
	done
	write_member user "[dependencies]
helper = { $fork, optional = true, registry = \"private\" }"
	expect_refused 'an optional fork with this registry' "$from_a_path"
	write_member user "[dependencies]
helper = { $fork }
original = { package = \"helper\", version = \"0.1.5\", optional = true }"
	expect_refused 'a fork beside the published crate' "$from_a_path"
	write_member user '[dependencies]
original = { package = "helper", version = "=0.1.0", optional = true }
[dev-dependencies]
helper = { path = "../../vendor/helper" }'
	expect_accepted 'a fork only for tests, beside the published crate'
	write_member user '[dependencies]
program = { path = "../../vendor/program", version = "0.1.0", registry = "private" }'
	expect_refused 'a program as a dependency' \
		"user uses program from a path, $published"
	write_member base "[dependencies]
helper = { $fork }"
	write_member user '[dependencies]
base = { path = "../base", version = "1.0.0", registry = "private" }'
	expect_refused 'a fork in a sibling' \
		"base uses helper from a path, $published"
	expect 'a fork in a sibling: advice' output_has \
		'Depend on a published version of each other crate, without [patch] or [replace]'
}

test_fork_from_git() {
	start_workspace
	commit_fork
	write_member user "[dependencies]
helper = { git = \"file://$fork\", version = \"0.1.0\", registry = \"private\" }"
	expect_refused 'a fork from Git' \
		"user uses helper from file://$fork#"
}

test_patches() {
	start_workspace '[replace]
"helper:0.1.0" = { path = "vendor/helper" }'
	write_member user '[dependencies]
helper = "=0.1.0"'
	expect_refused 'a replaced dependency' \
		"user uses helper from a path, $published"
	start_workspace "$patched_helper"
	for table in dependencies build-dependencies \
		'target."cfg(windows)".dependencies'; do
		write_member user "[$table]
helper = \"0.1.0\""
		expect_refused "a patched dependency in [$table]" \
			"user uses helper from a path, $published"
	done
	write_member user '[dependencies]
helper = { version = "0.1.0", optional = true }
[dev-dependencies]
helper = "0.1.0"'
	expect_refused 'a patched optional dependency that the tests use too' \
		"user uses helper from a path, $published"
	write_member user '[dependencies]
user_of_helper = { version = "0.1", features = ["more"] }
other-name = "0.1"'
	expect_refused 'a patched dependency of a dependency' \
		"user_of_helper uses helper from a path, $published"
	start_workspace '[patch.private]
base = { path = "vendor/older" }'
	write_crate "$workspace/vendor/older" base 0.9.0 ''
	write_member user '[dependencies]
base = { path = "../base", version = "1.0.0", registry = "private" }
older = { package = "base", version = "0.9", registry = "private" }'
	expect_refused 'a patched older version of a sibling' \
		"user uses base from a path, $published"
}

test_patches_from_registries() {
	for patch in 'helper = { version = "=0.1.5", registry = "private" }' \
		'renamed = { package = "helper", version = "=0.1.5", registry = "private" }'; do
		start_workspace "[patch.crates-io]
$patch"
		write_member user '[dependencies]
user_of_helper = { version = "0.1", features = ["more"] }'
		expect_refused "a patch from another registry: $patch" \
			"the workspace uses helper from [patch] or [replace], $published"
	done
	start_workspace '[patch.private]
helper = "=0.1.5"'
	write_member user '[dependencies]
helper = { version = "0.1", registry = "private" }'
	expect_refused 'a patch from crates.io' \
		"the workspace uses helper from [patch] or [replace], $published"
	write_member user ''
	write_unreleased_member '[dependencies]
helper = { version = "0.1", registry = "private" }'
	expect_accepted 'a patch from crates.io for a member that is not released'
}

test_patches_beside_the_release() {
	start_workspace "$patched_helper"
	write_member user '[dependencies]
user_of_helper = "0.1"'
	write_unreleased_member '[dependencies]
helper = "0.1.0"
user_of_helper = { version = "0.1", features = ["more"] }'
	expect_accepted 'a patch for a member that is not released'
	for source in 'path = "vendor/helper"' \
		"git = \"file://$workspace/vendor/helper\""; do
		start_workspace "[patch.crates-io]
helper = { $source }"
		commit_fork
		write_member user '[dependencies]
helper = { version = "=0.1.0", registry = "other" }
user_of_helper = "0.1"
[dev-dependencies]
user_of_helper = { version = "0.1", features = ["more"] }'
		expect_accepted "a patch for a feature that only the tests use: $source"
	done
}

test_patches_by_the_release() {
	for place in private "\"$crate_index\""; do
		start_workspace "[patch.$place]
base = { path = \"crates/base\" }"
		write_member user '[dependencies]
base = { version = "1.0.0", registry = "private" }'
		expect_accepted "a released crate in the place of its last release: $place"
	done
	for patch in '[patch.crates-io]
base = { path = "vendor/../crates/base" }' '[replace]
"base:1.0.0" = { path = "crates/base" }'; do
		start_workspace "$patch"
		write_member user '[dependencies]
user_of_base = "0.1"'
		expect_refused "a released crate in the place of a public one: $patch" \
			"from [patch] or [replace], $published"
	done
}

compare_saved() {
	python3 -I "$forgejo_resources/release-files.py" refuse-other-sources \
		private "$crate_index" "$step_folder/metadata" "$step_folder/tree"
}

test_unexpected_output() {
	start_workspace
	write_member base '[dependencies]
helper = "0.1"'
	write_member user '[dependencies]
base = { path = "../base", version = "1.0.0", registry = "private" }'
	export CARGO_TERM_COLOR=always
	expect_accepted 'the settings of a user who wants colors'
	unset CARGO_TERM_COLOR
	start_workspace
	write_member user '[dependencies]
helper = "0.1"'
	expect_accepted 'a crate with one dependency'
	/usr/bin/cp "$step_folder/tree" "$step_folder/right-tree" || exit 1
	for change in 's/^0/1/' 's/ v/ /' 's/^0user .*//' 's/ (.*//' \
		's/^1helper .*/1helper/' 's/^1helper .*/& [path]/' d; do
		sed "$change" "$step_folder/right-tree" >"$step_folder/tree"
		expect_status 1 "other output of cargo tree is refused: $change" \
			compare_saved
		expect 'other output of cargo tree: reason' \
			output_has 'in the output of cargo tree'
	done
}

write_registries
write_cargo_without_packing
test_published_dependencies
test_siblings
test_forks
test_fork_from_git
test_patches
test_patches_from_registries
test_patches_beside_the_release
test_patches_by_the_release
test_unexpected_output
finish_tests
