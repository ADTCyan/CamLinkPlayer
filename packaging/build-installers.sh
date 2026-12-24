#!/usr/bin/env bash
set -euo pipefail

VERSION="2.0.0"
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"
mkdir -p "$DIST_DIR"

# 1. Build Linux .deb package
if [ -f "$ROOT_DIR/target/release/camlink-player" ]; then
  DEB_ROOT="$ROOT_DIR/target/deb-pkg"
  rm -rf "$DEB_ROOT"
  mkdir -p "$DEB_ROOT/DEBIAN" \
           "$DEB_ROOT/usr/bin" \
           "$DEB_ROOT/usr/share/applications" \
           "$DEB_ROOT/usr/share/icons/hicolor/scalable/apps"

  install -m 755 "$ROOT_DIR/target/release/camlink-player" "$DEB_ROOT/usr/bin/camlink-player"
  install -m 644 "$ROOT_DIR/packaging/linux/camlink-player.desktop" "$DEB_ROOT/usr/share/applications/camlink-player.desktop"
  install -m 644 "$ROOT_DIR/packaging/linux/camlink-player.svg" "$DEB_ROOT/usr/share/icons/hicolor/scalable/apps/camlink-player.svg"

  INSTALLED_KB=$(du -sk "$DEB_ROOT/usr" | awk '{print $1}')
  cat > "$DEB_ROOT/DEBIAN/control" <<EOF
Package: camlink-player
Version: ${VERSION}
Section: video
Priority: optional
Architecture: amd64
Installed-Size: ${INSTALLED_KB}
Depends: libc6, libasound2t64 | libasound2, libgl1
Maintainer: ADTCyan <ADTCyan@users.noreply.github.com>
Description: Ultra-low latency console & HDMI capture card monitor
 Native Rust HDMI capture monitor with GPU image processing,
 low-latency audio routing, live telemetry HUD, and instant PNG screenshots.
EOF

  dpkg-deb --root-owner-group --build "$DEB_ROOT" "$DIST_DIR/camlink-player_${VERSION}_amd64.deb"
  echo "Built: $DIST_DIR/camlink-player_${VERSION}_amd64.deb"
fi

# 2. Build Windows NSIS Setup .exe
WIN_EXE="$ROOT_DIR/target/x86_64-pc-windows-gnu/release/camlink-player.exe"
if [ -f "$WIN_EXE" ] && command -v makensis >/dev/null 2>&1; then
  makensis \
    -DAPP_VERSION="${VERSION}" \
    -DEXE_PATH="${WIN_EXE}" \
    -DOUT_FILE="$DIST_DIR/CamLinkPlayer-Setup-${VERSION}.exe" \
    "$ROOT_DIR/packaging/windows/installer.nsi"
  echo "Built: $DIST_DIR/CamLinkPlayer-Setup-${VERSION}.exe"
fi
