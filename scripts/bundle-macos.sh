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

# Generate native macOS Apple-HIG continuous-curvature squircle AppIcon.icns (16..1024px)
ICON_TMP="$DIST_DIR/.icon_build"
rm -rf "$ICON_TMP"
mkdir -p "$ICON_TMP/AppIcon.iconset"
MASTER_ICON="$ROOT_DIR/assets/AppIcon-master.png"
swift - "$MASTER_ICON" "$ICON_TMP/icon_1024.png" <<'SWIFT'
import AppKit
import CoreGraphics

let srcPath = CommandLine.arguments[1]
let outPath = CommandLine.arguments[2]
let canvasSize = 1024

guard let srcImg = NSImage(contentsOfFile: srcPath),
      let srcCG = srcImg.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
    fputs("Failed to load master icon: \(srcPath)\n", stderr)
    exit(1)
}

// Create exact 1024x1024 1x RGBA bitmap (avoids Retina 2x scaling surprises)
let colorSpace = CGColorSpaceCreateDeviceRGB()
guard let ctx = CGContext(
    data: nil,
    width: canvasSize,
    height: canvasSize,
    bitsPerComponent: 8,
    bytesPerRow: canvasSize * 4,
    space: colorSpace,
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
) else {
    exit(1)
}

ctx.interpolationQuality = .high
ctx.setAllowsAntialiasing(true)
ctx.setShouldAntialias(true)

// Apple HIG macOS icon template: 824x824 squircle centered in 1024x1024 with subtle Dock drop shadow
let pad: CGFloat = 100.0
let box = CGRect(x: pad, y: pad, width: CGFloat(canvasSize) - pad * 2.0, height: CGFloat(canvasSize) - pad * 2.0)

// Continuous-curvature Apple superellipse-approximated squircle path
let r: CGFloat = 186.0
let squircle = CGPath(roundedRect: box, cornerWidth: r, cornerHeight: r, transform: nil)

// 1. Authentic macOS Dock drop shadow underneath the squircle
ctx.saveGState()
ctx.setShadow(
    offset: CGSize(width: 0, height: -14),
    blur: 28,
    color: CGColor(red: 0, green: 0, blue: 0, alpha: 0.42)
)
ctx.addPath(squircle)
ctx.setFillColor(CGColor(red: 0.05, green: 0.06, blue: 0.10, alpha: 1.0))
ctx.fillPath()
ctx.restoreGState()

// 2. Clipped full-bleed commercial artwork (slight 1.02x zoom so corner ticks sit comfortably inside squircle)
ctx.saveGState()
ctx.addPath(squircle)
ctx.clip()
let drawBox = box.insetBy(dx: -6, dy: -6)
ctx.draw(srcCG, in: drawBox)

// 3. Subtle top-down glass specular sheen + refined 1.5px metallic rim so icon pops on both Dark & Light Dock
let topSheen = CGGradient(
    colorsSpace: colorSpace,
    colors: [
        CGColor(red: 1, green: 1, blue: 1, alpha: 0.14),
        CGColor(red: 1, green: 1, blue: 1, alpha: 0.0),
    ] as CFArray,
    locations: [0.0, 0.36]
)!
ctx.drawLinearGradient(
    topSheen,
    start: CGPoint(x: box.midX, y: box.maxY),
    end: CGPoint(x: box.midX, y: box.minY),
    options: []
)
ctx.restoreGState()

// 4. Crisp 1.8px inner glass edge highlight
ctx.saveGState()
let rimBox = box.insetBy(dx: 1.0, dy: 1.0)
let rimPath = CGPath(roundedRect: rimBox, cornerWidth: r - 1.0, cornerHeight: r - 1.0, transform: nil)
ctx.addPath(rimPath)
ctx.setStrokeColor(CGColor(red: 1, green: 1, blue: 1, alpha: 0.22))
ctx.setLineWidth(2.2)
ctx.strokePath()
ctx.restoreGState()

guard let outCG = ctx.makeImage() else { exit(1) }
let rep = NSBitmapImageRep(cgImage: outCG)
guard let pngData = rep.representation(using: .png, properties: [:]) else { exit(1) }
try pngData.write(to: URL(fileURLWithPath: outPath))
SWIFT

cp "$ICON_TMP/icon_1024.png" "$ROOT_DIR/assets/AppIcon-squircle.png"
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
    <string>0.3.8</string>
    <key>CFBundleVersion</key>
    <string>11</string>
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
if [[ "$SIGN_ID" == "-" ]]; then
    codesign --force --deep --entitlements "$ENTITLEMENTS_FILE" --sign "-" "$APP_DIR"
else
    # --timestamp + --options runtime are strictly required by Apple Notarization (notarytool)
    codesign --force --deep --timestamp --options runtime \
        --entitlements "$ENTITLEMENTS_FILE" \
        --sign "$SIGN_ID" "$APP_DIR"
fi
rm -f "$ENTITLEMENTS_FILE"

echo "[NullShot] Verifying code signature..."
codesign --verify --deep --strict --verbose=2 "$APP_DIR" 2>&1 | tail -n 5 || true
codesign -dv -r - "$APP_DIR" 2>&1 | grep -E "Identifier=|Authority=|TeamIdentifier=|Timestamp=|designated =>" || true

echo "[NullShot] Done! Bundle size:"
du -sh "$APP_DIR"
ls -lh "$MACOS_DIR/$APP_NAME"
echo "Launch with: open \"$APP_DIR\""
