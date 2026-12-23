# shellcheck shell=sh
# shellcheck source-path=SCRIPTDIR

: "${aegis_forgejo_library_dir:?}"

# shellcheck source=paths.sh
. "$aegis_forgejo_library_dir/paths.sh"
# shellcheck source=messages.sh
. "$aegis_forgejo_library_dir/messages.sh"
# shellcheck source=pending-file.sh
. "$aegis_forgejo_library_dir/pending-file.sh"
# shellcheck source=instance-url.sh
. "$aegis_forgejo_library_dir/instance-url.sh"
# shellcheck source=instance.sh
. "$aegis_forgejo_library_dir/instance.sh"
# shellcheck source=lock.sh
. "$aegis_forgejo_library_dir/lock.sh"
# shellcheck source=stamp.sh
. "$aegis_forgejo_library_dir/stamp.sh"
# shellcheck source=api.sh
. "$aegis_forgejo_library_dir/api.sh"
