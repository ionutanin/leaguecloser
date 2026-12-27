# Lists what an .exe needs from Windows, without running it.
# Exit code 0: fine. 1: it may not start on a clean Windows 10. 2: the file could not be read.
param([Parameter(Mandatory)][string]$Exe, [switch]$List)
$ErrorActionPreference = 'Stop'
if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) { Write-Output "Not found: $Exe"; exit 2 }
$b = [IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $Exe).ProviderPath)
function U16($o) { [BitConverter]::ToUInt16($b, $o) }
function U32($o) { [BitConverter]::ToUInt32($b, $o) }
function Text($o) { $e = [Array]::IndexOf($b, [byte]0, [int]$o); [Text.Encoding]::ASCII.GetString($b, $o, $e - $o) }

$pe = U32 0x3c
if ((U32 $pe) -ne 0x4550 -or (U16 ($pe + 4)) -ne 0x8664 -or (U16 ($pe + 24)) -ne 0x20b) { Write-Output 'Not a 64-bit Windows .exe'; exit 2 }
$count = U16 ($pe + 6); $opt = $pe + 24; $sections = $opt + (U16 ($pe + 20))
function Offset($rva) {
    for ($i = 0; $i -lt $count; $i++) {
        $s = $sections + 40 * $i; $va = U32 ($s + 12)
        if ($rva -ge $va -and $rva -lt $va + [Math]::Max((U32 ($s + 8)), (U32 ($s + 16)))) { return $rva - $va + (U32 ($s + 20)) }
    }
    throw "Damaged file: address $rva is outside every section"
}

$imports = New-Object 'Collections.Generic.SortedSet[string]'
$dlls = New-Object 'Collections.Generic.SortedSet[string]'
$d = Offset (U32 ($opt + 120))
while ((U32 ($d + 12)) -ne 0) {
    $dll = (Text (Offset (U32 ($d + 12)))).ToLower(); [void]$dlls.Add($dll)
    $names = U32 $d; if ($names -eq 0) { $names = U32 ($d + 16) }
    $t = Offset $names
    while (($v = [BitConverter]::ToUInt64($b, $t)) -ne 0) {
        # The top bit means "by number" instead of by name.
        if ($b[$t + 7] -band 0x80) { [void]$imports.Add("$dll!#$(U16 $t)") } else { [void]$imports.Add("$dll!$(Text ((Offset (U32 $t)) + 2))") }
        $t += 8
    }
    $d += 20
}
if ($List) { $imports; exit 0 }

$bad = @($dlls | Where-Object { $_ -match '^(vcruntime|msvcp|concrt|libgcc|libstdc|libwinpthread|ucrtbased)' })
$known = @(Get-Content (Join-Path $PSScriptRoot 'known-imports.txt'))
# The C runtime differs between compilers and is part of Windows 10, so it is not worth comparing.
$new = @($imports | Where-Object { $known -notcontains $_ -and $_ -notmatch '^(msvcrt\.dll|api-ms-win-crt-)' })

"$($imports.Count) functions from $($dlls.Count) DLLs"
foreach ($x in $bad) { "FAIL  needs $x, which a clean Windows 10 may not have" }
foreach ($x in $new) { "NEW   $x" }
if ($bad.Count) { exit 1 }
if (-not $new.Count) { 'OK    nothing beyond what earlier versions use' }
exit 0
