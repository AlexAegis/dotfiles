#!/bin/sh

BETTER_BLUR_DX_DIR="${XDG_DATA_HOME:?}/kwin-effects-better-blur-dx"

if ! [ -d "$BETTER_BLUR_DX_DIR/.git" ]; then
	git clone https://github.com/xarblu/kwin-effects-better-blur-dx \
		"$BETTER_BLUR_DX_DIR" || exit 1
else
	(
		cd "$BETTER_BLUR_DX_DIR" || exit 1
		git pull
	) || exit 1
fi

cd "$BETTER_BLUR_DX_DIR" || exit 1

rm -rf -- build
mkdir -p build
cd build || exit 1

half_of_cpu_threads=$((($(nproc) + 1) / 2))

cmake .. -DCMAKE_INSTALL_PREFIX=/usr || exit 1
make -j"$half_of_cpu_threads" || exit 1
