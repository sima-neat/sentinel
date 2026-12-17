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

# An administrator's disable survives an upgrade. Without systemd running,
# `systemctl disable` amounts to removing the enable link.
rm -f "${WANTS}"
dpkg -i "${DEB}"
[[ ! -e "${WANTS}" && ! -L "${WANTS}" ]] || fail "upgrade re-enabled a disabled service"
ln -s "/usr/lib/systemd/system/${UNIT}" "${WANTS}"

# With systemd running, an upgrade restarts an enabled service and leaves a
# disabled, stopped one alone. A stand-in systemctl records the calls; it
# reports the service enabled while its enable link exists, and never active.
if [[ ! -d /run/systemd/system ]]; then
  shim="$(mktemp -d)"
  export SYSTEMCTL_LOG="${shim}/calls"
  cat > "${shim}/systemctl" <<'SHIM'
#!/bin/sh
echo "$*" >> "${SYSTEMCTL_LOG}"
case "$*" in
  *--version*) echo "systemd 252 (252.0)" ;;
  *is-enabled*)
    if [ -e /etc/systemd/system/multi-user.target.wants/simaai-sentinel.service ]; then
      echo enabled
    else
      echo disabled
      exit 1
    fi ;;
  *is-active*) exit 3 ;;
esac
exit 0
SHIM
  chmod 0755 "${shim}/systemctl"
  mkdir -p /run/systemd/system
  started='(^| )(start|restart)( .*)? simaai-sentinel.service$'
  # policy-rc.d, which Debian container images ship, forbids starting services.
  policy=/usr/sbin/policy-rc.d
  if [[ -e "${policy}" ]]; then
    PATH="${shim}:${PATH}" dpkg -i "${DEB}"
    if grep -qE "${started}" "${SYSTEMCTL_LOG}"; then
      fail "upgrade ignored policy-rc.d: $(cat "${SYSTEMCTL_LOG}")"
    fi
    : > "${SYSTEMCTL_LOG}"
    mv "${policy}" "${policy}.test-off"
  fi
  PATH="${shim}:${PATH}" dpkg -i "${DEB}"
  grep -qE '(^| )restart( .*)? simaai-sentinel.service$' "${SYSTEMCTL_LOG}" ||
    fail "upgrade did not restart the enabled service: $(cat "${SYSTEMCTL_LOG}")"
  : > "${SYSTEMCTL_LOG}"
  rm -f "${WANTS}"
  PATH="${shim}:${PATH}" dpkg -i "${DEB}"
  if grep -qE "${started}" "${SYSTEMCTL_LOG}"; then
    fail "upgrade started a disabled service: $(cat "${SYSTEMCTL_LOG}")"
  fi
  ln -s "/usr/lib/systemd/system/${UNIT}" "${WANTS}"
  if [[ -e "${policy}.test-off" ]]; then
    mv "${policy}.test-off" "${policy}"
  fi
  rmdir /run/systemd/system
  rm -rf "${shim}"
  unset SYSTEMCTL_LOG
fi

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
