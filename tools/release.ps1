# Makes the version in Cargo.toml ready and puts it on the server. Stops at the first thing that is not right,
# so nothing untested or unsigned is ever uploaded.
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\release.ps1            test, build, sign, upload
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\release.ps1 -NoDeploy  only test and build into dist
# It runs on this PC and not on the server or GitHub, because the signing key must never leave it. See publish.ps1.
param([switch]$NoDeploy, [string]$Server, [string]$Folder = '/var/www/leaguecloser', [string]$KeyName, [string]$PublicKey, [string]$Dist, [switch]$NoCheckOnline)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Set-Location $root
if (-not $Dist) { $Dist = "$root\dist" }
# The name of the server in the SSH settings of this PC. Not in Git.
if (-not $Server -and -not $NoDeploy) { $Server = [IO.File]::ReadAllText("$PSScriptRoot\server.txt").Trim() }
if (-not (Get-Command cargo -EA SilentlyContinue)) { $env:Path += ";$env:USERPROFILE\.cargo\bin" }
# Not to be felt in a game.
[Diagnostics.Process]::GetCurrentProcess().PriorityClass = 'Idle'
function Step($what, [scriptblock]$do) { "== $what"; & $do; if ($LASTEXITCODE) { throw "Stopped: $what did not work. Nothing was uploaded after this point." } }

$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "([\d.]+)"').Groups[1].Value
if ($version -notmatch '^\d{1,5}\.\d{1,5}\.\d{1,5}$') { throw 'No version in Cargo.toml.' }
$public = if ($PublicKey) { $PublicKey } else { "$root\assets\update-key.txt" }
if (-not $NoDeploy -and [IO.File]::ReadAllText($public) -notmatch '^\s*[0-9a-f]{128}\s*$') { throw 'There is no signing key yet. Run tools\publish.ps1 -NewKey once.' }
"League Closer $version"
Step 'Tests' { cargo test --offline --quiet }
Step 'Lint' { cargo clippy --offline --all-targets --quiet --target-dir target\lint }
# Without the folders of this PC in the .exe. Added to the flags in .cargo\config.toml, not in place of them.
$cut = "target.x86_64-pc-windows-msvc.rustflags=['--remap-path-prefix=$env:USERPROFILE=~','--remap-path-prefix=$root=.','-Clink-arg=/PDBALTPATH:%_PDB%']"
Step 'Build' { cargo build --offline --release --quiet --config $cut }
Step 'Windows 10 check' { powershell -NoProfile -ExecutionPolicy Bypass -File tools\check-exe.ps1 target\release\LeagueCloser.exe }
$name = "LeagueCloser-$version.exe"
New-Item -ItemType Directory -Force $Dist | Out-Null
Copy-Item target\release\LeagueCloser.exe "$Dist\$name" -Force
$sha = (Get-FileHash "$Dist\$name" -Algorithm SHA256).Hash.ToLower()
"$Dist\$name  $sha"
# Stops when Defender finds something.
$defender = "$env:ProgramFiles\Windows Defender\MpCmdRun.exe"
Step 'Virus scan' { & $defender -Scan -ScanType 3 -File "$Dist\$name" -DisableRemediation }
if ($NoDeploy) { return }

$sign = @{ Version = $version; Dist = $Dist }
if ($KeyName) { $sign.KeyName = $KeyName }
if ($PublicKey) { $sign.PublicKey = $PublicKey }
"== Sign"; & "$PSScriptRoot\publish.ps1" @sign
$ssh = @('-o', 'BatchMode=yes', '-o', 'ConnectTimeout=15')
# A published version never changes: people may have it already. Raise the number instead.
$there = ssh @ssh $Server "test -d $Folder || exit 9; sha256sum $Folder/$name 2>/dev/null | cut -c1-64"
if ($LASTEXITCODE) { throw "Stopped: $Folder on $Server could not be reached." }
if ($there -and $there -ne $sha) { throw "Stopped: version $version is on the server already with other contents. Raise the version in Cargo.toml." }
Step 'Upload' { scp -q @ssh "$Dist\$name" "${Server}:$Folder/.new.exe"; if (-not $LASTEXITCODE) { scp -q @ssh "$Dist\latest.json" "${Server}:$Folder/.new.json" } }
# Everything is checked on the server first. Renaming is one step, so nobody ever downloads half a file, and
# latest.json goes last, so no copy hears about a version that is not there yet.
Step 'Put in place' { ssh @ssh $Server "set -e; cd $Folder; echo '$sha  .new.exe' | sha256sum -c --quiet; chmod 644 .new.exe .new.json; mv .new.exe $name; ln -sfn $name .link; mv -T .link LeagueCloser.exe; mv .new.json latest.json; ls -l" }
if ($NoCheckOnline) { return }
"== Check online"
$at = [IO.File]::ReadAllText("$root\assets\update-address.txt").Trim()
[Net.ServicePointManager]::SecurityProtocol = 'Tls12'
$tmp = [IO.Path]::GetTempFileName()
try {
    foreach ($f in $name, 'LeagueCloser.exe') { Invoke-WebRequest "$at$f" -OutFile $tmp -UseBasicParsing; if ((Get-FileHash $tmp).Hash -ne $sha) { throw "$at$f is not the file that was uploaded." } }
    Invoke-WebRequest "${at}latest.json" -OutFile $tmp -UseBasicParsing; if ((Get-FileHash $tmp).Hash -ne (Get-FileHash "$Dist\latest.json").Hash) { throw "${at}latest.json is not the file that was uploaded." }
} finally { Remove-Item $tmp }
"Version $version is online: $at"
# The file is public now, so virus scanners may have it too. What they say never holds up a release.
if (Test-Path "$PSScriptRoot\virustotal.key") {
    "== VirusTotal"
    try { & "$PSScriptRoot\scan.ps1" -Version $version } catch { "No scan result: $_" }
}
