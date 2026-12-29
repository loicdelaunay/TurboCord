# Makes the Windows downloads out of a built executable.
#
#   package.ps1 <turbocord.exe> <version> <output folder>
#
# Writes the .zip people download and the .tar.gz the app updates itself with.
param([string]$Binary, [string]$Version, [string]$Out)
$ErrorActionPreference = 'Stop'

# Not every computer has the runtime of Microsoft's compiler: see .cargo/config.toml.
$text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes((Resolve-Path $Binary)))
if ($text -match '(VCRUNTIME|MSVCP)\d+(_\d)?\.dll') { throw "the program would need $($Matches[0]) at start" }

New-Item -ItemType Directory -Force $Out | Out-Null
$work = New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid()))
try {
    Copy-Item $Binary (Join-Path $work 'turbocord.exe')
    Copy-Item (Join-Path $PSScriptRoot '../../LICENSE') (Join-Path $work 'LICENSE.txt')
    Copy-Item (Join-Path $PSScriptRoot '../THIRD-PARTY.txt') $work
    $files = Join-Path $work '*'
    Compress-Archive -Path $files -DestinationPath (Join-Path $Out "TurboCord-$Version-windows-x86_64.zip") -Force
    # Windows' own bsdtar: another tar in PATH may take `C:` for a host name.
    & "$env:SystemRoot\System32\tar.exe" -C $work -czf (Join-Path $Out "update-$Version-windows-x86_64.tar.gz") turbocord.exe
    if ($LASTEXITCODE -ne 0) { throw 'tar failed' }
} finally {
    Remove-Item -Recurse -Force $work
}
