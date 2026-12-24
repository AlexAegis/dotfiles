#!/bin/sh

mounted=$(findmnt -r -n -t btrfs -o FSROOT,UUID --mountpoint /home/agent) || exit 1
btrfs balance start -f -mconvert=single,soft /home/agent || exit 1
mkdir -p /var/lib/agent-disk-writes &&
	: >"/var/lib/agent-disk-writes/converted-${mounted#* }"
