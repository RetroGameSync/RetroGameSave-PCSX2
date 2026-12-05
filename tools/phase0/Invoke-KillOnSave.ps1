<#
.SYNOPSIS
  T5 helper: waits until the PCSX2 session log reports a memory card save, then force-kills
  PCSX2 after -DelayMs. Simulates a crash at a defined point. TEST PROFILES ONLY.

.DESCRIPTION
  Watches the newest sessions\*\pcsx2.log of -RunDir (the log is flushed per line,
  common/Console.cpp:334 [V]). On the first line matching -Pattern it waits -DelayMs and
  calls Stop-Process -Force on the PCSX2 process whose command line contains -RunDir.
  Never touches any other PCSX2 process.
#>
# SPDX-License-Identifier: AGPL-3.0-or-later
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$RunDir,
    [int]$DelayMs = 500,
    [string]$Pattern = 'MemoryCardSave',
    [int]$TimeoutSeconds = 1800,
    [string]$TestBase = 'C:\RGS-Test'
)
$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'Rgs.Phase0.psm1') -Force
Assert-RgsTestPath -Path $RunDir -TestBase $TestBase

$deadline = (Get-Date).AddSeconds($TimeoutSeconds)
$log = $null
while (-not $log -and (Get-Date) -lt $deadline) {
    $sess = Get-ChildItem -LiteralPath (Join-Path $RunDir 'sessions') -Directory -ErrorAction SilentlyContinue |
        Sort-Object Name | Select-Object -Last 1
    if ($sess) {
        $candidate = Join-Path $sess.FullName 'pcsx2.log'
        if ((Test-Path -LiteralPath $candidate) -and $sess.CreationTime -gt (Get-Date).AddMinutes(-5)) { $log = $candidate }
    }
    if (-not $log) { Start-Sleep -Milliseconds 200 }
}
if (-not $log) { throw 'No fresh session log found.' }
Write-Host "Watching $log"

$hit = $null
while (-not $hit -and (Get-Date) -lt $deadline) {
    $fs = [IO.File]::Open($log, 'Open', 'Read', 'ReadWrite, Delete')
    try { $text = (New-Object IO.StreamReader($fs)).ReadToEnd() } finally { $fs.Dispose() }
    $hit = ($text -split "`n") | Where-Object { $_ -match $Pattern } | Select-Object -First 1
    if (-not $hit) { Start-Sleep -Milliseconds 50 }
}
if (-not $hit) { throw 'Timeout: no save detected.' }
$seen = Get-Date
Write-Host "Save line seen at $($seen.ToString('HH:mm:ss.fff')): $hit"
Start-Sleep -Milliseconds $DelayMs

$target = Get-CimInstance Win32_Process -Filter "Name='pcsx2-qt.exe'" |
    Where-Object { $_.CommandLine -and $_.CommandLine.Contains($RunDir) }
if (-not $target) { throw 'Target PCSX2 process (with this RunDir) not found - nothing killed.' }
foreach ($t in $target) {
    Stop-Process -Id $t.ProcessId -Force
    Write-Host "Killed PID $($t.ProcessId) at $((Get-Date).ToString('HH:mm:ss.fff')) (delay $DelayMs ms after detection)"
}
