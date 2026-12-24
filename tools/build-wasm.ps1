# Builds the WebAssembly engine into wasm\dist.
#
#   .\tools\build-wasm.ps1
#
# Needs Visual Studio with "C++ Clang tools for Windows", and the libc++ headers of Emscripten:
# from the .NET workload `wasm-tools`, or any copy named in WASM_CXX_SHIM_LIBCXX_HEADERS.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
. "$PSScriptRoot\env.ps1"

if (-not $env:WASM_CXX_SHIM_LIBCXX_HEADERS) {
    $headers = Get-ChildItem "$env:ProgramFiles\dotnet\packs\Microsoft.NET.Runtime.Emscripten.*.Cache.win-x64\*\tools\emscripten\cache\sysroot\include\c++\v1" -Directory -ErrorAction Ignore |
        Sort-Object FullName | Select-Object -Last 1
    if (-not $headers) { throw 'No libc++ headers. Run "dotnet workload install wasm-tools" or set WASM_CXX_SHIM_LIBCXX_HEADERS.' }
    $env:WASM_CXX_SHIM_LIBCXX_HEADERS = $headers.FullName.Replace('\', '/')
}

# The published manifold3d-sys does not find LLVM's tools on Windows.
$name = 'manifold3d-sys-4.0.1'
$patched = "$root\target\patched\manifold3d-sys"
$patch = "$root\tools\patches\$name.patch"
$stamp = "$patched\.patched"
$hash = (Get-FileHash $patch).Hash
if (-not (Test-Path $stamp) -or (Get-Content $stamp) -ne $hash) {
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
    $find = { Get-ChildItem "$cargoHome\registry\src\*\$name" -Directory -ErrorAction Ignore | Select-Object -First 1 }
    $source = & $find
    if (-not $source) {
        cargo fetch --manifest-path "$root\Cargo.toml"
        if ($LASTEXITCODE) { throw 'cargo fetch failed.' }
        $source = & $find
    }
    if (Test-Path $patched) { Remove-Item $patched -Recurse -Force }
    New-Item (Split-Path $patched) -ItemType Directory -Force | Out-Null
    Copy-Item $source.FullName $patched -Recurse
    git -C $root apply --directory=target/patched/manifold3d-sys $patch
    if ($LASTEXITCODE) { throw "Could not apply $patch" }
    Set-Content $stamp $hash
}

Push-Location "$root\wasm"
# Only for this build. With it, a native build in the same session finds a compiler that cannot link.
$generator = $env:CMAKE_GENERATOR
$env:CMAKE_GENERATOR = 'Ninja'
try {
    cargo build --release
    if ($LASTEXITCODE) { throw 'cargo build failed.' }
} finally {
    $env:CMAKE_GENERATOR = $generator
    Pop-Location
}
New-Item "$root\wasm\dist" -ItemType Directory -Force | Out-Null
Copy-Item "$root\target\wasm\wasm32-unknown-unknown\release\scad_wasm.wasm" "$root\wasm\dist\engine.wasm"
Copy-Item "$root\wasm\js\*" "$root\wasm\dist"
Get-Item "$root\wasm\dist\engine.wasm" | ForEach-Object { 'engine.wasm: {0:n0} KiB' -f ($_.Length / 1KB) }
