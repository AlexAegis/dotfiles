#!/bin/sh
set -eu

pacman -Syu --needed --noconfirm \
	qemu-base \
	qemu-img \
	edk2-ovmf \
	passt \
	libisoburn \
	nftables \
	jq
