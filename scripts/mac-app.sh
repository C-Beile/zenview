#!/bin/bash
# Baut aus den fertigen Programmdateien (Apple-Chip + Intel) das Paket Zenview.app und Zenview-mac.zip.
# Aufruf: scripts/mac-app.sh <programm> [<programm für die zweite Architektur>]
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=dist/Zenview.app
rm -rf "$app" && mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
if [ $# -gt 1 ]; then lipo -create "$@" -output "$app/Contents/MacOS/zenview"; else cp "$1" "$app/Contents/MacOS/zenview"; fi

icons=$(mktemp -d)/icon.iconset && mkdir -p "$icons"
for s in 16 32 128 256 512; do
  sips -z $s $s crates/zenview-mac/assets/icon.png --out "$icons/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) crates/zenview-mac/assets/icon.png --out "$icons/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/icon.icns"
cp LICENSE THIRD_PARTY.md "$app/Contents/Resources/"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>de.zenview.app</string>
  <key>CFBundleName</key><string>Zenview</string>
  <key>CFBundleExecutable</key><string>zenview</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleDevelopmentRegion</key><string>de</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppSleepDisabled</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Nur wenn du im Stream dein Mikrofon einschaltest, wird es an den anderen Computer gesendet.</string>
  <key>NSLocalNetworkUsageDescription</key><string>Zenview findet damit deine anderen Computer im eigenen Netzwerk und verbindet sich direkt mit ihnen.</string>
  <key>NSAppTransportSecurity</key><dict><key>NSAllowsLocalNetworking</key><true/></dict>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
# Ohne Apple-Entwicklerkonto nur „ad hoc“ signiert: läuft, aber macOS fragt beim ersten Öffnen nach.
codesign --force --sign - "$app"
codesign --verify --strict --verbose=2 "$app"
lipo -archs "$app/Contents/MacOS/zenview"
otool -l "$app/Contents/MacOS/zenview" | grep -m1 -A3 LC_BUILD_VERSION
rm -f Zenview-mac.zip && ditto -c -k --keepParent "$app" Zenview-mac.zip
ls -la Zenview-mac.zip
