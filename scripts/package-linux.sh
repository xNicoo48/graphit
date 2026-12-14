#!/bin/sh
# Builds dist/graphit-<version>-linux-x86_64.tar.gz and, if cargo-deb is
# installed, a .deb package.
set -eu
cd "$(dirname "$0")/.."

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
cargo build --release

NAME="graphit-$VERSION-linux-$(uname -m)"
STAGE="target/$NAME"
rm -rf "$STAGE"
mkdir -p "$STAGE" dist
cp target/release/graphit "$STAGE/"
cp packaging/graphit.desktop "$STAGE/"
cp assets/icon/graphit-512.png "$STAGE/graphit.png"
cp packaging/install-linux.sh "$STAGE/install.sh"
cp LICENSE-MIT LICENSE-APACHE "$STAGE/"
tar -C target -czf "dist/$NAME.tar.gz" "$NAME"
echo "Fertig: dist/$NAME.tar.gz"

if command -v cargo-deb >/dev/null 2>&1; then
    cargo deb --no-build --output dist/
fi
