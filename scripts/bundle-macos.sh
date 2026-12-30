#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_NAME="NullShot"
BUNDLE_ID="com.nullshot.app"
DIST_DIR="$ROOT_DIR/dist"
APP_DIR="$DIST_DIR/$APP_NAME.app"
CONTENTS_DIR="$APP_DIR/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"

echo "[NullShot] Building release binary..."
cd "$ROOT_DIR"
cargo build --release -p nullshot-app

echo "[NullShot] Assembling $APP_DIR ..."
rm -rf "$APP_DIR"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"

cp "$ROOT_DIR/target/release/nullshot" "$MACOS_DIR/$APP_NAME"
chmod +x "$MACOS_DIR/$APP_NAME"

cat > "$CONTENTS_DIR/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleExecutable</key>
    <string>$APP_NAME</string>
    <key>CFBundleIdentifier</key>
    <string>$BUNDLE_ID</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>$APP_NAME</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>0.2.0</string>
    <key>CFBundleVersion</key>
    <string>2</string>
    <key>LSMinimumSystemVersion</key>
    <string>14.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
    <key>NSScreenCaptureUsageDescription</key>
    <string>NullShot needs Screen Recording access to capture screenshots, scrolling captures, and hardware-accelerated screen recordings.</string>
    <key>NSAccessibilityUsageDescription</key>
    <string>NullShot optionally uses Accessibility access for UI element snapping and auto-scroll capture.</string>
</dict>
</plist>
PLIST

echo "[NullShot] Signing bundle (ad-hoc or local identity if NULLSHOT_SIGN_ID is set)..."
SIGN_ID="${NULLSHOT_SIGN_ID:--}"
codesign --force --deep --sign "$SIGN_ID" "$APP_DIR"

echo "[NullShot] Done! Bundle size:"
du -sh "$APP_DIR"
ls -lh "$MACOS_DIR/$APP_NAME"
echo "Launch with: open \"$APP_DIR\""
