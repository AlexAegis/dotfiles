#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu
umask 077

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"
# shellcheck source=github-lib.sh
. "$aegis_forgejo_library_dir/github-lib.sh"

quiet_seconds=43200
page_limit=100
parallel_migrations=4
commit_pattern='\A[0-9a-f]{40}(?:[0-9a-f]{24})?\z'
only_name=
credential_source=unit

fail_usage() {
	printf 'Usage: mirror-sync.sh [--only <repository>]\n' >&2
	exit 2
}

case $# in
	0) ;;
	2)
		[ "$1" = --only ] || fail_usage
		aegis_forgejo_valid_repository_name "$2" || fail_usage
		only_name=$2
		credential_source=credstore
		;;
	*) fail_usage ;;
esac

sync_scratch=$(mktemp -d) ||
	aegis_forgejo_fail 'cannot create temporary directory'
trap 'trap "" HUP INT TERM; rm -rf -- "${sync_scratch:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

api_token_file=$sync_scratch/api-token
github_token_file=$sync_scratch/github-token
request_file=$sync_scratch/request
response_file=$sync_scratch/response
raw_list=$sync_scratch/raw-list
organizations=$sync_scratch/organizations
github_repositories=$sync_scratch/github-repositories
forgejo_repositories=$sync_scratch/forgejo-repositories
missing_mirrors=$sync_scratch/missing-mirrors
candidates=$sync_scratch/candidates
source_heads=$sync_scratch/source-heads
lagging=$sync_scratch/lagging

fault_count=0
add_fault() {
	fault_count=$((fault_count + 1))
	aegis_forgejo_error "$1"
}

github_get() {
	: >"$response_file"
	aegis_forgejo_github_request "$1" "$github_token_file" "$response_file"
}

forgejo_get() {
	: >"$response_file"
	aegis_forgejo_api_request GET "$1" "$api_token_file" '' "$response_file"
}

fetch_pages() {
	page_getter=$1
	page_path=$2
	page_number=1
	: >"$raw_list"
	while [ "$page_number" -le "$page_limit" ]; do
		page_code=$("$page_getter" "$page_path&page=$page_number") || page_code=000
		if [ "$page_code" != 200 ] ||
			! page_items=$(jq -rs 'if length == 1 and (.[0] | type) == "array"
				then .[0] | length else error("not a list") end' \
				"$response_file" 2>/dev/null); then
			aegis_forgejo_error \
				"cannot list $page_path&page=$page_number (HTTP $page_code)"
			return 1
		fi
		[ "$page_items" -gt 0 ] || return 0
		jq -c '.[]' "$response_file" >>"$raw_list" || return 1
		page_number=$((page_number + 1))
	done
	aegis_forgejo_error "list exceeds $page_limit pages: $page_path"
	return 1
}

list_organizations() {
	fetch_pages github_get "/user/memberships/orgs?state=active\
&per_page=$aegis_forgejo_github_page_size" || return 1
	jq -er '.organization.login' "$raw_list" >"$organizations" ||
		[ ! -s "$raw_list" ]
}

list_github_repositories() {
	fetch_pages github_get "/user/repos?affiliation=owner&sort=full_name\
&per_page=$aegis_forgejo_github_page_size" || return 1
	jq -s --arg only "$only_name" \
		--arg pattern "$aegis_forgejo_repository_pattern" '
		def matches($expected):
			type == "string" and test("\\A(?:" + $expected + ")\\z");
		map(
			if (.name | matches($pattern) and . != "." and . != "..") and
				(.owner.login | matches("[A-Za-z0-9_-]+")) and
				.full_name == .owner.login + "/" + .name and
				(.clone_url | matches("https?://[^[:space:]]+")) and
				(.default_branch | matches(".+"))
			then {
				key: (.name | ascii_downcase),
				name, full_name, clone_url,
				branch: (.default_branch | @uri),
				pushed: (if .pushed_at then .pushed_at | fromdateiso8601 else 0 end)
			}
			else error("unexpected repository entry: " + (.name | tojson)) end
		) | unique_by(.key) |
		map(select($only == "" or .key == ($only | ascii_downcase)))' \
		"$raw_list" >"$github_repositories"
}

list_forgejo_repositories() {
	fetch_pages forgejo_get \
		"/api/v1/orgs/$mirror_owner/repos?limit=$aegis_forgejo_page_size" ||
		return 1
	jq -s --arg only "$only_name" '
		map({
			key: (.name | ascii_downcase),
			name, mirror,
			complete: (.mirror_interval != "")
		}) | unique_by(.key) |
		map(select($only == "" or .key == ($only | ascii_downcase)))' \
		"$raw_list" >"$forgejo_repositories"
}

migrate_repository() {
	migrate_started=$(date +%s)
	jq -n --arg name "$1" --arg clone_url "$2" --arg owner "$mirror_owner" \
		--arg service "$aegis_forgejo_migrate_service" \
		--rawfile token "$github_token_file" '{
			clone_addr: $clone_url, repo_owner: $owner, repo_name: $name,
			service: $service, auth_token: ($token | rtrimstr("\n")),
			mirror: true, private: true, wiki: true, lfs: true
		}' >"$request_file" || return 1
	: >"$response_file"
	migrate_code=$(
		aegis_forgejo_api_timeout_seconds=$aegis_forgejo_migrate_timeout_seconds
		aegis_forgejo_api_request POST /api/v1/repos/migrate \
			"$api_token_file" "$request_file" "$response_file"
	) || migrate_code=000
	migrate_seconds=$(($(date +%s) - migrate_started))
	if [ "$migrate_code" = 201 ]; then
		printf 'Created mirror: %s/%s (%ss)\n' "$mirror_owner" "$1" \
			"$migrate_seconds"
		return 0
	fi
	migrate_message=$(aegis_forgejo_response_message "$response_file")
	if printf '%s\n' "$migrate_message" | grep -qF -f "$github_token_file"; then
		migrate_message='message withheld: contains the GitHub token'
	fi
	add_fault \
		"cannot mirror $1 after ${migrate_seconds}s (HTTP $migrate_code)${migrate_message:+: $migrate_message}"
}

run_migrate_worker() {
	request_file=$sync_scratch/request-$1
	response_file=$sync_scratch/response-$1
	fault_count=0
	missing_index=0
	while read -r repository_name clone_url; do
		missing_index=$((missing_index + 1))
		(set -C && : >"$sync_scratch/claim-$missing_index") 2>/dev/null || continue
		printf 'Mirroring %s/%s: %s\n' "$missing_index" "$missing_count" \
			"$repository_name"
		migrate_repository "$repository_name" "$clone_url"
	done <"$missing_mirrors"
	[ "$fault_count" -eq 0 ]
}

migrate_missing_mirrors() {
	missing_count=$(wc -l <"$missing_mirrors")
	worker_index=1
	worker_pids=
	while [ "$worker_index" -lt "$parallel_migrations" ] &&
		[ "$worker_index" -lt "$missing_count" ]; do
		run_migrate_worker "$worker_index" &
		worker_pids="$worker_pids $!"
		worker_index=$((worker_index + 1))
	done
	(run_migrate_worker "$worker_index") || fault_count=$((fault_count + 1))
	for worker_pid in $worker_pids; do
		wait "$worker_pid" || fault_count=$((fault_count + 1))
	done
}

list_missing_mirrors() {
	jq -r --slurpfile forgejo "$forgejo_repositories" '
		($forgejo[0] | map(.key)) as $present |
		.[] | select(.key | IN($present[]) | not) | "\(.name) \(.clone_url)"' \
		"$github_repositories" >"$missing_mirrors"
}

read_head() {
	head_code=$("$1" "$2") || head_code=000
	case $head_code in
		200)
			head_commit=$(jq -ers --arg pattern "$commit_pattern" \
				"select(length == 1) | .[0] | $3 |
				select(type == \"string\" and test(\$pattern))" \
				"$response_file" 2>/dev/null)
			;;
		404) head_commit=none ;;
		*) return 1 ;;
	esac
}

read_source_heads() {
	: >"$2"
	while read -r mirror_name source_path branch_path _; do
		if read_head github_get \
			"/repos/$source_path/branches/$branch_path" .commit.sha; then
			printf '%s %s %s %s\n' "$mirror_name" "$source_path" "$branch_path" \
				"$head_commit" >>"$2"
		else
			add_fault "cannot read GitHub head of $source_path (HTTP $head_code)"
		fi
	done <"$1"
}

list_lagging_mirrors() {
	: >"$2"
	while read -r mirror_name source_path branch_path source_head; do
		if ! read_head forgejo_get \
			"/api/v1/repos/$mirror_owner/$mirror_name/branches/$branch_path" \
			.commit.id; then
			add_fault \
				"cannot read mirror head of $mirror_owner/$mirror_name (HTTP $head_code)"
		elif [ "$head_commit" != "$source_head" ]; then
			printf '%s %s %s %s\n' "$mirror_name" "$source_path" "$branch_path" \
				"$source_head" >>"$2"
		fi
	done <"$1"
}

request_syncs() {
	while read -r mirror_name _; do
		sync_code=$(aegis_forgejo_api_request POST \
			"/api/v1/repos/$mirror_owner/$mirror_name/mirror-sync" \
			"$api_token_file" '' "$response_file") || sync_code=000
		if [ "$sync_code" = 200 ]; then
			printf 'Requested sync: %s/%s\n' "$mirror_owner" "$mirror_name"
		else
			add_fault \
				"cannot request sync of $mirror_owner/$mirror_name (HTTP $sync_code)"
		fi
	done <"$1"
}

check_github_credential() {
	github_state=$(aegis_forgejo_check_github_credential \
		"$github_token_file" "$response_file" "$credential_source")
}

wait_for_github() {
	[ "$github_state" = unknown ] || return 0
	printf 'Waiting for GitHub\n'
	github_deadline=$(($(date +%s) + aegis_forgejo_github_wait_seconds))
	while [ "$github_state" = unknown ] &&
		[ "$(date +%s)" -lt "$github_deadline" ]; do
		sleep 5
		check_github_credential
	done
}

[ -n "$only_name" ] || aegis_forgejo_wait_lock || exit 1
aegis_forgejo_load_mirror_instance || exit 1
admin_name=$(aegis_forgejo_require_instance_value ADMIN_NAME) || exit 1
mirror_owner=$(aegis_forgejo_require_instance_value MIRROR_OWNER) || exit 1
aegis_forgejo_wait_healthz || exit 1

api_state=$(aegis_forgejo_check_api_credential "$admin_name" \
	"$api_token_file" "$response_file" "$credential_source")
[ "$api_state" = valid ] ||
	aegis_forgejo_fail "API credential is $api_state: $aegis_forgejo_api_cred_file"
check_github_credential
[ -n "$only_name" ] || wait_for_github
[ "$github_state" = valid ] ||
	aegis_forgejo_fail \
		"GitHub credential is $github_state: $aegis_forgejo_github_cred_file"

if [ -z "$only_name" ]; then
	list_organizations ||
		aegis_forgejo_fail 'cannot read GitHub organization memberships'
	while read -r organization_name; do
		add_fault "organization repositories are not mirrored: $organization_name"
	done <"$organizations"
fi
list_github_repositories ||
	aegis_forgejo_fail 'cannot read GitHub repositories'
list_forgejo_repositories ||
	aegis_forgejo_fail "cannot read Forgejo repositories of $mirror_owner"
[ -z "$only_name" ] || [ "$(jq length "$github_repositories")" -eq 1 ] ||
	aegis_forgejo_fail "no owned GitHub repository named $only_name"

list_missing_mirrors
if [ -s "$missing_mirrors" ]; then
	migrate_missing_mirrors
	list_forgejo_repositories ||
		aegis_forgejo_fail "cannot read Forgejo repositories of $mirror_owner"
	list_missing_mirrors
	while read -r repository_name _; do
		add_fault "missing mirror: $mirror_owner/$repository_name"
	done <"$missing_mirrors"
fi

jq -r '.[] | select(.mirror != true) | .name' "$forgejo_repositories" \
	>"$candidates"
while read -r repository_name; do
	add_fault "not a mirror: $mirror_owner/$repository_name"
done <"$candidates"

jq -r --slurpfile github "$github_repositories" '
	($github[0] | map(.key)) as $sources |
	.[] | select(.mirror == true and (.key | IN($sources[]) | not)) |
	.name' "$forgejo_repositories" >"$candidates"
while read -r repository_name; do
	printf 'Source gone: %s/%s\n' "$mirror_owner" "$repository_name"
done <"$candidates"

jq -r --slurpfile github "$github_repositories" '
	($github[0] | map(.key)) as $sources |
	.[] | select(.mirror == true and (.complete | not) and
		(.key | IN($sources[]))) | .name' "$forgejo_repositories" >"$candidates"
while read -r repository_name; do
	add_fault "behind: $mirror_owner/$repository_name (incomplete migration)"
done <"$candidates"

now_epoch=$(date +%s)
jq -r --slurpfile github "$github_repositories" \
	--argjson now "$now_epoch" --argjson quiet "$quiet_seconds" '
	($github[0] | map({(.key): .}) | add // {}) as $sources |
	.[] | select(.mirror == true and .complete) |
	.name as $mirror | $sources[.key] // empty |
	select($now - .pushed > $quiet) |
	"\($mirror) \(.full_name) \(.branch)"' \
	"$forgejo_repositories" >"$candidates"
printf 'Comparing mirrors: %s\n' "$(wc -l <"$candidates")"
read_source_heads "$candidates" "$source_heads"
list_lagging_mirrors "$source_heads" "$lagging"
if [ -s "$lagging" ]; then
	request_syncs "$lagging"
	sync_deadline=$(($(date +%s) + aegis_forgejo_mirror_wait_seconds))
	while :; do
		sleep 2
		mv -- "$lagging" "$source_heads"
		list_lagging_mirrors "$source_heads" "$lagging"
		[ -s "$lagging" ] || break
		[ "$(date +%s)" -lt "$sync_deadline" ] || break
	done
	read_source_heads "$lagging" "$source_heads"
	list_lagging_mirrors "$source_heads" "$lagging"
fi
while read -r repository_name _; do
	add_fault "behind: $mirror_owner/$repository_name"
done <"$lagging"

printf 'GitHub repositories: %s, mirrors: %s\n' \
	"$(jq length "$github_repositories")" \
	"$(jq 'map(select(.mirror == true)) | length' "$forgejo_repositories")"
[ "$fault_count" -eq 0 ]
