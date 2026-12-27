# [llama-cpp](https://github.com/ggml-org/llama.cpp)

Builds `llama-server` from the newest `b<number>` release tag of
`ggml-org/llama.cpp` with CUDA support for the host GPU and installs it to
`/usr/local/bin/llama-server`.

## Install And Update

- `0.root.pacman.sh` installs `cmake` and `ninja` on Arch Linux when missing.
- `1.user.sh` resolves the newest `b<number>` tag from upstream via
  `git ls-remote`, compiles a single static CUDA executable
  (`BUILD_SHARED_LIBS=OFF`, `GGML_BACKEND_DL=OFF`, `GGML_CUDA=ON`,
  `GGML_CUDA_FA_ALL_QUANTS=ON`, `GGML_NATIVE=ON`, `LLAMA_USE_PREBUILT_UI=OFF`)
  in `$XDG_CACHE_HOME/llama-cpp/build` and stages it at
  `$XDG_DATA_HOME/llama-cpp/bin/llama-server`.
- `2.root.sh` copies the staged binary without root-read exposure and atomically
  installs `/usr/local/bin/llama-server` (`root:root 0755`).
- `u0.user.sh` and `u1.root.sh` run the same build and install steps on
  `pont -iu` or `pont -u llama-cpp`, debounced by a daily `timelock`
  (`llama_cpp`) unless the CUDA toolchain, compiler, GPU architecture or build
  flags changed.

## Environment Overrides

- `LLAMA_CPP_REPO`: Git repository URL (default
  `https://github.com/ggml-org/llama.cpp.git`).
- `LLAMA_CPP_REF`: explicit tag, branch or commit ref (disables automatic
  `b<number>` tag lookup and `timelock` skipping).
- `LLAMA_CPP_CUDA_ARCH`: `auto` (default, detected via `nvidia-smi`), `native`
  or a semicolon-separated CMake CUDA architecture list (for example
  `89;120a`).
- `LLAMA_CPP_FORCE_UPDATE`: set to `1` to bypass `timelock` and offline
  fallback.
- `LLAMA_CPP_TIMELOCK_CADENCE`: `timelock` duration for default tag checks
  (default `day`).
- `CMAKE_CUDA_COMPILER`: explicit path to `nvcc`.
- `CUDAHOSTCXX` / `CXX`: explicit C++17 host compiler for `nvcc`.

## Removal

`pont -rr llama-cpp` runs `r0.root.sh` (removing `/usr/local/bin/llama-server`)
and `r1.user.sh` (unlocking `timelock`, removing `$XDG_DATA_HOME/llama-cpp` and
`$XDG_CACHE_HOME/llama-cpp`).

See [design.md](design.md) for the build boundaries, lock lifecycle and
privilege split.
