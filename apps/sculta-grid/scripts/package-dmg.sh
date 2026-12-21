#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="Sculta Grid"
BUNDLE="$ROOT/target/release/${APP_NAME}.app"
DMG_NAME="${1:-Sculta-Grid-macOS.dmg}"
OUT_DMG="$ROOT/target/release/${DMG_NAME}"

# Build release binary + .app bundle with AppIcon.icns
"$ROOT/scripts/bundle-macos.sh"

# Ad-hoc sign so macOS Gatekeeper / local launch verifies a clean bundle signature
echo "Ad-hoc signing $BUNDLE..."
codesign --force --deep --sign - "$BUNDLE"

# Stage a clean drag-to-Applications folder and create compressed UDZO disk image
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
cp -R "$BUNDLE" "$STAGE/${APP_NAME}.app"
ln -s /Applications "$STAGE/Applications"

rm -f "$OUT_DMG"
echo "Creating $OUT_DMG..."
hdiutil create \
  -volname "$APP_NAME" \
  -srcfolder "$STAGE" \
  -ov \
  -format UDZO \
  "$OUT_DMG"

echo "Done: $OUT_DMG"
ls -lh "$OUT_DMG"
