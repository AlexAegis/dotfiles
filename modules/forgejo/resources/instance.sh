# shellcheck shell=sh

: "${aegis_forgejo_example_file:?}" "${aegis_forgejo_instance_file:?}"

aegis_forgejo_instance_kinds='HOST_NAME:host_name HTTP_PORT:port'

aegis_forgejo_kind_of() {
	for instance_pair in $aegis_forgejo_instance_kinds; do
		if [ "${instance_pair%%:*}" = "$1" ]; then
			printf '%s\n' "${instance_pair#*:}"
			return 0
		fi
	done
	return 1
}

aegis_forgejo_matches() {
	printf '%s\n' "$1" | LC_ALL=C grep -Eqx -- "$2"
}

aegis_forgejo_value_fault() {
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
	done <"$1"
}

aegis_forgejo_instance_value() {
	aegis_forgejo_kind_of "$1" >/dev/null || return 1
	eval "printf '%s\\n' \"\$aegis_forgejo_instance_$1\""
}

aegis_forgejo_load_instance() {
	for instance_source in "$aegis_forgejo_example_file" \
		"$aegis_forgejo_instance_file"; do
		[ -r "$instance_source" ] || {
			aegis_forgejo_error "missing $instance_source"
			return 1
		}
	done
	for instance_pair in $aegis_forgejo_instance_kinds; do
		unset "aegis_forgejo_instance_${instance_pair%%:*}"
	done
	aegis_forgejo_read_instance_file "$aegis_forgejo_example_file" || return 1
	for instance_pair in $aegis_forgejo_instance_kinds; do
		eval "instance_key_state=\${aegis_forgejo_instance_${instance_pair%%:*}+set}"
		[ -n "$instance_key_state" ] || {
			aegis_forgejo_error \
				"$aegis_forgejo_example_file: missing default for ${instance_pair%%:*}"
			return 1
		}
	done
	aegis_forgejo_read_instance_file "$aegis_forgejo_instance_file" || return 1
	instance_fault_count=0
	for instance_pair in $aegis_forgejo_instance_kinds; do
		instance_key=${instance_pair%%:*}
		eval "instance_value=\$aegis_forgejo_instance_$instance_key"
		if [ -n "$instance_value" ]; then
			instance_fault=$(aegis_forgejo_value_fault \
				"${instance_pair#*:}" "$instance_value")
			instance_fault=${instance_fault:+$instance_fault: $instance_value}
		else
			instance_fault='is empty'
		fi
		[ -z "$instance_fault" ] || {
			aegis_forgejo_error \
				"$aegis_forgejo_instance_file: $instance_key $instance_fault"
			instance_fault_count=$((instance_fault_count + 1))
		}
	done
	[ "$instance_fault_count" -eq 0 ]
}
