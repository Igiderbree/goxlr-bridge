# Baut das Setup: Weboberfläche, Release-exe (eigener Zielordner, damit eine laufende Bridge nicht stört), dann Inno Setup.
# Aufruf aus dem Projektordner: powershell -File installer\build.ps1 [-SkipWeb]
param([switch]$SkipWeb)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
"Version $version"

if (-not $SkipWeb) {
  Push-Location web
  npm ci; if ($LASTEXITCODE) { throw 'npm ci (web) fehlgeschlagen' }
  npm run build; if ($LASTEXITCODE) { throw 'npm run build (web) fehlgeschlagen' }
  Pop-Location
}

$targetDir = Join-Path $root 'target\installer'
cargo build --release --locked --target-dir $targetDir
if ($LASTEXITCODE) { throw 'cargo build fehlgeschlagen' }
$exeDir = Join-Path $targetDir 'release'

$iscc = @(
  (Get-Command iscc.exe -ErrorAction SilentlyContinue).Source,
  "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
  "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
  "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 nicht gefunden (https://jrsoftware.org/isinfo.php)' }

& $iscc "/DAppVersion=$version" "/DRoot=$root" "/DExeDir=$exeDir" (Join-Path $PSScriptRoot 'goxlr-bridge.iss')
if ($LASTEXITCODE) { throw 'Inno Setup fehlgeschlagen' }
Get-Item (Join-Path $PSScriptRoot "Output\GoXLR-Bridge-Setup-$version.exe")
