#!/bin/sh
# Builds target/Dyskovery.app. Signed ad hoc, so it runs on this Mac; sharing it with others
# takes an Apple Developer ID.
set -eu
cd "$(dirname "$0")/.."
cargo build --release --locked
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=target/Dyskovery.app
rm -rf "$app" target/dyskovery.iconset
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" target/dyskovery.iconset
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        suffix=$([ $scale = 2 ] && echo @2x || true)
        sips -s format png -Z $((size * scale)) assets/dyskovery.svg \
            --out "target/dyskovery.iconset/icon_${size}x${size}$suffix.png" >/dev/null
    done
done
iconutil -c icns target/dyskovery.iconset -o "$app/Contents/Resources/dyskovery.icns"
cp target/release/dyskovery "$app/Contents/MacOS/dyskovery"
cp LICENSE assets/fonts/Inter-OFL.txt "$app/Contents/Resources/"
cp assets/icons/LICENSE "$app/Contents/Resources/Lucide-LICENSE"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
    <key>CFBundleName</key><string>Dyskovery</string>
    <key>CFBundleExecutable</key><string>dyskovery</string>
    <key>CFBundleIdentifier</key><string>io.github.ausdavoud.dyskovery</string>
    <key>CFBundleIconFile</key><string>dyskovery</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
codesign --force --sign - "$app"
echo "Built $app"
