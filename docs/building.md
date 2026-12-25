# Building

Needs Rust, Node 24 and Visual Studio with "Desktop development with C++", "C++ CMake tools for Windows" and "C++ Clang tools for Windows". WebAssembly also needs `dotnet workload install wasm-tools`.

```powershell
. .\tools\env.ps1
.\tools\build-wasm.ps1
cd app
npm install
npm run build              # web app, into app\dist
npm run desktop -- build   # installer, into target\release\bundle\nsis
```

For a Windows desktop build only, skip `build-wasm.ps1` and `npm run build`. Use `npm ci` in `app` to install the locked dependencies. See [Desktop releases](releasing.md) for signed updates and the platform matrix.

While working on the web app, use `npm run dev` in `app`.

`tools\install-shortcut.ps1 -Folder PATH` builds the desktop app and the command line tool, copies them to a folder and puts a shortcut on the desktop. The checkout has to be at the latest `main`, without changes.

The web app is a folder of static files. Any web server can deliver it.

## Folders

| Folder | Contents |
| --- | --- |
| `crates/scad-syntax` | Parser |
| `crates/scad-eval` | Evaluator |
| `crates/scad-geom` | Solids, outlines, imports and exports |
| `crates/scad-check` | Checks for 3D printing |
| `crates/scad-engine` | The above with fonts, as one engine |
| `crates/scad-language` | Completion, hover, references, rename, outline, customizer, reference |
| `crates/scad-format` | Formatter |
| `crates/scad-service` | Requests that the apps send to the engine |
| `crates/scad-project` | Folders on disk |
| `crates/scad-mcp`, `crates/scad-lsp`, `crates/scad-cli` | MCP server, language server, command line |
| `wasm` | WebAssembly build |
| `app` | User interface of the web and desktop apps |
| `desktop` | Desktop app |
| `docs` | Documentation |
| `tests`, `tools` | [Tests](testing.md) of the whole program, and scripts |

After dependencies changed, run `node tools/licenses.mjs`.
