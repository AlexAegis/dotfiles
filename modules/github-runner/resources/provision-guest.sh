#!/bin/sh
set -eu

cidata=${1:?cidata mount directory required}
[ -f "$cidata/actions-runner.tar.gz" ] || exit 1
[ -f "$cidata/rustup-init" ] || exit 1
[ -f "$cidata/aegis-runner-guest.sh" ] || exit 1

export DEBIAN_FRONTEND=noninteractive

if ! id -u runner >/dev/null 2>&1; then
	useradd -m -s /bin/bash runner
fi

printf 'Defaults env_keep += "DEBIAN_FRONTEND"\nrunner ALL=(ALL) NOPASSWD:ALL\n' >/etc/sudoers.d/runner
chmod 0440 /etc/sudoers.d/runner
visudo -cf /etc/sudoers.d/runner

env_tmp=$(mktemp /etc/environment.XXXXXX)
if [ -f /etc/environment ]; then
	awk '!/^DEBIAN_FRONTEND=/' /etc/environment >"$env_tmp"
fi
printf 'DEBIAN_FRONTEND=noninteractive\n' >>"$env_tmp"
chmod 0644 "$env_tmp"
mv -f "$env_tmp" /etc/environment

mkdir -p /etc/dpkg/dpkg.cfg.d
cat <<'EOF' >/etc/dpkg/dpkg.cfg.d/99-aegis-noninteractive
force-confdef
force-confold
EOF

mkdir -p /etc/needrestart/conf.d
cat <<'EOF' >/etc/needrestart/conf.d/99-aegis-noninteractive.conf
$nrconf{kernelhints} = 0;
$nrconf{ucodehints} = 0;
$nrconf{restart} = 'l';
EOF

mkdir -p /etc/apt/apt.conf.d
printf 'DPkg::Lock::Timeout "120";\n' >/etc/apt/apt.conf.d/99aegis-dpkg-lock

mkdir -p /opt/actions-runner
tar -xzf "$cidata/actions-runner.tar.gz" -C /opt/actions-runner
/opt/actions-runner/bin/installdependencies.sh
chown -R runner:runner /opt/actions-runner

apt-get update -qq
apt-get install -y -qq --no-install-recommends \
	ca-certificates curl gpg

if ! apt-cache show gh >/dev/null 2>&1; then
	install -d -m 0755 /etc/apt/keyrings
	curl -fsSL --connect-timeout 30 --max-time 60 \
		https://cli.github.com/packages/githubcli-archive-keyring.gpg \
		-o /etc/apt/keyrings/githubcli-archive-keyring.gpg
	chmod go+r /etc/apt/keyrings/githubcli-archive-keyring.gpg
	arch=$(dpkg --print-architecture)
	printf 'deb [arch=%s signed-by=/etc/apt/keyrings/githubcli-archive-keyring.gpg] https://cli.github.com/packages stable main\n' "$arch" \
		>/etc/apt/sources.list.d/github-cli.list
	apt-get update -qq
fi

apt-get install -y -qq --no-install-recommends \
	gh \
	git \
	git-lfs \
	jq \
	curl \
	ca-certificates \
	unzip \
	xz-utils \
	zstd \
	cloud-guest-utils \
	bubblewrap \
	build-essential \
	pkg-config \
	mold \
	clang \
	libasound2-dev \
	libudev-dev

install -m 0755 "$cidata/rustup-init" /tmp/rustup-init
runuser -u runner -- env HOME=/home/runner USER=runner \
	/tmp/rustup-init -y --default-toolchain stable --profile minimal
rm -f /tmp/rustup-init

rm -f /etc/netplan/50-cloud-init.yaml
mkdir -p /etc/systemd/network
cat <<'EOF' >/etc/systemd/network/10-aegis-eth.network
[Match]
Name=en*

[Network]
DHCP=ipv4
IPv6AcceptRA=no
LinkLocalAddressing=no

[Link]
RequiredForOnline=routable
EOF
systemctl enable systemd-networkd.service systemd-networkd-wait-online.service

install -Dm 0755 "$cidata/aegis-runner-guest.sh" /usr/local/libexec/aegis-runner-guest.sh
cat <<'EOF' >/etc/systemd/system/aegis-runner-job.service
[Unit]
Description=Aegis ephemeral GitHub Actions runner job
After=network-online.target dev-disk-by\x2dlabel-AEGISJIT.device
Wants=network-online.target dev-disk-by\x2dlabel-AEGISJIT.device
SuccessAction=poweroff-force
FailureAction=poweroff-force

[Service]
Type=oneshot
ExecStart=/usr/local/libexec/aegis-runner-guest.sh
StandardOutput=journal+console
StandardError=journal+console

[Install]
WantedBy=multi-user.target
EOF
systemctl enable aegis-runner-job.service

mkdir -p /etc/cloud
: >/etc/cloud/cloud-init.disabled
: >/etc/machine-id
rm -f /var/lib/dbus/machine-id
apt-get clean
rm -rf /var/lib/apt/lists/* /tmp/* /var/tmp/*

sync
printf '\nAEGIS_PROVISION_OK\n' >/dev/ttyS0
poweroff
