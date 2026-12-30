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

# Generate native macOS Apple-HIG squircle AppIcon.icns (16..1024px) via Swift CoreGraphics + iconutil
ICON_TMP="$DIST_DIR/.icon_build"
rm -rf "$ICON_TMP"
mkdir -p "$ICON_TMP/AppIcon.iconset"
swift - "$ICON_TMP/icon_1024.png" <<'SWIFT'
import AppKit
let outPath = CommandLine.arguments[1]
let size: CGFloat = 1024
let img = NSImage(size: NSSize(width: size, height: size))
img.lockFocus()
let ctx = NSGraphicsContext.current!.cgContext

// Apple-HIG squircle inset (824x824 centered in 1024 canvas with subtle outer shadow)
let inset: CGFloat = 100
let rect = CGRect(x: inset, y: inset, width: size - inset * 2, height: size - inset * 2)
let radius: CGFloat = 185
let bgPath = NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius)

ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: -18), blur: 36, color: NSColor(calibratedWhite: 0, alpha: 0.35).cgColor)
let grad = NSGradient(colors: [
    NSColor(calibratedRed: 0.07, green: 0.09, blue: 0.14, alpha: 1.0),
    NSColor(calibratedRed: 0.10, green: 0.15, blue: 0.28, alpha: 1.0),
    NSColor(calibratedRed: 0.06, green: 0.36, blue: 0.88, alpha: 1.0),
])!
grad.draw(in: bgPath, angle: -48)
ctx.restoreGState()

// Subtle glass top highlight rim
bgPath.lineWidth = 6
NSColor(calibratedWhite: 1.0, alpha: 0.22).setStroke()
bgPath.stroke()

// Viewfinder corner brackets (white translucent)
let pad: CGFloat = 232
let arm: CGFloat = 94
let vf = NSBezierPath()
vf.lineWidth = 26
vf.lineCapStyle = .round
vf.lineJoinStyle = .round
let x0 = pad, y0 = pad, x1 = size - pad, y1 = size - pad
vf.move(to: NSPoint(x: x0, y: y0 + arm)); vf.line(to: NSPoint(x: x0, y: y0)); vf.line(to: NSPoint(x: x0 + arm, y: y0))
vf.move(to: NSPoint(x: x1 - arm, y: y0)); vf.line(to: NSPoint(x: x1, y: y0)); vf.line(to: NSPoint(x: x1, y: y0 + arm))
vf.move(to: NSPoint(x: x0, y: y1 - arm)); vf.line(to: NSPoint(x: x0, y: y1)); vf.line(to: NSPoint(x: x0 + arm, y: y1))
vf.move(to: NSPoint(x: x1 - arm, y: y1)); vf.line(to: NSPoint(x: x1, y: y1)); vf.line(to: NSPoint(x: x1, y: y1 - arm))
NSColor(calibratedWhite: 1.0, alpha: 0.82).setStroke()
vf.stroke()

// Center crisp NullShot emblem: glowing ring + diagonal slash (∅)
let ringR: CGFloat = 178
let ringRect = CGRect(x: size/2 - ringR, y: size/2 - ringR, width: ringR * 2, height: ringR * 2)
let ring = NSBezierPath(ovalIn: ringRect)
ring.lineWidth = 44
NSColor.white.setStroke()
ring.stroke()

let slash = NSBezierPath()
slash.lineWidth = 44
slash.lineCapStyle = .round
let d: CGFloat = 186
slash.move(to: NSPoint(x: size/2 - d, y: size/2 - d))
slash.line(to: NSPoint(x: size/2 + d, y: size/2 + d))
NSColor(calibratedRed: 0.32, green: 0.78, blue: 1.0, alpha: 1.0).setStroke()
slash.stroke()

img.unlockFocus()
if let tiff = img.tiffRepresentation,
   let rep = NSBitmapImageRep(data: tiff),
   let png = rep.representation(using: .png, properties: [:]) {
    try png.write(to: URL(fileURLWithPath: outPath))
}
SWIFT

for sz in 16 32 128 256 512; do
    sips -z "$sz" "$sz" "$ICON_TMP/icon_1024.png" --out "$ICON_TMP/AppIcon.iconset/icon_${sz}x${sz}.png" >/dev/null
    sz2=$((sz * 2))
    sips -z "$sz2" "$sz2" "$ICON_TMP/icon_1024.png" --out "$ICON_TMP/AppIcon.iconset/icon_${sz}x${sz}@2x.png" >/dev/null
done
iconutil -c icns "$ICON_TMP/AppIcon.iconset" -o "$RESOURCES_DIR/AppIcon.icns"
rm -rf "$ICON_TMP"

cat > "$CONTENTS_DIR/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleExecutable</key>
    <string>$APP_NAME</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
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
