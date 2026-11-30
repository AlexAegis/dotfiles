#!/bin/sh

pacman -Syu --needed --noconfirm bubblewrap &&
	pacman -D --asexplicit bubblewrap
