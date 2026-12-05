<#
.SYNOPSIS
  Byte-level diff of two raw PS2 card images (.ps2, 528-byte pages incl. 16 ECC bytes).
  Reports changed pages and whether the PCSX2 checksum area 0x210-0x217 changed (T2).
#>
# SPDX-License-Identifier: AGPL-3.0-or-later
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$Before,
    [Parameter(Mandatory)] [string]$After,
    [int]$PageSize = 528
)
$ErrorActionPreference = 'Stop'
$a = [IO.File]::ReadAllBytes($Before)
$b = [IO.File]::ReadAllBytes($After)
if ($a.Length -ne $b.Length) { Write-Warning "Size differs: $($a.Length) vs $($b.Length)" }
$n = [Math]::Min($a.Length, $b.Length)
$pages = New-Object 'System.Collections.Generic.SortedDictionary[int,int]'
$total = 0; $chk = 0
for ($i = 0; $i -lt $n; $i++) {
    if ($a[$i] -ne $b[$i]) {
        $total++
        if ($i -ge 0x210 -and $i -lt 0x218) { $chk++ }
        $p = [int][Math]::Floor($i / $PageSize)
        if ($pages.ContainsKey($p)) { $pages[$p]++ } else { $pages[$p] = 1 }
    }
}
[pscustomobject]@{
    ChangedBytes          = $total
    ChangedBytesIn0x210   = $chk
    ChangedBytesOutside   = $total - $chk
    ChangedPages          = $pages.Count
    FirstPages            = (@($pages.Keys) | Select-Object -First 20) -join ','
}
