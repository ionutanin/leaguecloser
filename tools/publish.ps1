# Signs a new version of League Closer, so that copies already out there accept it as an update.
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\publish.ps1 -NewKey            once, before the first build with updates
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\publish.ps1 -Backup D:\safe.key  copy of the private key, for another PC
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\publish.ps1 -Version 1.6.1     makes dist\latest.json
# The private key stays in the key store of this Windows user. Losing it means no copy out there can ever update again.
# Whoever has it can put any program on the PC of every user, so it never goes on the server or into Git.
param([string]$Version, [switch]$NewKey, [string]$Backup, [string]$KeyName = 'League Closer updates', [string]$Dist, [string]$PublicKey)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Core
$root = Split-Path $PSScriptRoot
if (-not $Dist) { $Dist = "$root\dist" }
if (-not $PublicKey) { $PublicKey = "$root\assets\update-key.txt" }
function Hex($b) { ([BitConverter]::ToString($b) -replace '-', '').ToLower() }
function Public($k) { Hex ($k.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)[8..71]) }
$there = [Security.Cryptography.CngKey]::Exists($KeyName)

if ($NewKey) {
    if ($there) { throw 'There is a key already. A new one would lock out every copy that knows the old one.' }
    $p = New-Object Security.Cryptography.CngKeyCreationParameters
    $p.ExportPolicy = 'AllowExport, AllowPlaintextExport' # for -Backup
    $key = [Security.Cryptography.CngKey]::Create([Security.Cryptography.CngAlgorithm]::ECDsaP256, $KeyName, $p)
    [IO.File]::WriteAllText($PublicKey, (Public $key))
    "Made a key. The public part is in $PublicKey. Now make a backup with -Backup, and build."
    return
}
if (-not $there) { throw 'No key yet. Run this with -NewKey first.' }
$key = [Security.Cryptography.CngKey]::Open($KeyName)
if ($Backup) {
    if (Test-Path -LiteralPath $Backup) { throw "$Backup exists already." }
    [IO.File]::WriteAllBytes($Backup, $key.Export([Security.Cryptography.CngKeyBlobFormat]::EccPrivateBlob))
    "Private key saved in $Backup. Keep it offline, for example on a USB stick in a drawer."
    return
}
if ($Version -notmatch '^\d{1,5}\.\d{1,5}\.\d{1,5}$') { throw 'Give the version, for example -Version 1.6.1' }
if ([IO.File]::ReadAllText($PublicKey).Trim() -ne (Public $key)) { throw "$PublicKey does not belong to the key on this PC, so no copy would accept the update." }
$exe = "$Dist\LeagueCloser-$Version.exe"
$is = (Get-Item -LiteralPath $exe).VersionInfo.FileVersion
if ($is -ne $Version) { throw "$exe says it is version $is." }
$bytes = [IO.File]::ReadAllBytes($exe)
$sha = Hex ([Security.Cryptography.SHA256]::Create().ComputeHash($bytes))
$text = [Text.Encoding]::UTF8.GetBytes("League Closer`n$Version`n$($bytes.Length)`n$sha")
$ec = New-Object Security.Cryptography.ECDsaCng $key
$ec.HashAlgorithm = [Security.Cryptography.CngAlgorithm]::Sha256
$sig = $ec.SignData($text)
if (-not $ec.VerifyData($text, $sig)) { throw 'The signature does not check out.' }
[IO.File]::WriteAllText("$Dist\latest.json", "{`"version`":`"$Version`",`"size`":$($bytes.Length),`"sha256`":`"$sha`",`"signature`":`"$(Hex $sig)`"}")
"Signed $Version. Upload LeagueCloser-$Version.exe first and latest.json after it, to the address in assets\update-address.txt."
