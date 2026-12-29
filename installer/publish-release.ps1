param(
    [string]$Repository = 'KaMiKaZeE1221/SiR-Audio'
)

# Publishes the installer that build.ps1 made as a GitHub release, with the
# GitHub CLI (gh). The updater in the app reads latest.yml from the newest
# release, so every release needs both files. The tag must be pushed already.
# release-text.mjs makes the notes from this version's part of CHANGELOG.md.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$root = Split-Path -Parent $PSScriptRoot
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value

$id = [regex]::Match((Get-Content "$root\.cargo\config.toml" -Raw), '(?m)^SIR_AUDIO_USB_ID = "([^"]+)"').Groups[1].Value
if (-not $id) { throw 'SIR_AUDIO_USB_ID is not set in .cargo\config.toml' }
$owner = [regex]::Match((Get-Content "$root\.cargo\config.toml" -Raw), '(?m)^SIR_AUDIO_USB_OWNER = "([^"]+)"').Groups[1].Value
# Only what was agreed on may be given to others: the shared id for audio
# devices, with serial numbers that start with the owner's domain.
if ($id -cne '16C0:27E0' -or $owner -cne 'thesaltygamers.net:') { throw "The sound devices use the USB id $id with serial numbers from '$owner'. Only 16C0:27E0 with thesaltygamers.net: may be released." }
$program = "$root\target\release\sir-audio.exe"
$text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($program))
if (-not $text.Contains($owner)) { throw 'The program that was built has other serial numbers. Build it again.' }

$installer = "$root\dist\SiR-Audio-Setup-$version.exe"
$latest = "$root\dist\latest.yml"
$sum = (Get-FileHash -LiteralPath $installer -Algorithm SHA256).Hash.ToLower()
$yml = Get-Content $latest -Raw
if ($yml -notmatch "(?m)^version: $([regex]::Escape($version))\r?$" -or $yml -notmatch "sha256: $sum") { throw 'latest.yml does not belong to this installer' }
if ((Get-Item $installer).LastWriteTime -lt (Get-Item "$root\.cargo\config.toml").LastWriteTime) { throw 'The build settings changed after this installer was made. Build it again.' }

$text = & node "$PSScriptRoot\release-text.mjs" $version $sum
if ($LASTEXITCODE -ne 0) { throw 'The text of the release could not be made' }
$notes = Join-Path ([IO.Path]::GetTempPath()) "sir-audio-notes-$version.md"
[IO.File]::WriteAllText($notes, ($text -join "`n") + "`n", (New-Object Text.UTF8Encoding $false))

$tag = "V${version}_Release"
& gh release create $tag $installer $latest --repo $Repository --title "SiR Audio $version" --notes-file $notes --verify-tag --latest
if ($LASTEXITCODE -ne 0) { throw "gh release create failed ($LASTEXITCODE)" }
Remove-Item -LiteralPath $notes
