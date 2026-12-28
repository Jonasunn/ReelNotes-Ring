# Puts the built package where ReelNotes keeps its plugins (the same as "Install from file"),
# then opens ReelNotes. To replace an installed version, close ReelNotes first.
$ErrorActionPreference = 'Stop'
$package = Get-ChildItem "$PSScriptRoot\ring-*-windows.rnplugin" | Sort-Object LastWriteTime | Select-Object -Last 1
$plugins = Join-Path $env:APPDATA 'Rynir\plugins'
$dir = Join-Path $plugins 'ring'
$new = Join-Path $plugins '.ring-ny'
$open = [bool](Get-Process ReelNotes -ErrorAction SilentlyContinue)
if ($open -and (Test-Path $dir)) { throw 'Close ReelNotes first.' }
if (Test-Path $new) { Remove-Item -Recurse -Force $new }
New-Item -ItemType Directory -Force $new | Out-Null
& "$env:SystemRoot\System32\tar.exe" -xf $package.FullName -C $new
if ($LASTEXITCODE) { throw "tar $LASTEXITCODE" }
if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
Rename-Item $new 'ring'
"Installed: $dir"
if ($open) { 'Restart ReelNotes to see the Ring tab.' } else { Start-Process "$env:LOCALAPPDATA\Programs\ReelNotes\ReelNotes.exe" }
