<#
.SYNOPSIS
  Writes a JSON manifest (relative path, size, mtime UTC, SHA-256) of every file under -Path.
  For raw PS2 images (.ps2/.mcd) it also records a hash with bytes 0x210-0x217 zeroed (AP 2.3).
  Read-only on the scanned tree.
#>
# SPDX-License-Identifier: AGPL-3.0-or-later
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$Path,
    [Parameter(Mandatory)] [string]$OutFile,
    [string]$TestBase = 'C:\RGS-Test'
)
$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'Rgs.Phase0.psm1') -Force
Assert-RgsTestPath -Path $Path -TestBase $TestBase
Assert-RgsTestPath -Path $OutFile -TestBase $TestBase

$base = [IO.Path]::GetFullPath($Path).TrimEnd('\')
$outFull = [IO.Path]::GetFullPath($OutFile)
$entries = @()
Get-ChildItem -LiteralPath $base -Recurse -Force -File | Sort-Object FullName | ForEach-Object {
    if ($_.FullName -eq $outFull) { return }
    $rel = $_.FullName.Substring($base.Length + 1)
    $e = [ordered]@{
        path      = $rel
        size      = $_.Length
        mtime_utc = $_.LastWriteTimeUtc.ToString('o')
        sha256    = $null
        sha256_excl_0x210 = $null
        error     = $null
    }
    try {
        $e.sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash
        if ($_.Extension -in '.ps2', '.mcd', '.ps2x', '.binx', '.mc2x') {
            $e.sha256_excl_0x210 = Get-RgsFileHashExcluding -Path $_.FullName
        }
    } catch {
        # e.g. sharing violation while PCSX2 holds the file - recorded, not fatal
        $e.error = $_.Exception.Message
    }
    $entries += New-Object psobject -Property $e
}
$doc = [ordered]@{ root = $base; taken_utc = (Get-Date).ToUniversalTime().ToString('o'); files = $entries }
Write-RgsUtf8NoBom -Path $OutFile -Text ($doc | ConvertTo-Json -Depth 5)
Write-Output "$($entries.Count) files -> $OutFile"
