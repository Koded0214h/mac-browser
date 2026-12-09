#!/bin/sh
# Build a drag-to-install DMG for the website download:
#   target/release/Browser-<version>.dmg
#
#   scripts/dmg.sh                # universal app (Intel + Apple Silicon)
#   scripts/dmg.sh --native       # this Mac's architecture only (faster)
#
# Optional signing (removes the "Apple could not verify" warning). Needs a
# Developer ID Application certificate in the keychain and, for
# notarization, a stored notarytool profile:
#   xcrun notarytool store-credentials browser-notary --apple-id ... --team-id ...
#   DEVELOPER_ID="Developer ID Application: Name (TEAMID)" \
#   NOTARY_PROFILE=browser-notary scripts/dmg.sh
set -eu
cd "$(dirname "$0")/.."

if [ "${1:-}" = "--native" ]; then
  scripts/bundle.sh
else
  scripts/bundle.sh --universal
fi

app=target/release/Browser.app
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
dmg="target/release/Browser-$version.dmg"

if [ -n "${DEVELOPER_ID:-}" ]; then
  echo "Signing with $DEVELOPER_ID"
  codesign --force --options runtime --timestamp \
    --entitlements scripts/entitlements.plist \
    --sign "$DEVELOPER_ID" "$app"
fi

# Staging folder: the app plus an Applications shortcut to drag it onto.
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"

rm -f "$dmg"
hdiutil create -quiet -volname "Browser" -srcfolder "$stage" -fs HFS+ \
  -format ULMO -ov "$dmg"

if [ -n "${DEVELOPER_ID:-}" ]; then
  codesign --force --timestamp --sign "$DEVELOPER_ID" "$dmg"
  if [ -n "${NOTARY_PROFILE:-}" ]; then
    echo "Notarizing (takes a few minutes)"
    xcrun notarytool submit "$dmg" --keychain-profile "$NOTARY_PROFILE" --wait
    xcrun stapler staple "$dmg"
  fi
fi

shasum -a 256 "$dmg" | tee "$dmg.sha256"
echo "Built $dmg ($(du -h "$dmg" | cut -f1))"
