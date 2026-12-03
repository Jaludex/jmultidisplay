param(
    [Parameter(Mandatory = $true)]
    [ValidateSet("install", "uninstall")]
    [string]$Action,
    [Parameter(Mandatory = $true)]
    [string]$VddDir,
    [string]$VddHelper = ""
)

$ErrorActionPreference = "Stop"

if (-not $VddHelper) {
    $VddHelper = Join-Path $VddDir "jmultidisplay-vdd.exe"
}

function Write-VddLog([string]$Message) {
    try {
        $logDir = Join-Path $env:ProgramData "JMultiDisplay"
        if (-not (Test-Path $logDir)) { New-Item -ItemType Directory -Force -Path $logDir | Out-Null }
        $ts = (Get-Date).ToString("yyyy-MM-dd HH:mm:ss")
        Add-Content -Encoding UTF8 -Path (Join-Path $logDir "vdd-install.log") -Value "[$ts] $Message"
    } catch {}
}

try {
    $pnp = Join-Path $env:SystemRoot "System32\pnputil.exe"
    if ($Action -eq "install") {
        $catPath = Join-Path $VddDir "mttvdd.cat"
        $infPath = Join-Path $VddDir "MttVDD.inf"
        Write-VddLog "Iniciando instalación de MttVDD desde $VddDir (helper=$VddHelper)"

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
                Write-VddLog "Certificado TrustedPublisher verificado ($($sig.SignerCertificate.Thumbprint))."
            } else {
                Write-VddLog "Aviso: firma de mttvdd.cat no válida ($($sig.Status)); se omite TrustedPublisher."
            }
        }

        if (-not (Test-Path $VddHelper)) {
            Write-VddLog "Error: no se encontró $VddHelper"
            exit 1
        }

        $prevEap = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        $out = (& $VddHelper install $infPath 2>&1 | ForEach-Object { "$_" }) -join "`n"
        $rc = $LASTEXITCODE
        $ErrorActionPreference = $prevEap
        if ($out.Trim()) { Write-VddLog $out.Trim() }
        if ($rc -ne 0) {
            Write-VddLog "Error instalando MttVDD (código $rc)"
            exit $rc
        }

        try {
            $devs = (& $pnp /enum-devices /class Display 2>&1) -join "`n"
            $vddBlock = ($devs -split "\r?\n\r?\n" | Where-Object { $_ -imatch "Virtual Display|MttVDD|MikeTheTech" } | Select-Object -First 1)
            if ($vddBlock) {
                Write-VddLog ("Estado PnP Display: " + ($vddBlock -replace "\r?\n", " | "))
            }
        } catch {}

        Write-VddLog "MttVDD instalado correctamente desde $infPath"
    } else {
        if (Test-Path $VddHelper) {
            $prevEap = $ErrorActionPreference
            $ErrorActionPreference = "Continue"
            $out = (& $VddHelper uninstall 2>&1 | ForEach-Object { "$_" }) -join "`n"
            $ErrorActionPreference = $prevEap
            if ($out.Trim()) { Write-VddLog $out.Trim() }
        }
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
