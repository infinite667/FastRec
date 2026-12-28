# Builds with --features dev for scripted input. -ExePath must point to a dev build.
# Measures how much CPU and memory FastRec uses, without disturbing whoever is
# using the PC: the app opens off-screen and never takes focus (so it runs
# in its "in the background" mode), settles, is measured, then closes.
#
#   powershell -ExecutionPolicy Bypass -File tools/perf.ps1
#   powershell -ExecutionPolicy Bypass -File tools/perf.ps1 -Tab clips -Secs 30
#
# Prints CPU as a percentage of one core, working set and thread counts for
# the UI (fastrec.exe) and the recorder (fastrec-recorder.exe).
param(
    [string]$ExePath = "",
    [string]$Tab = "",
    [int]$Settle = 8,
    [int]$Secs = 20
)
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$exe = $ExePath
if (-not $exe) {
    $target = Join-Path $root "target\dev-tools"
    $build = @("build", "--locked", "--features", "dev", "--bin", "fastrec", "--bin", "fastrec-recorder",
               "--manifest-path", (Join-Path $root "Cargo.toml"), "--target-dir", $target)
    $build += "--release"
    cargo @build
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    $exe = Join-Path $target "release\fastrec.exe"
}

Get-Process fastrec -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force
Start-Sleep -Milliseconds 300
$env:FASTREC_DEV_POS = "-6000,40"
$env:FASTREC_DEV_TAB = $Tab
Start-Process $exe -WindowStyle Normal
Start-Sleep -Seconds $Settle

function Sample($name) {
    $p = Get-Process $name -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $p) { return $null }
    try { return @{ cpu = $p.TotalProcessorTime.TotalMilliseconds; ws = $p.WorkingSet64; th = $p.Threads.Count } } catch { return $null }
}
$names = "fastrec", "fastrec-recorder"
$before = @{}
foreach ($n in $names) { $before[$n] = Sample $n }
Start-Sleep -Seconds $Secs
foreach ($n in $names) {
    $a = $before[$n]; $b = Sample $n
    if ($a -and $b) {
        "{0,-14} {1,6:N2}% of one core   {2,6:N0} MB   {3} threads" -f $n, (($b.cpu - $a.cpu) / ($Secs * 10)), ($b.ws / 1MB), $b.th
    } else {
        "{0,-14} not readable (not running, or elevated)" -f $n
    }
}
Get-Process fastrec -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force
