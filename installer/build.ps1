# Builds the app and its installer into dist\. Needs NSIS 3; downloads nothing itself.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$makensis = (Get-Command makensis.exe -ErrorAction SilentlyContinue).Source
if (-not $makensis) {
    $makensis = @("$env:LOCALAPPDATA\tauri\NSIS-3.13\makensis.exe", "${env:ProgramFiles(x86)}\NSIS\makensis.exe", "$env:ProgramFiles\NSIS\makensis.exe") |
        Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $makensis) { throw 'makensis.exe was not found. Install NSIS 3 from https://nsis.sourceforge.io' }

# The driver installer goes in unmodified, and only this exact file.
$driver = "$root\driver\USBip-0.9.8.1-x64.exe"
$sum = '38CAD6D4432B52D5BB9409D9AD03B72FDFFC4ADA4CD3A48FBECA1A2752A8518A'
if ((Get-FileHash $driver -Algorithm SHA256).Hash -ne $sum) { throw "$driver is not the reviewed driver installer" }

$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
Push-Location $root
# Settings for quick test builds must not end up in the real one.
$kept = @{}
foreach ($n in 'CARGO_TARGET_DIR', 'CARGO_PROFILE_RELEASE_LTO') { $kept[$n] = [Environment]::GetEnvironmentVariable($n); [Environment]::SetEnvironmentVariable($n, $null) }
try { cargo build --release --bin sir-audio } finally {
    Pop-Location
    foreach ($n in $kept.Keys) { [Environment]::SetEnvironmentVariable($n, $kept[$n]) }
}
if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }

$built = (Get-Item "$root\target\release\sir-audio.exe").VersionInfo.ProductVersion
if ($built -notlike "$version*") { throw "The app that was built says it is $built, not $version" }

New-Item -ItemType Directory -Force "$root\dist" | Out-Null
$out = "$root\dist\SiR-Audio-Setup-$version.exe"
& $makensis /V2 /WX /INPUTCHARSET UTF8 "/DVERSION=$version" "/DSRCDIR=$root\target\release" "/DROOTDIR=$root" "/DDRIVER=$driver" "/DOUTFILE=$out" "$PSScriptRoot\sir-audio.nsi"
if ($LASTEXITCODE -ne 0) { throw "makensis failed ($LASTEXITCODE)" }
Get-Item $out | Select-Object FullName, Length
