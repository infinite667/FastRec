# Installs Inno Setup, which makes our Setup. GitHub's PCs have an older one.
#   powershell -ExecutionPolicy Bypass -File tools/get-inno-setup.ps1
$ErrorActionPreference = 'Stop'
$version = '7.1.1'
# Of this very file. The next version has another one, shown on its GitHub page.
$sha256 = '8a5a6711c3766a6e5fb74f280ba0e3551e719ce94538d901fdbd1f8f9920b3f0'
$file = Join-Path $env:TEMP "innosetup-$version-x64.exe"
$page = "https://github.com/jrsoftware/issrc/releases/download/is-$($version.Replace('.', '_'))"
Invoke-WebRequest "$page/innosetup-$version-x64.exe" -OutFile $file -UseBasicParsing
if ((Get-FileHash $file).Hash -ne $sha256) { throw "This is not the Inno Setup $version it should be." }
$program = Start-Process $file '/ALLUSERS /VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -PassThru -Wait
exit $program.ExitCode
