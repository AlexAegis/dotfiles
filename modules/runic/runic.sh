#!/bin/sh

entries=
script='nordic'

show_version() {
	printf '%s\n' "Version: 0.1.0"
	exit 0
}

show_help() {
	echo "runic $(show_version)
-h, --help                    -- Print information on usage and flags then
                                 exit
"
	exit 0
}

interpret_args() {
	IFS='
'
	while :; do
		case $1 in
			-h | -\? | --help) show_help ;;
			-v | --version) show_version ;;
			-s | --script)
				if [ "$2" = 'nordic' ]; then
					script="$2"
				elif [ "$2" = 'hungarian' ]; then
					printf 'Unsupported script: %s\n' "$2" >&2
					exit 1
				else
					printf 'Invalid script: %s\n' "$2" >&2
					exit 1
				fi
				shift
				;;
			--) ;;
			-?*) printf 'Unknown option (ignored): %s\n' "$1" >&2 ;;
			*)
				if [ "$1" ]; then
					if [ "$entries" ]; then
						entries="$entries${IFS:-\0}$1"
					else
						entries="$1"
					fi
				else
					break
				fi
				;;
		esac
		shift
	done
}

transform_entries() {
	insert_space=$1
	shift
	while [ "$1" ]; do
		[ "$insert_space" = 'true' ] && [ "$char" ] && printf ' '
		tmp="$1"
		while [ -n "$tmp" ]; do
			rest="${tmp#?}"
			char="${tmp%"$rest"}"
			if [ "$script" = "nordic" ]; then
				case $char in
					a | A) printf 'ᚨ' ;;
					b | B) printf 'ᛒ' ;;
					c | C) printf 'ᚲ' ;;
					d | D) printf 'ᛞ' ;;
					e | E) printf 'ᛖ' ;;
					f | F) printf 'ᚠ' ;;
					g | G) printf 'ᚷ' ;;
					h | H) printf 'ᚺ' ;;
					i | I) printf 'ᛁ' ;;
					j | J) printf 'ᛃ' ;;
					k | K) printf 'ᚴ' ;;
					l | L) printf 'ᛚ' ;;
					m | M) printf 'ᛗ' ;;
					n | N) printf 'ᚾ' ;;
					o | O) printf 'ᛟ' ;;
					p | P) printf 'ᛈ' ;;
					q | Q) printf 'ᛩ' ;;
					r | R) printf 'ᚱ' ;;
					s | S) printf 'ᛋ' ;;
					t | T) printf 'ᛏ' ;;
					u | U) printf 'ᚢ' ;;
					v | V) printf 'ᚡ' ;;
					w | W) printf 'ᚹ' ;;
					x | X) printf 'ᛪ' ;;
					y | Y) printf 'ᚤ' ;;
					z | Z) printf 'ᛉ' ;;
					*) printf '%s' "$char" ;;
				esac
			fi
			tmp="$rest"
		done
		shift
	done
}

args_with_parameters="-s
--script"

case $- in *f*) caller_noglob=1 ;; *) caller_noglob= ;; esac
set -f
parsed_args=$(parse_args "$args_with_parameters" "$@") || exit 1

old_ifs="$IFS"
IFS='
'
# shellcheck disable=SC2086 # intentional newline split, globbing off
set -- $parsed_args
IFS="$old_ifs"

interpret_args "$@"

# shellcheck disable=SC2086
transform_entries 'true' $entries
[ "$caller_noglob" ] || set +f

if [ -z "$entries" ]; then
	while read -r line; do
		transform_entries 'false' "$line"
		printf '\n'
	done
else
	printf '\n'
fi
