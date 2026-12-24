#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=github-runner-image-helpers.sh
. "$(dirname -- "$0")/github-runner-image-helpers.sh"

libexec="$tmp/libexec"
state="$tmp/state"
quick_bin="$tmp/quick-bin"
mkdir -p "$libexec" "$state/images" "$state/logs" "$quick_bin" || exit 1
cp -- "$res/build-base-image.sh" "$res/provision-guest.sh" \
	"$res/aegis-runner-guest.sh" "$libexec" || exit 1
make_stub "$quick_bin/sleep" 'exec /usr/bin/sleep 0.1'

cat <<'EOF' >"$bin/systemctl-during-installation"
#!/bin/sh
for name in build-base-image.sh provision-guest.sh aegis-runner-guest.sh; do
	script="${AEGIS_RUNNER_LIBEXEC_DIR:?}/$name"
	{ cat "$script" && printf '\n'; } >"$script.new" &&
		chmod +x "$script.new" && mv -f -- "$script.new" "$script" || exit 1
done
EOF
chmod +x "$bin/systemctl-during-installation" || exit 1

build() {
	run_builder "$state" "$fix/runner-ok.json" ok "$quick_bin" 2>&1
}

expect_build() {
	case $(build) in
		*'[7/7] installed '*) pass "$1" ;;
		*) fail "$1" ;;
	esac
}

expect_skip() {
	case $(build) in
		*'; skipping') pass "$1" ;;
		*) fail "$1" ;;
	esac
}

expect_build "builds a missing image"
expect_skip "skips a fresh image of the installed scripts"

for name in build-base-image.sh provision-guest.sh aegis-runner-guest.sh; do
	printf '\n' >>"$libexec/$name" || exit 1
	expect_build "builds a fresh image again after a change of $name"
done
expect_skip "skips the image of the changed scripts"

rm -f -- "$state/images/recipe.sha256"
expect_build "builds a fresh image without checksums again"
touch -d '1 hour ago' "$state/images/recipe.sha256" || exit 1
expect_build "builds an image that is newer than its checksums again"
touch -d '30 days ago' "$state/images/base.qcow2" "$state/images/recipe.sha256" || exit 1
expect_build "builds an image of 30 days again"

rm -f -- "$state/images/base.qcow2"
rb_systemctl="$bin/systemctl-during-installation"
expect_build "builds while other scripts are installed"
rb_systemctl=
expect_build "builds again after an installation during the last build"

printf '\n' >>"$libexec/provision-guest.sh" || exit 1
make_stub "$quick_bin/mv" 'exit 1'
build >/dev/null
rm -f -- "$quick_bin/mv" || exit 1
expect_build "builds again after a build that did not install its image"

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
