<#
.SYNOPSIS
  Logs file-system events under -Path with millisecond UTC timestamps (for T3 flush latency).
  Read-only. Stops after -DurationSeconds or Ctrl+C. Output: one JSON object per line.
  Press Enter in the console to insert a manual marker (e.g. "saved", "paused").
#>
# SPDX-License-Identifier: AGPL-3.0-or-later
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$Path,
    [Parameter(Mandatory)] [string]$OutFile,
    [int]$DurationSeconds = 600,
    [string]$TestBase = 'C:\RGS-Test'
)
$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'Rgs.Phase0.psm1') -Force
Assert-RgsTestPath -Path $Path -TestBase $TestBase
Assert-RgsTestPath -Path $OutFile -TestBase $TestBase

$w = New-Object IO.FileSystemWatcher
$w.Path = $Path
$w.IncludeSubdirectories = $true
$w.InternalBufferSize = 65536
$w.NotifyFilter = [IO.NotifyFilters]'FileName, DirectoryName, LastWrite, Size, CreationTime'
$sw = New-Object IO.StreamWriter($OutFile, $true, (New-Object Text.UTF8Encoding($false)))
$sw.AutoFlush = $true
function Log($kind, $name, $old) {
    $o = [ordered]@{ t = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ss.fffZ'); kind = $kind; path = $name }
    if ($old) { $o.old = $old }
    $sw.WriteLine(($o | ConvertTo-Json -Compress))
    Write-Host "$($o.t) $kind $name"
}
Log 'start' $Path $null
$w.EnableRaisingEvents = $true
$deadline = (Get-Date).AddSeconds($DurationSeconds)
# Manual markers only work with an interactive console (not when run in the background).
$interactive = $true
try { [void][Console]::KeyAvailable } catch { $interactive = $false }
try {
    while ((Get-Date) -lt $deadline) {
        $r = $w.WaitForChanged([IO.WatcherChangeTypes]::All, 200)
        if (-not $r.TimedOut) { Log $r.ChangeType $r.Name $r.OldName }
        if ($interactive -and [Console]::KeyAvailable) {
            [void][Console]::ReadKey($true)
            $label = Read-Host 'marker'
            Log 'marker' $label $null
        }
    }
} finally {
    Log 'stop' $Path $null
    $w.Dispose(); $sw.Dispose()
}
