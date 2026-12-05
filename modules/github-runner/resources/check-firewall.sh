#!/bin/sh
set -eu

nft_bin=${AEGIS_NFT_BIN:-/usr/bin/nft}
output=$("$nft_bin" -u list chain inet aegis_runner_egress output 2>/dev/null) || exit 1
printf '%s\n' "$output" | grep -Eq 'meta skuid "?aegis-runner-vm"?.*meta nfproto ipv6.*reject' &&
	printf '%s\n' "$output" | grep -Eq 'meta skuid "?aegis-runner-vm"?.*fib daddr type.*reject' &&
	printf '%s\n' "$output" | grep -Eq 'meta skuid "?aegis-runner-vm"?.*ip daddr.*reject'
