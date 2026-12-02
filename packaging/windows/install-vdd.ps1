param(
    [Parameter(Mandatory = $true)]
    [ValidateSet("install", "uninstall")]
    [string]$Action,
    [Parameter(Mandatory = $true)]
    [string]$HostExe,
    [Parameter(Mandatory = $true)]
    [string]$VddDir
)

$ErrorActionPreference = "Stop"

function Write-VddLog([string]$Message) {
    try {
        $logDir = Join-Path $env:ProgramData "JMultiDisplay"
        if (-not (Test-Path $logDir)) { New-Item -ItemType Directory -Force -Path $logDir | Out-Null }
        $ts = (Get-Date).ToString("yyyy-MM-dd HH:mm:ss")
        Add-Content -Encoding UTF8 -Path (Join-Path $logDir "vdd-install.log") -Value "[$ts] $Message"
    } catch {}
}

try {
    if ($Action -eq "install") {
        $catPath = Join-Path $VddDir "mttvdd.cat"
        $infPath = Join-Path $VddDir "MttVDD.inf"

        # Solo importa en TrustedPublisher (nunca en Root) si la firma Authenticode es válida y vigente.
        if (Test-Path $catPath) {
            $sig = Get-AuthenticodeSignature -FilePath $catPath
            if ($sig.Status -eq "Valid" -and $sig.SignerCertificate -and $sig.SignerCertificate.NotAfter -gt (Get-Date)) {
                $store = New-Object System.Security.Cryptography.X509Certificates.X509Store("TrustedPublisher", "LocalMachine")
                $store.Open("ReadWrite")
                try {
                    $store.Add($sig.SignerCertificate)
                } finally {
                    $store.Close()
                }
            } else {
                Write-VddLog "Aviso: firma de mttvdd.cat no válida ($($sig.Status)); se omite TrustedPublisher."
            }
        }

        $out = & $HostExe --install-vdd $infPath 2>&1
        if ($LASTEXITCODE -ne 0) {
            Write-VddLog "Error instalando MttVDD (código $LASTEXITCODE): $out"
            exit $LASTEXITCODE
        }
        Write-VddLog "MttVDD instalado correctamente desde $infPath"
    } else {
        if (Test-Path $HostExe) {
            $out = & $HostExe --uninstall-vdd 2>&1
            if ($LASTEXITCODE -ne 0) {
                Write-VddLog "Aviso eliminando nodo Root\MttVDD (código $LASTEXITCODE): $out"
            }
        }
        $pnp = Join-Path $env:SystemRoot "System32\pnputil.exe"
        $enum = (& $pnp /enum-drivers) -join "`n"
        foreach ($blk in ($enum -split "\r?\n\r?\n")) {
            if ($blk -imatch "mttvdd\.inf" -and $blk -imatch "(oem\d+\.inf)") {
                & $pnp /delete-driver $matches[1] /uninstall | Out-Null
            }
        }
        Write-VddLog "MttVDD desinstalado correctamente"
    }
} catch {
    Write-VddLog "Excepción en install-vdd.ps1 ($Action): $_"
    exit 1
}
