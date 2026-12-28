#!/bin/sh
set -eu

cidata=${1:?cidata mount directory required}
[ -f "$cidata/actions-runner.tar.gz" ] || exit 1
[ -f "$cidata/rustup-init" ] || exit 1
[ -f "$cidata/aegis-runner-guest.sh" ] || exit 1

export DEBIAN_FRONTEND=noninteractive

log_stage() {
	printf '\nAEGIS_STAGE: %s\n' "$*" >/dev/ttyS0
}

log_stage 'configuring runner user and non-interactive apt'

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

log_stage 'installing actions/runner'
mkdir -p /opt/actions-runner
tar -xzf "$cidata/actions-runner.tar.gz" -C /opt/actions-runner
/opt/actions-runner/bin/installdependencies.sh
chown -R runner:runner /opt/actions-runner

log_stage 'adding git-core PPA and installing packages'
apt-get update -qq
apt-get install -y -qq --no-install-recommends \
	ca-certificates curl gpg
apt-get install -y -qq software-properties-common
add-apt-repository -y -n ppa:git-core/ppa

if ! apt-cache show gh >/dev/null 2>&1; then
	install -d -m 0755 /etc/apt/keyrings
	curl -fsSL --connect-timeout 30 --max-time 60 \
		https://cli.github.com/packages/githubcli-archive-keyring.gpg \
		-o /etc/apt/keyrings/githubcli-archive-keyring.gpg
	chmod go+r /etc/apt/keyrings/githubcli-archive-keyring.gpg
	arch=$(dpkg --print-architecture)
	printf 'deb [arch=%s signed-by=/etc/apt/keyrings/githubcli-archive-keyring.gpg] https://cli.github.com/packages stable main\n' "$arch" \
		>/etc/apt/sources.list.d/github-cli.list
fi

apt-get update -qq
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
	stow \
	build-essential \
	pkg-config \
	mold \
	clang \
	libasound2-dev \
	libudev-dev

git_ver=$(/usr/bin/git --version | awk '{print $3}')
if [ -z "$git_ver" ] || ! dpkg --compare-versions "$git_ver" ge 2.56; then
	log_stage "failed: expected Git >= 2.56, got ${git_ver:-unknown}"
	printf 'provision-guest: expected Git >= 2.56, got %s\n' "${git_ver:-unknown}" >&2
	exit 1
fi
log_stage "verified Git $git_ver"

stow_ver=$(/usr/bin/stow --version | sed -n 1p)
case "$stow_ver" in
	*'GNU Stow'*) ;;
	*)
		log_stage "failed: expected GNU Stow, got ${stow_ver:-unknown}"
		printf 'provision-guest: expected GNU Stow, got %s\n' "${stow_ver:-unknown}" >&2
		exit 1
		;;
esac
log_stage "verified $stow_ver"

apt-get install -y -qq --allow-remove-essential \
	coreutils-from-gnu coreutils-from-uutils-
coreutils_ver=$(/usr/bin/timeout --version | sed -n 1p)
case "$coreutils_ver" in
	*'GNU coreutils'*) ;;
	*)
		log_stage "failed: expected GNU coreutils, got ${coreutils_ver:-unknown}"
		printf 'provision-guest: expected GNU coreutils, got %s\n' "${coreutils_ver:-unknown}" >&2
		exit 1
		;;
esac
log_stage "verified $coreutils_ver"

log_stage 'installing rustup toolchain'
install -m 0755 "$cidata/rustup-init" /tmp/rustup-init
runuser -u runner -- env HOME=/home/runner USER=runner \
	/tmp/rustup-init -y --default-toolchain stable --profile minimal
rm -f /tmp/rustup-init

log_stage 'configuring networkd, job unit and cleaning image'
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
