#!/bin/sh
# Build the release binary and wrap it in Browser.app, so macOS shows
# "Browser" (with its icon) in the menu bar, Dock and app switcher.
#
#   scripts/bundle.sh            # build target/release/Browser.app
#   open target/release/Browser.app
set -eu
cd "$(dirname "$0")/.."

cargo build --release

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=target/release/Browser.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/browser "$app/Contents/MacOS/Browser"
cp assets/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Browser</string>
  <key>CFBundleDisplayName</key><string>Browser</string>
  <key>CFBundleIdentifier</key><string>com.kodedlabs.browser</string>
  <key>CFBundleExecutable</key><string>Browser</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <!-- Let macOS stay on the integrated GPU when it can (saves battery). -->
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST

# Ad-hoc signature so macOS treats the bundle as one app.
codesign --force --deep --sign - "$app" >/dev/null 2>&1 || true
echo "Built $app"
