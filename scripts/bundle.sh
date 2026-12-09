#!/bin/sh
# Build the release binary and wrap it in Browser.app, so macOS shows
# "Browser" (with its icon) in the menu bar, Dock and app switcher.
#
#   scripts/bundle.sh              # this Mac's architecture only
#   scripts/bundle.sh --universal  # Intel + Apple Silicon in one app
#   open target/release/Browser.app
#
# --universal needs the other architecture's Rust target, e.g. on Intel:
#   rustup target add aarch64-apple-darwin
set -eu
cd "$(dirname "$0")/.."

universal=0
[ "${1:-}" = "--universal" ] && universal=1

if [ $universal = 1 ]; then
  # This Mac's architecture comes from the normal build; the other one is
  # cross-compiled into its own target dir (so the builds don't share a lock).
  case "$(uname -m)" in
    arm64) other=x86_64-apple-darwin ;;
    *) other=aarch64-apple-darwin ;;
  esac
  cargo build --release
  cargo build --release --target "$other" --target-dir target/cross
  binary=target/cross/universal/browser
  mkdir -p target/cross/universal
  lipo -create -output "$binary" target/release/browser "target/cross/$other/release/browser"
else
  cargo build --release
  binary=target/release/browser
fi

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=target/release/Browser.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/Browser"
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
echo "Built $app ($(lipo -archs "$app/Contents/MacOS/Browser"))"
