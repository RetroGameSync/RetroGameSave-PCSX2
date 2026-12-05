<#
.SYNOPSIS
  Runs one PCSX2 session against a test profile (Mode A primitive, AP 6.4) and records evidence.

.DESCRIPTION
  1. Manifest of <run>\PCSX2 before launch.
  2. Starts pcsx2-qt -batch -datapath <run> -logfile <run>\logs\session-<ts>.log <extra> [-- target].
  3. Waits for the process to exit (no kill, no timeout-kill: a blocking dialog is reported, not killed).
  4. Manifest after exit, diff, and session.json (pid, times, exit code).

.EXAMPLE
  .\Invoke-Pcsx2Session.ps1 -RunDir C:\RGS-Test\run-20261205-120000 -Bios
  .\Invoke-Pcsx2Session.ps1 -RunDir C:\RGS-Test\run-... -Target D:\Games\mygame.iso
#>
# SPDX-License-Identifier: AGPL-3.0-or-later
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$RunDir,
    [string]$Target,
    [switch]$Bios,
    [string[]]$ExtraArgs = @(),
    [string]$Pcsx2Exe = 'C:\Program Files\PCSX2\pcsx2-qt.exe',
    [int]$WarnAfterMinutes = 30,
    [string]$TestBase = 'C:\RGS-Test'
)
$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'Rgs.Phase0.psm1') -Force
Assert-RgsTestPath -Path $RunDir -TestBase $TestBase
if (-not $Target -and -not $Bios) { throw 'Specify -Target <file> or -Bios.' }
if (-not (Test-Path -LiteralPath (Join-Path $RunDir 'PCSX2\inis\PCSX2.ini'))) { throw 'Not a test profile (missing PCSX2\inis\PCSX2.ini). Use New-TestProfile.ps1.' }

$running = Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -like 'pcsx2*' }
if ($running) { throw "A PCSX2 process is already running (PID $($running.Id -join ', ')). Close it first." }

$ts = Get-RgsTimestamp
$sessDir = Join-Path $RunDir "sessions\$ts"
New-Item -ItemType Directory -Force -Path $sessDir | Out-Null
$dataRoot = Join-Path $RunDir 'PCSX2'
$logFile = Join-Path $sessDir 'pcsx2.log'

& (Join-Path $PSScriptRoot 'Get-TreeManifest.ps1') -Path $dataRoot -OutFile (Join-Path $sessDir 'before.json') -TestBase $TestBase | Out-Null
# Byte-level evidence: keep a copy of all cards as they were before the session (test data only).
Copy-Item -LiteralPath (Join-Path $dataRoot 'memcards') -Destination (Join-Path $sessDir 'memcards-before') -Recurse

# Quote each argument for CreateProcess.
function Quote([string]$s) { if ($s -match '[\s"]') { '"' + ($s -replace '"', '\"') + '"' } else { $s } }
$argList = @('-batch', '-datapath', $RunDir, '-logfile', $logFile) + $ExtraArgs
if ($Bios) { $argList += '-bios' } else { $argList += @('--', $Target) }
$argLine = ($argList | ForEach-Object { Quote $_ }) -join ' '

$start = Get-Date
Write-Host "Starting: `"$Pcsx2Exe`" $argLine"
$proc = Start-Process -FilePath $Pcsx2Exe -ArgumentList $argLine -PassThru
$warned = $false
while (-not $proc.HasExited) {
    Start-Sleep -Milliseconds 250
    if (-not $warned -and ((Get-Date) - $start).TotalMinutes -ge $WarnAfterMinutes) {
        Write-Warning "PCSX2 still running after $WarnAfterMinutes min. If a dialog is blocking, close it manually. The harness does not kill PCSX2."
        $warned = $true
    }
}
$end = Get-Date
$proc.Refresh()

& (Join-Path $PSScriptRoot 'Get-TreeManifest.ps1') -Path $dataRoot -OutFile (Join-Path $sessDir 'after.json') -TestBase $TestBase | Out-Null
$diff = & (Join-Path $PSScriptRoot 'Compare-Manifest.ps1') -Before (Join-Path $sessDir 'before.json') -After (Join-Path $sessDir 'after.json')
Write-RgsUtf8NoBom -Path (Join-Path $sessDir 'diff.json') -Text (ConvertTo-Json @($diff) -Depth 4)

$orphans = Get-ChildItem -LiteralPath (Join-Path $dataRoot 'memcards') -Force -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -match '\.(binx|mc2x)$' } | Select-Object -ExpandProperty Name
$logHits = @()
if (Test-Path -LiteralPath $logFile) {
    $logHits = Select-String -LiteralPath $logFile -Pattern 'FolderMcd:|McdSlot|ReportErrorAsync|Aborting flush|Serial:|CRC:|saved to storage' |
        ForEach-Object { $_.Line }
}

$session = [ordered]@{
    started_local = $start.ToString('o')
    exited_local  = $end.ToString('o')
    duration_s    = [math]::Round(($end - $start).TotalSeconds, 2)
    pid           = $proc.Id
    exit_code     = $proc.ExitCode
    args          = $argLine
    orphans       = @($orphans)
    log_hits      = @($logHits)
}
Write-RgsUtf8NoBom -Path (Join-Path $sessDir 'session.json') -Text ($session | ConvertTo-Json -Depth 4)

Write-Host "Exit code: $($proc.ExitCode)   duration: $($session.duration_s) s"
if ($orphans) { Write-Warning "Orphan temp cards present: $($orphans -join ', ')" }
$diff | Format-Table -AutoSize | Out-String | Write-Host
Write-Output $sessDir
