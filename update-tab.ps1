# Replaces only the tab (ring_plugin.dll) of the installed plugin. For versions where app\ is
# unchanged: the recorder keeps running, and ReelNotes shows the new tab the next time it opens.
$ErrorActionPreference = 'Stop'
$package = Get-ChildItem "$PSScriptRoot\ring-*-windows.rnplugin" | Sort-Object LastWriteTime | Select-Object -Last 1
$dir = Join-Path $env:APPDATA 'Rynir\plugins\ring'
$new = Join-Path $env:TEMP "ring-tab-$PID"
New-Item -ItemType Directory $new | Out-Null
& "$env:SystemRoot\System32\tar.exe" -xf $package.FullName -C $new plugin.json ring_plugin.dll
if ($LASTEXITCODE) { throw "tar $LASTEXITCODE" }
# a library in use can be renamed but not overwritten
Get-ChildItem $dir -Filter 'ring_plugin.dll.old*' | Remove-Item -ErrorAction SilentlyContinue
Rename-Item "$dir\ring_plugin.dll" "ring_plugin.dll.old$PID"
Copy-Item "$new\ring_plugin.dll", "$new\plugin.json" $dir -Force
Remove-Item -Recurse $new
"Installed the tab from $($package.Name): " + (Get-FileHash "$dir\ring_plugin.dll").Hash.Substring(0, 12)
