# shellcheck shell=sh

: "${aegis_forgejo_example_file:?}" "${aegis_forgejo_instance_file:?}"
: "${aegis_forgejo_instance_local_file:?}" "${aegis_forgejo_admin_owner:?}"
: "${aegis_forgejo_work_dir:?}" "${aegis_forgejo_config_dir:?}"
: "${aegis_forgejo_instance_dir:?}"

aegis_forgejo_instance_kinds='HOST_NAME:host_name HTTP_PORT:port
BACKUP_KEEP:kept_count ADMIN_NAME:name ADMIN_EMAIL:email PACKAGE_OWNER:name
MIRROR_OWNER:name CARGO_REGISTRY:name NPM_SCOPE:scope BACKUP_DIR:backup_dir'
aegis_forgejo_core_keys='HOST_NAME HTTP_PORT BACKUP_KEEP'
aegis_forgejo_client_keys="$aegis_forgejo_core_keys PACKAGE_OWNER CARGO_REGISTRY NPM_SCOPE"
aegis_forgejo_mirror_keys="$aegis_forgejo_core_keys ADMIN_NAME MIRROR_OWNER"
aegis_forgejo_unset_keys=

aegis_forgejo_kind_of() {
	for instance_pair in $aegis_forgejo_instance_kinds; do
		if [ "${instance_pair%%:*}" = "$1" ]; then
			printf '%s\n' "${instance_pair#*:}"
			return 0
		fi
	done
	return 1
}

aegis_forgejo_newline='
'

aegis_forgejo_matches() {
	case $1 in
		*"$aegis_forgejo_newline"*) return 1 ;;
	esac
	printf '%s\n' "$1" | LC_ALL=C grep -Eqx -- "$2"
}

aegis_forgejo_strip_trailing_slashes() {
	stripped_path=$1
	while [ "$stripped_path" != / ] &&
		[ "${stripped_path%/}" != "$stripped_path" ]; do
		stripped_path=${stripped_path%/}
	done
	printf '%s\n' "$stripped_path"
}

aegis_forgejo_resolved_dir() {
	case "$1/" in
		*/./* | */../*) return 1 ;;
	esac
	resolved_input=$(aegis_forgejo_strip_trailing_slashes "$1")
	[ -d "$resolved_input" ] && [ ! -L "$resolved_input" ] &&
		readlink -e -- "$resolved_input"
}

aegis_forgejo_backup_dir_path_fault() {
	case $1 in
		*"$aegis_forgejo_newline"*)
			printf 'is not a single-line path\n'
			return 0
			;;
		/*) ;;
		*)
			printf 'is not an absolute path\n'
			return 0
			;;
	esac
	case "$1/" in
		*/./* | */../*)
			printf 'must not contain . or .. path segments\n'
			return 0
			;;
	esac
	backup_dir_clean=$(aegis_forgejo_strip_trailing_slashes "$1")
	if [ "$backup_dir_clean" = / ]; then
		printf 'must not be /\n'
		return 0
	fi
	if [ -e "$backup_dir_clean" ] && [ ! -L "$backup_dir_clean" ] &&
		[ ! -d "$backup_dir_clean" ]; then
		printf 'does not exist or is not a directory\n'
		return 0
	fi
	backup_dir_resolved=$(readlink -m -- "$backup_dir_clean") || {
		printf 'cannot resolve path\n'
		return 0
	}
	if [ "$backup_dir_resolved" = / ]; then
		printf 'must not be /\n'
		return 0
	fi
	for saved_dir in "$aegis_forgejo_work_dir" "$aegis_forgejo_config_dir" \
		"$aegis_forgejo_instance_dir"; do
		saved_resolved=$(readlink -m -- "$saved_dir") || {
			printf 'cannot resolve backed-up directory %s\n' "$saved_dir"
			return 0
		}
		case "$backup_dir_resolved/" in
			"$saved_resolved"/*)
				printf 'must not be inside backed-up directory %s\n' \
					"$saved_resolved"
				return 0
				;;
		esac
		case "$saved_resolved/" in
			"$backup_dir_resolved"/*)
				printf 'must not contain backed-up directory %s\n' \
					"$saved_resolved"
				return 0
				;;
		esac
	done
	if [ -L "$backup_dir_clean" ]; then
		printf 'must not be a symlink\n'
		return 0
	fi
	return 0
}

aegis_forgejo_backup_dir_fault() {
	path_fault=$(aegis_forgejo_backup_dir_path_fault "$1")
	if [ -n "$path_fault" ]; then
		printf '%s\n' "$path_fault"
		return 0
	fi
	aegis_forgejo_resolved_dir "$1" >/dev/null || {
		printf 'does not exist or is not a directory\n'
		return 0
	}
	return 0
}

aegis_forgejo_value_fault() {
	name_pattern='[A-Za-z0-9]([A-Za-z0-9_-]{0,38}[A-Za-z0-9])?'
	label_pattern='[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?'
	case $1 in
		host_name)
			if [ "${#2}" -gt 253 ] ||
				! aegis_forgejo_matches "$2" "$label_pattern(\.$label_pattern)*" ||
				aegis_forgejo_matches "$2" '[0-9.]+'; then
				printf 'is not a valid hostname\n'
			fi
			;;
		port)
			if ! aegis_forgejo_matches "$2" '[1-9][0-9]{3,4}' ||
				[ "$2" -lt 1024 ] || [ "$2" -gt 65535 ]; then
				printf 'must be a port between 1024 and 65535\n'
			fi
			;;
		kept_count)
			aegis_forgejo_matches "$2" '[1-9][0-9]{0,5}' ||
				printf 'must be an integer from 1 to 999999\n'
			;;
		name)
			aegis_forgejo_matches "$2" "$name_pattern" ||
				printf 'must use letters, digits, - and _ (1 to 40 chars)\n'
			;;
		email)
			aegis_forgejo_matches "$2" \
				"[A-Za-z0-9][A-Za-z0-9._%+-]*@$label_pattern(\.$label_pattern)+" ||
				printf 'is not a valid email address\n'
			;;
		scope)
			aegis_forgejo_matches "$2" '@[a-z0-9]([a-z0-9_-]{0,38}[a-z0-9])?' ||
				printf 'must start with @ and use lowercase letters, digits, - and _\n'
			;;
		backup_dir) aegis_forgejo_backup_dir_fault "$2" ;;
		*) printf 'has no validator\n' ;;
	esac
	return 0
}

aegis_forgejo_read_instance_file() {
	instance_line_number=0
	while IFS= read -r instance_line || [ -n "$instance_line" ]; do
		instance_line_number=$((instance_line_number + 1))
		case $instance_line in
			'' | '#'*) continue ;;
			*=*) ;;
			*)
				aegis_forgejo_error "$1:$instance_line_number: expected KEY=value"
				return 1
				;;
		esac
		instance_key=${instance_line%%=*}
		aegis_forgejo_kind_of "$instance_key" >/dev/null || {
			aegis_forgejo_error \
				"$1:$instance_line_number: unknown key $instance_key"
			return 1
		}
		eval "aegis_forgejo_instance_$instance_key=\${instance_line#*=}"
		eval "aegis_forgejo_source_$instance_key=\$1"
	done <"$1"
}

aegis_forgejo_instance_value() {
	aegis_forgejo_kind_of "$1" >/dev/null || return 1
	eval "printf '%s\\n' \"\$aegis_forgejo_instance_$1\""
}

aegis_forgejo_require_instance_value() {
	required_value=$(aegis_forgejo_instance_value "$1") || return 1
	if [ -z "$required_value" ]; then
		required_origin=
		eval "required_origin=\${aegis_forgejo_source_$1:-\$aegis_forgejo_instance_local_file}"
		aegis_forgejo_error "$required_origin: $1 is not set"
		return 1
	fi
	printf '%s\n' "$required_value"
}

aegis_forgejo_check_regular_instance_file() {
	if [ -L "$1" ]; then
		aegis_forgejo_error "refusing symlink config file: $1"
		return 1
	fi
	if [ ! -e "$1" ]; then
		aegis_forgejo_error "missing $1"
		return 1
	fi
	if [ ! -f "$1" ]; then
		aegis_forgejo_error "refusing non-regular config file: $1"
		return 1
	fi
	if [ ! -r "$1" ]; then
		aegis_forgejo_error "cannot read $1"
		return 1
	fi
}

aegis_forgejo_load_instance_keys() {
	validated_keys=$1
	aegis_forgejo_unset_keys=
	for instance_source in "$aegis_forgejo_example_file" \
		"$aegis_forgejo_instance_file"; do
		aegis_forgejo_check_regular_instance_file "$instance_source" || return 1
	done
	for instance_pair in $aegis_forgejo_instance_kinds; do
		unset "aegis_forgejo_instance_${instance_pair%%:*}" \
			"aegis_forgejo_source_${instance_pair%%:*}"
	done
	aegis_forgejo_read_instance_file "$aegis_forgejo_example_file" || return 1
	for instance_pair in $aegis_forgejo_instance_kinds; do
		instance_key=${instance_pair%%:*}
		eval "instance_key_state=\${aegis_forgejo_instance_$instance_key+set}
			instance_value=\${aegis_forgejo_instance_$instance_key-}"
		[ -n "$instance_key_state" ] || {
			aegis_forgejo_error \
				"$aegis_forgejo_example_file: missing default for $instance_key"
			return 1
		}
		case " $aegis_forgejo_core_keys " in
			*" $instance_key "*)
				[ -n "$instance_value" ] || {
					aegis_forgejo_error \
						"$aegis_forgejo_example_file: $instance_key is empty"
					return 1
				}
				;;
		esac
	done
	aegis_forgejo_read_instance_file "$aegis_forgejo_instance_file" || return 1
	if [ -e "$aegis_forgejo_instance_local_file" ] ||
		[ -L "$aegis_forgejo_instance_local_file" ]; then
		aegis_forgejo_check_regular_instance_file \
			"$aegis_forgejo_instance_local_file" || return 1
		if ! local_meta=$(stat -c '%a %U:%G' -- \
			"$aegis_forgejo_instance_local_file" 2>/dev/null); then
			aegis_forgejo_error "cannot stat $aegis_forgejo_instance_local_file"
			return 1
		fi
		if [ "$local_meta" != "644 $aegis_forgejo_admin_owner" ]; then
			aegis_forgejo_error \
				"invalid permissions or owner on $aegis_forgejo_instance_local_file (expected 644 $aegis_forgejo_admin_owner, got $local_meta)"
			return 1
		fi
		aegis_forgejo_read_instance_file "$aegis_forgejo_instance_local_file" ||
			return 1
	fi
	instance_fault_count=0
	instance_origin=
	for instance_pair in $aegis_forgejo_instance_kinds; do
		instance_key=${instance_pair%%:*}
		eval "instance_value=\$aegis_forgejo_instance_$instance_key
			instance_origin=\${aegis_forgejo_source_$instance_key:-\$aegis_forgejo_instance_file}"
		if [ -n "$instance_value" ]; then
			case " ${validated_keys:-$instance_key} " in
				*" $instance_key "*) ;;
				*) continue ;;
			esac
			instance_fault=$(aegis_forgejo_value_fault \
				"${instance_pair#*:}" "$instance_value")
			instance_fault=${instance_fault:+$instance_fault: $instance_value}
		else
			case " $aegis_forgejo_core_keys " in
				*" $instance_key "*) instance_fault='is empty' ;;
				*)
					instance_fault=
					aegis_forgejo_unset_keys="$aegis_forgejo_unset_keys $instance_key"
					;;
			esac
		fi
		[ -z "$instance_fault" ] || {
			aegis_forgejo_error "$instance_origin: $instance_key $instance_fault"
			instance_fault_count=$((instance_fault_count + 1))
		}
	done
	[ "$instance_fault_count" -eq 0 ]
}

aegis_forgejo_load_instance() {
	aegis_forgejo_load_instance_keys ''
}

aegis_forgejo_load_core_instance() {
	aegis_forgejo_load_instance_keys "$aegis_forgejo_core_keys"
}

aegis_forgejo_load_client_instance() {
	aegis_forgejo_load_instance_keys "$aegis_forgejo_client_keys"
}

aegis_forgejo_load_mirror_instance() {
	aegis_forgejo_load_instance_keys "$aegis_forgejo_mirror_keys"
}
