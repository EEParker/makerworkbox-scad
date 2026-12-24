# Sets up the current PowerShell session for building the Manifold geometry kernel.
#
#   . .\tools\env.ps1
#
# Puts CMake, Ninja and Clang from the newest Visual Studio first on PATH. Another CMake, such as
# the one in Strawberry Perl, may choose GCC, whose objects the MSVC linker rejects.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (-not (Test-Path $vswhere)) { throw 'Visual Studio is not installed.' }
$visualStudio = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $visualStudio) { throw 'Visual Studio has no C++ build tools. Add "Desktop development with C++".' }

$cmake = Join-Path $visualStudio 'Common7\IDE\CommonExtensions\Microsoft\CMake'
$llvm = Join-Path $visualStudio 'VC\Tools\Llvm\x64\bin'
foreach ($directory in "$cmake\CMake\bin", "$cmake\Ninja") {
    if (-not (Test-Path $directory)) { throw "Missing $directory. Add 'C++ CMake tools for Windows' in the Visual Studio Installer." }
}
$env:PATH = "$cmake\CMake\bin;$cmake\Ninja;$llvm;$env:PATH"

# Built programs name the source files of panics. Without this they show the folders of this PC.
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$remap = "--remap-path-prefix=$cargo=cargo --remap-path-prefix=$(Split-Path $PSScriptRoot)=source"
if ("$cargo$PSScriptRoot" -match '\s') {
    Write-Warning 'A folder has a space in its name, so built programs will contain the paths of this PC.'
} else {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = $remap
    $env:CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS = $remap
}
Write-Host "Using $visualStudio"
