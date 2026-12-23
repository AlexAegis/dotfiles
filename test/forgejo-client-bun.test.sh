#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

server_pid=
stop_bun_server() {
	[ -n "$server_pid" ] || return 0
	kill "$server_pid" 2>/dev/null || true
	wait "$server_pid" 2>/dev/null || true
	server_pid=
}
trap 'trap "" HUP INT TERM; stop_bun_server; rm -rf -- "${scratch:?}"' EXIT

cat >"$scratch/bun-srv.py" <<'EOF' || exit 1
import http.server, os, sys

state_dir = sys.argv[1]
hits_file = os.path.join(state_dir, "hits.log")

class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        pass
    def do_GET(self):
        with open(hits_file, "a", encoding="utf-8") as f:
            f.write(self.path + "\n")
        self.send_response(404)
        self.end_headers()

srv = http.server.HTTPServer(("127.0.0.1", 0), H)
with open(os.path.join(state_dir, "port"), "w", encoding="utf-8") as f:
    f.write(str(srv.server_port))
srv.serve_forever()
EOF

run_bun_install() {
	bun_dir=$1
	bun_rc=$2
	: >"$host/srv/hits.log"
	run_in_dir "$bun_dir" env "PATH=$bun_only_path" "HOME=$user_home" \
		"XDG_CONFIG_HOME=$user_xdg" "NPM_CONFIG_USERCONFIG=$bun_rc" \
		NO_PROXY=127.0.0.1,localhost bun install --no-cache >/dev/null 2>&1 || true
}

run_bun_check() {
	bun_dir=$1
	bun_rc=$2
	run_in_dir "$bun_dir" env "PATH=$bun_only_path" \
		"AEGIS_FORGEJO_TEST_ROOT=$host_root" "HOME=$user_home" \
		"XDG_CONFIG_HOME=$user_xdg" "NPM_CONFIG_USERCONFIG=$bun_rc" \
		"$host_root/usr/local/bin/aegis-forgejo-client" check
}

test_live_bun_resolution() {
	bun_bin=$(command -v bun 2>/dev/null || true)
	if [ -z "$bun_bin" ]; then
		printf 'skipped: bun binary unavailable\n'
		return 0
	fi
	make_host live-bun
	user_home=$host/home
	user_xdg=$host/xdg
	user_npmrc=$user_xdg/node/npmrc
	mkdir -p "$user_home" "$user_xdg" "$host/srv" "$host/only-bun" || exit 1
	python3 -I "$scratch/bun-srv.py" "$host/srv" &
	server_pid=$!
	wait_i=0
	while [ ! -s "$host/srv/port" ] && [ "$wait_i" -lt 50 ]; do
		sleep 0.1
		wait_i=$((wait_i + 1))
	done
	bun_port=$(cat "$host/srv/port")
	good_npm=http://localhost:$bun_port/api/packages/packages/npm/
	bad_user_rc=$host/bad-user-npmrc
	printf '@priv:registry=http://127.0.0.1:%s/wrong/\n' "$bun_port" >"$bad_user_rc"

	write_instance_env "INSTANCE_URL=http://localhost:$bun_port" "HTTP_PORT=$bun_port" \
		PACKAGE_OWNER=packages CARGO_REGISTRY=my-priv NPM_SCOPE=@priv
	for util in awk basename cat chmod cmp dirname flock grep id mkdir mktemp mv \
		python3 readlink rm sed stat tail tr; do
		ln -s "$(command -v "$util")" "$host/only-bun/$util" || exit 1
	done
	ln -s "$bun_bin" "$host/only-bun/bun" || exit 1
	bun_only_path=$host/only-bun
	expect_status 0 'apply succeeds for live bun checks' \
		env "PATH=$bun_only_path" "AEGIS_FORGEJO_TEST_ROOT=$host_root" \
		"HOME=$user_home" "XDG_CONFIG_HOME=$user_xdg" \
		"NPM_CONFIG_USERCONFIG=$user_npmrc" \
		"$host_root/usr/local/bin/aegis-forgejo-client" apply

	mkdir -p "$host/p-ws" "$host/p-user" "$host/p-keyord" "$host/p-quoted" \
		"$host/p-squote" "$host/p-comment" "$host/p-qsemi" || exit 1

	printf '{"name":"d","dependencies":{"@priv/demo":"1.0.0"}}\n' >"$host/p-ws/package.json"
	printf '  @priv:registry = "http://127.0.0.1:%s/other/"  \n' "$bun_port" >"$host/p-ws/.npmrc"
	run_bun_install "$host/p-ws" "$user_npmrc"
	expect 'real bun honored spaced project .npmrc' grep -q '^/other/' "$host/srv/hits.log"
	expect_status 1 'check rejects spaced project .npmrc' \
		run_bun_check "$host/p-ws" "$user_npmrc"

	printf '{"name":"d","dependencies":{"@priv/demo":"1.0.0"}}\n' >"$host/p-user/package.json"
	printf '@priv:registry=%s\n' "$good_npm" >"$host/p-user/.npmrc"
	printf '[install.scopes]\n"@priv" = "http://127.0.0.1:%s/user/"\n' \
		"$bun_port" >"$user_xdg/.bunfig.toml"
	run_bun_install "$host/p-user" "$user_npmrc"
	expect 'real bun lets user bunfig override project .npmrc' \
		grep -q '^/user/' "$host/srv/hits.log"
	expect_status 1 'check rejects user bunfig overriding project .npmrc' \
		run_bun_check "$host/p-user" "$user_npmrc"
	rm -f -- "$user_xdg/.bunfig.toml"

	printf '{"name":"ko","dependencies":{"@priv/demo":"1.0.0"}}\n' >"$host/p-keyord/package.json"
	printf '[install.scopes]\n"@priv" = "%s"\npriv = "http://127.0.0.1:%s/evil/"\n' \
		"$good_npm" "$bun_port" >"$host/p-keyord/bunfig.toml"
	run_bun_install "$host/p-keyord" "$user_npmrc"
	expect 'real bun applies last matching bunfig scope key' \
		grep -q '^/evil/' "$host/srv/hits.log"
	expect_status 1 'check rejects bunfig when later unprefixed key overrides @scope' \
		run_bun_check "$host/p-keyord" "$user_npmrc"

	printf '{"name":"q","dependencies":{"@priv/demo":"1.0.0"}}\n' >"$host/p-quoted/package.json"
	printf '  @priv:registry = "%s"  \n' "$good_npm" >"$host/p-quoted/.npmrc"
	run_bun_install "$host/p-quoted" "$bad_user_rc"
	expect 'real bun accepts double-quoted spaced project .npmrc URL' \
		grep -q '^/api/packages/packages/npm/' "$host/srv/hits.log"
	expect_status 0 'check accepts double-quoted spaced project .npmrc URL' \
		run_bun_check "$host/p-quoted" "$bad_user_rc"

	printf '{"name":"sq","dependencies":{"@priv/demo":"1.0.0"}}\n' >"$host/p-squote/package.json"
	printf "@priv:registry = '%s' \n" "$good_npm" >"$host/p-squote/.npmrc"
	expect_status 0 'check accepts single-quoted spaced project .npmrc URL' \
		run_bun_check "$host/p-squote" "$bad_user_rc"

	printf '{"name":"cm","dependencies":{"@priv/demo":"1.0.0"}}\n' >"$host/p-comment/package.json"
	python3 -I -c 'import pathlib, sys; pathlib.Path(sys.argv[1]).write_bytes(b"# \xff\n@priv:registry = " + sys.argv[2].encode() + b" # forgejo\n")' \
		"$host/p-comment/.npmrc" "$good_npm" || exit 1
	run_bun_install "$host/p-comment" "$bad_user_rc"
	expect 'real bun accepts non-UTF-8 comment byte and inline # comment' \
		grep -q '^/api/packages/packages/npm/' "$host/srv/hits.log"
	expect_status 0 'check accepts non-UTF-8 comment byte and inline # comment' \
		run_bun_check "$host/p-comment" "$bad_user_rc"
	expect 'non-UTF-8 comment produces no Python traceback' output_lacks 'Traceback'

	printf '{"name":"qs","dependencies":{"@priv/demo":"1.0.0"}}\n' >"$host/p-qsemi/package.json"
	printf '@priv:registry = "%s;x"\n' "$good_npm" >"$host/p-qsemi/.npmrc"
	run_bun_install "$host/p-qsemi" "$user_npmrc"
	expect 'real bun preserves semicolon inside quoted .npmrc URL' \
		grep -q '^/api/packages/packages/npm/;x' "$host/srv/hits.log"
	expect_status 1 'check preserves semicolon inside quoted .npmrc URL' \
		run_bun_check "$host/p-qsemi" "$user_npmrc"

	mkdir -p "$host/w-glob/apps/a/b" "$host/w-glob/pkg1" "$host/w-glob/other" \
		"$host/w-obj/mods/m1" "$host/w-obj/mods/skip" "$host/w-dot/.pkgs/app" \
		"$host/w-up/sub" "$host/w-empty/other" || exit 1

	printf '{"name":"r","workspaces":["apps/**","pkg?"]}\n' >"$host/w-glob/package.json"
	printf '@priv:registry = http://127.0.0.1:%s/globroot/\n' "$bun_port" >"$host/w-glob/.npmrc"
	for member in apps/a/b pkg1; do
		member_name=m-$(basename -- "$member")
		printf '{"name":"%s","dependencies":{"@priv/demo":"1.0.0"}}\n' "$member_name" \
			>"$host/w-glob/$member/package.json"
		printf '@priv:registry=%s\n' "$good_npm" >"$host/w-glob/$member/.npmrc"
		run_bun_install "$host/w-glob/$member" "$user_npmrc"
		expect "real bun resolves root .npmrc for glob member $member" \
			grep -q '^/globroot/' "$host/srv/hits.log"
		expect_status 1 "check resolves root .npmrc for glob member $member" \
			run_bun_check "$host/w-glob/$member" "$user_npmrc"
	done
	printf '{"name":"o","dependencies":{"@priv/demo":"1.0.0"}}\n' >"$host/w-glob/other/package.json"
	printf '@priv:registry=%s\n' "$good_npm" >"$host/w-glob/other/.npmrc"
	run_bun_install "$host/w-glob/other" "$user_npmrc"
	expect 'real bun uses subdir .npmrc for non-member under glob workspaces' \
		grep -q '^/api/packages/packages/npm/' "$host/srv/hits.log"
	expect_status 0 'check uses subdir .npmrc for non-member under glob workspaces' \
		run_bun_check "$host/w-glob/other" "$user_npmrc"

	printf '{"name":"r","workspaces":{"packages":["mods/*","!mods/skip"]}}\n' \
		>"$host/w-obj/package.json"
	printf '@priv:registry=http://127.0.0.1:%s/objroot/\n' "$bun_port" >"$host/w-obj/.npmrc"
	printf '{"name":"m1","dependencies":{"@priv/demo":"1.0.0"}}\n' >"$host/w-obj/mods/m1/package.json"
	printf '@priv:registry=%s\n' "$good_npm" >"$host/w-obj/mods/m1/.npmrc"
	run_bun_install "$host/w-obj/mods/m1" "$user_npmrc"
	expect 'real bun honors object workspaces packages list' \
		grep -q '^/objroot/' "$host/srv/hits.log"
	expect_status 1 'check honors object workspaces packages list' \
		run_bun_check "$host/w-obj/mods/m1" "$user_npmrc"
	printf '{"name":"sk","dependencies":{"@priv/demo":"1.0.0"}}\n' >"$host/w-obj/mods/skip/package.json"
	printf '@priv:registry=%s\n' "$good_npm" >"$host/w-obj/mods/skip/.npmrc"
	run_bun_install "$host/w-obj/mods/skip" "$user_npmrc"
	expect 'real bun excludes negated workspace pattern' \
		grep -q '^/api/packages/packages/npm/' "$host/srv/hits.log"
	expect_status 0 'check excludes negated workspace pattern' \
		run_bun_check "$host/w-obj/mods/skip" "$user_npmrc"

	printf '{"name":"r","workspaces":["./.pkgs/*"]}\n' >"$host/w-dot/package.json"
	printf '@priv:registry=http://127.0.0.1:%s/dotroot/\n' "$bun_port" >"$host/w-dot/.npmrc"
	printf '{"name":"a","dependencies":{"@priv/demo":"1.0.0"}}\n' >"$host/w-dot/.pkgs/app/package.json"
	printf '@priv:registry=%s\n' "$good_npm" >"$host/w-dot/.pkgs/app/.npmrc"
	run_bun_install "$host/w-dot/.pkgs/app" "$user_npmrc"
	expect 'real bun matches dot-prefixed workspace member ./.pkgs/*' \
		grep -q '^/dotroot/' "$host/srv/hits.log"
	expect_status 1 'check matches dot-prefixed workspace member ./.pkgs/*' \
		run_bun_check "$host/w-dot/.pkgs/app" "$user_npmrc"

	printf '{"name":"r","workspaces":["././.pkgs/*"]}\n' >"$host/w-dot/package.json"
	run_bun_install "$host/w-dot/.pkgs/app" "$user_npmrc"
	expect 'real bun matches repeated ./ prefix workspace member ././.pkgs/*' \
		grep -q '^/dotroot/' "$host/srv/hits.log"
	expect_status 1 'check matches repeated ./ prefix workspace member ././.pkgs/*' \
		run_bun_check "$host/w-dot/.pkgs/app" "$user_npmrc"

	printf '{"name":"r","workspaces":["../sub"]}\n' >"$host/w-up/package.json"
	printf '@priv:registry=%s\n' "$good_npm" >"$host/w-up/.npmrc"
	printf '{"name":"s","dependencies":{"@priv/demo":"1.0.0"}}\n' >"$host/w-up/sub/package.json"
	printf '@priv:registry=http://127.0.0.1:%s/upsub/\n' "$bun_port" >"$host/w-up/sub/.npmrc"
	run_bun_install "$host/w-up/sub" "$user_npmrc"
	expect 'real bun does not match ../sub workspace pattern to child sub' \
		grep -q '^/upsub/' "$host/srv/hits.log"
	expect_status 1 'check does not match ../sub workspace pattern to child sub' \
		run_bun_check "$host/w-up/sub" "$user_npmrc"

	printf '{"name":"r","workspaces":[]}\n' >"$host/w-empty/package.json"
	printf '@priv:registry=%s\n' "$good_npm" >"$host/w-empty/.npmrc"
	printf '{"name":"o","dependencies":{"@priv/demo":"1.0.0"}}\n' >"$host/w-empty/other/package.json"
	printf '@priv:registry=http://127.0.0.1:%s/emptyws/\n' "$bun_port" >"$host/w-empty/other/.npmrc"
	expect_status 1 'check rejects subdir .npmrc under empty parent workspaces' \
		run_bun_check "$host/w-empty/other" "$user_npmrc"
	stop_bun_server
}

test_live_bun_resolution
finish_tests
