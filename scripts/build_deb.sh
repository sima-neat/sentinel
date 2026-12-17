#!/usr/bin/env bash
# Build the simaai-sentinel Debian package.
#
#   scripts/build_deb.sh <binary> <version> <output-dir>
#
# The package installs the binary to /usr/bin and its systemd unit to
# /usr/lib/systemd/system, and enables the service. See packaging/debian.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BINARY="$1"
# A pre-release suffix such as 0.3.0-rc1 becomes 0.3.0~rc1, which Debian
# sorts before 0.3.0. A hyphen would mean a Debian revision instead.
VERSION="$(printf '%s' "$2" | tr -- '-_' '~~')"
OUT_DIR="$3"
PACKAGE="simaai-sentinel"

if [[ ! "${VERSION}" =~ ^[0-9][A-Za-z0-9.+~-]*$ ]]; then
  echo "Not a Debian package version: ${VERSION}" >&2
  exit 1
fi

STAGE="$(mktemp -d)"
trap 'rm -rf -- "${STAGE}"' EXIT
ROOT="${STAGE}/${PACKAGE}"

install -m 0755 -D "${BINARY}" "${ROOT}/usr/bin/${PACKAGE}"
install -m 0755 -d "${ROOT}/usr/lib/systemd/system"
# The unit in packaging/systemd is also published on its own for installs
# that keep the binary in /usr/local/bin, so it keeps that path. The package
# points it at /usr/bin.
sed 's#^ExecStart=/usr/local/bin/#ExecStart=/usr/bin/#' \
  "${ROOT_DIR}/packaging/systemd/${PACKAGE}.service" \
  > "${ROOT}/usr/lib/systemd/system/${PACKAGE}.service"
chmod 0644 "${ROOT}/usr/lib/systemd/system/${PACKAGE}.service"
grep -q "^ExecStart=/usr/bin/${PACKAGE} " "${ROOT}/usr/lib/systemd/system/${PACKAGE}.service"
if [[ -f "${ROOT_DIR}/LICENSE" ]]; then
  install -m 0644 -D "${ROOT_DIR}/LICENSE" "${ROOT}/usr/share/doc/${PACKAGE}/copyright"
fi

install -m 0755 -d "${ROOT}/DEBIAN"
installed_size="$(du -sk --exclude=DEBIAN "${ROOT}" | cut -f1)"
sed -e "s/@VERSION@/${VERSION}/" -e "s/@INSTALLED_SIZE@/${installed_size}/" \
  "${ROOT_DIR}/packaging/debian/control.in" > "${ROOT}/DEBIAN/control"
for script in postinst prerm postrm; do
  install -m 0755 "${ROOT_DIR}/packaging/debian/${script}" "${ROOT}/DEBIAN/${script}"
done

mkdir -p "${OUT_DIR}"
DEB="${OUT_DIR}/${PACKAGE}_${VERSION}_arm64.deb"
dpkg-deb --root-owner-group --build "${ROOT}" "${DEB}"
dpkg-deb --info "${DEB}"
dpkg-deb --contents "${DEB}"
