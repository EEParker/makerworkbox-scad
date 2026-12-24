# Command line

```powershell
. .\tools\env.ps1
cargo build --release
target\release\makerworkbox-scad.exe -o part.3mf -D width=40 part.scad
```

It takes most options of OpenSCAD. `--help` lists them. The examples below assume that the folder of the program is on the `PATH`.

To format files, or only check whether they are formatted:

```powershell
makerworkbox-scad format part.scad lid.scad
makerworkbox-scad format --check (Get-ChildItem -Recurse *.scad)
```

## STEP files

`-o part.step` writes a solid for CAD programs. `cylinder`, `sphere`, `circle` and round extrusions become true cylinders, cones, spheres and tori in it. With `$fn` below 24, they are polygons, such as the hexagon of `$fn = 6`. What has no exact form, such as `hull`, has flat faces, and a warning says so.

## Print check

```powershell
makerworkbox-scad check --nozzle 0.6 --bed 256,256,256 part.scad
```

This lists what makes a model hard to print. `--help` shows the limits, `--format json` gives data. The exit code is 1 when there are errors, and 2 when the model cannot be made.

## Other programs

`makerworkbox-scad lsp` is a language server for [other editors](editors.md). `makerworkbox-scad mcp FOLDER` serves a folder to an [AI assistant](ai-assistants.md).
