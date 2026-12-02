#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="$(awk -F'"' '/^version =/{print $2; exit}' "$ROOT/host/app/Cargo.toml")"
TOPDIR="$ROOT/dist/rpmbuild"
OUTDIR="$ROOT/dist/linux"

echo "==> Compilando jmultidisplay-host v${VERSION} (release)..."
cargo build --release --manifest-path "$ROOT/host/Cargo.toml"

rm -rf "$TOPDIR"
mkdir -p "$TOPDIR"/{BUILD,RPMS,SOURCES,SPECS,SRPMS} "$OUTDIR"

cp "$ROOT/host/target/release/jmultidisplay-host" "$TOPDIR/SOURCES/"
cp "$ROOT/packaging/linux/jmultidisplay.desktop" "$TOPDIR/SOURCES/"
cp "$ROOT/packaging/linux/99-jmultidisplay-uinput.rules" "$TOPDIR/SOURCES/"
cp -r "$ROOT/packaging/linux/icons" "$TOPDIR/SOURCES/"
cp "$ROOT/LICENSE" "$TOPDIR/SOURCES/"
cp "$ROOT/THIRD_PARTY_LICENSES.md" "$TOPDIR/SOURCES/"

sed "s/^Version:.*/Version:        ${VERSION}/" "$ROOT/packaging/linux/jmultidisplay.spec" > "$TOPDIR/SPECS/jmultidisplay.spec"

echo "==> Construyendo paquete RPM..."
rpmbuild --define "_topdir $TOPDIR" -bb "$TOPDIR/SPECS/jmultidisplay.spec"

cp "$TOPDIR"/RPMS/*/*.rpm "$OUTDIR/"
echo "==> RPM generado en: $OUTDIR"
ls -lh "$OUTDIR"/*.rpm
