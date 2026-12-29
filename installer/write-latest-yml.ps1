param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Version
)

# Writes latest.yml next to the installer, in the format of the other SiR apps
# plus sha256, which this app's updater checks the installer against.
$ErrorActionPreference = 'Stop'
$file = Get-Item -LiteralPath $Installer
$sha512 = [Security.Cryptography.SHA512]::Create()
$stream = [IO.File]::OpenRead($file.FullName)
try { $sum = [Convert]::ToBase64String($sha512.ComputeHash($stream)) } finally { $stream.Dispose(); $sha512.Dispose() }
$sha256 = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLower()
$date = (Get-Date).ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss.fff'Z'")
$yml = @"
version: $Version
files:
  - url: $($file.Name)
    sha512: $sum
    sha256: $sha256
    size: $($file.Length)
path: $($file.Name)
sha512: $sum
releaseDate: '$date'
"@
[IO.File]::WriteAllText((Join-Path $file.DirectoryName 'latest.yml'), $yml.Replace("`r`n", "`n") + "`n", (New-Object Text.UTF8Encoding $false))
