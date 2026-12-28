<#
.SYNOPSIS
    Builds the Windows release binary and Inno Setup installer locally.
#>
param(
    [string]$Version = ""
)

$ErrorActionPreference = "Stop"
$RepoRoot = Resolve-Path "$PSScriptRoot\.."
Push-Location $RepoRoot

try {
    if (-not $Version) {
        $cargoToml = Get-Content "Cargo.toml" -Raw
        if ($cargoToml -match 'version\s*=\s*"([^"]+)"') {
            $Version = $Matches[1]
        } else {
            $Version = "0.1.0"
        }
    }

    Write-Host "Building Activity File Viewer v$Version (release)..." -ForegroundColor Cyan
    cargo build --release

    $iscc = Get-Command iscc -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source
    if (-not $iscc) {
        $candidates = @(
            "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
            "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
        )
        foreach ($c in $candidates) {
            if (Test-Path $c) { $iscc = $c; break }
        }
    }

    if (-not $iscc) {
        Write-Error "Inno Setup 6 (ISCC.exe) not found. Install it with: winget install JRSoftware.InnoSetup"
    }

    Write-Host "Packaging Windows installer with Inno Setup..." -ForegroundColor Cyan
    & $iscc "/DAppVersion=$Version" "packaging\windows\installer.iss"

    Write-Host "Done! Installer created in .\dist\" -ForegroundColor Green
}
finally {
    Pop-Location
}
