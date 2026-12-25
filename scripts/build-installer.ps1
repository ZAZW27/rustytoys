# Builds the standalone single-file Windows installer: dist\RustyToysSetup-v0.3.0-x64.exe
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    Write-Host "[1/3] Building rustytoysd.exe and rustytoys.exe (release)..."
    cargo build --release --bin rustytoysd --bin rustytoys
    if ($LASTEXITCODE -ne 0) { throw "Stage 1 build failed" }

    Write-Host "[2/3] Bundling payloads into standalone rustytoys-setup.exe..."
    cargo build --release --bin rustytoys-setup --features bundle-installer
    if ($LASTEXITCODE -ne 0) { throw "Stage 2 installer build failed" }

    $dist = Join-Path $root "dist"
    if (-not (Test-Path $dist)) { New-Item -ItemType Directory -Path $dist | Out-Null }
    $outExe = Join-Path $dist "RustyToysSetup-v0.3.0-x64.exe"
    Copy-Item -Force "target\release\rustytoys-setup.exe" $outExe

    Write-Host "[3/3] Built standalone installer:"
    Get-Item $outExe | Select-Object FullName, @{N='SizeMB';E={[math]::Round($_.Length/1MB,2)}}, LastWriteTime | Format-List
} finally {
    Pop-Location
}
