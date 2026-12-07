#!/bin/sh
set -eu

rm -rf -- "${XDG_DATA_HOME:?}/github-runner" "${XDG_CACHE_HOME:?}/github-runner"
