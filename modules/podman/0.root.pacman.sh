#!/bin/sh

pacman -Syu --needed --noconfirm podman crun &&
	pacman -D --asexplicit podman crun
