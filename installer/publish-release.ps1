param(
    [string]$Repository = 'KaMiKaZeE1221/SiR-Audio'
)

# Publishes the installer that build.ps1 made as a GitHub release, with the
# GitHub CLI (gh). The updater in the app reads latest.yml from the newest
# release, so every release needs both files. The tag must be pushed already.
# The notes are this version's section in CHANGELOG.md.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value

$id = [regex]::Match((Get-Content "$root\.cargo\config.toml" -Raw), '(?m)^SIR_AUDIO_USB_ID = "([^"]+)"').Groups[1].Value
if (-not $id) { throw 'SIR_AUDIO_USB_ID is not set in .cargo\config.toml' }
if ($id -match '^1209:00(0[1-9a-f]|10)$') { throw "$id is a USB id for private tests and must not be given to others. Set our own id in .cargo\config.toml and build again." }

$installer = "$root\dist\SiR-Audio-Setup-$version.exe"
$latest = "$root\dist\latest.yml"
$sum = (Get-FileHash -LiteralPath $installer -Algorithm SHA256).Hash.ToLower()
$yml = Get-Content $latest -Raw
if ($yml -notmatch "(?m)^version: $([regex]::Escape($version))\r?$" -or $yml -notmatch "sha256: $sum") { throw 'latest.yml does not belong to this installer' }
if ((Get-Item $installer).LastWriteTime -lt (Get-Item "$root\.cargo\config.toml").LastWriteTime) { throw 'The build settings changed after this installer was made. Build it again.' }

$changelog = [IO.File]::ReadAllText("$root\CHANGELOG.md", [Text.Encoding]::UTF8)
if ($changelog -notmatch "(?ms)^## \[$([regex]::Escape($version))\][^\n]*\n(.*?)(?=^## |\z)") { throw "CHANGELOG.md has nothing about $version" }
$notes = Join-Path ([IO.Path]::GetTempPath()) "sir-audio-notes-$version.md"
[IO.File]::WriteAllText($notes, $Matches[1].Trim(), (New-Object Text.UTF8Encoding $false))

$tag = "V${version}_Release"
& gh release create $tag $installer $latest --repo $Repository --title "SiR Audio $version" --notes-file $notes --verify-tag --latest
if ($LASTEXITCODE -ne 0) { throw "gh release create failed ($LASTEXITCODE)" }
Remove-Item -LiteralPath $notes
