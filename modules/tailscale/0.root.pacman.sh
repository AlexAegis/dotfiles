#!/bin/sh

pacman -Syu --needed --noconfirm tailscale &&
	pacman -D --asexplicit tailscale
