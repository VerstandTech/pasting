#!/usr/bin/env bash
set -euo pipefail

# Builds Pasting.app, Pasting-<version>-<arch>.dmg, and Pasting-<version>-<arch>.tar.gz (auto-updater archive).
# Usage: ./packaging/macos/build-macos-installer.sh <version> <arch: aarch64|x86_64> [target-triple]

VERSION="${1:?version required (e.g. 0.1.0)}"
ARCH="${2:-$(uname -m)}"
TARGET="${3:-}"
ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
DIST_DIR="${ROOT_DIR}/dist/macos-${ARCH}"

if [[ "${ARCH}" == "arm64" ]]; then
  ARCH="aarch64"
fi

if [[ -n "${TARGET}" ]]; then
  BIN_PATH="${ROOT_DIR}/target/${TARGET}/release/pasting-desktop"
else
  BIN_PATH="${ROOT_DIR}/target/release/pasting-desktop"
fi

if [[ ! -f "${BIN_PATH}" ]]; then
  echo "error: binary not found at ${BIN_PATH}. Run cargo build --release -p pasting-desktop first." >&2
  exit 1
fi

rm -rf "${DIST_DIR}"
mkdir -p "${DIST_DIR}"

APP_DIR="${DIST_DIR}/Pasting.app"
mkdir -p "${APP_DIR}/Contents/MacOS" "${APP_DIR}/Contents/Resources"

cp "${BIN_PATH}" "${APP_DIR}/Contents/MacOS/pasting-desktop"
chmod +x "${APP_DIR}/Contents/MacOS/pasting-desktop"
cp "${ROOT_DIR}/apps/desktop/assets/Pasting.icns" "${APP_DIR}/Contents/Resources/Pasting.icns"
sed "s/__VERSION__/${VERSION}/g" "${ROOT_DIR}/packaging/macos/Info.plist.template" > "${APP_DIR}/Contents/Info.plist"

# Developer ID codesign when secrets are configured in CI; otherwise bind Info.plist
# with a proper ad-hoc bundle signature using com.verstand.pasting so macOS TCC recognizes the bundle.
if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  echo "Signing Pasting.app with identity ${APPLE_SIGNING_IDENTITY}..."
  codesign --force --deep --options runtime --timestamp \
    --sign "${APPLE_SIGNING_IDENTITY}" "${APP_DIR}"
  codesign --verify --deep --strict "${APP_DIR}"

  # Notarize & staple Pasting.app before archiving so BOTH .tar.gz auto-updates and .dmg carry the ticket
  if [[ -n "${APPLE_ID:-}" && -n "${APPLE_TEAM_ID:-}" && -n "${APPLE_APP_SPECIFIC_PASSWORD:-}" ]]; then
    APP_ZIP="${DIST_DIR}/Pasting-notarize.zip"
    ditto -c -k --keepParent "${APP_DIR}" "${APP_ZIP}"
    echo "Submitting Pasting.app for Apple notarization..."
    xcrun notarytool submit "${APP_ZIP}" \
      --apple-id "${APPLE_ID}" \
      --team-id "${APPLE_TEAM_ID}" \
      --password "${APPLE_APP_SPECIFIC_PASSWORD}" \
      --wait
    xcrun stapler staple "${APP_DIR}"
    rm -f "${APP_ZIP}"
  fi
else
  codesign --force --deep --sign - --identifier "com.verstand.pasting" "${APP_DIR}"
fi

# 1. Auto-updater .tar.gz archive (contains Pasting.app at archive root)
TAR_PATH="${DIST_DIR}/Pasting-${VERSION}-macos-${ARCH}.tar.gz"
tar -C "${DIST_DIR}" -czf "${TAR_PATH}" "Pasting.app"

# 2. Drag-to-Applications .dmg installer
DMG_STAGE="${DIST_DIR}/dmg-stage"
mkdir -p "${DMG_STAGE}"
cp -R "${APP_DIR}" "${DMG_STAGE}/"
ln -s /Applications "${DMG_STAGE}/Applications"

DMG_PATH="${DIST_DIR}/Pasting-${VERSION}-macos-${ARCH}.dmg"
hdiutil create \
  -volname "Pasting ${VERSION}" \
  -srcfolder "${DMG_STAGE}" \
  -ov -format UDZO \
  "${DMG_PATH}"

if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  codesign --force --timestamp --sign "${APPLE_SIGNING_IDENTITY}" "${DMG_PATH}"
fi

# Optional Apple notarization when credentials are provided
if [[ -n "${APPLE_ID:-}" && -n "${APPLE_TEAM_ID:-}" && -n "${APPLE_APP_SPECIFIC_PASSWORD:-}" ]]; then
  echo "Submitting ${DMG_PATH} for Apple notarization..."
  xcrun notarytool submit "${DMG_PATH}" \
    --apple-id "${APPLE_ID}" \
    --team-id "${APPLE_TEAM_ID}" \
    --password "${APPLE_APP_SPECIFIC_PASSWORD}" \
    --wait
  xcrun stapler staple "${DMG_PATH}"
fi

rm -rf "${DMG_STAGE}" "${APP_DIR}"
echo "Built macOS artifacts:"
echo "  DMG:    ${DMG_PATH}"
echo "  Update: ${TAR_PATH}"
