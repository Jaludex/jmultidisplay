<#
.SYNOPSIS
Empaqueta JMultiDisplay para Windows en un instalador MSI único usando WiX v4/v5.
.EXAMPLE
.\packaging\windows\build-msi.ps1 -GStreamerRoot "C:\gstreamer\1.0\msvc_x86_64" -AdbDir "C:\platform-tools" -MttVddDir "C:\VirtualDisplayDriver"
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

$VddInf = Join-Path $MttVddDir "MttVDD.inf"
$VddDll = Join-Path $MttVddDir "MttVDD.dll"
if (-not (Test-Path $VddInf) -or -not (Test-Path $VddDll)) {
    throw "No se encontró MttVDD.inf / MttVDD.dll en '$MttVddDir'. Especifica -MttVddDir con el driver Virtual-Display-Driver x64 firmado."
}
if ((Get-Content $VddInf -Raw) -notmatch 'NTamd64') {
    throw "El MttVDD.inf en '$MttVddDir' no es x64 (NTamd64); evita empaquetar el driver ARM64."
}
$dllBytes = [System.IO.File]::ReadAllBytes($VddDll)
$peOff = [BitConverter]::ToInt32($dllBytes, 0x3C)
$peMachine = [BitConverter]::ToUInt16($dllBytes, $peOff + 4)
if ($peMachine -ne 0x8664) {
    throw ("MttVDD.dll en '$MttVddDir' tiene arquitectura PE 0x{0:X4}, se requiere 0x8664 (AMD64/x64)." -f $peMachine)
}

if (-not (Get-Command wix -ErrorAction SilentlyContinue)) {
    throw "No se encontró 'wix' (WiX Toolset v4/v5). Instálalo con: dotnet tool install --global wix"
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
if (-not (Test-Path $VddHelperExe)) {
    throw "No se encontró $VddHelperExe. Compila jmultidisplay-vdd antes de usar -SkipCargoBuild."
}

$Staging = Join-Path $Root "dist\win-staging"
$OutDir = Join-Path $Root "dist\windows"
if (Test-Path $Staging) { Remove-Item $Staging -Recurse -Force }
New-Item -ItemType Directory -Force -Path `
    (Join-Path $Staging "adb"), `
    (Join-Path $Staging "gstreamer\bin"), `
    (Join-Path $Staging "gstreamer\lib\gstreamer-1.0"), `
    (Join-Path $Staging "mttvdd"), `
    (Join-Path $Staging "licenses"), `
    $OutDir | Out-Null

# Binario principal, icono y licencias
Copy-Item (Join-Path $Root "host\target\release\jmultidisplay-host.exe") $Staging
Copy-Item (Join-Path $Root "host\app\assets\jmultidisplay.ico") $Staging
Copy-Item (Join-Path $Root "LICENSE") $Staging
Copy-Item (Join-Path $Root "THIRD_PARTY_LICENSES.md") $Staging
Copy-Item (Join-Path $PSScriptRoot "vdd_settings.default.xml") (Join-Path $Staging "vdd_settings.xml")

# ADB mínimo
foreach ($f in @("adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll")) {
    $src = Join-Path $AdbDir $f
    if (-not (Test-Path $src)) { throw "Falta $f en $AdbDir" }
    Copy-Item $src (Join-Path $Staging "adb")
}

# Driver MttVDD + helper autónomo y script de instalación/desinstalación de nodo raíz
Copy-Item (Join-Path $MttVddDir "*") (Join-Path $Staging "mttvdd") -Recurse -Exclude "vdd_settings.xml"
Copy-Item $VddHelperExe (Join-Path $Staging "mttvdd")
Copy-Item (Join-Path $PSScriptRoot "install-vdd.ps1") (Join-Path $Staging "mttvdd")

# Runtime mínimo de GStreamer MSVC (DLLs core + plugins usados por jmultidisplay)
Copy-Item (Join-Path $GStreamerRoot "bin\*.dll") (Join-Path $Staging "gstreamer\bin")
$PluginSrc = Join-Path $GStreamerRoot "lib\gstreamer-1.0"
$PluginDst = Join-Path $Staging "gstreamer\lib\gstreamer-1.0"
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
    if (Test-Path $licCandidate.Src) {
        Copy-Item $licCandidate.Src (Join-Path $Staging ("licenses\" + $licCandidate.Dst))
    }
}
"GStreamer MSVC runtime (LGPL-2.1-or-later): https://gstreamer.freedesktop.org/src/" |
    Set-Content -Encoding UTF8 (Join-Path $Staging "licenses\GSTREAMER-SOURCE-OFFER.txt")

$MsiOut = Join-Path $OutDir "JMultiDisplay-$Version-x64.msi"
Write-Host "==> Empaquetando MSI en $MsiOut..."
wix build (Join-Path $PSScriptRoot "jmultidisplay.wxs") `
    -ext WixToolset.Util.wixext `
    -d "ProductVersion=$Version" `
    -d "StagingDir=$Staging" `
    -arch x64 `
    -o $MsiOut

if ($LASTEXITCODE -ne 0) { throw "Falló wix build" }
Write-Host "==> MSI generado en: $MsiOut"
