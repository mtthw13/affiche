#!/bin/sh
# Build Affiche.app (release) and install it to ~/Applications.
# Signed ad hoc (locally, no Apple account). macOS ties the Accessibility / Screen Recording
# grants to the signature, so after a rebuild you may need to re-tick Affiche in
# System Settings → Privacy & Security.
set -eu
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

cargo build --release

APP="target/Affiche.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp target/release/affiche "$APP/Contents/MacOS/Affiche"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Affiche</string>
  <key>CFBundleIdentifier</key><string>local.affiche</string>
  <key>CFBundleExecutable</key><string>Affiche</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.2.0</string>
  <key>CFBundleVersion</key><string>2</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSUIElement</key><true/>
</dict>
</plist>
PLIST
codesign --force --sign - --identifier local.affiche "$APP"

mkdir -p "$HOME/Applications"
pkill -x Affiche 2>/dev/null || true
rm -rf "$HOME/Applications/Affiche.app"
cp -R "$APP" "$HOME/Applications/"
echo "Installed: $HOME/Applications/Affiche.app"
