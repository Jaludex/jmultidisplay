#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="$(awk -F'"' '/versionName =/{print $2; exit}' "$ROOT/android/app/build.gradle.kts")"
OUTDIR="$ROOT/dist/android"
APK_DIR="$ROOT/android/app/build/outputs/apk/release"

mkdir -p "$OUTDIR"

echo "==> Ejecutando tests y compilando APK release v${VERSION}..."
(cd "$ROOT/android" && ./gradlew test assembleRelease)

APK_PATH=""
OUT_NAME=""
if [ -f "$APK_DIR/app-release.apk" ]; then
    APK_PATH="$APK_DIR/app-release.apk"
    OUT_NAME="JMultiDisplay-${VERSION}-android.apk"
elif [ -f "$APK_DIR/app-release-unsigned.apk" ]; then
    APK_PATH="$APK_DIR/app-release-unsigned.apk"
    OUT_NAME="JMultiDisplay-${VERSION}-android-unsigned.apk"
fi

if [ -z "$APK_PATH" ]; then
    echo "Error: no se encontró el APK release en $APK_DIR" >&2
    exit 1
fi

cp "$APK_PATH" "$OUTDIR/$OUT_NAME"
echo "==> APK release copiado a: $OUTDIR/$OUT_NAME"

if [[ "$APK_PATH" == *-unsigned.apk ]]; then
    cat <<'EOF'

[Nota] APK generado SIN firmar (no se encontró keystore configurado).
Para generar un APK firmado:
  1) keytool -genkeypair -v -keystore android/release.jks -keyalg RSA -keysize 2048 -validity 10000 -alias jmultidisplay
  2) Crea android/keystore.properties (ignorado en git) con:
       storeFile=release.jks
       storePassword=...
       keyAlias=jmultidisplay
       keyPassword=...
     (o define JMD_KEYSTORE_PATH, JMD_KEYSTORE_PASSWORD, JMD_KEY_ALIAS, JMD_KEY_PASSWORD)
EOF
fi
