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
Copy-Item -LiteralPath "$out\OneBoxHardware.exe" -Destination "$out\OneBox.Hardware.exe" -Force
Copy-Item -LiteralPath "$out\OneBoxService.exe" -Destination "$out\OneBox.Service.exe" -Force
$dotnet = if ($env:DOTNET_ROOT) { $env:DOTNET_ROOT } else { Join-Path $env:ProgramFiles 'dotnet' }
$sdk = Join-Path $dotnet 'dotnet.exe'
$provider = Join-Path $out 'provider'
$publish = @('publish', "$root\rust\provider\OneBox.Lhm.csproj", '-c', 'Release', '-r', 'win-x64', '--self-contained', 'false', '-o', $provider, '--nologo')
if ($Offline) { $publish += @('-p:NuGetAudit=false', "-p:RestoreSources=$root\rust\provider") }
& $sdk @publish
if ($LASTEXITCODE) { throw 'Could not build LibreHardwareMonitor bindings' }
$hostPack = Get-ChildItem -Directory -Path "$dotnet\packs\Microsoft.NETCore.App.Host.win-x64\10.*" |
    Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
if (!$hostPack) { throw "Missing .NET 10 Windows x64 host pack under $dotnet" }
Copy-Item -LiteralPath "$($hostPack.FullName)\runtimes\win-x64\native\nethost.dll" -Destination $provider -Force
& "$out\OneBox.Hardware.exe" --startup-probe
if ($LASTEXITCODE) { throw 'Could not load LibreHardwareMonitor bindings' }
& "$out\OneBox.Service.exe" --startup-probe
if ($LASTEXITCODE) { throw 'Service IPC probe failed' }
$native = Join-Path $root 'src\AudioStudio\Native'
if ((Get-FileHash -LiteralPath "$native\deep_filter_ladspa.dll").Hash -ne 'F97E34275EB884B6076A96D261683D2A43C6B2D97DDF9E346BC06F7C8057EB04') {
    throw 'Unexpected DeepFilterNet3 DLL. Check src/AudioStudio/Native/NOTICE.md'
}
$dest = Join-Path $out 'AudioStudio\Native'
New-Item -ItemType Directory -Force -Path $dest | Out-Null
foreach ($file in 'deep_filter_ladspa.dll','DeepFilterNet.LICENSE.txt','RNNoise.LICENSE.txt','RNNoise.NET.LICENSE.txt','NOTICE.md') {
    Copy-Item -LiteralPath "$native\$file" -Destination $dest -Force
}
$packages = if ($env:NUGET_PACKAGES) { $env:NUGET_PACKAGES } else { Join-Path $env:USERPROFILE '.nuget\packages' }
$ort = Join-Path $packages 'microsoft.ml.onnxruntime\1.23.2'
$rn = Join-Path $packages 'yellowdogman.rrnoise.net\0.1.9'
$models = Join-Path $root 'src\AudioStudio\Models'
$files = @{
    "$ort\runtimes\win-x64\native\onnxruntime.dll"='DEC964AB1EE36CC9B0AE247D13B376627992FC57DEC0454354017AB8FD84F1EA'
    "$rn\runtimes\win-x64\native\rnnoise.dll"='12E19BF7A18D13E092A5FBE5A7C5B2081F5E7B56F6D77AEAB5837335F44CEEDF'
    "$models\gtcrn_simple.onnx"='B4718DF6228E7BDF1A8A435CF98F838636EB2FD331ACABF86BA87C5192EBCB87'
}
foreach ($file in $files.Keys) {
    if (!(Test-Path -LiteralPath $file)) { throw "Missing $file. Restore OneBox audio packages before building." }
    if ((Get-FileHash -LiteralPath $file).Hash -ne $files[$file]) { throw "Unexpected audio asset hash for $file" }
    if ($file.EndsWith('.dll')) { Copy-Item -LiteralPath $file -Destination $dest -Force }
}
Copy-Item -LiteralPath "$ort\LICENSE" -Destination "$dest\OnnxRuntime.LICENSE.txt" -Force
Copy-Item -LiteralPath "$ort\ThirdPartyNotices.txt" -Destination "$dest\OnnxRuntime.ThirdPartyNotices.txt" -Force
$modelDest = Join-Path $out 'AudioStudio\Models'
New-Item -ItemType Directory -Force -Path $modelDest | Out-Null
Get-ChildItem -LiteralPath $models -File | Copy-Item -Destination $modelDest -Force
Get-Item -LiteralPath "$out\OneBox.exe" | Select-Object FullName,Length
