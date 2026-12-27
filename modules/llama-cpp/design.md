# llama-cpp Module Design

## Single Static Binary

`llama-server` is compiled with `-DBUILD_SHARED_LIBS=OFF -DGGML_BACKEND_DL=OFF`
so one binary at `/usr/local/bin/llama-server` serves every local account
without extra shared-library directories. `verify_built_binary` checks
`env -i PATH=/usr/bin:/bin llama-server --version`, exact `--no-webui` support
in `--help` and `env -u LD_LIBRARY_PATH -u LD_PRELOAD ldd` so every resolved
shared library lies under `/usr`, `/lib`, `/lib64` or `/opt`.
`-DCMAKE_BUILD_WITH_INSTALL_RPATH=ON` with `-DCMAKE_INSTALL_RPATH="$cuda_lib"`
prevents build-tree RPATH leaks while resolving CUDA runtime libraries even on
hosts where `/etc/ld.so.conf.d` does not include the toolkit directory.

## Upstream Tracking

`ggml-org/llama.cpp` publishes rolling builds as `b<number>` tags alongside
periodic semver tags. `resolve_latest_b_tag` queries `git ls-remote --tags`
for `refs/tags/b*`, peels annotated tags (`^{}`) to their commit SHA and
selects the highest numeric tag in one call without using GitHub's rate-limited
REST API.

`--depth 1` checkouts would cause `cmake/build-info.cmake` to count only 1
commit, so `1.user.sh` passes `-DLLAMA_BUILD_NUMBER=<number>` (or
`-ULLAMA_BUILD_NUMBER` for non-`b<number>` refs) and
`-DLLAMA_BUILD_COMMIT=<short_sha>` explicitly.

## Caching, Timelock And Invalidation

- `$cache_root/build.stamp` stores `repo_url`, `ref_mode`, `tag`, `commit` and
  a SHA-256 `toolchain_stamp` over `nvcc` path and version, host C and C++
  compiler paths and versions, `cuda_arch`, detected GPU compute capabilities,
  `cuda_lib` and `CMAKE_FLAGS_VERSION`.
- `$build_dir/.toolchain-stamp` stores `toolchain_stamp`. Whenever
  `CMAKE_HOME_DIRECTORY` or `.toolchain-stamp` differs (including in-place
  system GCC or CUDA upgrades at unchanged paths), `$build_dir` is deleted
  before reconfiguring.
- When `ref_mode=latest`, the staged binary passes verification,
  `toolchain_stamp` matches and `timelock llama_cpp` is active, `1.user.sh`
  exits 0 with zero network calls.
- When a network query or fetch fails, `1.user.sh` warns and keeps the existing
  binary only if `LLAMA_CPP_FORCE_UPDATE` is not `1`, the staged binary and
  `toolchain_stamp` are valid and the requested source matches the stamped
  source. First installs and newly requested refs fail with exit 1.

## Lock Lifecycle

`1.user.sh` and `r1.user.sh` acquire a non-blocking `flock` on FD 9 of
`$cache_root/build.lock`, checking FD/path device and inode identity with up to
5 retries. External subprocesses close `9>&-` so child processes cannot keep
the lock open. `r1.user.sh` unlinks `build.lock` last before `rmdir`.

## Privilege Split

Compilation runs as the regular user in `1.user.sh` / `u0.user.sh`.
`2.root.sh.condition` and regular-file mirror `u1.root.sh.condition` normalize
`XDG_DATA_HOME`, reject symlinks on all staged path components (exit 2), skip
missing staged binaries (exit 1) and compare bytes via `runuser -u "$SUDO_USER"`
when running as root. `2.root.sh` (invoked by `u1.root.sh`) re-validates the
normalized path, symlinks and `${SUDO_USER:-$(id -un)}` ownership, reads the
staged binary via `runuser -u "$SUDO_USER" -- cat` under `sudo`, verifies
non-empty output, sets `root:root 0755` and swaps `/usr/local/bin/llama-server`
atomically with `mv -fT`.
