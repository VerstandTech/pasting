#!/usr/bin/env bash
set -euo pipefail

# Builds Linux .deb package and portable .AppImage (for Debian/Ubuntu and universal Linux distros).
# Usage: ./packaging/linux/build-linux-packages.sh <version> [arch: x86_64|aarch64]

VERSION="${1:?version required (e.g. 0.1.0)}"
ARCH="${2:-x86_64}"
ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
DIST_DIR="${ROOT_DIR}/dist/linux-${ARCH}"
BIN_PATH="${ROOT_DIR}/target/release/pasting-desktop"

if [[ ! -f "${BIN_PATH}" ]]; then
  echo "error: binary not found at ${BIN_PATH}. Run cargo build --release -p pasting-desktop first." >&2
  exit 1
fi

DEB_ARCH="amd64"
if [[ "${ARCH}" == "aarch64" ]]; then
  DEB_ARCH="arm64"
fi

rm -rf "${DIST_DIR}"
mkdir -p "${DIST_DIR}"

# 1. Debian / Ubuntu .deb package
DEB_ROOT="${DIST_DIR}/deb-stage"
mkdir -p "${DEB_ROOT}/DEBIAN" \
         "${DEB_ROOT}/usr/bin" \
         "${DEB_ROOT}/usr/share/applications" \
         "${DEB_ROOT}/usr/share/icons/hicolor/256x256/apps"

cp "${BIN_PATH}" "${DEB_ROOT}/usr/bin/pasting-desktop"
chmod 0755 "${DEB_ROOT}/usr/bin/pasting-desktop"
cp "${ROOT_DIR}/packaging/linux/pasting.desktop" "${DEB_ROOT}/usr/share/applications/pasting.desktop"
cp "${ROOT_DIR}/apps/desktop/assets/app-icon-256.png" "${DEB_ROOT}/usr/share/icons/hicolor/256x256/apps/pasting.png"

cat > "${DEB_ROOT}/DEBIAN/control" <<EOF
Package: pasting
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: ${DEB_ARCH}
Maintainer: Verstand <dev@verstand.dev>
Description: Compact native Rust + GPUI clipboard manager with E2EE cross-device sync
EOF

DEB_PATH="${DIST_DIR}/pasting_${VERSION}_${DEB_ARCH}.deb"
dpkg-deb --build --root-owner-group "${DEB_ROOT}" "${DEB_PATH}"
rm -rf "${DEB_ROOT}"

# 2. Portable AppImage (also used as the self-replacing Linux auto-updater artifact)
APPDIR="${DIST_DIR}/Pasting.AppDir"
mkdir -p "${APPDIR}/usr/bin"
cp "${BIN_PATH}" "${APPDIR}/usr/bin/pasting-desktop"
chmod 0755 "${APPDIR}/usr/bin/pasting-desktop"
cp "${ROOT_DIR}/packaging/linux/pasting.desktop" "${APPDIR}/pasting.desktop"
cp "${ROOT_DIR}/apps/desktop/assets/app-icon-256.png" "${APPDIR}/pasting.png"
ln -sf "pasting.png" "${APPDIR}/.DirIcon"

cat > "${APPDIR}/AppRun" <<'EOF'
#!/usr/bin/env sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "${HERE}/usr/bin/pasting-desktop" "$@"
EOF
chmod 0755 "${APPDIR}/AppRun"

APPIMAGE_PATH="${DIST_DIR}/Pasting-${VERSION}-linux-${ARCH}.AppImage"
if command -v appimagetool >/dev/null 2>&1; then
  ARCH="${ARCH}" appimagetool "${APPDIR}" "${APPIMAGE_PATH}"
else
  echo "warning: appimagetool not found; packaging standalone tar.gz instead"
  tar -C "${APPDIR}/usr/bin" -czf "${DIST_DIR}/Pasting-${VERSION}-linux-${ARCH}.tar.gz" "pasting-desktop"
fi
rm -rf "${APPDIR}"

echo "Built Linux artifacts in ${DIST_DIR}:"
ls -lh "${DIST_DIR}"
