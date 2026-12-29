# Makes Setup (dist\FastRec-Setup-x64.exe) from the two programs in dist.
#   powershell -ExecutionPolicy Bypass -File tools/setup.ps1
# Needs Inno Setup 7, which tools/get-inno-setup.ps1 installs.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
$compiler = "$env:ProgramFiles\Inno Setup 7\ISCC.exe"
if (-not (Test-Path $compiler)) { $compiler = (Get-Command ISCC.exe).Source }
# The first package is one of those in crates.
$packages = (cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json).packages
$version = ($packages | Where-Object name -eq 'fastrec').version
& $compiler /Q "/DVersion=$version" installer\setup.iss
exit $LASTEXITCODE
