# shellcheck shell=sh
# shellcheck source-path=SCRIPTDIR
# shellcheck disable=SC2034

# shellcheck source=forgejo-api-stubs.sh
. "$(dirname -- "$0")/forgejo-api-stubs.sh"

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd) || exit 1
forgejo_module=$repo_root/modules/forgejo
forgejo_resources=$forgejo_module/resources
stub_secret=stub-secret-value
failures=0

if [ "$(id -u)" = 0 ]; then
	printf 'skipped: tests cannot run as root (AEGIS_FORGEJO_TEST_ROOT is ignored for uid 0)\n'
	[ -z "${CI:-}" ] || exit 1
	exit 0
fi

scratch=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${scratch:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM
command_output=$scratch/command-output

git rev-parse --local-env-vars >"$scratch/git-vars" 2>/dev/null || :
while IFS= read -r git_var; do
	[ -n "$git_var" ] || continue
	unset "$git_var"
done <"$scratch/git-vars"
unset GIT_CEILING_DIRECTORIES GIT_AUTHOR_NAME GIT_AUTHOR_EMAIL \
	GIT_AUTHOR_DATE GIT_COMMITTER_NAME GIT_COMMITTER_EMAIL GIT_COMMITTER_DATE
python3 -I -c 'import os, re
for name in os.environ:
    if re.fullmatch(r"(?:CARGO_REGISTRIES_|AEGIS_FORGEJO_(?!TEST_))[A-Za-z0-9_]*", name):
        print(name)' >"$scratch/registry-vars" || exit 1
while IFS= read -r registry_var; do
	[ -n "$registry_var" ] || continue
	unset "$registry_var"
done <"$scratch/registry-vars"
mkdir -p "$scratch/git-home" "$scratch/git-config" || exit 1

run_isolated_git() {
	env "HOME=$scratch/git-home" "XDG_CONFIG_HOME=$scratch/git-config" \
		GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null \
		GIT_CONFIG_NOSYSTEM=1 \
		GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.invalid \
		GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.invalid \
		git -c commit.gpgsign=false "$@"
}

pass() {
	printf 'ok: %s\n' "$1"
}

fail() {
	printf 'FAIL: %s\n' "$1"
	failures=$((failures + 1))
}

expect() {
	expectation=$1
	shift
	if "$@"; then
		pass "$expectation"
	else
		fail "$expectation"
	fi
}

expect_status() {
	wanted_status=$1
	expectation=$2
	shift 2
	actual_status=0
	"$@" >"$command_output" 2>&1 || actual_status=$?
	if [ "$actual_status" -eq "$wanted_status" ]; then
		pass "$expectation"
	else
		fail "$expectation (status $actual_status, expected $wanted_status)"
		sed 's/^/    /' "$command_output"
	fi
}

output_has() {
	grep -qF -- "$1" "$command_output"
}

output_lacks() {
	! grep -qF -- "$1" "$command_output"
}

write_stub() {
	{
		printf '#!/bin/sh\nstub_host="%s"\nstub_root="%s"\n' "$host" "$host_root"
		cat <<'EOF'
stub_value() {
	cat "$stub_host/stubs/$1" 2>/dev/null || printf '%s\n' "$2"
}
printf '%s %s\n' "${0##*/}" "$*" >>"$stub_host/commands.log"
EOF
		cat
	} >"$1" || exit 1
	chmod +x "$1" || exit 1
}

set_stub() {
	printf '%s\n' "$2" >"$host/stubs/$1" || exit 1
}

make_empty_host() {
	host=$scratch/$1
	host_root=$host/root
	host_bin=$host/bin
	host_log=$host/commands.log
	mkdir -p "$host_bin" "$host/stubs" "$host_root/etc" "$host_root/run" \
		"$host_root/usr/bin" || exit 1
	: >"$host_log" || exit 1
	write_stub "$host_bin/systemctl" <<'EOF'
if [ "${1:-}" = --user ]; then
	shift
fi
case $1 in
	is-active)
		unit=${3:-${2:-}}
		if [ -f "$stub_host/stubs/active-$unit" ]; then
			exit "$(cat "$stub_host/stubs/active-$unit")"
		fi
		exit "$(stub_value service-active-status 3)"
		;;
	is-enabled)
		unit=${3:-${2:-}}
		if [ -f "$stub_host/stubs/enabled-$unit" ]; then
			exit "$(cat "$stub_host/stubs/enabled-$unit")"
		fi
		exit "$(stub_value unit-enabled-status 0)"
		;;
	show)
		case " $* " in
			*' LoadState '*) stub_value unit-load-state loaded ;;
			*' ExecMainStartTimestamp '*) stub_value service-started-at '' ;;
		esac
		;;
	start)
		if [ -f "$stub_host/stubs/check-lock-on-start" ]; then
			if flock -n "$stub_root/run/aegis-forgejo.lock" true 2>/dev/null; then
				printf 'lock-free-on-start\n' >>"$stub_host/commands.log"
			else
				printf 'lock-held-on-start\n' >>"$stub_host/commands.log"
			fi
		fi
		case " $* " in
			*' --verbose '*) stub_value unit-output '' ;;
		esac
		exit "$(stub_value start-status 0)"
		;;
	disable)
		if [ -f "$stub_host/stubs/update-enabled-on-disable" ]; then
			unit=${3:-${2:-}}
			[ -z "$unit" ] || printf '1\n' >"$stub_host/stubs/enabled-$unit"
		fi
		exit "$(stub_value disable-status 0)"
		;;
	stop)
		if [ -f "$stub_host/stubs/resume-on-stop-backup" ] &&
			[ "${2:-}" = aegis-forgejo-backup.service ]; then
			"$stub_root/usr/local/libexec/aegis-forgejo/resume.sh" || exit $?
		fi
		exit "$(stub_value stop-status 0)"
		;;
	daemon-reload | enable | restart | reset-failed)
		exit "$(stub_value "$1-status" 0)"
		;;
esac
EOF
	write_stub "$host_bin/systemd-tmpfiles" <<'EOF'
[ "$(stub_value tmpfiles-status 0)" -eq 0 ] || exit 1
mkdir -p "$stub_root/var/lib/aegis-forgejo"
chmod 755 "$stub_root/var/lib/aegis-forgejo"
(umask 077 && : >>"$stub_root/run/aegis-forgejo.lock")
chmod 600 "$stub_root/run/aegis-forgejo.lock"
EOF
	write_api_stubs "$host_bin"
	write_stub "$host_bin/pacman" <<'EOF'
exit "$(stub_value pacman-status 0)"
EOF
	write_stub "$host_bin/getent" <<'EOF'
exit 2
EOF
	write_stub "$host_bin/notify-send" <<'EOF'
exit "$(stub_value notify-status 0)"
EOF
	write_stub "$host_bin/aegis-route" <<'EOF'
case $1 in
	set) printf '%-16s https://%s -> 127.0.0.1:%s\n' "$2" "$4" "$3" >"$stub_host/stubs/routes" ;;
	remove) rm -f -- "$stub_host/stubs/routes" ;;
	list) [ ! -e "$stub_host/stubs/routes" ] || cat "$stub_host/stubs/routes" ;;
	check) stub_value route-fault '' >&2 ;;
esac
exit "$(stub_value "route-$1-status" 0)"
EOF
	write_stub "$host_root/usr/bin/forgejo" <<'EOF'
while [ "$#" -gt 0 ]; do
	case $1 in
		--work-path | --config | -w | -c) shift 2 ;;
		*) break ;;
	esac
done
case "${1:-} ${2:-} ${3:-}" in
	'generate secret '*)
		case $(stub_value generator-mode ok) in
			ok) printf 'stub-secret-value-%s' "$3" ;;
			fails)
				printf 'partial'
				exit 1
				;;
			silent) ;;
		esac
		;;
	'admin user list')
		[ "$(stub_value admin-list-status 0)" -eq 0 ] || exit 1
		printf 'ID   Username    Email                 IsActive\n'
		if [ -f "$stub_host/stubs/admin-users" ]; then
			cat "$stub_host/stubs/admin-users"
		fi
		;;
	'admin user create')
		[ "$(stub_value admin-create-status 0)" -eq 0 ] || exit 1
		u=
		e=
		shift 3
		while [ "$#" -gt 0 ]; do
			case $1 in
				--username)
					u=$2
					shift 2
					;;
				--email)
					e=$2
					shift 2
					;;
				*) shift ;;
			esac
		done
		printf '1    %s %s true\n' "$u" "$e" >>"$stub_host/stubs/admin-users"
		printf 'New user %s has been successfully created!\n' "$u"
		;;
	'admin user generate-access-token')
		[ "$(stub_value token-gen-status 0)" -eq 0 ] || exit 1
		tok=$(stub_value generated-token "stub-secret-value-token-123456")
		printf '%s\n' "$tok"
		;;
	*) exit 2 ;;
esac
EOF
}

run_in_host() {
	env "PATH=$host_bin:$PATH" "AEGIS_FORGEJO_TEST_ROOT=$host_root" \
		AEGIS_FORGEJO_TEST_HEALTH_WAIT_SECONDS=1 \
		AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS=1 "$@"
}

run_in_dir() {
	(
		target_dir=$1
		shift
		CDPATH='' cd -- "$target_dir" && "$@"
	)
}

make_host() {
	make_empty_host "$1"
	run_in_host sh "$forgejo_resources/manifest.sh" install || exit 1
	ln -s "$host_bin/aegis-route" "$host_root/usr/local/bin/aegis-route" ||
		exit 1
}

aegis_forgejo() {
	run_in_host "$host_root/usr/local/bin/aegis-forgejo" "$@"
}

aegis_forgejo_client() {
	run_in_host "$host_root/usr/local/bin/aegis-forgejo-client" "$@"
}

aegis_forgejo_health() {
	run_in_host "$host_root/usr/local/bin/aegis-forgejo-health" "$@"
}

run_job() {
	job_name=$1
	shift
	run_in_host "$host_root/usr/local/libexec/aegis-forgejo/$job_name" "$@"
}

write_raw_instance_env() {
	mkdir -p "$host_root/etc/aegis-forgejo" || exit 1
	printf '%s\n' "$@" >"$host_root/etc/aegis-forgejo/instance.env" || exit 1
	chmod 644 "$host_root/etc/aegis-forgejo/instance.env" || exit 1
}

write_instance_env() {
	mkdir -p "$host_root/etc/aegis-forgejo" || exit 1
	if [ ! -e "$host_root/etc/aegis-forgejo/instance.env" ] &&
		[ -r "$host_root/usr/local/share/aegis-forgejo/instance.env.example" ]; then
		cp -- "$host_root/usr/local/share/aegis-forgejo/instance.env.example" \
			"$host_root/etc/aegis-forgejo/instance.env" || exit 1
		chmod 644 "$host_root/etc/aegis-forgejo/instance.env" || exit 1
	fi
	printf '%s\n' "$@" >"$host_root/etc/aegis-forgejo/instance.local.env" || exit 1
	chmod 644 "$host_root/etc/aegis-forgejo/instance.local.env" || exit 1
}

seed_admin_db() {
	db_admin_u=$1
	mkdir -p "$host_root/var/lib/forgejo/data" || exit 1
	python3 -I - "$host_root/var/lib/forgejo/data/forgejo.db" "$db_admin_u" <<'EOF' || exit 1
import sqlite3, sys
con = sqlite3.connect(sys.argv[1])
con.execute('CREATE TABLE IF NOT EXISTS "user" (id INTEGER PRIMARY KEY, name TEXT, is_admin INTEGER)')
con.execute('DELETE FROM "user"')
if sys.argv[2]:
    con.execute('INSERT INTO "user" (name, is_admin) VALUES (?, 1)', (sys.argv[2],))
con.commit()
con.close()
EOF
}

seed_github_credential() {
	github_tok="${stub_secret}-github-token"
	mkdir -p "$host_root/etc/credstore.encrypted" || exit 1
	chmod 700 "$host_root/etc/credstore.encrypted" || exit 1
	rm -f -- "$host_root/etc/credstore.encrypted/aegis-forgejo-github"
	printf 'ENC:forgejo-github:%s\n' "$github_tok" \
		>"$host_root/etc/credstore.encrypted/aegis-forgejo-github" || exit 1
	chmod 400 "$host_root/etc/credstore.encrypted/aegis-forgejo-github" || exit 1
	set_stub github-expected-token "$github_tok"
}

seed_valid_setup_stubs() {
	admin_u=${1:-forge-admin}
	pkg_org=${2:-packages}
	mir_org=${3:-mirrors}
	api_tok="${stub_secret}-api-token"
	printf '1    %s admin@mail.test true\n' "$admin_u" >"$host/stubs/admin-users"
	seed_admin_db "$admin_u"
	mkdir -p "$host_root/etc/credstore.encrypted" || exit 1
	chmod 700 "$host_root/etc/credstore.encrypted" || exit 1
	rm -f -- "$host_root/etc/credstore.encrypted/aegis-forgejo-api"
	printf 'ENC:forgejo-api:%s\n' "$api_tok" \
		>"$host_root/etc/credstore.encrypted/aegis-forgejo-api" || exit 1
	chmod 400 "$host_root/etc/credstore.encrypted/aegis-forgejo-api" || exit 1
	set_stub api-expected-token "$api_tok"
	set_stub api-user-body "{\"login\":\"$admin_u\",\"is_admin\":true}"
	set_stub "org-$pkg_org" private
	set_stub "org-$mir_org" private
	seed_github_credential
}

snapshot_host() {
	find "$host_root" -printf '%p %y %m %s %T@ %C@\n' | LC_ALL=C sort
}

logged() {
	grep -qxF -- "$1" "$host_log"
}

not_logged() {
	! grep -qxF -- "$1" "$host_log"
}

not_logged_regex() {
	! grep -q -- "$1" "$host_log"
}

logs_expose_secret() {
	[ -n "$(find "$1" -name commands.log \
		-exec grep -lF -- "$stub_secret" {} +)" ]
}

finish_tests() {
	if logs_expose_secret "$scratch"; then
		fail 'stubbed command arguments leaked the stub secret'
	fi
	[ "$failures" -eq 0 ] || {
		printf '%s test(s) failed\n' "$failures"
		exit 1
	}
}
