# Render only sample data through the Windows UI in the Rust test binary.
param([switch]$Offline)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$options = @('test', '--locked', '--bin', 'OneBox')
if ($Offline) { $options += '--offline' }
& "$PSScriptRoot\rust.ps1" @options render_readme '--' --ignored
if ($LASTEXITCODE) { throw 'Could not render documentation screenshots' }
Add-Type -AssemblyName System.Drawing
$dest = Join-Path $root 'assets\screenshots'
New-Item -ItemType Directory -Force -Path $dest | Out-Null
foreach ($name in 'panel','performance','chart','onemic','equalizer','tray-menu') {
    $bitmap = [Drawing.Bitmap]::FromFile("$root\artifacts\readme\$name.bmp")
    try {
        $bitmap.Save("$dest\$name.png", [Drawing.Imaging.ImageFormat]::Png)
    } finally { $bitmap.Dispose() }
}
