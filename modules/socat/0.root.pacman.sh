#!/bin/sh

pacman -Syu --needed --noconfirm socat &&
	pacman -D --asexplicit socat
