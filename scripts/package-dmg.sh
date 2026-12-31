#!/usr/bin/env bash
set -euo pipefail

# Packages dist/NullShot.app into a polished macOS drag-to-Applications DMG installer.
# Usage:
#   bash scripts/package-dmg.sh                # builds NullShot.app if needed, outputs dist/NullShot-<ver>-<arch>.dmg
#   SKIP_BUILD=1 bash scripts/package-dmg.sh   # reuses existing dist/NullShot.app

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_NAME="NullShot"
DIST_DIR="$ROOT_DIR/dist"
APP_DIR="$DIST_DIR/$APP_NAME.app"
VERSION="${NULLSHOT_VERSION:-$(awk -F'"' '/^version =/{print $2; exit}' "$ROOT_DIR/Cargo.toml")}"
ARCH="${NULLSHOT_ARCH:-$(uname -m)}"
VOL_NAME="$APP_NAME $VERSION"
DMG_FINAL="$DIST_DIR/${APP_NAME}-${VERSION}-macos-${ARCH}.dmg"
DMG_RW="$DIST_DIR/.${APP_NAME}-rw.dmg"
STAGE_DIR="$DIST_DIR/.dmg_stage"

if [[ "${SKIP_BUILD:-0}" != "1" || ! -d "$APP_DIR" ]]; then
    bash "$ROOT_DIR/scripts/bundle-macos.sh"
fi

echo "[NullShot] Preparing DMG staging directory..."
rm -rf "$STAGE_DIR" "$DMG_RW" "$DMG_FINAL"
mkdir -p "$STAGE_DIR/.background"
cp -R "$APP_DIR" "$STAGE_DIR/$APP_NAME.app"
ln -s /Applications "$STAGE_DIR/Applications"

# Render a crisp Retina macOS DMG installer background (640x400 @2x = 1280x800) via Swift CoreGraphics
swift - "$STAGE_DIR/.background/background.png" "$VERSION" <<'SWIFT'
import AppKit
import CoreGraphics

let outPath = CommandLine.arguments[1]
let version = CommandLine.arguments[2]
let w = 1280, h = 800

let cs = CGColorSpaceCreateDeviceRGB()
guard let ctx = CGContext(
    data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
    space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
) else { exit(1) }

// Clean Apple studio light-silver gradient backdrop
let grad = CGGradient(
    colorsSpace: cs,
    colors: [
        CGColor(red: 0.96, green: 0.97, blue: 0.99, alpha: 1.0),
        CGColor(red: 0.91, green: 0.93, blue: 0.97, alpha: 1.0),
    ] as CFArray,
    locations: [0.0, 1.0]
)!
ctx.drawLinearGradient(grad, start: CGPoint(x: 0, y: CGFloat(h)), end: CGPoint(x: CGFloat(w), y: 0), options: [])

let nsCtx = NSGraphicsContext(cgContext: ctx, flipped: false)
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = nsCtx

// Top brand header
let titleAttrs: [NSAttributedString.Key: Any] = [
    .font: NSFont.systemFont(ofSize: 44, weight: .semibold),
    .foregroundColor: NSColor(calibratedRed: 0.10, green: 0.12, blue: 0.18, alpha: 1.0),
]
let title = "NullShot" as NSString
let ts = title.size(withAttributes: titleAttrs)
title.draw(at: NSPoint(x: (CGFloat(w) - ts.width) * 0.5, y: 676), withAttributes: titleAttrs)

let subAttrs: [NSAttributedString.Key: Any] = [
    .font: NSFont.systemFont(ofSize: 22, weight: .regular),
    .foregroundColor: NSColor(calibratedRed: 0.36, green: 0.40, blue: 0.48, alpha: 1.0),
]
let sub = "Instant capture. Zero trace. · v\(version)" as NSString
let ss = sub.size(withAttributes: subAttrs)
sub.draw(at: NSPoint(x: (CGFloat(w) - ss.width) * 0.5, y: 634), withAttributes: subAttrs)

// Sleek blue chevron arrow pointing left-to-right (NullShot.app -> Applications)
let arrow = NSBezierPath()
arrow.lineWidth = 7.0
arrow.lineCapStyle = .round
arrow.lineJoinStyle = .round
let cy: CGFloat = 390
arrow.move(to: NSPoint(x: 565, y: cy))
arrow.line(to: NSPoint(x: 705, y: cy))
arrow.move(to: NSPoint(x: 675, y: cy + 24))
arrow.line(to: NSPoint(x: 707, y: cy))
arrow.line(to: NSPoint(x: 675, y: cy - 24))
NSColor(calibratedRed: 0.04, green: 0.44, blue: 0.96, alpha: 0.85).setStroke()
arrow.stroke()

let hintAttrs: [NSAttributedString.Key: Any] = [
    .font: NSFont.systemFont(ofSize: 21, weight: .medium),
    .foregroundColor: NSColor(calibratedRed: 0.38, green: 0.42, blue: 0.50, alpha: 1.0),
]
let hint = "将 NullShot 拖入右侧 Applications 文件夹完成安装" as NSString
let hs = hint.size(withAttributes: hintAttrs)
hint.draw(at: NSPoint(x: (CGFloat(w) - hs.width) * 0.5, y: 74), withAttributes: hintAttrs)

NSGraphicsContext.restoreGraphicsState()

guard let cg = ctx.makeImage(),
      let data = NSBitmapImageRep(cgImage: cg).representation(using: .png, properties: [:]) else { exit(1) }
try data.write(to: URL(fileURLWithPath: outPath))
SWIFT

echo "[NullShot] Creating read-write DMG..."
hdiutil create \
    -volname "$VOL_NAME" \
    -srcfolder "$STAGE_DIR" \
    -ov \
    -format UDRW \
    -fs HFS+ \
    "$DMG_RW" >/dev/null

MOUNT_OUT="$(hdiutil attach -readwrite -noverify -noautoopen "$DMG_RW")"
MOUNT_DEV="$(echo "$MOUNT_OUT" | awk '/Apple_HFS/{print $1; exit}')"
MOUNT_DIR="$(echo "$MOUNT_OUT" | awk -F'\t' '/\/Volumes\//{print $NF; exit}')"

cleanup_mount() {
    if [[ -n "${MOUNT_DEV:-}" ]]; then
        hdiutil detach "$MOUNT_DEV" -quiet 2>/dev/null || hdiutil detach "$MOUNT_DEV" -force -quiet 2>/dev/null || true
    fi
}
trap cleanup_mount EXIT

# Apply Finder window layout when running in a GUI session (gracefully skipped in headless CI)
if [[ -n "${MOUNT_DIR:-}" ]]; then
    osascript <<APPLESCRIPT 2>/dev/null || true
tell application "Finder"
    tell disk "$VOL_NAME"
        open
        set current view of container window to icon view
        set toolbar visible of container window to false
        set statusbar visible of container window to false
        set the bounds of container window to {240, 180, 880, 580}
        set viewOptions to the icon view options of container window
        set arrangement of viewOptions to not arranged
        set icon size of viewOptions to 112
        set background picture of viewOptions to file ".background:background.png"
        set position of item "$APP_NAME.app" of container window to {180, 205}
        set position of item "Applications" of container window to {460, 205}
        close
        open
        update without registering applications
        delay 1
        close
    end tell
end tell
APPLESCRIPT
    sync
fi

cleanup_mount
trap - EXIT

echo "[NullShot] Compressing final DMG: $DMG_FINAL"
hdiutil convert "$DMG_RW" -format UDZO -imagekey zlib-level=9 -o "$DMG_FINAL" >/dev/null
rm -rf "$STAGE_DIR" "$DMG_RW"

# Sign the DMG itself if a Developer ID / persistent certificate is available
if [[ -n "${NULLSHOT_SIGN_ID:-}" ]]; then
    SIGN_ID="$NULLSHOT_SIGN_ID"
else
    SIGN_ID="$(security find-identity -v -p codesigning 2>/dev/null \
        | awk -F'"' '/Developer ID Application|Apple Development/ { print $2; exit }')"
fi
if [[ -n "${SIGN_ID:-}" && "$SIGN_ID" != "-" ]]; then
    echo "[NullShot] Signing DMG with: $SIGN_ID"
    codesign --force --timestamp --sign "$SIGN_ID" "$DMG_FINAL"
fi

shasum -a 256 "$DMG_FINAL" > "${DMG_FINAL}.sha256"
echo "[NullShot] DMG ready:"
ls -lh "$DMG_FINAL" "${DMG_FINAL}.sha256"
