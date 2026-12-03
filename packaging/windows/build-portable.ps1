<#
.SYNOPSIS
Empaqueta JMultiDisplay para Windows en una versión portable (.zip) sin instalador.
.EXAMPLE
.\packaging\windows\build-portable.ps1 -GStreamerRoot "C:\gstreamer\1.0\msvc_x86_64" -AdbDir "C:\platform-tools" -MttVddDir "C:\VirtualDisplayDriver"
#>
param(
    [string]$GStreamerRoot = $env:GSTREAMER_1_0_ROOT_MSVC_X86_64,
    [string]$AdbDir = "",
    [string]$MttVddDir = "C:\VirtualDisplayDriver",
    [switch]$SkipCargoBuild
)

$ErrorActionPreference = "Stop"

$Root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$CargoToml = Get-Content (Join-Path $Root "host\app\Cargo.toml") -Raw
if ($CargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
} else {
    throw "No se pudo leer la versión desde host\app\Cargo.toml"
}

if (-not $GStreamerRoot -or -not (Test-Path (Join-Path $GStreamerRoot "bin"))) {
    throw "Especifica -GStreamerRoot (por ejemplo C:\gstreamer\1.0\msvc_x86_64) o define GSTREAMER_1_0_ROOT_MSVC_X86_64."
}

if (-not $AdbDir) {
    $AdbCmd = Get-Command adb.exe -ErrorAction SilentlyContinue
    if ($AdbCmd) {
        $AdbDir = Split-Path $AdbCmd.Source -Parent
    } else {
        throw "No se encontró adb.exe en PATH. Especifica -AdbDir con la carpeta de Android Platform Tools."
    }
}

$VddHelperExe = Join-Path $Root "host\target-vdd\release\jmultidisplay-vdd.exe"
if (-not $SkipCargoBuild) {
    Write-Host "==> Compilando jmultidisplay-host v$Version (release)..."
    cargo build --release --manifest-path (Join-Path $Root "host\Cargo.toml") --bin jmultidisplay-host
    if ($LASTEXITCODE -ne 0) { throw "Falló cargo build --release --bin jmultidisplay-host" }

    Write-Host "==> Compilando helper autónomo jmultidisplay-vdd (+crt-static)..."
    $prevRustFlags = $env:RUSTFLAGS
    $env:RUSTFLAGS = "-C target-feature=+crt-static"
    try {
        cargo build --release --manifest-path (Join-Path $Root "host\Cargo.toml") --bin jmultidisplay-vdd --target-dir (Join-Path $Root "host\target-vdd")
        if ($LASTEXITCODE -ne 0) { throw "Falló cargo build --release --bin jmultidisplay-vdd" }
    } finally {
        $env:RUSTFLAGS = $prevRustFlags
    }
}

$StagingBase = Join-Path $Root "dist\win-portable-staging"
$PortableName = "JMultiDisplay-$Version-portable"
$PortableRoot = Join-Path $StagingBase $PortableName
$OutDir = Join-Path $Root "dist\windows"
if (Test-Path $StagingBase) { Remove-Item $StagingBase -Recurse -Force }
New-Item -ItemType Directory -Force -Path `
    (Join-Path $PortableRoot "adb"), `
    (Join-Path $PortableRoot "gstreamer\bin"), `
    (Join-Path $PortableRoot "gstreamer\lib\gstreamer-1.0"), `
    (Join-Path $PortableRoot "licenses"), `
    $OutDir | Out-Null

# Binario principal, lanzador portable y licencias
Copy-Item (Join-Path $Root "host\target\release\jmultidisplay-host.exe") $PortableRoot
Copy-Item (Join-Path $Root "LICENSE") $PortableRoot
Copy-Item (Join-Path $Root "THIRD_PARTY_LICENSES.md") $PortableRoot

@"
@echo off
setlocal
set "PATH=%~dp0adb;%~dp0gstreamer\bin;%PATH%"
set "GST_PLUGIN_PATH=%~dp0gstreamer\lib\gstreamer-1.0"
start "" "%~dp0jmultidisplay-host.exe" --gui %*
"@ | Set-Content -Encoding ASCII (Join-Path $PortableRoot "JMultiDisplay.cmd")

@"
JMultiDisplay $Version - Edicion Portable (Windows x64)
=========================================================
1. Ejecuta JMultiDisplay.cmd para iniciar la aplicacion con ADB y GStreamer incluidos.
2. Para crear pantallas virtuales en un PC sin MttVDD instalado:
   - Abre PowerShell como Administrador en esta carpeta y ejecuta:
     powershell -ExecutionPolicy Bypass -File mttvdd\install-vdd.ps1 -Action install -VddDir .\mttvdd
   - Copia mttvdd\vdd_settings.default.xml a C:\VirtualDisplayDriver\vdd_settings.xml
"@ | Set-Content -Encoding UTF8 (Join-Path $PortableRoot "README-PORTABLE.txt")

# ADB mínimo
foreach ($f in @("adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll")) {
    $src = Join-Path $AdbDir $f
    if (-not (Test-Path $src)) { throw "Falta $f en $AdbDir" }
    Copy-Item $src (Join-Path $PortableRoot "adb")
}

# Driver MttVDD opcional si está disponible (validando arquitectura x64)
if ($MttVddDir -and (Test-Path (Join-Path $MttVddDir "MttVDD.inf"))) {
    $VddInf = Join-Path $MttVddDir "MttVDD.inf"
    $VddDll = Join-Path $MttVddDir "MttVDD.dll"
    if ((Get-Content $VddInf -Raw) -notmatch 'NTamd64') {
        throw "El MttVDD.inf en '$MttVddDir' no es x64 (NTamd64)."
    }
    $dllBytes = [System.IO.File]::ReadAllBytes($VddDll)
    $peOff = [BitConverter]::ToInt32($dllBytes, 0x3C)
    $peMachine = [BitConverter]::ToUInt16($dllBytes, $peOff + 4)
    if ($peMachine -ne 0x8664) {
        throw ("MttVDD.dll en '$MttVddDir' tiene arquitectura PE 0x{0:X4}, se requiere 0x8664 (AMD64/x64)." -f $peMachine)
    }
    $VddDst = Join-Path $PortableRoot "mttvdd"
    New-Item -ItemType Directory -Force -Path $VddDst | Out-Null
    Copy-Item (Join-Path $MttVddDir "*") $VddDst -Recurse -Exclude "vdd_settings.xml"
    if (Test-Path $VddHelperExe) {
        Copy-Item $VddHelperExe $VddDst
    }
    Copy-Item (Join-Path $PSScriptRoot "install-vdd.ps1") $VddDst
    Copy-Item (Join-Path $PSScriptRoot "vdd_settings.default.xml") $VddDst
}

# Runtime mínimo de GStreamer MSVC (DLLs core + plugins usados por jmultidisplay)
Copy-Item (Join-Path $GStreamerRoot "bin\*.dll") (Join-Path $PortableRoot "gstreamer\bin")
$PluginSrc = Join-Path $GStreamerRoot "lib\gstreamer-1.0"
$PluginDst = Join-Path $PortableRoot "gstreamer\lib\gstreamer-1.0"
$WantedPlugins = @(
    "gstcoreelements.dll",
    "gstapp.dll",
    "gstvideoconvertscale.dll",
    "gstvideotestsrc.dll",
    "gstvideofilter.dll",
    "gstvideoparsersbad.dll",
    "gstd3d11.dll",
    "gstnvcodec.dll",
    "gstqsv.dll",
    "gstamfcodec.dll",
    "gstmediafoundation.dll",
    "gstopenh264.dll",
    "gstrtp.dll"
)
foreach ($p in $WantedPlugins) {
    $src = Join-Path $PluginSrc $p
    if (Test-Path $src) {
        Copy-Item $src $PluginDst
    } else {
        Write-Warning "Plugin opcional no encontrado en ${PluginSrc}: $p"
    }
}

# Licencias de terceros incluidas si existen en origen
foreach ($licCandidate in @(
    @{ Src = (Join-Path $MttVddDir "LICENSE"); Dst = "MttVDD-LICENSE.txt" },
    @{ Src = (Join-Path $AdbDir "NOTICE.txt"); Dst = "ADB-NOTICE.txt" }
)) {
    if ($licCandidate.Src -and (Test-Path $licCandidate.Src)) {
        Copy-Item $licCandidate.Src (Join-Path $PortableRoot ("licenses\" + $licCandidate.Dst))
    }
}
"GStreamer MSVC runtime (LGPL-2.1-or-later): https://gstreamer.freedesktop.org/src/" |
    Set-Content -Encoding UTF8 (Join-Path $PortableRoot "licenses\GSTREAMER-SOURCE-OFFER.txt")

$ZipOut = Join-Path $OutDir "JMultiDisplay-$Version-win-x64-portable.zip"
if (Test-Path $ZipOut) { Remove-Item $ZipOut -Force }
Write-Host "==> Empaquetando portable en $ZipOut..."
Compress-Archive -Path $PortableRoot -DestinationPath $ZipOut -CompressionLevel Optimal
Write-Host "==> Portable generado en: $ZipOut"
