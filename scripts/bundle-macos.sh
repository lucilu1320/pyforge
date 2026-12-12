#!/bin/sh
# Builds Stoke.app, a macOS application you can double-click.
#
#     ./scripts/bundle-macos.sh             build target/Stoke.app
#     ./scripts/bundle-macos.sh --install   put it in /Applications instead
#
# Run it on a Mac, from anywhere inside the repository.
set -eu

cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
app="target/Stoke.app"

cargo build --release

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/stoke "$app/Contents/MacOS/stoke"
cp assets/icon.icns "$app/Contents/Resources/icon.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Stoke</string>
    <key>CFBundleDisplayName</key>
    <string>Stoke</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.lucilu1320.stoke</string>
    <key>CFBundleExecutable</key>
    <string>stoke</string>
    <key>CFBundleIconFile</key>
    <string>icon</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.developer-tools</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Python Script</string>
            <key>CFBundleTypeRole</key>
            <string>Editor</string>
            <!-- Listed under Open With, without becoming the default app. -->
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.python-script</string>
            </array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Markdown Document</string>
            <key>CFBundleTypeRole</key>
            <string>Editor</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>net.daringfireball.markdown</string>
            </array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Text Document</string>
            <key>CFBundleTypeRole</key>
            <string>Editor</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.plain-text</string>
            </array>
        </dict>
    </array>
</dict>
</plist>
PLIST

# An ad-hoc signature lets macOS treat the bundle as one unit. It is not a
# Developer ID signature, so the app is meant for the Mac that built it.
if command -v codesign >/dev/null 2>&1; then
    codesign --force --sign - "$app"
fi

if [ "${1:-}" = "--install" ]; then
    rm -rf /Applications/Stoke.app
    cp -R "$app" /Applications/
    # The copy in target/ has done its job. Left there, the system finds it
    # as well and lists Stoke twice among the apps.
    rm -rf "$app"
    echo "Installed /Applications/Stoke.app"
else
    echo "Built $app"
    echo "Open it with:  open $app"
fi
