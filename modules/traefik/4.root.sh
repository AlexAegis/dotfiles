#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -u

# shellcheck source=resources/library.sh
. ./resources/library.sh

systemctl is-active --quiet "$service_unit" ||
	fail "$service_unit is not active"
"$root_dir/usr/local/bin/aegis-route" check --wait
