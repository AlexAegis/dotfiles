# shellcheck shell=sh

: "${env_file:?}" "${default_xdg_npmrc:?}" "${xdg_config_home:?}"
: "${aegis_forgejo_client_lock_wait_seconds:?}"

client_pending=
client_tmp_dir=
client_lock_held=0
saved_tty=

client_error() {
	printf 'aegis-forgejo-client: %s\n' "$1" >&2
}

client_fail() {
	client_error "$1"
	exit 1
}

cleanup_client() {
	if [ -n "$saved_tty" ]; then
		stty "$saved_tty" 2>/dev/null || true
		saved_tty=
	fi
	[ -z "$client_pending" ] || rm -f -- "$client_pending"
	client_pending=
	[ -z "$client_tmp_dir" ] || rm -rf -- "${client_tmp_dir:?}"
	client_tmp_dir=
	release_client_lock
	aegis_forgejo_discard_pending_file
}

validate_env_file() {
	if [ -L "$env_file" ]; then
		client_error "refusing symlink environment file: $env_file"
		return 1
	fi
	if [ -e "$env_file" ] && [ ! -f "$env_file" ]; then
		client_error "refusing non-regular environment file: $env_file"
		return 1
	fi
	if [ -e "$env_file" ] && [ ! -r "$env_file" ]; then
		client_error "cannot read environment file: $env_file"
		return 1
	fi
}

acquire_client_lock() {
	client_lock_dir=$xdg_config_home/aegis-forgejo
	client_lock_file=$client_lock_dir/client.lock
	client_lock_wait=$aegis_forgejo_client_lock_wait_seconds
	if [ -L "$client_lock_dir" ] ||
		{ [ -e "$client_lock_dir" ] && [ ! -d "$client_lock_dir" ]; }; then
		client_error "refusing non-directory lock parent: $client_lock_dir"
		return 1
	fi
	(umask 077 && mkdir -p -- "$client_lock_dir") || {
		client_error "cannot create lock directory: $client_lock_dir"
		return 1
	}
	if [ -L "$client_lock_file" ] ||
		{ [ -e "$client_lock_file" ] && [ ! -f "$client_lock_file" ]; }; then
		client_error "refusing non-regular lock file: $client_lock_file"
		return 1
	fi
	if [ ! -e "$client_lock_file" ]; then
		(umask 077 && : >>"$client_lock_file") 2>/dev/null || {
			client_error "cannot create lock file: $client_lock_file"
			return 1
		}
	fi
	[ -r "$client_lock_file" ] || {
		client_error "cannot open lock file: $client_lock_file"
		return 1
	}
	exec 9<"$client_lock_file"
	client_lock_held=1
	lock_rc=0
	flock -E 75 -w "$client_lock_wait" 9 || lock_rc=$?
	case $lock_rc in
		0) return 0 ;;
		75)
			release_client_lock
			client_error "lock wait timed out after ${client_lock_wait}s: $client_lock_file"
			return 1
			;;
		*)
			release_client_lock
			client_error "cannot lock $client_lock_file (flock exit $lock_rc)"
			return 1
			;;
	esac
}

release_client_lock() {
	[ "$client_lock_held" -eq 1 ] || return 0
	client_lock_held=0
	exec 9<&-
}

begin_user_file() {
	dest_file=$1
	if [ -e "$dest_file" ] && [ ! -L "$dest_file" ] && [ ! -f "$dest_file" ]; then
		client_error "refusing non-regular destination: $dest_file"
		return 1
	fi
	mkdir -p -- "$(dirname -- "$dest_file")" || return 1
	[ -z "$client_pending" ] || rm -f -- "$client_pending"
	pending_template=$(dirname -- "$dest_file")/.$(basename -- "$dest_file").XXXXXX
	if ! client_pending=$(umask 077 && mktemp "$pending_template"); then
		client_pending=
		client_error "cannot create temporary file for $dest_file"
		return 1
	fi
}

commit_user_file() {
	dest_file=$1
	dest_mode=$2
	if chmod "$dest_mode" -- "$client_pending" &&
		mv -fT -- "$client_pending" "$dest_file"; then
		client_pending=
		return 0
	fi
	rm -f -- "$client_pending"
	client_pending=
	client_error "cannot write $dest_file"
	return 1
}

resolve_npmrc() {
	if [ -n "${NPM_CONFIG_USERCONFIG:-}" ]; then
		npmrc_path=$NPM_CONFIG_USERCONFIG
	elif [ -e "$default_xdg_npmrc" ] || [ -L "$default_xdg_npmrc" ]; then
		client_error \
			"NPM_CONFIG_USERCONFIG is unset while $default_xdg_npmrc exists"
		return 1
	else
		npmrc_path=$HOME/.npmrc
	fi
	if [ -L "$npmrc_path" ]; then
		client_error "refusing symlink npmrc: $npmrc_path"
		return 1
	fi
	if [ -e "$npmrc_path" ] && [ ! -f "$npmrc_path" ]; then
		client_error "refusing non-regular npmrc: $npmrc_path"
		return 1
	fi
	if [ -e "$npmrc_path" ] && [ ! -r "$npmrc_path" ]; then
		client_error "cannot read npmrc: $npmrc_path"
		return 1
	fi
}

cargo_env_suffix() {
	printf '%s\n' "$1" | LC_ALL=C tr '[:lower:]-' '[:upper:]_'
}

read_env_value() {
	[ -f "$1" ] && [ ! -L "$1" ] && [ -r "$1" ] || return 0
	LC_ALL=C awk -v key="$2" '
		index($0, key "=") == 1 { val = substr($0, length(key) + 2) }
		END { if (val != "") print val }
	' <"$1"
}

read_env_cargo_suffix() {
	[ -f "$1" ] && [ ! -L "$1" ] && [ -r "$1" ] || return 0
	LC_ALL=C sed -n 's/^CARGO_REGISTRIES_\([A-Z0-9_]*\)_INDEX=.*$/\1/p' \
		<"$1" | tail -n 1
}

strip_npmrc_scopes() {
	target_npmrc=$1
	strip_url=$2
	[ -f "$target_npmrc" ] && [ -n "$strip_url" ] || return 0
	prev_mode=$(stat -c %a -- "$target_npmrc") || return 1
	begin_user_file "$target_npmrc" || return 1
	if ! LC_ALL=C awk -v prefix="$strip_url/api/packages/" '
		/^@[a-z0-9][a-z0-9_-]*:registry=/ {
			rhs = substr($0, index($0, "=") + 1)
			if (index(rhs, prefix) == 1) next
		}
		{ print }
	' <"$target_npmrc" >"$client_pending"; then
		client_error "cannot read $target_npmrc"
		return 1
	fi
	if cmp -s -- "$client_pending" "$target_npmrc"; then
		rm -f -- "$client_pending"
		client_pending=
		return 0
	fi
	commit_user_file "$target_npmrc" "$prev_mode"
}

set_npmrc_scope_direct() {
	target_npmrc=$1
	scope_key=$2:registry=
	scope_val=$3
	prev_mode=644
	[ ! -f "$target_npmrc" ] || prev_mode=$(stat -c %a -- "$target_npmrc") ||
		return 1
	begin_user_file "$target_npmrc" || return 1
	if [ -f "$target_npmrc" ]; then
		if ! LC_ALL=C awk -v key="$scope_key" 'index($0, key) != 1 { print }' \
			<"$target_npmrc" >"$client_pending"; then
			client_error "cannot read $target_npmrc"
			return 1
		fi
	fi
	printf '%s%s\n' "$scope_key" "$scope_val" >>"$client_pending" || return 1
	commit_user_file "$target_npmrc" "$prev_mode"
}

load_env_for_cargo() {
	cargo_env_name=$1
	[ -r "$env_file" ] || {
		client_error "missing $env_file (run aegis-forgejo-client apply first)"
		return 1
	}
	loaded_url=$(read_env_value "$env_file" AEGIS_FORGEJO_URL)
	loaded_index=$(read_env_value "$env_file" \
		"CARGO_REGISTRIES_${cargo_env_name}_INDEX")
	loaded_provider=$(read_env_value "$env_file" \
		"CARGO_REGISTRIES_${cargo_env_name}_CREDENTIAL_PROVIDER")
	[ -z "$loaded_url" ] || {
		AEGIS_FORGEJO_URL=$loaded_url
		export AEGIS_FORGEJO_URL
	}
	[ -z "$loaded_index" ] || {
		eval "CARGO_REGISTRIES_${cargo_env_name}_INDEX=\$loaded_index"
		export "CARGO_REGISTRIES_${cargo_env_name}_INDEX"
	}
	[ -z "$loaded_provider" ] || {
		eval "CARGO_REGISTRIES_${cargo_env_name}_CREDENTIAL_PROVIDER=\$loaded_provider"
		export "CARGO_REGISTRIES_${cargo_env_name}_CREDENTIAL_PROVIDER"
	}
}

resolve_bun_scope() {
	python3 -I - "$1" "$2" "$PWD" "$HOME" "${XDG_CONFIG_HOME:-}" <<'EOF'
import json, pathlib, re, sys, tomllib

user_npmrc, scope, cwd_arg, home_arg, xdg_env = sys.argv[1:6]


def read_npmrc_scope(path_obj, target_scope):
    if not path_obj.exists() and not path_obj.is_symlink():
        return None
    if not path_obj.is_file():
        sys.exit(1)
    try:
        lines = path_obj.read_text(encoding="latin-1").splitlines()
    except OSError:
        sys.exit(1)
    want_key = f"{target_scope}:registry"
    found = None
    for raw in lines:
        line = raw.strip()
        if not line or line[0] in ("#", ";") or "=" not in line:
            continue
        key, val = line.split("=", 1)
        if key.strip() != want_key:
            continue
        val = val.strip()
        if val and val[0] in ('"', "'"):
            if len(val) >= 2 and val[-1] == val[0]:
                val = val[1:-1]
        else:
            for marker in ("#", ";"):
                if marker in val:
                    val = val.split(marker, 1)[0]
            val = val.strip()
        found = val
    return found


def read_bunfig_scope(path_obj, target_scope):
    if not path_obj.exists() and not path_obj.is_symlink():
        return None
    try:
        with path_obj.open("rb") as handle:
            data = tomllib.load(handle)
    except Exception:
        sys.exit(1)
    if not isinstance(data, dict):
        sys.exit(1)
    install = data.get("install")
    if install is None:
        return None
    if not isinstance(install, dict):
        sys.exit(1)
    scopes = install.get("scopes")
    if scopes is None:
        return None
    if not isinstance(scopes, dict):
        sys.exit(1)
    matched = None
    want_keys = (target_scope, target_scope.lstrip("@"))
    for key, val in scopes.items():
        if key in want_keys:
            url = val.get("url") if isinstance(val, dict) else val
            if not isinstance(url, str) or not url:
                sys.exit(1)
            matched = url
    return matched


def match_glob(rel_path, pattern):
    pat = pattern.strip()
    while pat.startswith("./"):
        pat = pat[2:]
    pat = pat.rstrip("/")
    if not pat:
        return False
    regex_parts = []
    i = 0
    while i < len(pat):
        if pat[i : i + 3] == "**/":
            regex_parts.append("(?:.*/)?")
            i += 3
        elif pat[i : i + 2] == "**":
            regex_parts.append(".*")
            i += 2
        elif pat[i] == "*":
            regex_parts.append("[^/]*")
            i += 1
        elif pat[i] == "?":
            regex_parts.append("[^/]")
            i += 1
        else:
            regex_parts.append(re.escape(pat[i]))
            i += 1
    return re.fullmatch("".join(regex_parts), rel_path) is not None


def workspace_includes(ws_spec, rel_path):
    if isinstance(ws_spec, dict):
        ws_spec = ws_spec.get("packages")
    if not isinstance(ws_spec, list) or not ws_spec:
        return False
    included = False
    for raw in ws_spec:
        if not isinstance(raw, str):
            continue
        if raw.startswith("!"):
            if match_glob(rel_path, raw[1:]):
                included = False
        elif match_glob(rel_path, raw):
            included = True
    return included


def find_project_root(start_dir):
    nearest_pkg = None
    for directory in (start_dir, *start_dir.parents):
        pkg_json = directory / "package.json"
        if pkg_json.is_file():
            nearest_pkg = directory
            break
    if nearest_pkg is None:
        return start_dir
    ws_root = nearest_pkg
    for directory in nearest_pkg.parents:
        pkg_json = directory / "package.json"
        if not pkg_json.is_file():
            continue
        try:
            data = json.loads(pkg_json.read_text(encoding="utf-8"))
        except (OSError, UnicodeDecodeError, json.JSONDecodeError):
            continue
        if isinstance(data, dict):
            rel = nearest_pkg.relative_to(directory).as_posix()
            if workspace_includes(data.get("workspaces"), rel):
                ws_root = directory
    return ws_root


cwd = pathlib.Path(cwd_arg).resolve()
project_root = find_project_root(cwd)
global_bunfig = (
    pathlib.Path(xdg_env) / ".bunfig.toml"
    if xdg_env
    else pathlib.Path(home_arg) / ".bunfig.toml"
)

effective = ""
for val in (
    read_npmrc_scope(pathlib.Path(user_npmrc), scope),
    read_npmrc_scope(project_root / ".npmrc", scope),
    read_bunfig_scope(global_bunfig, scope),
    read_bunfig_scope(project_root / "bunfig.toml", scope),
):
    if val is not None:
        effective = val
print(effective)
EOF
}
