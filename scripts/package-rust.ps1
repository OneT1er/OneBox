[CmdletBinding()]
param([switch]$Offline, [switch]$SkipBuild, [string]$OutputDirectory)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'artifacts\rust-target' }
$build = Join-Path $target 'release'
$version = ([xml](Get-Content -Raw -LiteralPath "$root\Directory.Build.props")).Project.PropertyGroup.Version
if (![regex]::IsMatch((Get-Content -Raw -LiteralPath "$root\rust\Cargo.toml"), ('(?m)^version = "' + [regex]::Escape($version) + '"'))) {
    throw "Version mismatch with Directory.Build.props"
}
if (!$SkipBuild) { & "$PSScriptRoot\build-rust.ps1" -Offline:$Offline }
$package = Join-Path $root ('artifacts\rust-packages\' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff'))
$stage = Join-Path $package 'stage'
$dist = if ($OutputDirectory) { [IO.Path]::GetFullPath($OutputDirectory) } else { Join-Path $package 'output' }
if (Test-Path -LiteralPath $dist) { throw "Use a fresh package directory: $dist" }
$ico = Get-ChildItem -LiteralPath "$build\build" -Recurse -Filter 'OneBox.ico' -File |
    Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1
if (!$ico) { throw 'Missing application icon' }
$executables = @('OneBox.exe','OneBox.Hardware.exe','OneBox.Service.exe')
foreach ($exe in $executables) {
    $metadata = (Get-Item -LiteralPath "$build\$exe").VersionInfo
    if ($metadata.ProductVersion -cne $version -or $metadata.OriginalFilename -cne $exe) {
        throw "Unexpected $exe metadata. Rebuild Rust for $version before packaging."
    }
}
$required = $executables + @(
    'AudioStudio/Native/deep_filter_ladspa.dll', 'AudioStudio/Native/onnxruntime.dll',
    'AudioStudio/Native/rnnoise.dll', 'AudioStudio/Models/gtcrn_simple.onnx',
    'AudioStudio/Native/RNNoise.LICENSE.txt','AudioStudio/Native/RNNoise.NET.LICENSE.txt',
    'AudioStudio/Native/DeepFilterNet.LICENSE.txt','AudioStudio/Native/OnnxRuntime.LICENSE.txt',
    'provider/OneBox.Lhm.dll','provider/OneBox.Lhm.deps.json','provider/OneBox.Lhm.runtimeconfig.json',
    'provider/nethost.dll','provider/LibreHardwareMonitorLib.dll',
    'provider/BlackSharp.Core.dll','provider/DiskInfoToolkit.dll','provider/HidSharp.dll',
    'provider/libMonoPosixHelper.dll','provider/Mono.Posix.NETStandard.dll','provider/MonoPosixHelper.dll',
    'provider/RAMSPDToolkit-NDD.dll','provider/System.CodeDom.dll','provider/System.IO.Ports.dll','provider/System.Management.dll',
    'AudioStudio/Models/GTCRN-ONNX-Sample.LICENSE.txt','AudioStudio/Models/GTCRN.LICENSE.txt',
    'AudioStudio/Models/NOTICE.md','AudioStudio/Native/NOTICE.md','AudioStudio/Native/OnnxRuntime.ThirdPartyNotices.txt'
)
New-Item -ItemType Directory -Path $stage,$dist | Out-Null
foreach ($file in $required) {
    $dest = Join-Path $stage $file
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dest) | Out-Null
    Copy-Item -LiteralPath "$build\$file" -Destination $dest
}
Copy-Item -LiteralPath $ico.FullName -Destination "$package\OneBox.ico"
foreach ($item in $required) {
    if (!(Test-Path -LiteralPath "$stage\$item" -PathType Leaf)) { throw "Package missing $item" }
}
foreach ($exe in 'OneBox.Hardware.exe','OneBox.Service.exe') {
    & "$stage\$exe" --startup-probe
    if ($LASTEXITCODE) { throw "Startup failure in $exe" }
}
$dotnet = if ($env:DOTNET_ROOT) { Join-Path $env:DOTNET_ROOT 'dotnet.exe' } else { Join-Path $env:ProgramFiles 'dotnet\dotnet.exe' }
Push-Location -LiteralPath $root
try {
    # Preserve the existing OneBox installation and Velopack update channel.
    & $dotnet tool run vpk -- pack --packId OneBox --packVersion $version --packDir $stage --mainExe OneBox.exe --runtime win-x64 --framework net10-x64-desktop --packAuthors OneT1er --packTitle OneBox --icon "$package\OneBox.ico" --channel win --outputDir $dist --yes
    if ($LASTEXITCODE) { throw 'Velopack packaging failed' }
} finally { Pop-Location }
Add-Type -AssemblyName System.IO.Compression.FileSystem
foreach ($pattern in '*-full.nupkg','*-Portable.zip') {
    $paths = @(Get-ChildItem -LiteralPath $dist -File -Filter $pattern)
    if ($paths.Count -ne 1) { throw "Expected one $pattern" }
    $zip = [IO.Compression.ZipFile]::OpenRead($paths[0].FullName)
    try {
        $entries = @($zip.Entries | ForEach-Object { $_.FullName.Replace('\','/') })
        $main = @($entries | Where-Object { $_ -match '(^|/)OneBox\.exe$' } | Sort-Object Length -Descending)[0]
        if (!$main) { throw 'Packaged executable missing' }
        $prefix = $main.Substring(0,$main.Length - 'OneBox.exe'.Length)
        foreach ($name in $required) {
            if ($entries -notcontains ($prefix + $name)) { throw "$pattern missing $name" }
        }
        if ($entries -match '\.(log|pdb)$|(^|/)(obj|target|artifacts)/') { throw "Unexpected build artifacts in $pattern" }
    } finally { $zip.Dispose() }
}
$feed = Get-Content -LiteralPath "$dist\releases.win.json" -Raw | ConvertFrom-Json
$full = @($feed.Assets | Where-Object Type -eq 'Full')
if ($full.Count -ne 1 -or $full[0].PackageId -cne 'OneBox' -or $full[0].Version -cne $version -or
    $full[0].FileName -cne "OneBox-$version-full.nupkg" -or
    $full[0].SHA256 -ne (Get-FileHash -LiteralPath "$dist\OneBox-$version-full.nupkg").Hash) {
    throw "Invalid Velopack update feed for OneBox $version"
}
$assets = @(Get-ChildItem -LiteralPath $dist -File | Where-Object { $_.Extension -in '.zip','.exe','.nupkg' })
if ($assets.Count -ne 3 -or !($assets.Name -like '*-Setup.exe')) { throw 'Expected the installer, portable archive and full package' }
$assets | Sort-Object Name | ForEach-Object {
    '{0}  {1}' -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant(),$_.Name
} | Set-Content -LiteralPath "$dist\SHA256SUMS.txt" -Encoding ascii
Get-ChildItem -LiteralPath $dist -File | Select-Object Name,Length
Write-Output $dist
