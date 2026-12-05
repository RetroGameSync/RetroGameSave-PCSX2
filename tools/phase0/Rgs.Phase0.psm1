# RetroGameSync - Phase 0 harness shared helpers (Windows PowerShell 5.1)
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Safety: every helper that writes or launches must call Assert-RgsTestPath first.
# The user's real PCSX2 data root is never touched by this harness.

Set-StrictMode -Version 2.0

$script:DefaultTestBase = 'C:\RGS-Test'

function Get-RgsUserDataRoots {
    # Known locations of *real* PCSX2 data. Anything inside these is off limits.
    $roots = @()
    $docs = [Environment]::GetFolderPath('MyDocuments')
    if ($docs) { $roots += (Join-Path $docs 'PCSX2') }
    if ($env:APPDATA) { $roots += (Join-Path $env:APPDATA 'PCSX2') }
    if ($env:LOCALAPPDATA) { $roots += (Join-Path $env:LOCALAPPDATA 'PCSX2') }
    $roots += 'C:\Program Files\PCSX2'   # portable.ini next to an installed exe would make this a data root
    return $roots | ForEach-Object { [IO.Path]::GetFullPath($_).TrimEnd('\') }
}

function Test-RgsPathUnder([string]$Path, [string]$Root) {
    $p = [IO.Path]::GetFullPath($Path).TrimEnd('\') + '\'
    $r = [IO.Path]::GetFullPath($Root).TrimEnd('\') + '\'
    return $p.StartsWith($r, [StringComparison]::OrdinalIgnoreCase)
}

function Assert-RgsTestPath {
    <# Throws unless $Path is inside the test base and outside every real PCSX2 data root. #>
    param(
        [Parameter(Mandatory)] [string]$Path,
        [string]$TestBase = $script:DefaultTestBase
    )
    foreach ($root in Get-RgsUserDataRoots) {
        if (Test-RgsPathUnder $Path $root) {
            throw "SAFETY ABORT: '$Path' is inside a real PCSX2 data root ('$root'). Phase 0 never touches user data."
        }
    }
    if (-not (Test-RgsPathUnder $Path $TestBase)) {
        throw "SAFETY ABORT: '$Path' is not inside the test base '$TestBase'."
    }
}

function Write-RgsUtf8NoBom([string]$Path, [string]$Text) {
    $enc = New-Object System.Text.UTF8Encoding($false)
    [IO.File]::WriteAllText($Path, $Text, $enc)
}

function Get-RgsTimestamp { (Get-Date).ToUniversalTime().ToString('yyyyMMdd-HHmmss') }

function Get-RgsFileHashExcluding {
    <# SHA-256 of a file with the byte range [Offset, Offset+Length) treated as zero.
       Used to compare raw .ps2 images while ignoring PCSX2's checksum at 0x210 (AP 2.3). #>
    param([string]$Path, [long]$Offset = 0x210, [int]$Length = 8)
    $bytes = [IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt ($Offset + $Length)) { return $null }
    for ($i = 0; $i -lt $Length; $i++) { $bytes[$Offset + $i] = 0 }
    $sha = [Security.Cryptography.SHA256]::Create()
    try { return ([BitConverter]::ToString($sha.ComputeHash($bytes))).Replace('-', '') }
    finally { $sha.Dispose() }
}

Export-ModuleMember -Function Get-RgsUserDataRoots, Test-RgsPathUnder, Assert-RgsTestPath, `
    Write-RgsUtf8NoBom, Get-RgsTimestamp, Get-RgsFileHashExcluding -Variable DefaultTestBase
