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
    <key>NSMicrophoneUsageDescription</key>
    <string>NullShot uses Microphone access when you enable microphone narration during screen recording.</string>
    <key>NSCameraUsageDescription</key>
    <string>NullShot uses Camera access when you enable picture-in-picture webcam overlay during screen recording.</string>
    <key>NSAccessibilityUsageDescription</key>
    <string>NullShot optionally uses Accessibility access for UI element snapping and auto-scroll capture.</string>
</dict>
</plist>
PLIST

echo "[NullShot] Resolving persistent code signing identity..."
if [[ -n "${NULLSHOT_SIGN_ID:-}" ]]; then
    SIGN_ID="$NULLSHOT_SIGN_ID"
else
    # Auto-select a persistent Keychain identity so macOS TCC (Screen Recording / Accessibility)
    # permissions survive across rebuilds instead of being invalidated by ad-hoc cdhash changes.
    SIGN_ID="$(security find-identity -v -p codesigning 2>/dev/null \
        | awk -F'"' '/Developer ID Application|Apple Development|NullShot Dev/ { print $2; exit }')"
    if [[ -z "$SIGN_ID" ]]; then
        echo "[NullShot] Warning: No persistent signing certificate found in Keychain; falling back to ad-hoc ('-')."
        echo "           Rebuilds will require re-granting Screen Recording permission until a certificate is installed."
        SIGN_ID="-"
    fi
fi

ENTITLEMENTS_FILE="$DIST_DIR/NullShot.entitlements"
cat > "$ENTITLEMENTS_FILE" <<ENT
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>com.apple.security.device.audio-input</key>
    <true/>
    <key>com.apple.security.device.camera</key>
    <true/>
</dict>
</plist>
ENT

echo "[NullShot] Signing bundle with: $SIGN_ID"
codesign --force --deep --options runtime --entitlements "$ENTITLEMENTS_FILE" --sign "$SIGN_ID" "$APP_DIR" 2>/dev/null \
    || codesign --force --deep --entitlements "$ENTITLEMENTS_FILE" --sign "$SIGN_ID" "$APP_DIR"
rm -f "$ENTITLEMENTS_FILE"
codesign -dv -r - "$APP_DIR" 2>&1 | grep -E "Identifier=|Authority=|designated =>" || true

echo "[NullShot] Done! Bundle size:"
du -sh "$APP_DIR"
ls -lh "$MACOS_DIR/$APP_NAME"
echo "Launch with: open \"$APP_DIR\""
