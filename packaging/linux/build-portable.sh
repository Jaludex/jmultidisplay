#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="$(awk -F'"' '/^version =/{print $2; exit}' "$ROOT/host/app/Cargo.toml")"
STAGING="$ROOT/dist/linux-portable-staging"
BUNDLE_DIR="$STAGING/jmultidisplay-${VERSION}-portable"
OUTDIR="$ROOT/dist/linux"
ARCHIVE="$OUTDIR/jmultidisplay-${VERSION}-linux-x86_64-portable.tar.gz"

if [[ "${1:-}" != "--skip-build" ]]; then
  echo "==> Compilando jmultidisplay-host v${VERSION} (release)..."
  cargo build --release --manifest-path "$ROOT/host/Cargo.toml"
fi

rm -rf "$STAGING"
mkdir -p "$BUNDLE_DIR" "$OUTDIR"

cp "$ROOT/host/target/release/jmultidisplay-host" "$BUNDLE_DIR/"
cp "$ROOT/packaging/linux/jmultidisplay.desktop" "$BUNDLE_DIR/"
cp "$ROOT/packaging/linux/99-jmultidisplay-uinput.rules" "$BUNDLE_DIR/"
cp -r "$ROOT/packaging/linux/icons" "$BUNDLE_DIR/"
cp "$ROOT/LICENSE" "$BUNDLE_DIR/"
cp "$ROOT/THIRD_PARTY_LICENSES.md" "$BUNDLE_DIR/"

cat > "$BUNDLE_DIR/jmultidisplay.sh" <<'EOF'
#!/usr/bin/env bash
exec "$(cd "$(dirname "$0")" && pwd)/jmultidisplay-host" --gui "$@"
EOF
chmod +x "$BUNDLE_DIR/jmultidisplay.sh" "$BUNDLE_DIR/jmultidisplay-host"

echo "==> Empaquetando portable en $ARCHIVE..."
tar -czf "$ARCHIVE" -C "$STAGING" "jmultidisplay-${VERSION}-portable"
echo "==> Portable generado en: $ARCHIVE"
ls -lh "$ARCHIVE"
