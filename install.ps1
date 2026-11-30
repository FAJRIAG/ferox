# Ferox (Fe2O3) - Universal 1-line installer for Windows (PowerShell)
# Usage:
#   irm https://raw.githubusercontent.com/FAJRIAG/ferox/master/install.ps1 | iex
# Optional env overrides:
#   $env:FEROX_VERSION = "v0.2.1"
#   $env:FEROX_INSTALL_DIR = "$HOME\.ferox\bin"

$ErrorActionPreference = 'Stop'

$Repo = "FAJRIAG/ferox"
$Version = if ($env:FEROX_VERSION) { $env:FEROX_VERSION } else { "latest" }
$Target = "x86_64-pc-windows-msvc"
$Archive = "ferox-$Target.zip"

$BaseUrl = if ($Version -eq "latest") {
    "https://github.com/$Repo/releases/latest/download"
} else {
    "https://github.com/$Repo/releases/download/$Version"
}

$InstallDir = if ($env:FEROX_INSTALL_DIR) {
    $env:FEROX_INSTALL_DIR
} else {
    Join-Path $env:LOCALAPPDATA "ferox\bin"
}

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("ferox-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null

try {
    $ZipPath = Join-Path $TmpDir $Archive
    $SumsPath = Join-Path $TmpDir "SHA256SUMS.txt"

    Write-Host "[ferox] Mengunduh ferox ($Target, $Version)..." -ForegroundColor Cyan
    Invoke-WebRequest -Uri "$BaseUrl/$Archive" -OutFile $ZipPath -UseBasicParsing

    try {
        Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS.txt" -OutFile $SumsPath -UseBasicParsing
        $ExpectedLine = Get-Content $SumsPath | Where-Object { $_ -match "\s$([regex]::Escape($Archive))$" } | Select-Object -First 1
        if ($ExpectedLine) {
            $Expected = ($ExpectedLine -split '\s+')[0].ToLowerInvariant()
            $Actual = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($Actual -ne $Expected) {
                throw "Checksum SHA256 tidak cocok! expected=$Expected actual=$Actual"
            }
            Write-Host "[OK] Checksum SHA256 terverifikasi" -ForegroundColor Green
        }
    } catch {
        if ($_.Exception.Message -like "Checksum SHA256*") { throw }
    }

    Expand-Archive -Path $ZipPath -DestinationPath $TmpDir -Force
    $BinSrc = Join-Path $TmpDir "ferox.exe"
    if (-not (Test-Path $BinSrc)) {
        throw "Binary 'ferox.exe' tidak ditemukan di dalam arsip."
    }

    $BinDst = Join-Path $InstallDir "ferox.exe"
    Copy-Item -Path $BinSrc -Destination $BinDst -Force

    # Tambahkan ke User PATH secara otomatis bila belum terdaftar
    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $PathParts = if ($UserPath) { $UserPath -split ';' | Where-Object { $_ -ne '' } } else { @() }
    if ($PathParts -notcontains $InstallDir) {
        $NewPath = ($PathParts + $InstallDir) -join ';'
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        $env:Path = "$InstallDir;$env:Path"
        Write-Host "[OK] Ditambahkan ke User PATH: $InstallDir" -ForegroundColor Green
    }

    $VerOut = & $BinDst --version
    Write-Host ""
    Write-Host "[OK] Terpasang: $BinDst ($VerOut)" -ForegroundColor Green
    Write-Host "  Buka terminal baru lalu jalankan: ferox" -ForegroundColor Gray
} finally {
    Remove-Item -Recurse -Force $TmpDir -ErrorAction SilentlyContinue
}
