#!/bin/sh
# Build Affiche.app (release) and install it to /Applications.
# Signed with a local certificate (scripts/setup-signing.sh, run once) so macOS keeps the
# privacy permissions across rebuilds.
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
# Sign with the stable local certificate if it exists (see setup-signing.sh), so macOS keeps
# the permissions across rebuilds. Otherwise fall back to ad hoc, which loses them each build.
KC="$HOME/Library/Keychains/affiche-signing.keychain-db"
if security find-certificate -c "Affiche Local Signing" "$KC" >/dev/null 2>&1; then
  security unlock-keychain -p affiche-local "$KC"
  codesign --force --sign "Affiche Local Signing" --keychain "$KC" --identifier local.affiche "$APP"
else
  echo "warning: no stable signing identity; run scripts/setup-signing.sh once so permissions survive rebuilds"
  codesign --force --sign - --identifier local.affiche "$APP"
fi

pkill -x Affiche 2>/dev/null || true
rm -rf "/Applications/Affiche.app"
cp -R "$APP" "/Applications/"
echo "Installed: /Applications/Affiche.app"
