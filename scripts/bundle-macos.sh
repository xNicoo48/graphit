#!/bin/sh
# Builds target/Graphit.app on macOS.
#   UNIVERSAL=1  one app for Apple Silicon and Intel
#   DMG=1        also write dist/Graphit-<version>-macos.dmg
set -eu
cd "$(dirname "$0")/.."

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)

if [ "${UNIVERSAL:-0}" = 1 ]; then
    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    cargo build --release --target aarch64-apple-darwin
    cargo build --release --target x86_64-apple-darwin
    BIN=target/graphit-universal
    lipo -create -output "$BIN" \
        target/aarch64-apple-darwin/release/graphit \
        target/x86_64-apple-darwin/release/graphit
else
    cargo build --release
    BIN=target/release/graphit
fi

APP=target/Graphit.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/graphit"
cp assets/icon/graphit.icns "$APP/Contents/Resources/graphit.icns"
sed "s/@VERSION@/$VERSION/g" packaging/Info.plist > "$APP/Contents/Info.plist"

# Ad-hoc signature: no Apple account needed, keeps Apple Silicon happy.
codesign --force --deep --sign - "$APP"
echo "Fertig: $APP"

if [ "${DMG:-0}" = 1 ]; then
    STAGE=target/dmg
    rm -rf "$STAGE"
    mkdir -p "$STAGE" dist
    cp -R "$APP" "$STAGE/"
    ln -s /Applications "$STAGE/Applications"
    # hdiutil sometimes fails with "Resource busy" on CI machines: try again.
    for attempt in 1 2 3 4 5; do
        if hdiutil create -volname Graphit -srcfolder "$STAGE" -ov -format UDZO \
            "dist/Graphit-$VERSION-macos.dmg"; then
            break
        fi
        if [ "$attempt" = 5 ]; then
            echo "hdiutil failed 5 times" >&2
            exit 1
        fi
        sleep $((attempt * 5))
    done
    echo "Fertig: dist/Graphit-$VERSION-macos.dmg"
fi
