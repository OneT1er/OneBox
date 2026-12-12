param([ValidateSet('debug','release')][string]$Configuration='release', [switch]$WithService)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'artifacts\rust-target' }
$exe = Join-Path $target "$Configuration\OneBox.exe"
$dir = Join-Path $root ('artifacts\rust-smoke\' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff'))
New-Item -ItemType Directory -Path $dir -Force | Out-Null
$start = [Diagnostics.ProcessStartInfo]::new($exe)
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$mode = if ($WithService) { '--smoke-service' } else { '--smoke' }
$start.Arguments = $mode + ' "' + $dir + '"'
$start.RedirectStandardError = $true
$p = [Diagnostics.Process]::Start($start)
try {
    $err = $p.StandardError.ReadToEndAsync()
    Start-Sleep -Milliseconds 4200
    if ($p.HasExited) { throw "Early exit $($p.ExitCode) $($err.Result)" }
    $p.Refresh()
    Write-Output ("Private MiB {0:n2}   Working set MiB {1:n2}" -f ($p.PrivateMemorySize64 / 1MB), ($p.WorkingSet64 / 1MB))
    if (!$p.WaitForExit(11000)) { throw 'Timed out' }
    if ($p.ExitCode) { throw "Exit $($p.ExitCode) $($err.Result)" }
}
finally {
    if (!$p.HasExited) { $p.Kill() }
    $p.Dispose()
}
Add-Type -AssemblyName System.Drawing
foreach ($name in 'expanded','collapsed','sections','chart','image-translation','toast','translation','clipboard') {
    $bitmap = [Drawing.Bitmap]::FromFile((Join-Path $dir "$name.bmp"))
    try {
        if ($bitmap.Width -lt 150 -or $bitmap.Height -lt 22) { throw 'Invalid dimensions' }
        if ($bitmap.GetPixel(0,0).ToArgb() -eq $bitmap.GetPixel(14,14).ToArgb()) { throw 'Empty or unrounded window' }
        $bitmap.Save((Join-Path $dir "$name.png"),[Drawing.Imaging.ImageFormat]::Png)
        Write-Output "$name $($bitmap.Width)x$($bitmap.Height)"
    }
    finally { $bitmap.Dispose() }
}
Write-Output $dir
