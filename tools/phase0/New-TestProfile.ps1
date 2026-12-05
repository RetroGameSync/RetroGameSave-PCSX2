<#
.SYNOPSIS
  Creates an isolated PCSX2 test profile for Phase 0 (plan section 3.1).

.DESCRIPTION
  Layout: <TestBase>\run-<utc-ts>\PCSX2\{inis,memcards,logs,...}
  PCSX2 is later started with -datapath <TestBase>\run-<ts>, which makes
  <run>\PCSX2 the data root (pcsx2/Pcsx2Config.cpp:2272) [V].

  The BIOS is NOT copied: [Folders] Bios points to the folder you supply.

.EXAMPLE
  .\New-TestProfile.ps1 -BiosDir C:\RGS-Test\bios -BiosFile scph39001.bin -Slot1 Raw -Slot2 Folder
#>
# SPDX-License-Identifier: AGPL-3.0-or-later
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$BiosDir,
    [Parameter(Mandatory)] [string]$BiosFile,
    [ValidateSet('Raw', 'Folder', 'Bin', 'None')] [string]$Slot1 = 'Raw',
    [ValidateSet('Raw', 'Folder', 'Bin', 'None')] [string]$Slot2 = 'Folder',
    [switch]$EnablePine,
    [string]$TestBase = 'C:\RGS-Test'
)
$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'Rgs.Phase0.psm1') -Force

$runDir = Join-Path $TestBase ("run-" + (Get-RgsTimestamp))
Assert-RgsTestPath -Path $runDir -TestBase $TestBase
foreach ($root in Get-RgsUserDataRoots) {
    if (Test-RgsPathUnder $BiosDir $root) { throw "SAFETY ABORT: BIOS dir must not be inside a real PCSX2 data root." }
}
if (-not (Test-Path -LiteralPath (Join-Path $BiosDir $BiosFile))) { throw "BIOS file not found: $BiosDir\$BiosFile" }

$dataRoot = Join-Path $runDir 'PCSX2'
$memcards = Join-Path $dataRoot 'memcards'
New-Item -ItemType Directory -Force -Path (Join-Path $dataRoot 'inis'), $memcards, (Join-Path $dataRoot 'logs') | Out-Null

function New-Card([int]$slot, [string]$type) {
    switch ($type) {
        'None'   { return @{ Enable = 'false'; Name = '' } }
        'Raw'    {
            # Let PCSX2 create it: FileMemoryCard::Open auto-creates a missing file as 8 MB (MemoryCardFile.cpp:288-296) [V].
            # The BIOS browser then formats it.
            return @{ Enable = 'true'; Name = "RgsSlot$slot.ps2" }
        }
        'Folder' {
            # Same as FileMcd_CreateNewCard: directory + empty _pcsx2_superblock (MemoryCardFile.cpp:1036) [V].
            $dir = Join-Path $memcards "RgsSlot$slot-Folder.ps2"
            New-Item -ItemType Directory -Force -Path $dir | Out-Null
            [IO.File]::WriteAllBytes((Join-Path $dir '_pcsx2_superblock'), [byte[]]@())
            return @{ Enable = 'true'; Name = "RgsSlot$slot-Folder.ps2" }
        }
        'Bin'    {
            # 8 MB no-ECC image filled with 0xFF (erased flash). Unformatted; BIOS formats it. [I] verify in T1.
            $path = Join-Path $memcards "RgsSlot$slot.bin"
            $buf = New-Object byte[] (8 * 1024 * 1024)
            for ($i = 0; $i -lt $buf.Length; $i++) { $buf[$i] = 0xFF }
            [IO.File]::WriteAllBytes($path, $buf)
            return @{ Enable = 'true'; Name = "RgsSlot$slot.bin" }
        }
    }
}

$c1 = New-Card 1 $Slot1
$c2 = New-Card 2 $Slot2

$ini = @"
[UI]
SettingsVersion = 1
SetupWizardIncomplete = false

[Folders]
Bios = $BiosDir

[Filenames]
BIOS = $BiosFile

[EmuCore]
EnablePINE = $(if ($EnablePine) { 'true' } else { 'false' })

[MemoryCards]
Slot1_Enable = $($c1.Enable)
Slot1_Filename = $($c1.Name)
Slot2_Enable = $($c2.Enable)
Slot2_Filename = $($c2.Name)
"@
# SettingsVersion must equal SETTINGS_VERSION (=1, VMManager.cpp:153/552) or PCSX2 shows a modal
# "reset all settings?" dialog at startup (QtHost.cpp:1374-1382) [V], [R] in T0 attempt 1.
# Keys: QtHost.cpp:1388/1432, Pcsx2Config.cpp:1724, 2006, 2077-2097, 2305/2331 [V].
Write-RgsUtf8NoBom -Path (Join-Path $dataRoot 'inis\PCSX2.ini') -Text $ini

$meta = [ordered]@{
    created_utc = (Get-Date).ToUniversalTime().ToString('o')
    run_dir     = $runDir
    data_root   = $dataRoot
    slot1       = $Slot1
    slot2       = $Slot2
    pine        = [bool]$EnablePine
}
Write-RgsUtf8NoBom -Path (Join-Path $runDir 'profile.json') -Text ($meta | ConvertTo-Json)
Write-Output $runDir
