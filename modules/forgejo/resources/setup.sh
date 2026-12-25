#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu
umask 077

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"
# shellcheck source=password-lib.sh
. "$aegis_forgejo_library_dir/password-lib.sh"
# shellcheck source=github-lib.sh
. "$aegis_forgejo_library_dir/github-lib.sh"
# shellcheck source=release-account-lib.sh
. "$aegis_forgejo_library_dir/release-account-lib.sh"

no_prompt=0
case $# in
	0) ;;
	1)
		if [ "$1" = --no-prompt ]; then
			no_prompt=1
		else
			printf 'Usage: setup.sh [--no-prompt]\n' >&2
			exit 2
		fi
		;;
	*)
		printf 'Usage: setup.sh [--no-prompt]\n' >&2
		exit 2
		;;
esac

interactive_setup=0
if [ "$no_prompt" -eq 0 ] && [ -t 0 ] &&
	[ "${AEGIS_FORGEJO_NO_PROMPT:-0}" != 1 ]; then
	interactive_setup=1
fi

setup_scratch=$(mktemp -d) ||
	aegis_forgejo_fail 'cannot create temporary directory'
cleanup_setup() {
	aegis_forgejo_restore_tty
	aegis_forgejo_discard_pending_file
	rm -rf -- "${setup_scratch:?}"
}
trap 'trap "" HUP INT TERM; cleanup_setup' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

"$aegis_forgejo_library_dir/instance-file.sh" --check ||
	aegis_forgejo_fail 'invalid configuration: run aegis-forgejo configure first'
aegis_forgejo_load_instance || exit 1
"$aegis_forgejo_library_dir/render-app-ini.sh" --check ||
	aegis_forgejo_fail 'invalid configuration: run aegis-forgejo configure first'
"$aegis_forgejo_library_dir/secrets.sh" --check ||
	aegis_forgejo_fail 'invalid configuration: run aegis-forgejo configure first'

admin_name=$(aegis_forgejo_instance_value ADMIN_NAME)
admin_email=$(aegis_forgejo_instance_value ADMIN_EMAIL)
package_owner=$(aegis_forgejo_instance_value PACKAGE_OWNER)
release_user=$(aegis_forgejo_instance_value RELEASE_USER)
mirror_owner=$(aegis_forgejo_instance_value MIRROR_OWNER)
backup_dir=$(aegis_forgejo_instance_value BACKUP_DIR)

pending=0
admin_ready=0
admin_created=0
api_ready=0
token_file=$setup_scratch/api-token
resp_file=$setup_scratch/api-response
req_file=$setup_scratch/api-request
pw_file=$setup_scratch/new-password
github_token_file=$setup_scratch/github-token
err_file=$setup_scratch/cli-stderr

release_user_status=0
if [ -n "$release_user" ]; then
	aegis_forgejo_use_release_account "$release_user" "$package_owner" \
		"$token_file" "$setup_scratch"
	aegis_forgejo_check_release_user || release_user_status=$?
else
	aegis_forgejo_remove_release_tokens || exit 1
	release_user_status=10
fi
aegis_forgejo_wait_healthz || exit 1

note_pending_key() {
	printf 'pending: set %s in %s\n' "$1" "$aegis_forgejo_instance_local_file"
	pending=1
}

if [ -z "$admin_name" ]; then
	note_pending_key ADMIN_NAME
fi
if [ -z "$admin_email" ]; then
	note_pending_key ADMIN_EMAIL
fi

if [ -n "$admin_name" ] && [ -n "$admin_email" ]; then
	admin_state=$(aegis_forgejo_check_admin_user "$admin_name")
	case $admin_state in
		valid) admin_ready=1 ;;
		invalid)
			if ! aegis_forgejo_run_cli admin user create --admin \
				--username "$admin_name" --email "$admin_email" \
				--random-password --must-change-password=false \
				>/dev/null 2>"$err_file"; then
				cat "$err_file" >&2 || true
				aegis_forgejo_fail "cannot create admin user $admin_name"
			fi
			if [ "$(aegis_forgejo_check_admin_user "$admin_name")" != valid ]; then
				aegis_forgejo_fail "admin user verification failed for $admin_name"
			fi
			printf 'Created admin user: %s\n' "$admin_name"
			admin_ready=1
			admin_created=1
			;;
		*) aegis_forgejo_fail "cannot verify admin user $admin_name" ;;
	esac
fi

if [ "$admin_ready" -eq 1 ]; then
	api_state=$(aegis_forgejo_check_api_credential "$admin_name" \
		"$token_file" "$resp_file")
	case $api_state in
		valid) api_ready=1 ;;
		invalid)
			raw_host=$(uname -n 2>/dev/null || printf host)
			raw_host=${raw_host%%.*}
			safe_host=$(printf '%s' "$raw_host" |
				LC_ALL=C tr -cs 'A-Za-z0-9._-' '-' | sed 's/^-*//;s/-*$//')
			[ -n "$safe_host" ] || safe_host=host
			api_scopes='write:organization,write:repository,read:package,read:user,write:admin'
			new_token=$(aegis_forgejo_make_token "$admin_name" \
				"aegis-api-$safe_host" "$api_scopes" "$setup_scratch") || exit 1
			printf '%s' "$new_token" >"$token_file"
			aegis_forgejo_encrypt_credential "$aegis_forgejo_api_cred_name" \
				"$aegis_forgejo_api_cred_file" "$token_file" || exit 1
			if [ "$(aegis_forgejo_check_api_credential "$admin_name" \
				"$token_file" "$resp_file")" != valid ]; then
				aegis_forgejo_fail "API credential verification failed: $aegis_forgejo_api_cred_file"
			fi
			printf 'Created API credential: %s\n' "$aegis_forgejo_api_cred_file"
			api_ready=1
			;;
		*) aegis_forgejo_fail "cannot verify API credential $aegis_forgejo_api_cred_file" ;;
	esac
fi

owners_backup_ready=1
if [ -z "$backup_dir" ]; then
	note_pending_key BACKUP_DIR
	owners_backup_ready=0
elif ! systemctl is-enabled --quiet "$aegis_forgejo_backup_timer_unit"; then
	printf 'pending: enable %s (run sudo aegis-forgejo service)\n' \
		"$aegis_forgejo_backup_timer_unit"
	pending=1
	owners_backup_ready=0
fi

if [ -z "$package_owner" ]; then
	note_pending_key PACKAGE_OWNER
fi
if [ -z "$mirror_owner" ]; then
	note_pending_key MIRROR_OWNER
fi
if [ -z "$release_user" ]; then
	note_pending_key RELEASE_USER
fi

sync_private_org() {
	org_target=$1
	org_state=$(aegis_forgejo_check_org "$org_target" "$token_file" "$resp_file")
	case $org_state in
		valid) return 0 ;;
		invalid)
			jq -n --arg u "$org_target" '{username: $u, visibility: "private"}' \
				>"$req_file" || aegis_forgejo_fail "cannot build request for $org_target"
			if ! post_code=$(aegis_forgejo_api_request POST /api/v1/orgs \
				"$token_file" "$req_file" "$resp_file"); then
				aegis_forgejo_fail "cannot create organization $org_target"
			fi
			case $post_code in
				200 | 201) ;;
				*) aegis_forgejo_fail \
					"cannot create organization $org_target (HTTP $post_code)" ;;
			esac
			if [ "$(aegis_forgejo_check_org "$org_target" \
				"$token_file" "$resp_file")" != valid ]; then
				aegis_forgejo_fail "organization verification failed for $org_target"
			fi
			printf 'Created private organization: %s\n' "$org_target"
			;;
		not_private)
			aegis_forgejo_fail "organization $org_target exists but is not private"
			;;
		*) aegis_forgejo_fail "cannot verify organization $org_target" ;;
	esac
}

if [ "$api_ready" -eq 1 ] && [ "$owners_backup_ready" -eq 1 ]; then
	if [ -n "$package_owner" ]; then
		sync_private_org "$package_owner"
	fi
	if [ -n "$mirror_owner" ] && [ "$mirror_owner" != "$package_owner" ]; then
		sync_private_org "$mirror_owner"
	fi
fi

if [ "$admin_created" -eq 1 ] && [ "$api_ready" -eq 1 ] &&
	[ "$interactive_setup" -eq 1 ]; then
	while :; do
		prompt_rc=0
		aegis_forgejo_prompt_admin_password "$admin_name" 1 "$pw_file" ||
			prompt_rc=$?
		case $prompt_rc in
			0)
				patch_rc=0
				aegis_forgejo_patch_admin_password "$admin_name" "$token_file" \
					"$pw_file" "$req_file" "$resp_file" || patch_rc=$?
				case $patch_rc in
					0)
						printf 'Updated password for %s.\n' "$admin_name"
						break
						;;
					20)
						printf 'Try another password, or press Enter to keep random password.\n' >&2
						;;
					*)
						printf 'Admin account exists. Set the password later with: sudo aegis-forgejo password\n' >&2
						exit 1
						;;
				esac
				;;
			10)
				printf 'Keeping random password for %s (set later with: sudo aegis-forgejo password).\n' \
					"$admin_name"
				break
				;;
			*) exit 1 ;;
		esac
	done
fi

prompt_github_token() {
	printf 'Mirrors need a fine-grained GitHub token without expiration: all repositories, read-only Contents and Metadata.\n' >&2
	while :; do
		aegis_forgejo_hide_tty_input || return 1
		printf 'GitHub token (Enter to skip): ' >&2
		read_status=0
		IFS= read -r github_input || read_status=$?
		printf '\n' >&2
		aegis_forgejo_restore_tty
		if [ "$read_status" -ne 0 ]; then
			github_input=
			aegis_forgejo_error 'aborted reading GitHub token'
			return 1
		fi
		github_input=${github_input%"$(printf '\r')"}
		[ -n "$github_input" ] || return 10
		github_state=invalid
		if aegis_forgejo_valid_token "$github_input"; then
			printf '%s\n' "$github_input" >"$github_token_file"
			github_state=$(aegis_forgejo_check_github_token \
				"$github_token_file" "$resp_file")
		fi
		github_input=
		case $github_state in
			valid) return 0 ;;
			invalid)
				printf 'GitHub token rejected. Try again, or press Enter to skip.\n' >&2
				;;
			*)
				aegis_forgejo_error 'cannot verify GitHub token'
				return 11
				;;
		esac
	done
}

github_answers=1
github_state=$(aegis_forgejo_check_github_credential \
	"$github_token_file" "$resp_file")
case $github_state in
	valid) ;;
	invalid)
		prompt_rc=10
		if [ "$interactive_setup" -eq 1 ]; then
			prompt_rc=0
			prompt_github_token || prompt_rc=$?
		fi
		case $prompt_rc in
			0)
				aegis_forgejo_encrypt_credential "$aegis_forgejo_github_cred_name" \
					"$aegis_forgejo_github_cred_file" "$github_token_file" || exit 1
				if ! aegis_forgejo_read_credential "$aegis_forgejo_github_cred_name" \
					"$aegis_forgejo_github_cred_file" "$req_file" ||
					! cmp -s -- "$github_token_file" "$req_file"; then
					aegis_forgejo_fail \
						"GitHub credential verification failed: $aegis_forgejo_github_cred_file"
				fi
				printf 'Created GitHub credential: %s\n' "$aegis_forgejo_github_cred_file"
				;;
			10)
				printf 'pending: GitHub token for %s (asked on a terminal)\n' \
					"$aegis_forgejo_github_cred_file"
				pending=1
				;;
			11) github_answers=0 ;;
			*) exit 1 ;;
		esac
		;;
	*)
		aegis_forgejo_error \
			"cannot verify GitHub credential $aegis_forgejo_github_cred_file"
		github_answers=0
		;;
esac

case $release_user_status in
	0)
		if [ "$api_ready" -eq 1 ] && [ "$owners_backup_ready" -eq 1 ] &&
			[ -n "$package_owner" ]; then
			aegis_forgejo_setup_release_account || exit 1
		fi
		;;
	10) ;;
	*)
		aegis_forgejo_fail \
			"no release account for $release_user: see the error above"
		;;
esac
[ "$github_answers" -eq 1 ] || exit 1

if [ "$pending" -eq 1 ]; then
	printf 'Continue with: sudo aegis-forgejo setup\n'
else
	printf 'Setup complete.\n'
fi
