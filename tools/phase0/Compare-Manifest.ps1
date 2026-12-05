<#
.SYNOPSIS
  Diffs two manifests from Get-TreeManifest.ps1.
  Categories: Added, Removed, ContentChanged, ChecksumOnly (raw image differs only in 0x210-0x217),
  MtimeOnly (same hash, different mtime), Unchanged (omitted unless -IncludeUnchanged).
#>
# SPDX-License-Identifier: AGPL-3.0-or-later
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$Before,
    [Parameter(Mandatory)] [string]$After,
    [switch]$IncludeUnchanged
)
$ErrorActionPreference = 'Stop'
$b = Get-Content -LiteralPath $Before -Raw | ConvertFrom-Json
$a = Get-Content -LiteralPath $After -Raw | ConvertFrom-Json
$bm = @{}; foreach ($f in $b.files) { $bm[$f.path] = $f }
$am = @{}; foreach ($f in $a.files) { $am[$f.path] = $f }

$paths = @($bm.Keys) + @($am.Keys) | Sort-Object -Unique
foreach ($p in $paths) {
    $x = $bm[$p]; $y = $am[$p]
    $kind =
        if (-not $x) { 'Added' }
        elseif (-not $y) { 'Removed' }
        elseif ($x.error -or $y.error) { 'Unreadable' }
        elseif ($x.sha256 -ne $y.sha256) {
            if ($x.sha256_excl_0x210 -and $x.sha256_excl_0x210 -eq $y.sha256_excl_0x210) { 'ChecksumOnly' } else { 'ContentChanged' }
        }
        elseif ($x.mtime_utc -ne $y.mtime_utc) { 'MtimeOnly' }
        else { 'Unchanged' }
    if ($kind -eq 'Unchanged' -and -not $IncludeUnchanged) { continue }
    [pscustomobject]@{
        Change      = $kind
        Path        = $p
        SizeBefore  = if ($x) { $x.size } else { $null }
        SizeAfter   = if ($y) { $y.size } else { $null }
        MtimeBefore = if ($x) { $x.mtime_utc } else { $null }
        MtimeAfter  = if ($y) { $y.mtime_utc } else { $null }
    }
}
