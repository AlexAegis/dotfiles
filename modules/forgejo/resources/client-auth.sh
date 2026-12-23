# shellcheck shell=sh

: "${aegis_forgejo_cli_bin:?}" "${aegis_forgejo_effective_uid:?}"
: "${env_file:?}" "${instance_url:=}" "${package_owner:=}"
: "${npm_scope:=}" "${cargo_registry:=}"
: "${has_npm_ecosystem:=0}" "${npmrc_path:=}" "${client_pending:=}"

npm_auth_key() {
	printf '%s/api/packages/%s/npm/:_authToken\n' "${1#*:}" "$package_owner"
}

npm_auth_token_state() {
	target_npmrc=$1
	target_key=$2
	if [ ! -e "$target_npmrc" ] && [ ! -L "$target_npmrc" ]; then
		printf 'missing\n'
		return 0
	fi
	[ -f "$target_npmrc" ] && [ ! -L "$target_npmrc" ] && [ -r "$target_npmrc" ] ||
		return 1
	LC_ALL=C awk -v key="$target_key" -v sq="'" '
		{
			s = $0
			sub(/\r$/, "", s)
			sub(/^[[:space:]]+/, "", s)
			if (s == "" || substr(s, 1, 1) == "#" || substr(s, 1, 1) == ";") next
			eq = index(s, "=")
			if (eq <= 1) next
			k = substr(s, 1, eq - 1)
			sub(/[[:space:]]+$/, "", k)
			if (k != key) next
			v = substr(s, eq + 1)
			gsub(/^[[:space:]]+|[[:space:]]+$/, "", v)
			first = substr(v, 1, 1)
			if ((first == "\"" || first == sq) && length(v) >= 2 &&
				substr(v, length(v), 1) == first) {
				v = substr(v, 2, length(v) - 2)
				gsub(/^[[:space:]]+|[[:space:]]+$/, "", v)
			} else {
				sub(/[[:space:]]*[#;].*$/, "", v)
				gsub(/^[[:space:]]+|[[:space:]]+$/, "", v)
			}
			found = v
		}
		END {
			if (found != "") print "present"
			else print "missing"
		}
	' <"$target_npmrc"
}

strip_npmrc_auth_token() {
	target_npmrc=$1
	target_key=$2
	LC_ALL=C awk -v key="$target_key" '
		{
			s = $0
			sub(/\r$/, "", s)
			sub(/^[[:space:]]+/, "", s)
			if (s != "" && substr(s, 1, 1) != "#" && substr(s, 1, 1) != ";") {
				eq = index(s, "=")
				if (eq > 1) {
					k = substr(s, 1, eq - 1)
					sub(/[[:space:]]+$/, "", k)
					if (k == key) next
				}
			}
			print
		}
	' <"$target_npmrc"
}

move_npm_auth_token() {
	target_npmrc=$1
	old_key=$(npm_auth_key "$2")
	new_key=$(npm_auth_key "$instance_url")
	[ "$old_key" != "$new_key" ] || return 0
	if ! old_state=$(npm_auth_token_state "$target_npmrc" "$old_key") ||
		! new_state=$(npm_auth_token_state "$target_npmrc" "$new_key"); then
		client_error "cannot inspect npm credentials in $target_npmrc"
		return 1
	fi
	[ "$old_state" = present ] || return 0
	begin_user_file "$target_npmrc" || return 1
	if ! LC_ALL=C awk -v old="$old_key" -v new="$new_key" \
		-v new_state="$new_state" '
		{
			s = $0
			sub(/^[[:space:]]+/, "", s)
			eq = index(s, "=")
			k = substr(s, 1, eq - 1)
			sub(/[[:space:]]+$/, "", k)
			if (k == old) {
				if (new_state == "missing") print new substr(s, eq)
				next
			}
			if (k == new && new_state == "missing") next
			print
		}
	' <"$target_npmrc" >"$client_pending"; then
		client_error "cannot read $target_npmrc"
		return 1
	fi
	commit_user_file "$target_npmrc" 600 || return 1
	printf 'Updated npm credentials: %s\n' "$target_npmrc"
}

cargo_auth_token_state() {
	target_cargo_reg=$1
	cargo_home_dir=${CARGO_HOME:-$HOME/.cargo}
	python3 -I - "$cargo_home_dir" "$target_cargo_reg" <<'EOF'
import os, stat, sys, tomllib

cargo_home, reg_name = sys.argv[1], sys.argv[2]
for fname in ("credentials.toml", "credentials"):
    path = os.path.join(cargo_home, fname)
    try:
        st = os.lstat(path)
    except FileNotFoundError:
        continue
    except OSError:
        sys.exit(2)
    if stat.S_ISLNK(st.st_mode) or not stat.S_ISREG(st.st_mode):
        sys.exit(2)
    try:
        with open(path, "rb") as handle:
            data = tomllib.load(handle)
    except Exception:
        sys.exit(2)
    if not isinstance(data, dict):
        sys.exit(2)
    if "registries" not in data:
        continue
    regs = data["registries"]
    if not isinstance(regs, dict):
        sys.exit(2)
    if reg_name not in regs:
        continue
    entry = regs[reg_name]
    if not isinstance(entry, dict):
        sys.exit(2)
    if "token" not in entry:
        continue
    tok = entry["token"]
    if not isinstance(tok, str):
        sys.exit(2)
    if tok.strip():
        print("present")
        sys.exit(0)
print("missing")
EOF
}

mint_publish_token() {
	token_tmp_dir=$1
	token_out_file=$token_tmp_dir/token
	token_err_file=$token_tmp_dir/stderr
	if [ ! -x "$aegis_forgejo_cli_bin" ]; then
		return 10
	fi
	if [ "$aegis_forgejo_effective_uid" = 0 ]; then
		if ! (umask 077 && "$aegis_forgejo_cli_bin" token publish >"$token_out_file"); then
			client_error 'cannot mint publish token'
			return 1
		fi
	else
		if ! command -v sudo >/dev/null 2>&1; then
			return 10
		fi
		if [ "${AEGIS_FORGEJO_NO_PROMPT:-0}" = 1 ] || [ ! -t 0 ]; then
			if ! (
				umask 077
				exec >"$token_out_file" 2>"$token_err_file"
				sudo -n -- "$aegis_forgejo_cli_bin" token publish
			); then
				if grep -qF 'aegis-forgejo:' "$token_err_file" 2>/dev/null; then
					cat "$token_err_file" >&2 || true
					client_error 'cannot mint publish token via sudo'
					return 1
				fi
				return 10
			fi
		else
			if ! (
				umask 077
				exec >"$token_out_file"
				sudo -- "$aegis_forgejo_cli_bin" token publish
			); then
				client_error 'cannot mint publish token via sudo'
				return 1
			fi
		fi
	fi
	minted_token=
	IFS= read -r minted_token <"$token_out_file" || [ -n "$minted_token" ] || {
		client_error 'empty token from aegis-forgejo token publish'
		return 1
	}
	minted_token=${minted_token%"$(printf '\r')"}
	aegis_forgejo_valid_token "$minted_token" || {
		minted_token=
		client_error 'invalid token format from aegis-forgejo token publish'
		return 1
	}
	return 0
}

verify_autologin_state_unchanged() {
	expected_env_file=$1
	expected_url=$2
	expected_owner=$3
	expected_scope=$4
	expected_registry=$5
	validate_env_file || return 1
	[ -f "$env_file" ] && cmp -s -- "$expected_env_file" "$env_file" ||
		return 1
	load_client_settings || return 1
	[ "$instance_url" = "$expected_url" ] &&
		[ "$package_owner" = "$expected_owner" ] &&
		[ "$npm_scope" = "$expected_scope" ] &&
		[ "$cargo_registry" = "$expected_registry" ]
}

detect_missing_auth() {
	need_npm_auth=0
	need_cargo_auth=0
	if [ -n "$npm_scope" ] && [ "$has_npm_ecosystem" -eq 1 ]; then
		resolve_npmrc || return 1
		auth_key=$(npm_auth_key "$instance_url")
		npm_auth_state=$(npm_auth_token_state "$npmrc_path" "$auth_key") || {
			client_error "cannot inspect npm credentials in $npmrc_path"
			return 1
		}
		case $npm_auth_state in
			present) ;;
			missing) need_npm_auth=1 ;;
			*)
				client_error "cannot inspect npm credentials in $npmrc_path"
				return 1
				;;
		esac
	fi
	if [ -n "$cargo_registry" ] && command -v cargo >/dev/null 2>&1; then
		cargo_auth_state=$(cargo_auth_token_state "$cargo_registry") || {
			client_error \
				"cannot inspect Cargo credentials in ${CARGO_HOME:-$HOME/.cargo}"
			return 1
		}
		case $cargo_auth_state in
			present) ;;
			missing) need_cargo_auth=1 ;;
			*)
				client_error \
					"cannot inspect Cargo credentials in ${CARGO_HOME:-$HOME/.cargo}"
				return 1
				;;
		esac
	fi
	: "$need_npm_auth" "$need_cargo_auth"
}
