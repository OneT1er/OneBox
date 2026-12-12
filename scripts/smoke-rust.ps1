param([ValidateSet('debug','release')][string]$Configuration='release', [switch]$WithService, [switch]$Measure, [string]$Executable)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'artifacts\rust-target' }
$exe = if ($Executable) { (Get-Item -LiteralPath $Executable).FullName } else { Join-Path $target "$Configuration\OneBox.exe" }
$dir = Join-Path $root ('artifacts\rust-smoke\' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff'))
New-Item -ItemType Directory -Path $dir -Force | Out-Null
$start = [Diagnostics.ProcessStartInfo]::new($exe)
$start.WorkingDirectory = Split-Path -Parent $exe
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$mode = if ($WithService) { '--smoke-service' } else { '--smoke' }
$start.Arguments = $mode + ' "' + $dir + '"'
$start.RedirectStandardError = $true
$p = [Diagnostics.Process]::Start($start)
try {
    $err = $p.StandardError.ReadToEndAsync()
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $delay = if ($Measure) { 500 } else { 4200 }
    do {
        if ($p.WaitForExit($delay)) {
            if ($timer.ElapsedMilliseconds -lt 4200) { throw "Early exit $($p.ExitCode) $($err.Result)" }
            break
        }
        $p.Refresh()
        Write-Output ("{0,5:n1}s   Private MiB {1:n2}   Working set MiB {2:n2}  Threads {3}" -f $timer.Elapsed.TotalSeconds, ($p.PrivateMemorySize64 / 1MB), ($p.WorkingSet64 / 1MB), $p.Threads.Count)
    } while ($Measure -and $timer.ElapsedMilliseconds -lt 11000)
    if (!$p.WaitForExit(11000)) { throw 'Timed out' }
    if ($p.ExitCode) { throw "Exit $($p.ExitCode) $($err.Result)" }
}
finally {
    if (!$p.HasExited) { $p.Kill() }
    $p.Dispose()
}
Add-Type -AssemblyName System.Drawing
foreach ($name in 'expanded','collapsed','sections','metrics','chart','image-translation','toast','translation','clipboard','settings','settings-modules','settings-memory','settings-translate','settings-screenshot','settings-clipboard','settings-performance','settings-studio','settings-about','settings-memory-areas','settings-game','settings-fans','settings-picker','settings-metric','settings-shortcut','onemic','equalizer','with-onemic','menu','tray-menu','tray-devices') {
    $bitmap = [Drawing.Bitmap]::FromFile((Join-Path $dir "$name.bmp"))
    try {
        if ($bitmap.Width -lt 150 -or $bitmap.Height -lt 22) { throw 'Invalid dimensions' }
        $sampleX = if ($name -eq 'tray-devices') { $bitmap.Width - 24 } else { 14 }
        if ($name -ne 'menu' -and $bitmap.GetPixel(0,0).ToArgb() -eq $bitmap.GetPixel($sampleX,14).ToArgb()) { throw 'Empty or unrounded window' }
        $bitmap.Save((Join-Path $dir "$name.png"),[Drawing.Imaging.ImageFormat]::Png)
        Write-Output "$name $($bitmap.Width)x$($bitmap.Height)"
    }
    finally { $bitmap.Dispose() }
}
Write-Output $dir
