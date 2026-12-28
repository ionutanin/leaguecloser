# Asks VirusTotal what about 70 virus scanners say about a finished version, and writes exactly that into
# web\src\scan.json (for the download page) and README.md. Uploads the file if VirusTotal does not know it yet.
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\scan.ps1 -SetKey   once: asks for your API key
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\scan.ps1           the version in Cargo.toml
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\scan.ps1 -Again    lets them look at the same file once more
# Whatever is uploaded there can be seen by others, so only for versions that are public anyway.
# The free key allows 4 requests a minute and 500 a day, and is not for commercial use.
param([switch]$SetKey, [switch]$Again, [string]$Version, [string]$Api = 'https://www.virustotal.com/api/v3', [string]$Root, [string]$KeyFile, [int]$Pause = 20)
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path $PSScriptRoot }
# Encrypted by Windows for this user on this PC, and never in Git (*.key is ignored).
if (-not $KeyFile) { $KeyFile = "$PSScriptRoot\virustotal.key" }
if ($SetKey) {
    $k = Read-Host 'VirusTotal API key (it stays hidden)' -AsSecureString
    if ($k.Length -ne 64) { throw "An API key has 64 characters, this has $($k.Length). Nothing was saved." }
    ConvertFrom-SecureString $k | Set-Content $KeyFile -Encoding ascii
    "Saved for this Windows account only: $KeyFile"; return
}
if (-not (Test-Path $KeyFile)) { throw 'There is no API key yet. Run tools\scan.ps1 -SetKey once.' }
if (-not $Version) { $Version = [regex]::Match([IO.File]::ReadAllText("$Root\Cargo.toml"), '(?m)^version = "([\d.]+)"').Groups[1].Value }
$exe = "$Root\dist\LeagueCloser-$Version.exe"
if (-not (Test-Path $exe)) { throw "$exe is not there." }
if ((Get-Item $exe).Length -gt 32MB) { throw 'VirusTotal takes at most 32 MB this way.' }
$sha = (Get-FileHash $exe -Algorithm SHA256).Hash.ToLower()

Add-Type -AssemblyName System.Net.Http
[Net.ServicePointManager]::SecurityProtocol = 'Tls12'
$web = New-Object Net.Http.HttpClient
$web.Timeout = [TimeSpan]::FromMinutes(3)
$web.DefaultRequestHeaders.Add('x-apikey', (New-Object Net.NetworkCredential('', (ConvertTo-SecureString ([IO.File]::ReadAllText($KeyFile).Trim())))).Password)
# The answer, or nothing when VirusTotal does not know the file.
function Ask([string]$method, [string]$path, $body) {
    for ($try = 1; ; $try++) {
        $q = New-Object Net.Http.HttpRequestMessage (New-Object Net.Http.HttpMethod $method), "$Api/$path"
        if ($body) { $q.Content = & $body }
        $r = $web.SendAsync($q).GetAwaiter().GetResult()
        $text = $r.Content.ReadAsStringAsync().GetAwaiter().GetResult()
        $code = [int]$r.StatusCode
        if ($code -eq 200) { return $text | ConvertFrom-Json }
        if ($code -eq 404 -and $method -eq 'GET') { return }
        if ($code -eq 401) { throw 'VirusTotal does not accept the API key. Run tools\scan.ps1 -SetKey again.' }
        # Too many requests in this minute. If it goes on, the day is used up.
        if ($code -eq 429 -and $try -lt 5) { Start-Sleep $Pause; continue }
        throw "VirusTotal answered with error $code to $method $path."
    }
}
try {
    "League Closer $Version  $sha"
    $file = Ask GET "files/$sha"
    # Known, but the first look can still be going on.
    $ready = $file -and $file.data.attributes.last_analysis_date
    if ($Again -or -not $ready) {
        $job = if ($file) { 'Asking for another look'; Ask POST "files/$sha/analyse" } else {
            'Uploading'
            Ask POST 'files' { $f = New-Object Net.Http.MultipartFormDataContent; $f.Add((New-Object Net.Http.ByteArrayContent @(, [IO.File]::ReadAllBytes($exe))), 'file', "LeagueCloser-$Version.exe"); , $f }
        }
        $job[0]; $id = $job[-1].data.id
        if (-not $id) { throw 'VirusTotal did not say where the result will be.' }
        $end = (Get-Date).AddSeconds($Pause * 60)
        do {
            if ((Get-Date) -gt $end) { throw 'VirusTotal is still scanning. Run this again later: nothing was changed.' }
            Start-Sleep $Pause
            $state = (Ask GET "analyses/$id").data.attributes.status
            "  $state"
        } while ($state -ne 'completed')
        # The file itself can lag a moment behind.
        $started = (Ask GET "analyses/$id").data.attributes.date
        for ($n = 0; $n -lt 5; $n++) { $file = Ask GET "files/$sha"; if ($file -and $file.data.attributes.last_analysis_date -ge $started) { break }; Start-Sleep $Pause }
    }
} finally { $web.Dispose() }

$a = $file.data.attributes
if (-not $a -or $file.data.id -ne $sha) { throw 'This is not the result for our file. Nothing was changed.' }
$s = $a.last_analysis_stats
# Counted like the website does: only scanners that gave an answer.
$all = $s.malicious + $s.suspicious + $s.undetected + $s.harmless
if ($all -lt 30) { throw "Only $all scanners answered so far. Run this again later: nothing was changed." }
$bad = @($a.last_analysis_results.PSObject.Properties | ForEach-Object { $_.Value } | Where-Object { $_.category -in 'malicious', 'suspicious' } | Sort-Object engine_name)
if ($bad.Count -ne $s.malicious + $s.suspicious) { throw 'The numbers of VirusTotal do not fit together. Nothing was changed.' }
$en = [Globalization.CultureInfo]::InvariantCulture
# The day here, like the dates in CHANGELOG.md.
$date = [DateTimeOffset]::FromUnixTimeSeconds($a.last_analysis_date).LocalDateTime.ToString('d MMMM yyyy', $en)
# The API calls this one by its engine, the report people open by its maker.
$shown = @{ APEX = 'SecureAge' }
$names = @($bad | ForEach-Object { $e = [string]$_.engine_name; if ($shown[$e]) { $shown[$e] } else { $e } } | Sort-Object)
"$($bad.Count) of $all raise an alarm, on $date"
$bad | ForEach-Object { "  $($_.engine_name): $($_.result)" }

$utf8 = New-Object Text.UTF8Encoding $false
$json = "$Root\web\src\scan.json"
$old = [IO.File]::ReadAllText($json) | ConvertFrom-Json
$new = [ordered]@{ version = $Version; sha256 = $sha; date = $date; scanners = $all; alarms = $names; reported = [string]$old.reported }
[IO.File]::WriteAllText($json, ((ConvertTo-Json $new -Compress) + "`n"), $utf8)

$link = "https://www.virustotal.com/gui/file/$sha"
$list = if ($names.Count -gt 1) { ($names[0..($names.Count - 2)] -join ', ') + ' and ' + $names[-1] } else { $names -join '' }
$text = "[VirusTotal]($link) checks a file with many scanners at once. For version $Version, on $date, $($all - $names.Count) of $all found nothing."
if ($names) {
    $text += " $($names.Count) raised an alarm: $list.`n`nWe believe $(if ($names.Count -gt 1) { 'these alarms are' } else { 'this alarm is' }) wrong."
    if ($old.reported) { $text += " We reported $($old.reported)." }
}
$readme = "$Root\README.md"
$md = [IO.File]::ReadAllText($readme).Replace("`r`n", "`n")
$part = '(?s)(?<=<!-- scan: written by tools/scan\.ps1 -->\n).*?(?=\n<!-- /scan -->)'
if ([regex]::Matches($md, $part).Count -ne 1) { throw 'README.md has no place for the result. The page was updated, README.md was not.' }
$md = [regex]::Replace($md, $part, [Text.RegularExpressions.MatchEvaluator] { $text })
$md = [regex]::Replace($md, '(?<=\[VirusTotal report\]\()[^)]*', $link)
[IO.File]::WriteAllText($readme, $md, $utf8)
"Written to web\src\scan.json and README.md. tools\site.ps1 puts it on the page."
