#!/bin/sh
# Builds dist/Fleece-<version>-mac-<arch>.dmg from a release binary. Runs on a Mac (uses
# iconutil and hdiutil): make-app.sh <path to fleece> <version> <arch>
set -e
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
BIN="$1"; VERSION="$2"; ARCH="$3"
WORK="$(mktemp -d)"
APP="$WORK/Fleece.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$ROOT/dist"
cp "$BIN" "$APP/Contents/MacOS/fleece"
sed "s/VERSION/$VERSION/g" "$ROOT/packaging/macos/Info.plist" > "$APP/Contents/Info.plist"
SET="$WORK/Fleece.iconset"
mkdir "$SET"
I="$ROOT/packaging/icons"
cp "$I/32x32.png" "$SET/icon_16x16@2x.png"; cp "$I/32x32.png" "$SET/icon_32x32.png"
cp "$I/64x64.png" "$SET/icon_32x32@2x.png"; cp "$I/128x128.png" "$SET/icon_128x128.png"
cp "$I/256x256.png" "$SET/icon_128x128@2x.png"; cp "$I/256x256.png" "$SET/icon_256x256.png"
cp "$I/512x512.png" "$SET/icon_256x256@2x.png"; cp "$I/512x512.png" "$SET/icon_512x512.png"
cp "$I/1024x1024.png" "$SET/icon_512x512@2x.png"
sips -z 16 16 "$I/32x32.png" --out "$SET/icon_16x16.png" >/dev/null
iconutil -c icns "$SET" -o "$APP/Contents/Resources/Fleece.icns"
# Ad-hoc signature so Apple Silicon will run it; a Developer ID signature and notarization
# are needed for it to open without the "unidentified developer" step.
codesign --force --deep --sign - "$APP"
mkdir "$WORK/dmg"
cp -R "$APP" "$WORK/dmg/"
ln -s /Applications "$WORK/dmg/Applications"
# Set the image size: hdiutil's own guess can be too small ("No space left on device").
SIZE_MB=$(( $(du -sm "$WORK/dmg" | awk '{print $1}') + 64 ))
hdiutil create -volname Fleece -srcfolder "$WORK/dmg" -size "${SIZE_MB}m" -fs HFS+ -ov -format UDZO "$ROOT/dist/Fleece-$VERSION-mac-$ARCH.dmg"
rm -rf "$WORK"
