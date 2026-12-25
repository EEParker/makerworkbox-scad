# Installs the desktop app of the current main into a folder, with a shortcut on the desktop.
#
#   .\tools\install-shortcut.ps1 -Folder E:\apps\makerworkbox-scad
#
# Run it after every push to main. A copy that is open goes on, and the next start is the new one.
param(
    [Parameter(Mandatory)]
    [string]$Folder,
    # Takes the programs that are in target\release already.
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot

git -C $root fetch --quiet origin main
if ($LASTEXITCODE) { throw 'Could not ask the server for the latest main.' }
$commit = git -C $root rev-parse HEAD
if ($commit -ne (git -C $root rev-parse origin/main)) { throw 'This checkout is not at the latest main.' }
if (git -C $root status --porcelain) { throw 'This checkout has changes that are not on main.' }

if (-not $SkipBuild) {
    Push-Location "$root\app"
    try {
        npm run desktop -- build --no-bundle
        if ($LASTEXITCODE) { throw 'The desktop app was not built.' }
    } finally {
        Pop-Location
    }
    cargo build --release --manifest-path "$root\Cargo.toml" -p scad-cli
    if ($LASTEXITCODE) { throw 'The command line tool was not built.' }
}

New-Item $Folder -ItemType Directory -Force | Out-Null
# Left over from programs that were open the last time. One that is still open cannot be deleted.
Get-ChildItem $Folder -Filter 'makerworkbox-scad*.old' | Remove-Item -ErrorAction Ignore
foreach ($name in 'makerworkbox-scad-desktop.exe', 'makerworkbox-scad.exe') {
    $target = Join-Path $Folder $name
    # Windows lets a program that is open be renamed, but not replaced.
    if (Test-Path $target) { Move-Item $target "$target.$([DateTime]::Now.Ticks).old" }
    Copy-Item "$root\target\release\$name" $target
}
Get-ChildItem $Folder -Filter 'makerworkbox-scad*.old' | Remove-Item -ErrorAction Ignore

Copy-Item "$root\app\public\licenses.txt" $Folder

$version = 'main {0}, {1}' -f $commit.Substring(0, 7), (git -C $root show -s --format=%cs HEAD)
$desktop = [Environment]::GetFolderPath('Desktop')
$link = Join-Path $desktop 'Maker Workbox SCAD.lnk'
$legacy = Join-Path $desktop 'makerworkbox-scad.lnk'
$program = Join-Path $Folder 'makerworkbox-scad-desktop.exe'
$icon = Join-Path $Folder 'scad-shortcut.ico'
Copy-Item "$root\desktop\icons\icon.ico" $icon -Force
$shell = New-Object -ComObject WScript.Shell
if ((Test-Path -LiteralPath $legacy) -and !(Test-Path -LiteralPath $link) -and $shell.CreateShortcut($legacy).TargetPath -eq $program) {
    Rename-Item -LiteralPath $legacy -NewName 'Maker Workbox SCAD.lnk'
}
$shortcut = $shell.CreateShortcut($link)
if ((Test-Path -LiteralPath $link) -and $shortcut.TargetPath -ne $program) { throw "Another program uses $link." }
$shortcut.TargetPath = $program
$shortcut.IconLocation = "$icon,0"
$shortcut.WorkingDirectory = $Folder
$shortcut.Description = "Maker Workbox SCAD ($version)"
$shortcut.Save()
"Installed $version"
