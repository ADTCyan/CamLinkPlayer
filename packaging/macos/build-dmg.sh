#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:-2.0.1}"
ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"
STAGE_DIR="$ROOT_DIR/target/dmg-stage"
APP_BUNDLE="$STAGE_DIR/CamLink Player.app"
BIN_PATH="$ROOT_DIR/target/release/camlink-player"

mkdir -p "$DIST_DIR"
rm -rf "$STAGE_DIR"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"

cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/camlink-player"
chmod +x "$APP_BUNDLE/Contents/MacOS/camlink-player"
sed "s/__VERSION__/${VERSION}/g" "$ROOT_DIR/packaging/macos/Info.plist" > "$APP_BUNDLE/Contents/Info.plist"

# Add Applications symlink for drag-and-drop DMG install
ln -s /Applications "$STAGE_DIR/Applications"

DMG_OUT="$DIST_DIR/CamLinkPlayer-${VERSION}-macos.dmg"
rm -f "$DMG_OUT"
hdiutil create \
  -volname "CamLink Player ${VERSION}" \
  -srcfolder "$STAGE_DIR" \
  -ov \
  -format UDZO \
  "$DMG_OUT"

cp "$BIN_PATH" "$DIST_DIR/camlink-player-macos-arm64"
echo "Built: $DMG_OUT"
