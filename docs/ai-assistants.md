# AI assistants

The desktop app shows the settings under "Connect an AI assistant". For Claude Code:

```powershell
claude mcp add makerworkbox-scad -- D:\path\to\makerworkbox-scad.exe mcp D:\path\to\project
```

The assistant can read and change only files in that folder. Models that it runs can also use the installed OpenSCAD libraries: `Documents\OpenSCAD\libraries` and the folders in `OPENSCADPATH`.
