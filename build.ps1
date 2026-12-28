# Builds ring-<version>-windows.rnplugin. See README.md.
#   -Work:      a SHORT folder (Windows' path limit) where app\node_modules has ring-client-api
#               and ffmpeg installed:  npm install ring-client-api@15.0.1
#   -ReelNotes: the source of the ReelNotes version the plugin is for
#   -Part:      app (the recorder's files), tab (the Rust library), all, or package (all + zip)
param([Parameter(Mandatory)][string]$Work, [string]$ReelNotes, [ValidateSet('app', 'tab', 'all', 'package')][string]$Part = 'package')
$ErrorActionPreference = 'Stop'
$src = $PSScriptRoot
$stage = Join-Path $Work 'stage'

if ($Part -ne 'tab') {
  if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
  New-Item -ItemType Directory -Force "$stage\node", "$stage\app" | Out-Null
  Copy-Item "$src\plugin.json" $stage
  Copy-Item "$src\app\*" "$stage\app" -Recurse
  Copy-Item 'C:\Program Files\nodejs\node.exe' "$stage\node\node.exe"
  # Not needed when running: ffmpeg's download cache, tar (only unpacks ffmpeg on Mac/Linux), types, maps
  $modules = Join-Path $Work 'app\node_modules'
  robocopy $modules "$stage\app\node_modules" /E /XD .build "$modules\tar" /XF *.d.ts *.d.mts *.d.cts *.map /NFL /NDL /NJH /NJS /NP | Out-Null
  if ($LASTEXITCODE -ge 8) { throw "robocopy $LASTEXITCODE" }
  if (-not (Test-Path "$stage\app\node_modules\ffmpeg-for-homebridge\ffmpeg.exe")) { throw 'ffmpeg.exe is missing' }
}
if ($Part -ne 'app') {
  if (-not $ReelNotes) { throw '-ReelNotes is needed to build the tab' }
  robocopy "$src\tab" "$Work\tab" /MIR /XD target /NFL /NDL /NJH /NJS /NP | Out-Null
  robocopy "$ReelNotes\plugin-api" "$Work\reelnotes\plugin-api" /MIR /XD target /NFL /NDL /NJH /NJS /NP | Out-Null
  $env:CARGO_TARGET_DIR = Join-Path $Work 'target-tab'
  $cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
  Push-Location "$Work\tab"
  $ErrorActionPreference = 'Continue' # cargo reports progress on stderr
  & $cargo build --release
  $code = $LASTEXITCODE
  $ErrorActionPreference = 'Stop'
  Pop-Location
  if ($code) { throw "cargo $code" }
  Copy-Item "$Work\tab\Cargo.lock" "$src\tab\Cargo.lock"
  if (Test-Path $stage) { Copy-Item "$env:CARGO_TARGET_DIR\release\ring_plugin.dll" $stage }
}
if ($Part -ne 'package') { "done: $Part"; exit 0 }

$version = (Get-Content "$src\plugin.json" -Raw -Encoding UTF8 | ConvertFrom-Json).version
$zip = Join-Path $Work 'ring.zip'
if (Test-Path $zip) { Remove-Item $zip }
Push-Location $stage
try { & "$env:SystemRoot\System32\tar.exe" -a -c -f $zip plugin.json ring_plugin.dll node app; if ($LASTEXITCODE) { throw "tar $LASTEXITCODE" } } finally { Pop-Location }
$out = Join-Path $src "ring-$version-windows.rnplugin"
Move-Item -Force $zip $out
"$out  $([math]::Round((Get-Item $out).Length / 1MB)) MB"
exit 0
