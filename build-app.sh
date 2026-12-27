#!/bin/bash
# Makes "target/release/Agent DRS.app" for this Mac.
set -euo pipefail
cd "$(dirname "$0")"
cargo build --locked --release

app="target/release/Agent DRS.app"
version=$(cargo pkgid | sed 's/.*[#@]//')
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/agent-drs "$app/Contents/MacOS/"
cp LICENSE NOTICE "$app/Contents/Resources/"

icons=$(mktemp -d)
trap 'rm -rf "$icons"' EXIT
mkdir "$icons/app.iconset"
for size in 16 32 128 256 512; do
    sips -s format png -z $size $size assets/icon.svg \
        --out "$icons/app.iconset/icon_${size}x$size.png" >/dev/null
    sips -s format png -z $((size * 2)) $((size * 2)) assets/icon.svg \
        --out "$icons/app.iconset/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns "$icons/app.iconset" -o "$app/Contents/Resources/app.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDisplayName</key><string>Agent DRS</string>
    <key>CFBundleExecutable</key><string>agent-drs</string>
    <key>CFBundleIconFile</key><string>app</string>
    <key>CFBundleIdentifier</key><string>io.github.isaacpovey.agent-drs</string>
    <key>CFBundleName</key><string>Agent DRS</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
codesign --force --sign - "$app"
echo "$app"
