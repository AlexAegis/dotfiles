#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
pont="$root/modules/pont/pont.sh"
all_modules='antigravity-cli claude-code codex opencode pi-coding-agent'
all_programs='agy claude codex opencode pi'
all_packages='antigravity-cli claude-code openai-codex opencode pi-coding-agent-bin'
all_settings='agy codex opencode pi'
aur_modules='antigravity-cli claude-code pi-coding-agent'
every_record='antigravity-cli aura claude-code codex opencode pi-coding-agent'
cases='preset new_machine all_present one_by_one failed_packages missing_aura
no_pacman skipped_root_steps no_settings_script failed_settings
removed_with_pacman removed_with_pont'

[ -x "$pont" ] || {
	printf 'FAIL: missing Pont executable: git submodule update --init modules/pont\n' >&2
	exit 1
}

tmp=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

write_stub() {
	{
		printf '#!/bin/sh\n'
		cat
	} >"$1" || exit 1
	chmod 755 "$1" || exit 1
}

prepare_tools() {
	mkdir "$tmp/tools" "$tmp/stubs" || exit 1
	ln -s /usr/bin/* "$tmp/tools/" || exit 1
	rm -f "$tmp/tools/pacman" "$tmp/tools/aura" "$tmp/tools/sudo" \
		"$tmp/tools/getent"
	write_stub "$tmp/stubs/getent" <<'EOF'
printf 'test:x:1000:1000::%s:/bin/sh\n' "$HOME"
EOF
	write_stub "$tmp/stubs/sudo" <<'EOF'
printf 'sudo\n' >>"$TEST_CASE/calls"
while [ $# -gt 0 ]; do
	case $1 in
		-*) shift ;;
		*) break ;;
	esac
done
exec "$@"
EOF
	write_stub "$tmp/package-tool" <<'EOF'
tool=${0##*/}
for package; do :; done
case $package in
	antigravity-cli) program=agy ;;
	claude-code) program=claude ;;
	openai-codex) program=codex ;;
	opencode) program=opencode ;;
	pi-coding-agent-bin) program=pi ;;
	*)
		printf 'target not found: %s\n' "$package" >&2
		exit 1
		;;
esac
printf '%s %s\n' "$tool" "$package" >>"$TEST_CASE/calls"
case "$tool $*" in
	"pacman -Syu --needed --noconfirm $package")
		[ ! -e "$TEST_CASE/broken" ] || exit 1
		;;
	"aura -A --noconfirm $package")
		[ ! -e "$TEST_CASE/broken" ] || exit 0
		;;
	"pacman -R --noconfirm $package") exec rm "$TEST_CASE/bin/$program" ;;
	*) exit 1 ;;
esac
printf '#!/bin/sh\n' >"$TEST_CASE/bin/$program"
chmod 755 "$TEST_CASE/bin/$program"
EOF
}

prepare_machine() {
	case_folder=$tmp/$1
	modules=$case_folder/dotfiles/modules
	mkdir -p "$modules/ai-prompts/system" "$modules/aura" \
		"$case_folder/dotfiles/presets" "$case_folder/home" \
		"$case_folder/bin" || exit 1
	for module in $all_modules; do
		cp -R "$root/modules/$module" "$modules/$module" || exit 1
		rm -f "$modules/$module/.tarhash"
		sed -i "s|/usr/bin/|$case_folder/bin/|g" "$modules/$module"/[0-9]*.sh* ||
			exit 1
	done
	write_stub "$modules/aura/0.user.sh" <<'EOF'
ln -s "$TEST_CASE/../package-tool" "$TEST_CASE/bin/aura"
EOF
	write_stub "$modules/ai-prompts/system/program-settings.sh" <<'EOF'
printf 'settings %s\n' "$*" >>"$TEST_CASE/calls"
[ ! -e "$TEST_CASE/failed-settings" ]
EOF
	ln -s "$tmp/package-tool" "$case_folder/bin/pacman" || exit 1
}

add_program() {
	write_stub "$case_folder/bin/$1" </dev/null
}

run_pont() {
	: >"$case_folder/calls"
	pont_status=0
	env -i HOME="$case_folder/home" USER=test \
		XDG_CONFIG_HOME="$case_folder/home/.config" \
		PATH="$case_folder/bin:$tmp/stubs:$tmp/tools" \
		DOTFILES_HOME="$case_folder/dotfiles" \
		PONT_TARGET="$case_folder/home" TEST_CASE="$case_folder" \
		"$pont" "$@" >>"$case_folder/log" 2>&1 || pont_status=$?
}

check() {
	if [ "$2" = "$3" ]; then
		printf 'ok: %s: %s\n' "$case_name" "$1"
	else
		printf 'FAIL: %s: %s\n  expected: %s\n  actual:   %s\n' \
			"$case_name" "$1" "$2" "$3"
	fi
}

joined() {
	sort | tr '\n' ' ' | sed 's/ $//'
}

packages_requested() {
	sed -nE 's/^(pacman|aura) //p' "$case_folder/calls" | joined
}

settings_applied() {
	sed -n 's/^settings //p' "$case_folder/calls" | joined
}

recorded() {
	for module in "$modules"/*/.tarhash; do
		[ ! -e "$module" ] || basename "$(dirname "$module")"
	done | joined
}

programs_present() {
	for program in $all_programs; do
		[ ! -e "$case_folder/bin/$program" ] || printf '%s\n' "$program"
	done | joined
}

preset() {
	selected=$(env -i HOME="$case_folder/home" USER=test \
		XDG_CONFIG_HOME="$case_folder/home/.config" \
		PATH="$tmp/stubs:$tmp/tools" DOTFILES_HOME="$root" \
		"$pont" -nL +ai 2>/dev/null)
	for module in $all_modules pont-extra; do
		check "the ai preset contains $module" "$module" \
			"$(printf '%s\n' "$selected" | tr ' ' '\n' | grep -xF "$module")"
	done
	plain=$(grep -Ev '^[[:space:]]*(#|:|$)' "$root/presets/ai.preset")
	check 'the ai preset plain entries are sorted' \
		"$(printf '%s\n' "$plain" | LC_ALL=C sort)" "$plain"
}

new_machine() {
	run_pont -bex :ai
	check 'installs each package once' "$all_packages" "$(packages_requested)"
	check 'applies the settings of each program' "$all_settings" \
		"$(settings_applied)"
	check 'records every module' "$every_record" "$(recorded)"
	check 'succeeds' 0 "$pont_status"
	run_pont -bex :ai
	check 'does nothing in a second run' '' "$(joined <"$case_folder/calls")"
}

all_present() {
	for program in $all_programs; do add_program "$program"; done
	run_pont -bex :ai
	check 'runs no package tool and no sudo' '' \
		"$(grep -v '^settings' "$case_folder/calls" | joined)"
	check 'applies the settings of each program' "$all_settings" \
		"$(settings_applied)"
	check 'succeeds' 0 "$pont_status"
}

settings_of() {
	case $1 in
		antigravity-cli) printf 'agy\n' ;;
		claude-code) ;;
		pi-coding-agent) printf 'pi\n' ;;
		*) printf '%s\n' "$1" ;;
	esac
}

one_by_one() {
	with_aura=
	for module; do
		rm -f "$case_folder/bin/aura" "$modules/aura/.tarhash"
		run_pont -bex "$module"
		check "installs $module without the others" 0 "$pont_status"
		check "applies the settings of $module only" \
			"$(settings_of "$module")" "$(settings_applied)"
		[ ! -e "$case_folder/bin/aura" ] || with_aura="$with_aura$module
"
	done
	check 'installs aura only for the packages of the AUR' "$aur_modules" \
		"$(printf '%s' "$with_aura" | joined)"
}

failed_packages() {
	: >"$case_folder/broken"
	run_pont -bex :ai
	check 'records no module without its program' aura "$(recorded)"
	check 'applies no settings' '' "$(settings_applied)"
	check 'fails' 1 "$pont_status"
	mv "$case_folder/broken" "$case_folder/repaired" || exit 1
	run_pont -bex :ai
	check 'installs them in the next run' "$all_programs" "$(programs_present)"
	check 'succeeds in the next run' 0 "$pont_status"
}

missing_aura() {
	mv "$modules/aura/0.user.sh" "$case_folder/aura-step" || exit 1
	# shellcheck disable=SC2086
	run_pont -bex $aur_modules
	check 'records no module without its program' aura "$(recorded)"
	check 'fails' 1 "$pont_status"
}

no_pacman() {
	rm "$case_folder/bin/pacman" || exit 1
	run_pont -bex :ai
	check 'installs neither a module nor aura' '' "$(recorded)"
	check 'succeeds' 0 "$pont_status"
}

skipped_root_steps() {
	run_pont -bexR :ai
	check 'records no module without its program' aura "$(recorded)"
	run_pont -bex :ai
	check 'installs them in the next run' "$all_programs" "$(programs_present)"
}

no_settings_script() {
	rm "$modules/ai-prompts/system/program-settings.sh" || exit 1
	run_pont -bex :ai
	check 'installs every program' "$all_programs" "$(programs_present)"
	check 'records every module' "$every_record" "$(recorded)"
	check 'succeeds' 0 "$pont_status"
}

failed_settings() {
	: >"$case_folder/failed-settings"
	run_pont -bex :ai
	check 'records no module without its settings' 'aura claude-code' \
		"$(recorded)"
	check 'fails' 1 "$pont_status"
}

removed_with_pacman() {
	run_pont -bex :ai
	rm "$case_folder/bin/codex" || exit 1
	run_pont -bex :ai
	check 'does not install the program again' 'agy claude opencode pi' \
		"$(programs_present)"
}

removed_with_pont() {
	run_pont -bex :ai
	run_pont -rr "$@"
	check 'removes every program' '' "$(programs_present)"
	run_pont -bex :ai
	check 'installs them again' "$all_programs" "$(programs_present)"
}

prepare_tools
for case_name in $cases; do
	(
		prepare_machine "$case_name"
		# shellcheck disable=SC2086
		"$case_name" $all_modules
	) >"$tmp/$case_name.out" 2>&1 &
done
wait
for case_name in $cases; do
	cat "$tmp/$case_name.out"
	grep -q '^ok' "$tmp/$case_name.out" ||
		printf 'FAIL: %s: no check ran\n' "$case_name"
done | tee "$tmp/results"

if grep -qv '^ok' "$tmp/results"; then
	printf 'agent-program-modules failed\n'
	exit 1
fi
