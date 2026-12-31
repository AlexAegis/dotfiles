# shellcheck shell=sh

setup_forgejo_ci_stubs() {
	stub_root=$1
	mkdir -p "$stub_root/bin" "$stub_root/fixtures" || exit 1

	cat >"$stub_root/fixtures/releases.json" <<'EOF' || exit 1
[
  {"tag_name": "v99.0.0", "draft": true, "prerelease": false},
  {"tag_name": "v98.0.0", "draft": false, "prerelease": true},
  {"tag_name": "v90.0.0-test", "draft": false, "prerelease": false},
  {"tag_name": "v18.0.0-rc1", "draft": false, "prerelease": true},
  {"tag_name": "v17.0.5", "draft": false, "prerelease": false},
  {"tag_name": "v17.0.4", "draft": false, "prerelease": false},
  {"tag_name": "v9.0.9", "draft": false, "prerelease": false},
  {"tag_name": "v11.0.10", "draft": false, "prerelease": false}
]
EOF

	cat >"$stub_root/fixtures/forgejo-17.0.5-linux-amd64" <<'EOF' || exit 1
#!/bin/sh
printf 'Forgejo stub version 17.0.5\n'
EOF

	(
		cd "$stub_root/fixtures" &&
			sha256sum forgejo-17.0.5-linux-amd64 >forgejo-17.0.5-linux-amd64.sha256
	) || exit 1

	printf '%s  forgejo-17.0.5-linux-amd64\n' \
		'0000000000000000000000000000000000000000000000000000000000000000' \
		>"$stub_root/fixtures/forgejo-17.0.5-linux-amd64.bad.sha256" || exit 1

	{
		cat "$stub_root/fixtures/forgejo-17.0.5-linux-amd64.sha256"
		printf 'MALFORMED CHECKSUM LINE\n'
	} >"$stub_root/fixtures/forgejo-17.0.5-linux-amd64.malformed.sha256" || exit 1

	cat >"$stub_root/bin/curl" <<'EOF' || exit 1
#!/bin/sh
set -eu

ua=''
fail=0
fail_early=0
location=0
retry=0
connect_timeout=0
max_time=0
remote_all=0
urls_file=$(mktemp)
trap 'rm -f -- "$urls_file"' EXIT

require_positive_int() {
	case $1 in
		'' | *[!0-9]* | 0) return 1 ;;
		*) return 0 ;;
	esac
}

check_release_ua() {
	trimmed=$1
	while :; do
		case $trimmed in
			[[:blank:]]*) trimmed=${trimmed#?} ;;
			*) break ;;
		esac
	done
	case $trimmed in
		'' | [Cc][Uu][Rr][Ll]* | [Ww][Gg][Ee][Tt]* | [Mm][Oo][Zz][Ii][Ll][Ll][Aa]* | [Hh][Tt][Tt][Pp]://* | [Hh][Tt][Tt][Pp][Ss]://*)
			return 1
			;;
		[A-Za-z0-9]*https://github.com/AlexAegis/dotfiles*)
			return 0
			;;
		*)
			return 1
			;;
	esac
}

handle_url() {
	url=$1
	printf '%s\t%s\n' "$ua" "$url" >>"$STUB_CURL_LOG"
	host_prefix=''
	case $url in
		https://code.forgejo.org/*) host_prefix=https://code.forgejo.org ;;
		https://codeberg.org/*) host_prefix=https://codeberg.org ;;
		*)
			printf 'curl: (22) unexpected URL: %s\n' "$url" >&2
			return 22
			;;
	esac
	if ! check_release_ua "$ua"; then
		if [ "$fail" -eq 1 ]; then
			printf 'curl: (22) The requested URL returned error: 403\n' >&2
			return 22
		fi
		printf 'Access denied, use non-generic UA and include contact details\n'
		return 0
	fi
	[ "$fail" -eq 1 ] || {
		printf 'curl: expected --fail for release host request\n' >&2
		return 2
	}
	[ "$location" -eq 1 ] || {
		printf 'curl: expected --location for release host request\n' >&2
		return 2
	}
	[ "$retry" -ge 1 ] || {
		printf 'curl: expected --retry for release host request\n' >&2
		return 2
	}
	[ "$connect_timeout" -ge 1 ] || {
		printf 'curl: expected --connect-timeout for release host request\n' >&2
		return 2
	}
	[ "$max_time" -ge 1 ] || {
		printf 'curl: expected --max-time for release host request\n' >&2
		return 2
	}
	if [ "${STUB_FAIL_HOST:-}" = all ] ||
		[ "${STUB_FAIL_HOST:-}" = "$host_prefix" ]; then
		printf 'curl: (22) The requested URL returned error: 504\n' >&2
		return 22
	fi
	rel=${url#"$host_prefix"}
	case $rel in
		/api/v1/repos/forgejo/forgejo/releases\?draft=false\&pre-release=false\&limit=*)
			if [ "${STUB_REQUIRE_CLEAN_HOST:-}" = "$host_prefix" ]; then
				for stale in forgejo-*-linux-amd64 forgejo-*-linux-amd64.sha256; do
					[ ! -e "$stale" ] || {
						printf 'curl: stale artifact left before %s: %s\n' \
							"$host_prefix" "$stale" >&2
						return 2
					}
				done
			fi
			cat "$STUB_RELEASES_JSON"
			if [ "${STUB_PARTIAL_API_HOST:-}" = "$host_prefix" ]; then
				printf 'curl: (18) transfer closed with outstanding read data\n' >&2
				return 18
			fi
			;;
		/forgejo/forgejo/releases/download/v17.0.5/forgejo-17.0.5-linux-amd64)
			[ "$remote_all" -eq 1 ] || {
				printf 'curl: expected --remote-name-all for binary\n' >&2
				return 2
			}
			if [ "${STUB_FAIL_BIN_HOST:-}" = "$host_prefix" ]; then
				printf 'curl: (22) The requested URL returned error: 504\n' >&2
				return 22
			fi
			cp "$STUB_BINARY_FILE" ./forgejo-17.0.5-linux-amd64
			;;
		/forgejo/forgejo/releases/download/v17.0.5/forgejo-17.0.5-linux-amd64.sha256)
			[ "$remote_all" -eq 1 ] || {
				printf 'curl: expected --remote-name-all for sha256\n' >&2
				return 2
			}
			if [ "${STUB_FAIL_SHA_HOST:-}" = "$host_prefix" ]; then
				printf 'curl: (22) The requested URL returned error: 504\n' >&2
				return 22
			fi
			cp "$STUB_SHA256_FILE" ./forgejo-17.0.5-linux-amd64.sha256
			;;
		*)
			printf 'curl: (22) unexpected URL: %s\n' "$url" >&2
			return 22
			;;
	esac
}

while [ $# -gt 0 ]; do
	case $1 in
		--fail | -f)
			fail=1
			;;
		--fail-early)
			fail_early=1
			;;
		--location | -L)
			location=1
			;;
		--retry)
			shift
			[ $# -gt 0 ] && require_positive_int "$1" || exit 2
			retry=$1
			;;
		--retry=*)
			val=${1#--retry=}
			require_positive_int "$val" || exit 2
			retry=$val
			;;
		--connect-timeout)
			shift
			[ $# -gt 0 ] && require_positive_int "$1" || exit 2
			connect_timeout=$1
			;;
		--connect-timeout=*)
			val=${1#--connect-timeout=}
			require_positive_int "$val" || exit 2
			connect_timeout=$val
			;;
		--max-time | -m)
			shift
			[ $# -gt 0 ] && require_positive_int "$1" || exit 2
			max_time=$1
			;;
		--max-time=*)
			val=${1#--max-time=}
			require_positive_int "$val" || exit 2
			max_time=$val
			;;
		--silent | -s | --show-error | -S)
			;;
		--remote-name-all)
			remote_all=1
			;;
		--user-agent | -A)
			shift
			[ $# -gt 0 ] || exit 2
			ua=$1
			;;
		--user-agent=*)
			ua=${1#--user-agent=}
			;;
		--header | -H)
			shift
			[ $# -gt 0 ] || exit 2
			case $1 in
				[Uu][Ss][Ee][Rr]-[Aa][Gg][Ee][Nn][Tt]:*)
					ua=${1#*:}
					;;
			esac
			;;
		--header=*)
			hdr=${1#--header=}
			case $hdr in
				[Uu][Ss][Ee][Rr]-[Aa][Gg][Ee][Nn][Tt]:*)
					ua=${hdr#*:}
					;;
			esac
			;;
		-*)
			printf 'curl: unsupported option in stub: %s\n' "$1" >&2
			exit 2
			;;
		https://* | http://*)
			printf '%s\n' "$1" >>"$urls_file"
			;;
		*)
			printf 'curl: unexpected argument in stub: %s\n' "$1" >&2
			exit 2
			;;
	esac
	shift
done

last_rc=0
while IFS= read -r url; do
	rc=0
	handle_url "$url" || rc=$?
	last_rc=$rc
	if [ "$rc" -ne 0 ] && [ "$fail_early" -eq 1 ]; then
		exit "$rc"
	fi
done <"$urls_file"
exit "$last_rc"
EOF
	chmod +x "$stub_root/bin/curl" || exit 1

	cat >"$stub_root/bin/sudo" <<'EOF' || exit 1
#!/bin/sh
set -eu
if [ $# -eq 5 ] && [ "$1" = install ] && [ "$2" = -m ] &&
	[ "$3" = 0755 ] && [ "$5" = /usr/local/bin/forgejo ]; then
	printf '%s\n' "$*" >>"$STUB_SUDO_LOG"
	install -m 0755 "$4" "$STUB_DEST/forgejo"
	exit 0
fi
printf 'unexpected sudo call: %s\n' "$*" >&2
exit 1
EOF
	chmod +x "$stub_root/bin/sudo" || exit 1
}
