# makerworkbox-scad

A CAD program for the OpenSCAD language, written in Rust. It is a desktop app, a web app that works offline, a command line tool, and an engine for other web tools.

![Maker Workbox SCAD showing a six-compartment HF organizer bin, its source code, and the Parameters panel](docs/screenshots/hf-bin.png)

Change the wall thickness, divider count, or scoop radius in **Parameters** to preview a different HF-compatible bin. The model comes from the [Maker Workbox HF bins generator](https://makerworkbox.com/#storehouse).

Windows is the only system it has been built and tested on so far. The web app also runs in browsers on other systems. This is an early version.

- Runs OpenSCAD programs and libraries, such as BOSL2.
- Editor with completion, hover help, folding, and errors where they occur.
- [Sketches](docs/sketches.md) with sizes and constraints, such as parallel or tangent, instead of calculated coordinates.
- [Fillets and chamfers](docs/fillets.md) on chosen edges of solids.
- Formatter, rename and references across files. A language server brings them to other editors.
- Customizer, examples, language reference, libraries, sharing by link.
- Imports STL, OFF, OBJ, AMF, 3MF, SVG, DXF, PNG and JSON. Exports STL, 3MF, STEP, OBJ, OFF, AMF, SVG, DXF, CSG and PNG.
- 3D view that measures between corners, edges, axes and faces, and shows sections as solid cuts.
- [Changes in the view that become code](docs/edit-in-view.md): an outline of the model, handles to move and resize parts, round edges, and sketches on faces.
- Checks for 3D printing: thin walls, overhangs, bridges, floating parts, holes in the surface, and the size of the bed.
- MCP server, so that an AI assistant can build, look at and measure models.

## Start

[Download makerworkbox-scad for Windows x64](https://github.com/EEParker/makerworkbox-scad/releases/latest). Choose the installer or extract the portable ZIP and run `makerworkbox-scad-desktop.exe`. Both use Microsoft Edge WebView2.

Open a SCAD file and select a call in the Outline. Drag a ring to rotate, a face box to resize, or a teal corner to keep proportions. The editor previews each change as you drag. Click the eye beside an operation to hide it temporarily.

![The demo bracket with its rotate call selected, three rotation rings, and visibility controls in the Outline](docs/screenshots/rotation.png)

To try the rotation rings, open `gizmos.scad` from the portable ZIP and select `rotate` in the Outline.

You can also [build the app from source](docs/building.md).

| Page | |
| --- | --- |
| [Command line](docs/command-line.md) | Convert, format and check files |
| [Other editors](docs/editors.md) | Language server for VS Code, Neovim and Helix |
| [AI assistants](docs/ai-assistants.md) | MCP server |
| [Embedding](docs/embedding.md) | The app or the engine in another web page |
| [Differences from OpenSCAD](docs/differences.md) | What is missing, and what is added |
| [Testing](docs/testing.md) | How results are compared with OpenSCAD |
| [Benchmarks](docs/benchmarks.md) | Speed and correctness |

## Licence

[GPL-2.0-or-later](LICENSE). [More about licences](docs/licences.md).

Copyright (C) 2026 EEParker
