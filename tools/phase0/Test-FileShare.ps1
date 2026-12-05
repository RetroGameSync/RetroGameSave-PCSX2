<#
.SYNOPSIS
  Probes which operations another process may perform on a file while PCSX2 holds it (T4).
  Tests: open for read, open for write (no data written), rename-and-rename-back.
  The rename probe changes the name for a moment, so it only runs with -IncludeRename,
  and only inside the test base.
#>
# SPDX-License-Identifier: AGPL-3.0-or-later
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string[]]$Path,
    [switch]$IncludeRename,
    [string]$TestBase = 'C:\RGS-Test'
)
$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'Rgs.Phase0.psm1') -Force

function Probe([scriptblock]$op) {
    try { & $op; return 'allowed' }
    catch {
        $ex = $_.Exception
        while ($ex.InnerException) { $ex = $ex.InnerException }
        $code = if ($ex.HResult) { '0x{0:X8}' -f $ex.HResult } else { '' }
        return "denied $code $($ex.GetType().Name)"
    }
}

foreach ($p in $Path) {
    Assert-RgsTestPath -Path $p -TestBase $TestBase
    $full = [IO.Path]::GetFullPath($p)
    $read = Probe { $s = [IO.File]::Open($full, 'Open', 'Read', 'ReadWrite, Delete'); $s.Dispose() }
    $write = Probe { $s = [IO.File]::Open($full, 'Open', 'Write', 'ReadWrite, Delete'); $s.Dispose() }
    $rename = 'skipped'
    if ($IncludeRename) {
        $tmp = "$full.rgsprobe"
        $rename = Probe {
            [IO.File]::Move($full, $tmp)
            [IO.File]::Move($tmp, $full)
        }
        if (Test-Path -LiteralPath $tmp) { Write-Warning "Probe left '$tmp' behind; rename it back to '$full' manually." }
    }
    [pscustomobject]@{ Path = $full; Read = $read; Write = $write; Rename = $rename; At = (Get-Date).ToString('o') }
}
