#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

output_line() {
	grep -qxF -- "$1" "$command_output"
}

run_isolation_probe() {
	env \
		CARGO_REGISTRIES_FOREIGN_INDEX=sparse+https://code.example.test/api/packages/packages/cargo/ \
		'CARGO_REGISTRIES_FOREIGN_TOKEN=Bearer stub-token' \
		CARGO_REGISTRIES_FOREIGN_CREDENTIAL_PROVIDER=cargo:token \
		'CARGO_REGISTRIES_MULTILINE=first
CARGO_REGISTRIES_BAD NAME=1' \
		'UNRELATED_MULTILINE=keep
CARGO_REGISTRIES_BAD NAME=2' \
		'CARGO_REGISTRIES_BAD-NAME=3' \
		AEGIS_FORGEJO_URL=https://code.example.test \
		AEGIS_FORGEJO_CARGO_REGISTRY=foreign \
		AEGIS_FORGEJO_NO_PROMPT=1 \
		AEGIS_FORGEJO_TEST_API_TIMEOUT_SECONDS=9 \
		sh -c '
			. "$(dirname -- "$0")/forgejo-helpers.sh"
			printf "index=%s\n" "${CARGO_REGISTRIES_FOREIGN_INDEX-unset}"
			printf "token=%s\n" "${CARGO_REGISTRIES_FOREIGN_TOKEN-unset}"
			printf "provider=%s\n" "${CARGO_REGISTRIES_FOREIGN_CREDENTIAL_PROVIDER-unset}"
			printf "multiline=%s\n" "${CARGO_REGISTRIES_MULTILINE-unset}"
			printf "unrelated=%s\n" "$(printf "%s" "${UNRELATED_MULTILINE-unset}" | tr "\n" "|")"
			printf "url=%s\n" "${AEGIS_FORGEJO_URL-unset}"
			printf "registry=%s\n" "${AEGIS_FORGEJO_CARGO_REGISTRY-unset}"
			printf "prompt=%s\n" "${AEGIS_FORGEJO_NO_PROMPT-unset}"
			printf "test_timeout=%s\n" "${AEGIS_FORGEJO_TEST_API_TIMEOUT_SECONDS-unset}"
			leaks=$(env | grep -cE "^(CARGO_REGISTRIES_FOREIGN_|AEGIS_FORGEJO_(URL|CARGO_REGISTRY|NO_PROMPT)=)" || true)
			printf "child_env_leaks=%s\n" "$leaks"
		' "$repo_root/test/forgejo-env-isolation.test.sh"
}

expect_status 0 'helpers source cleanly with inherited registry environment' \
	run_isolation_probe
expect 'inherited CARGO_REGISTRIES_FOREIGN_INDEX is unset' \
	output_line 'index=unset'
expect 'inherited CARGO_REGISTRIES_FOREIGN_TOKEN is unset' \
	output_line 'token=unset'
expect 'inherited CARGO_REGISTRIES_FOREIGN_CREDENTIAL_PROVIDER is unset' \
	output_line 'provider=unset'
expect 'inherited multiline CARGO_REGISTRIES_* variable is unset' \
	output_line 'multiline=unset'
expect 'unrelated multiline variable is preserved' \
	output_line 'unrelated=keep|CARGO_REGISTRIES_BAD NAME=2'
expect 'inherited AEGIS_FORGEJO_URL is unset' \
	output_line 'url=unset'
expect 'inherited AEGIS_FORGEJO_CARGO_REGISTRY is unset' \
	output_line 'registry=unset'
expect 'inherited AEGIS_FORGEJO_NO_PROMPT is unset' \
	output_line 'prompt=unset'
expect 'inherited AEGIS_FORGEJO_TEST_* override is preserved' \
	output_line 'test_timeout=9'
expect 'spawned child environment omits cleared registry variables' \
	output_line 'child_env_leaks=0'

finish_tests
