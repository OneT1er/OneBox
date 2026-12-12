# Run from the checkout, e.g. ./scripts/rust.ps1 test --locked
# Use an installed toolchain, or the isolated OneBox developer toolchain.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$portable = Join-Path $env:USERPROFILE 'AppData\Local\OneBox-Dev\rust-1.100.1-gnu'
$old = @{}
foreach ($key in 'PATH','RUSTFLAGS','CARGO_HOME','CARGO_TARGET_DIR','CC','AR','CXX') {
    $old[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
}
Push-Location -LiteralPath (Join-Path $root 'rust')
try {
    if (Test-Path -LiteralPath "$portable\bin\cargo.exe") {
        $tools = "$portable\lib\rustlib\x86_64-pc-windows-gnu\bin"
        $env:PATH = "$portable\bin;$tools;$tools\self-contained;$env:PATH"
        $env:RUSTFLAGS = "-C dlltool=$tools\llvm-dlltool.exe -C linker=rust-lld.exe $env:RUSTFLAGS".Trim()
        $env:CARGO_HOME = Join-Path $root 'artifacts\cargo-home'
        $llvm = Join-Path $env:USERPROFILE 'AppData\Local\OneBox-Dev\llvm-mingw-20261202-msvcrt-x86_64\bin'
        if (Test-Path -LiteralPath "$llvm\clang.exe") {
            $env:PATH = "$env:PATH;$llvm"
            $env:CC = "$llvm\clang.exe"
            $env:CXX = "$llvm\clang++.exe"
            $env:AR = "$llvm\llvm-ar.exe"
        }
    }
    if (!$env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = Join-Path $root 'artifacts\rust-target' }
    & cargo @args
    $status = $LASTEXITCODE
}
finally {
    Pop-Location
    foreach ($key in $old.Keys) {
        [Environment]::SetEnvironmentVariable($key, $old[$key], 'Process')
    }
}
exit $status
