param([switch]$Debug, [switch]$Offline)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'artifacts\rust-target' }
$profile = if ($Debug) { 'debug' } else { 'release' }
$options = @('build','--locked')
if (!$Debug) { $options += '--release' }
if ($Offline) { $options += '--offline' }
& "$PSScriptRoot\rust.ps1" @options
if ($LASTEXITCODE) { throw "Rust build failed with status $LASTEXITCODE" }
$out = Join-Path $target $profile
$native = Join-Path $root 'src\AudioStudio\Native'
if ((Get-FileHash -LiteralPath "$native\deep_filter_ladspa.dll").Hash -ne 'F97E34275EB884B6076A96D261683D2A43C6B2D97DDF9E346BC06F7C8057EB04') {
    throw 'Unexpected DeepFilterNet3 DLL. Check src/AudioStudio/Native/NOTICE.md'
}
$dest = Join-Path $out 'AudioStudio\Native'
New-Item -ItemType Directory -Force -Path $dest | Out-Null
foreach ($file in 'deep_filter_ladspa.dll','DeepFilterNet.LICENSE.txt','NOTICE.md') {
    Copy-Item -LiteralPath "$native\$file" -Destination $dest -Force
}
Get-Item -LiteralPath "$out\OneBox.exe" | Select-Object FullName,Length
