#!/usr/bin/env bash
# Install, upgrade and remove the Sentinel Debian package in a Debian
# container, starting from an install.sh install in /usr/local/bin. Run as
# root, without systemd running:
#
#   scripts/test_deb_install.sh dist/sentinel/simaai-sentinel_<version>_arm64.deb
set -euo pipefail

DEB="$1"
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
UNIT=simaai-sentinel.service
WANTS="/etc/systemd/system/multi-user.target.wants/${UNIT}"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

# What install.sh left before the package existed.
install -m 0755 -D "$(dirname "${DEB}")/simaai-sentinel" /usr/local/bin/simaai-sentinel
install -m 0644 "${ROOT_DIR}/packaging/systemd/${UNIT}" "/etc/systemd/system/${UNIT}"
mkdir -p "$(dirname "${WANTS}")"
ln -sf "/etc/systemd/system/${UNIT}" "${WANTS}"

dpkg -i "${DEB}"
[[ ! -e /usr/local/bin/simaai-sentinel ]] || fail "install.sh binary left in /usr/local/bin"
[[ ! -e "/etc/systemd/system/${UNIT}" ]] || fail "install.sh unit left in /etc/systemd/system"
[[ -x /usr/bin/simaai-sentinel ]] || fail "no binary in /usr/bin"
[[ "$(command -v simaai-sentinel)" == /usr/bin/simaai-sentinel ]] || fail "simaai-sentinel on PATH is $(command -v simaai-sentinel)"
grep -q '^ExecStart=/usr/bin/simaai-sentinel daemon ' "/usr/lib/systemd/system/${UNIT}" ||
  fail "packaged unit does not start /usr/bin/simaai-sentinel"
[[ "$(readlink -f "${WANTS}")" == "/usr/lib/systemd/system/${UNIT}" ]] ||
  fail "service not enabled from the packaged unit: $(readlink -f "${WANTS}" || true)"
units="$(find /etc/systemd/system /usr/lib/systemd/system /lib/systemd/system -maxdepth 1 -name "${UNIT}" 2>/dev/null | xargs -r readlink -f | sort -u | wc -l)"
[[ "${units}" -eq 1 ]] || fail "${units} copies of ${UNIT}"
[[ -d /var/lib/simaai-sentinel/runs ]] || fail "no runs directory"
/usr/bin/simaai-sentinel --version

dpkg -i "${DEB}"
[[ "$(readlink -f "${WANTS}")" == "/usr/lib/systemd/system/${UNIT}" ]] || fail "reinstall disabled the service"

dpkg -r simaai-sentinel
[[ ! -e /usr/bin/simaai-sentinel ]] || fail "binary left after removal"
[[ ! -e "${WANTS}" && ! -L "${WANTS}" ]] || fail "service still enabled after removal"
[[ -d /var/lib/simaai-sentinel/runs ]] || fail "removal deleted saved runs"

# A symlink in /usr/local/bin belongs to another installer, such as Kerrigan.
ln -sf /usr/bin/true /usr/local/bin/simaai-sentinel
dpkg -i "${DEB}"
[[ -L /usr/local/bin/simaai-sentinel ]] || fail "package removed a symlink it does not own"
dpkg --purge simaai-sentinel
rm -f /usr/local/bin/simaai-sentinel

echo "Debian package install, upgrade and removal checks passed."
