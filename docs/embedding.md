# Using the engine in other programs

There are three ways, from the most to the least complete.

| | What you get | Files |
| --- | --- | --- |
| The app in a frame | Editor, viewport, customizer | the web app, `app/dist` |
| The engine | Run, analyse and export models from JavaScript | `wasm/dist/engine.js`, `engine.wasm` |
| In place of OpenSCAD's WebAssembly build | The same `callMain` and `FS` | the above and `wasm/dist/openscad.js` |

Build them with `.\tools\build-wasm.ps1`, then `npm run build` in `app`.

## The app in a frame

```html
<iframe id="cad" src="https://cad.example/?embed" title="Model"></iframe>
```

In this mode the app stores nothing in the browser. The page gives it files, and gets every change back.

```js
const frame = document.getElementById('cad');
const origin = new URL(frame.src).origin;
const post = (message) => frame.contentWindow.postMessage(message, origin);

addEventListener('message', ({ source, origin: from, data }) => {
  if (source !== frame.contentWindow || from !== origin || data.source !== 'makerworkbox-scad') return;
  if (data.type === 'ready') post({ type: 'open', files: { 'main.scad': 'size = 10; cube(size);' } });
  if (data.type === 'model') console.log(data.ok, data.summary, data.log);
});
```

Requests can have an `id`, which the reply repeats.

| Request | Fields | |
| --- | --- | --- |
| `open` | `files` (path to text or `Uint8Array`), `main`, `name`, `theme`, `parameters` | Replaces the project. `theme` is `system`, `light` or `dark`. `parameters` are customizer values by name |
| `theme` | `theme` | |
| `actions` | `actions` | Adds entries to the Export menu, see below |
| `write` | `path`, `text` | Changes a file that is open in a tab |
| `parameters` | `values` | Sets customizer values by name |
| `export` | `format` | The reply has `name`, `data`, an `ArrayBuffer`, and `flat`, the number of warnings about flat faces in a STEP file |

| Message from the app | Fields |
| --- | --- |
| `ready` | |
| `reply` | `id`, `request`, `ok`, and `error` when `ok` is false |
| `model` | `ok`, `summary`, `log`, after each run |
| `parameters` | `values`, after the user changed one |
| `changed` | `path`, `content`, which is missing when the file was deleted |

The app answers only the origin that sent the first message.

### As a tool of a site

With `?embed=site`, the app keeps its projects in the browser, as it does alone. This only works on the same origin as the page around it. The page can still open a project, which is then stored with the others.

`actions` adds entries to the Export menu:

```js
post({ type: 'actions', actions: [{ action: 'queue', label: 'Add to print queue', format: '3mf' }] });
```

When the user chooses one, the page gets `{ type: 'action', action, project, name, data, flat }`, with the exported file as in the reply to `export`.

## The engine

```js
import { compile, Engine } from './engine.js';

const engine = new Engine(await compile());
engine.files.set('/main.scad', new TextEncoder().encode('sphere(10);'));
const { json, data } = engine.request({ op: 'export', format: '3mf', path: '/main.scad' });
```

- `engine.js` finds `engine.wasm` next to itself. Pass another address to `compile`.
- Calls block, so use a worker. To cancel a run, end the worker.
- `text()` needs fonts: `engine.addFont(bytes)`. The standard ones are in `crates/scad-engine/fonts`.
- A page with a content security policy needs `'wasm-unsafe-eval'` in `script-src`.
- `Request` in `crates/scad-service/src/lib.rs` lists all requests and their fields.

## In place of OpenSCAD's WebAssembly build

```js
import createOpenSCAD from './openscad.js';

const openscad = await createOpenSCAD({ print: console.log, printErr: console.warn });
openscad.FS.writeFile('/a.scad', 'cube(5);');
openscad.callMain(['/a.scad', '-o', '/a.stl']);
const stl = openscad.FS.readFile('/a.stl');
```

Only the part of `FS` that programs commonly use exists. `openscad.js` lists it.

### A copy for a site

```powershell
.\tools\build-wasm.ps1
npm -C app run build
node tools/site.mjs PATH
```

This puts the app into `PATH\app`, the engine into `PATH\engine`, and the source of the same commit into `PATH\source.zip`. It replaces those folders. Whoever offers the built app has to [offer its source](licences.md) too.
