#!/bin/sh
set -eu

script_dir=$(dirname -- "$0")
exec sh "$script_dir/1.user.sh"
