# Makes the package for the Microsoft Store from the version in Cargo.toml: dist\LeagueCloser-<version>.msix.
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\store.ps1
# The Store signs it after its check, so it needs no certificate, and nothing here uploads it: that is done by hand in
# Partner Center. store\identity.json holds what Partner Center shows under "Product identity". Without that file the
# package is only good for a test on this PC. Needs the Windows SDK for makeappx and makepri.
param([string]$Dist)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Set-Location $root
if (-not $Dist) { $Dist = "$root\dist" }
if (-not (Get-Command cargo -EA SilentlyContinue)) { $env:Path += ";$env:USERPROFILE\.cargo\bin" }
# Not to be felt in a game.
[Diagnostics.Process]::GetCurrentProcess().PriorityClass = 'Idle'
function Step($what, [scriptblock]$do) { "== $what"; & $do; if ($LASTEXITCODE) { throw "Stopped: $what did not work." } }
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" -EA SilentlyContinue | Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1 -ExpandProperty DirectoryName
if (-not $sdk) { throw 'makeappx.exe is missing. Install the Windows SDK.' }

$version = [regex]::Match([IO.File]::ReadAllText("$root\Cargo.toml"), '(?m)^version = "([\d.]+)"').Groups[1].Value
if ($version -notmatch '^\d{1,5}\.\d{1,5}\.\d{1,5}$') { throw 'No version in Cargo.toml.' }
$id = [pscustomobject]@{ name = 'LeagueCloser.Test'; publisher = 'CN=LeagueCloserTest'; publisherName = 'Test'; title = 'League Closer (test)' }
$real = Test-Path "$root\store\identity.json"
if ($real) { $id = [IO.File]::ReadAllText("$root\store\identity.json") | ConvertFrom-Json }
foreach ($k in 'name', 'publisher', 'publisherName', 'title') { if (-not $id.$k) { throw "store\identity.json has no $k." } }

$out = "$root\target\store"
Step 'Tests' { cargo test --offline --quiet --features store --target-dir $out }
$cut = "target.x86_64-pc-windows-msvc.rustflags=['--remap-path-prefix=$env:USERPROFILE=~','--remap-path-prefix=$root=.','-Clink-arg=/PDBALTPATH:%_PDB%']"
Step 'Build' { cargo build --offline --release --quiet --features store --target-dir $out --config $cut }
Step 'Windows 10 check' { powershell -NoProfile -ExecutionPolicy Bypass -File tools\check-exe.ps1 "$out\release\LeagueCloser.exe" }

"== Package"
$pack = "$out\package"
if (Test-Path $pack) { Remove-Item $pack -Recurse -Force }
New-Item -ItemType Directory "$pack\images", $Dist -Force | Out-Null
Copy-Item "$out\release\LeagueCloser.exe" $pack
$xml = [IO.File]::ReadAllText("$root\store\AppxManifest.xml")
$fill = @{ NAME = $id.name; PUBLISHER = $id.publisher; PUBLISHER_NAME = $id.publisherName; TITLE = $id.title; VERSION = $version }
foreach ($k in $fill.Keys) { $xml = $xml.Replace("@$k@", [Security.SecurityElement]::Escape($fill[$k])) }
if ($xml -match '@[A-Z_]+@') { throw "Nothing fills in $($Matches[0])." }
[IO.File]::WriteAllText("$pack\AppxManifest.xml", $xml, (New-Object Text.UTF8Encoding $false))
# "unplated" is the icon as it is, on the taskbar and in the Start menu, without a square of color behind it.
Add-Type -AssemblyName System.Drawing
$icon = [Drawing.Image]::FromFile("$root\assets\icon.png")
$sizes = @{ 'StoreLogo.scale-100' = 50; 'StoreLogo.scale-200' = 100; 'Square150x150Logo.scale-100' = 150; 'Square150x150Logo.scale-200' = 300; 'Square44x44Logo.scale-100' = 44; 'Square44x44Logo.scale-200' = 88 }
foreach ($n in 16, 24, 32, 48, 256) { $sizes["Square44x44Logo.targetsize-$n"] = $n; $sizes["Square44x44Logo.targetsize-${n}_altform-unplated"] = $n }
foreach ($name in $sizes.Keys) {
    $n = $sizes[$name]
    $bmp = New-Object Drawing.Bitmap $n, $n
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = 'HighQualityBicubic'; $g.PixelOffsetMode = 'HighQuality'
    # A tile keeps some room around the picture.
    $edge = if ($name -like 'Square150*') { [int]($n / 6) } else { 0 }
    $g.DrawImage($icon, $edge, $edge, $n - 2 * $edge, $n - 2 * $edge)
    $bmp.Save("$pack\images\$name.png", [Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
}
$icon.Dispose()
# One list: by default the sharper images go into a list of their own, which only a bundle of packages would use.
Step 'List of images' { & "$sdk\makepri.exe" createconfig /cf "$out\priconfig.xml" /dq en-us /o | Out-Null; if (-not $LASTEXITCODE) { [IO.File]::WriteAllText("$out\priconfig.xml", ([IO.File]::ReadAllText("$out\priconfig.xml") -replace '(?s)<packaging>.*?</packaging>', '')); & "$sdk\makepri.exe" new /pr $pack /cf "$out\priconfig.xml" /of "$pack\resources.pri" /mn "$pack\AppxManifest.xml" /o | Out-Null } }
$msix = "$Dist\LeagueCloser-$version.msix"
if (-not $real) { $msix = "$out\LeagueCloser-$version-test.msix" }
Step 'Pack' { & "$sdk\makeappx.exe" pack /o /h SHA256 /d $pack /p $msix | Select-String 'rror|succeeded' }
$msix
if (-not $real) { 'Only a test package: store\identity.json is missing.' }
