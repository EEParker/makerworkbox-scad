import { once } from 'node:events';
import { Worker } from 'node:worker_threads';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { Engine, compile } from '../dist/engine.js';
import createOpenSCAD from '../dist/openscad.js';

const module = await compile();
const font = await readFile(new URL('../../crates/scad-engine/fonts/LiberationSans-Regular.ttf', import.meta.url));
const text = (value) => new TextEncoder().encode(value);

test('has no imports besides the host', () => {
  assert.deepEqual([...new Set(WebAssembly.Module.imports(module).map((entry) => entry.module))], ['host']);
});

test('renders, completes and exports', () => {
  const engine = new Engine(module);
  engine.addFont(font);
  engine.files.set('/libraries/box.scad', text('module box(w) { difference() { cube(w); translate([1, 1, 1]) cube(w - 2); } }'));
  engine.files.set('/main.scad', text('use <box.scad>\nbox(4);\necho("größe");\ntranslate([9, 0]) linear_extrude(1) text("A");'));
  const { json, data } = engine.request({ op: 'render', path: '/main.scad' });
  assert.equal(json.log[0].text, 'ECHO: "größe"');
  assert.equal(json.summary.closed, true);
  const [part] = json.scene.parts;
  assert.equal(new Float32Array(data, ...part.positions).length, part.positions[1]);
  engine.files.set('/main.scad', text('use <box.scad>\nbo'));
  assert.equal(engine.request({ op: 'complete', path: '/main.scad', offset: 17 }).json.items[0].label, 'box');
  assert.throws(() => engine.request({ op: 'export', path: '/nope.scad', format: 'stl' }), /nope/);
});

// `crates/scad-engine/tests/sketch.rs` compares the same files.
test('solves sketches to the same digits as on Windows', async () => {
  const read = (name) => readFile(new URL(`../../crates/scad-engine/tests/sketches/${name}`, import.meta.url), 'utf8');
  const engine = new Engine(module);
  engine.files.set('/digits.scad', text(await read('digits.scad')));
  const { data } = engine.request({ op: 'export', path: '/digits.scad', format: 'svg' });
  assert.equal(new TextDecoder().decode(data), (await read('digits.svg')).replaceAll('\r\n', '\n'));
});

// `crates/scad-engine/tests/fillets.rs` compares the same files.
test('rounds edges to the same digits as on Windows', async () => {
  const read = (name) => readFile(new URL(`../../crates/scad-engine/tests/fillets/${name}`, import.meta.url), 'utf8');
  const engine = new Engine(module);
  engine.files.set('/digits.scad', text(await read('digits.scad')));
  const { data } = engine.request({ op: 'export', path: '/digits.scad', format: 'off' });
  assert.ok(new TextDecoder().decode(data) === (await read('digits.off')).replaceAll('\r\n', '\n'));
});

test('starts again after a program that is nested too deeply', () => {
  const engine = new Engine(module);
  engine.files.set('/deep.scad', text('function f(n) = n == 0 ? 0 : 1 + f(n - 1); echo(f(100000));'));
  const log = [];
  try {
    log.push(...engine.request({ op: 'render', path: '/deep.scad' }).json.log.map((line) => line.text));
  } catch (error) {
    log.push(error.message);
  }
  assert.match(log.join('\n'), /[Rr]ecursion|nested too deeply/);
  engine.files.set('/a.scad', text('echo(1);'));
  assert.equal(engine.request({ op: 'render', path: '/a.scad' }).json.log[0].text, 'ECHO: 1');
});

test('stands in for the OpenSCAD module', async () => {
  const lines = [];
  const openscad = await createOpenSCAD({ print: (l) => lines.push(l), printErr: (l) => lines.push(l) });
  const { FS, ENV } = openscad;
  FS.mkdir('/fonts');
  ENV.FONTCONFIG_FILE = '/fonts.conf';
  FS.writeFile('/fonts.conf', '<fontconfig><dir>/fonts</dir></fontconfig>');
  FS.writeFile('/fonts/sans.ttf', font);
  FS.writeFile('/m.scad', 'size = 1; cube(size); echo(size); translate([0, 9]) linear_extrude(1) text("i");');
  assert.equal(openscad.callMain(['/m.scad', '--backend=Manifold', '-D', 'size=3', '--export-format=binstl', '-o', '/m.stl']), 0);
  const stl = FS.readFile('/m.stl');
  assert.equal(stl.byteOffset, 0);
  assert.equal(new DataView(stl.buffer).getUint32(80, true) * 50 + 84, stl.length);
  assert.ok(lines.includes('ECHO: 3'));
  assert.equal(openscad.callMain(['--backend', 'Manifold', '/m.scad', '-O', 'export-3mf/color-mode=model', '-o', '/m.3mf']), 0);
  assert.equal(FS.analyzePath('/m.3mf').exists, true);
  assert.equal(openscad.callMain(['/nope.scad', '-o', '/n.stl']), 1);
});

test('deep programs fit into the small stack of a browser', async () => {
  // What gives a warning is not remembered for the next run.
  const end = 'union() { cube(1); square(1); }';
  const source = `module nest(n) { if (n > 0) translate([1, 0, 0]) nest(n - 1); else ${end} } nest(340);`;
  const code = `
    const { parentPort, workerData } = require('node:worker_threads');
    import(workerData.engine).then(async ({ Engine, compile }) => {
      const engine = new Engine(await compile(), () => {});
      engine.files.set('/a.scad', new TextEncoder().encode(workerData.source));
      const { json } = engine.request({ op: 'render', path: '/a.scad' });
      parentPort.postMessage([json.log.length, json.summary?.max]);
    }).catch((error) => parentPort.postMessage(String(error)));`;
  const worker = new Worker(code, {
    eval: true,
    workerData: { source, engine: new URL('../dist/engine.js', import.meta.url).href },
    // Edge and Chrome give a worker 500 KB. Node keeps 192 KB of this for itself.
    resourceLimits: { stackSizeMb: 0.676 },
  });
  const [answer] = await once(worker, 'message');
  await worker.terminate();
  assert.deepEqual(answer, [2, [341, 1, 1]]);
});
