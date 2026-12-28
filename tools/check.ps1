# Everything that has to pass before a commit:
#   powershell -ExecutionPolicy Bypass -File tools/check.ps1
# Exits non-zero on the first failure.
# With -SkipDesktopTests leave the registry and desktop alone.
param([switch]$SkipDesktopTests)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)

function Invoke-Step($name, [scriptblock]$cmd) {
    Write-Host "==> $name" -ForegroundColor Cyan
    & $cmd
    if ($LASTEXITCODE -ne 0) { Write-Host "FAILED: $name" -ForegroundColor Red; exit $LASTEXITCODE }
}

$env:RUSTFLAGS = '-Dwarnings'
Invoke-Step 'cargo check (all targets, warnings as errors)' { cargo check --all-targets }
Invoke-Step 'cargo check (as it is released, without the test switches)' { cargo check --release --locked }
Remove-Item Env:RUSTFLAGS
Invoke-Step 'cargo clippy (likely bugs)' { cargo clippy --workspace --all-targets --features auto-clips --locked -- -A clippy::all -D clippy::correctness -D clippy::suspicious }
$filters = @()
if ($SkipDesktopTests) {
    $filters = @('--skip', 'values_come_back_and_can_be_removed',

                 '--skip', 'the_window_gives_what_was_marked',
                 '--skip', 'the_window_opens_and_can_be_closed')
}
Invoke-Step 'cargo test (including automatic clips)' { cargo test --workspace --features auto-clips --locked -- @filters }
Write-Host 'All checks passed.' -ForegroundColor Green
