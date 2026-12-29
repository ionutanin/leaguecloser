# Builds the download page (web/, Astro) in WSL and puts it on the server. The version, size and checksum on it come from
# latest.json in the browser, so a release does not need this: only a change to the page itself does.
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\site.ps1
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\site.ps1 -NoDeploy   only builds web\dist
param([switch]$NoDeploy, [string]$Server, [string]$Folder = '/var/www/leaguecloser', [string]$Distro = 'Ubuntu')
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
if (-not $Server -and -not $NoDeploy) { $Server = [IO.File]::ReadAllText("$PSScriptRoot\server.txt").Trim() } # not in Git
function Step($what, [scriptblock]$do) { "== $what"; & $do; if ($LASTEXITCODE) { throw "Stopped: $what did not work." } }
Step 'Build' { wsl.exe -d $Distro --cd $root -- bash tools/site-build.sh }
$pages = @(Get-ChildItem "$root\web\dist\*.html")
# The server forbids inline code, so it would silently not run.
foreach ($p in $pages) { if ([IO.File]::ReadAllText($p.FullName) -match '<script(?![^>]*\ssrc=)|<style|\sstyle=|\son\w+=') { throw "Stopped: $($p.Name) has inline code or styles, which the server does not allow." } }
if ($NoDeploy) { return }
$ssh = @('-o', 'BatchMode=yes', '-o', 'ConnectTimeout=15')
Step 'Upload' { ssh @ssh $Server "set -e; test -d $Folder; rm -rf $Folder/.site.new; mkdir $Folder/.site.new"; if (-not $LASTEXITCODE) { scp -q -r @ssh $pages.FullName "$root\web\dist\favicon.ico" "$root\web\dist\_astro" "${Server}:$Folder/.site.new/" } }
# Files of the page before stay for a while, for whoever still has it open.
Step 'Put in place' { ssh @ssh $Server "set -e; cd $Folder; chmod -R u=rwX,go=rX .site.new; if [ -d site ]; then cp -rn site/_astro/. .site.new/_astro/; find .site.new/_astro -type f -mtime +60 -delete; rm -rf .site.old; mv site .site.old; fi; mv .site.new site; rm -rf .site.old; ls -l site" }
