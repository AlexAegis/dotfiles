#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -u

# shellcheck source=resources/library.sh
. ./resources/library.sh

sh ./resources/files.sh check ||
	fail 'installed files differ from the module'
[ -s "$token_file" ] || grep -qs '"certificate": *"' "$acme_file" ||
	fail 'neither a DuckDNS token nor a certificate is stored'

systemd-tmpfiles --create traefik.conf &&
	systemctl daemon-reload &&
	systemctl enable "$service_unit" &&
	systemctl restart "$service_unit"
