#!/usr/bin/env bash
set -euo pipefail

# Submits a Developer ID signed NullShot .dmg (or .app) to Apple Notarization (notarytool),
# waits for approval, staples the ticket offline, and verifies with Gatekeeper (spctl).
#
# Supported authentication modes (auto-detected):
#   1. Keychain profile (recommended for local Macs):
#        NULLSHOT_NOTARY_PROFILE="nullshot-notary" bash scripts/notarize-macos.sh dist/NullShot-*.dmg
#   2. App Store Connect API Key (recommended for GitHub Actions CI):
#        APPLE_API_KEY_PATH=/path/to/AuthKey.p8 APPLE_API_KEY_ID=... APPLE_API_ISSUER_ID=... \
#        bash scripts/notarize-macos.sh dist/NullShot-*.dmg
#   3. Apple ID + App-Specific Password:
#        APPLE_ID=you@example.com APPLE_TEAM_ID=XXXXXXXXXX APPLE_APP_SPECIFIC_PASSWORD=xxxx-xxxx-xxxx-xxxx \
#        bash scripts/notarize-macos.sh dist/NullShot-*.dmg

TARGET="${1:-}"
if [[ -z "$TARGET" || ! -e "$TARGET" ]]; then
    echo "Usage: bash scripts/notarize-macos.sh <path-to-NullShot.dmg-or-NullShot.app>" >&2
    exit 1
fi

AUTH_ARGS=()
if [[ -n "${NULLSHOT_NOTARY_PROFILE:-}" ]]; then
    AUTH_ARGS=(--keychain-profile "$NULLSHOT_NOTARY_PROFILE")
elif [[ -n "${APPLE_API_KEY_PATH:-}" && -n "${APPLE_API_KEY_ID:-}" && -n "${APPLE_API_ISSUER_ID:-}" ]]; then
    AUTH_ARGS=(--key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER_ID")
elif [[ -n "${APPLE_ID:-}" && -n "${APPLE_TEAM_ID:-}" && -n "${APPLE_APP_SPECIFIC_PASSWORD:-}" ]]; then
    AUTH_ARGS=(--apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_SPECIFIC_PASSWORD")
else
    echo "[NullShot] Error: No Apple Notarization credentials provided." >&2
    echo "See docs/signing-and-notarization.md for setup instructions." >&2
    exit 1
fi

# Verify the target is signed with Developer ID Application before uploading to Apple
if [[ "$TARGET" == *.app ]]; then
    AUTHORITY="$(codesign -dv "$TARGET" 2>&1 | grep "Authority=Developer ID Application" || true)"
else
    AUTHORITY="$(codesign -dv "$TARGET" 2>&1 | grep "Authority=Developer ID Application" || true)"
fi
if [[ -z "$AUTHORITY" ]]; then
    echo "[NullShot] Error: '$TARGET' is NOT signed with a 'Developer ID Application' certificate." >&2
    echo "Apple Notarization strictly requires a Developer ID Application certificate (Apple Development will be rejected)." >&2
    exit 1
fi

SUBMIT_FILE="$TARGET"
TMP_ZIP=""
if [[ "$TARGET" == *.app ]]; then
    TMP_ZIP="$(mktemp -t nullshot_notary).zip"
    echo "[NullShot] Archiving $TARGET for notarytool..."
    ditto -c -k --keepParent "$TARGET" "$TMP_ZIP"
    SUBMIT_FILE="$TMP_ZIP"
fi

cleanup() {
    if [[ -n "$TMP_ZIP" && -f "$TMP_ZIP" ]]; then
        rm -f "$TMP_ZIP"
    fi
}
trap cleanup EXIT

echo "[NullShot] Submitting '$SUBMIT_FILE' to Apple Notarization service..."
xcrun notarytool submit "$SUBMIT_FILE" "${AUTH_ARGS[@]}" --wait

echo "[NullShot] Stapling notarization ticket to '$TARGET'..."
xcrun stapler staple "$TARGET"
xcrun stapler validate "$TARGET"

echo "[NullShot] Verifying Gatekeeper acceptance (spctl)..."
if [[ "$TARGET" == *.dmg ]]; then
    spctl -a -t open --context context:primary-signature -vvv "$TARGET"
else
    spctl -a -t exec -vvv "$TARGET"
fi

echo "[NullShot] Notarization & Gatekeeper verification PASSED!"
