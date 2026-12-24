#!/usr/bin/env node
// Golden harness: run an OpenSCAD-compatible CLI over .scad files, store echo, csg and mesh summaries.
//   node golden.mjs run     <casesDir> <outDir> [--engine exe] [--jobs 6] [--timeout 60] [--filter re,re] [--backend Manifold] [--raw]
//   node golden.mjs compare <goldenDir> <actualDir> [--tol 1e-4]
// Per case: <name>.args.json (JSON string array, "{dir}" = case folder) adds CLI flags.
// <name>.case.json = {"file": "vendor/model.scad", "args": [...]} runs a shared model with its own flags.
// Folders called inc or vendor hold inputs, not cases.
import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';

import { basename, dirname, join, relative, resolve } from 'node:path';
import { summarizeStl, summarizeSvg } from './mesh.mjs';

const argv = process.argv.slice(2), opts = {}, pos = [];
for (let i = 0; i < argv.length; i++) {
  if (!argv[i].startsWith('--')) pos.push(argv[i]);
  else if (argv[i] === '--raw') opts.raw = true;
  else opts[argv[i].slice(2)] = argv[++i];
}
const walk = (d) => readdirSync(d, { withFileTypes: true }).flatMap((e) => e.isDirectory() ? walk(join(d, e.name)) : [join(d, e.name)]);
const slash = (s) => s.replaceAll('\\', '/');

function exec(engine, args, cwd, seconds) {
  return new Promise((done) => {
    const t = performance.now(), out = []; let timedOut = false;
    const [cmd, all] = /\.m?js$/.test(engine) ? [process.execPath, [engine, ...args]] : [engine, args];
    const p = spawn(cmd, all, { cwd, windowsHide: true, env: { ...process.env, OPENSCADPATH: '' } });
    // openscad.com starts openscad.exe, so kill the whole tree on timeout
    const timer = setTimeout(() => { timedOut = true; if (process.platform === 'win32') spawn('taskkill', ['/pid', String(p.pid), '/t', '/f']); else p.kill('SIGKILL'); }, seconds * 1000);
    p.stdout.on('data', (d) => out.push(d)); p.stderr.on('data', (d) => out.push(d));
    p.on('error', (e) => { clearTimeout(timer); done({ code: null, log: String(e), ms: 0 }); });
    p.on('close', (code) => { clearTimeout(timer); done({ code, timedOut, log: Buffer.concat(out).toString('utf8'), ms: Math.round(performance.now() - t) }); });
  });
}

// Drop what varies per run or per checkout: timestamps, absolute paths, line endings, timings.
function clean(text, dir) {
  const roots = [slash(dir), dir, dir.replaceAll('\\', '\\\\')];
  let s = text.replace(/\r\n/g, '\n').replace(/, timestamp = -?\d+/g, '');
  for (const p of roots) s = s.replaceAll(p + '/', '').replaceAll(p + '\\', '').replaceAll(p, '.');
  return s.replaceAll('/work/', '');
}
const diagnostics = (log) => log.split('\n').filter((l) => /^(ERROR|WARNING|DEPRECATED|TRACE|ECHO|FONT-WARNING|EXPORT-WARNING|UI-WARNING|EXPORT-ERROR|PARSER-ERROR|Can't|Status|Current top)/.test(l.trim()));

async function run() {
  const [cases, outDir] = pos.slice(1).map((p) => resolve(p));
  let engine = opts.engine ?? process.env.OPENSCAD ?? 'C:/Program Files/OpenSCAD (Nightly)/openscad.com';
  if (existsSync(engine)) engine = resolve(engine);
  const seconds = Number(opts.timeout ?? 60), filter = new RegExp((opts.filter ?? '.').replaceAll(',', String.fromCharCode(124))); // commas, because Volta's node shim breaks on a pipe character
  const files = walk(cases).filter((f) => /\.(scad|case\.json)$/.test(f)).map((f) => slash(relative(cases, f)))
    .filter((f) => !/(^|\/)(inc|vendor)\//.test(f) && filter.test(f)).sort();
  const version = (await exec(engine, ['--version'], cases, 30)).log.match(/OpenSCAD version .*/)?.[0];
  if (!version) throw Error('Engine did not answer --version: ' + engine);
  const results = {}, scratch = join(outDir, '.tmp'); mkdirSync(scratch, { recursive: true });
  async function one(rel) {
    const at = join(cases, rel), spec = rel.endsWith('.json') ? JSON.parse(readFileSync(at, 'utf8')) : null;
    const src = spec ? join(dirname(at), spec.file) : at, dir = dirname(src), base = basename(rel).replace(/\.(scad|case\.json)$/, '');
    const argFile = src.replace(/\.scad$/, '.args.json');
    const extra = spec ? spec.args : existsSync(argFile) ? JSON.parse(readFileSync(argFile, 'utf8')).map((a) => a.replace('{dir}', slash(dir))) : [];
    const dest = join(outDir, dirname(rel)); mkdirSync(dest, { recursive: true });
    const tmp = mkdtempSync(join(scratch, 'case-'));
    const go = (file, more = []) => exec(engine, [basename(src), '-o', join(tmp, file), '--backend=' + (opts.backend ?? 'Manifold'), ...extra, ...more], dir, seconds);
    const read = (file, enc) => existsSync(join(tmp, file)) ? readFileSync(join(tmp, file), enc) : null;
    const res = { args: extra, exit: {}, ms: {} };
    try {
      let x = await go('out.echo'); res.exit.echo = x.timedOut ? 'timeout' : x.code; res.ms.echo = x.ms;
      writeFileSync(join(dest, base + '.echo'), clean(read('out.echo', 'utf8') ?? x.log, dir));
      x = await go('out.csg'); res.exit.csg = x.timedOut ? 'timeout' : x.code; res.ms.csg = x.ms;
      const csg = read('out.csg', 'utf8'); if (csg !== null) writeFileSync(join(dest, base + '.csg'), clean(csg, dir));
      x = await go('out.stl', ['--export-format=binstl']); res.exit.mesh = x.timedOut ? 'timeout' : x.code; res.ms.mesh = x.ms;
      const stl = read('out.stl');
      let mesh = stl?.length ? summarizeStl(stl) : null;
      if (stl?.length && opts.raw) writeFileSync(join(dest, base + '.stl'), stl);
      if (!mesh && /not a 3D object/i.test(x.log)) {
        const y = await go('out.svg'); res.exit.mesh = y.timedOut ? 'timeout' : y.code; res.ms.mesh += y.ms;
        const svg = read('out.svg', 'utf8'); if (svg) mesh = summarizeSvg(svg);
        if (svg && opts.raw) writeFileSync(join(dest, base + '.svg'), svg);
        x = y;
      }
      if (!mesh) mesh = { kind: /empty/i.test(x.log) ? 'empty' : 'none' };
      const { parts, ...top } = mesh;
      mesh.log = clean(diagnostics(x.log).filter((l) => !/^\s*(ECHO|TRACE)/.test(l)).join('\n'), dir).split('\n').filter(Boolean);
      writeFileSync(join(dest, base + '.mesh.json'), JSON.stringify(mesh, null, 1) + '\n');
      Object.assign(res, { mesh: top });
    } catch (e) { res.error = String(e); }
    rmSync(tmp, { recursive: true, force: true });
    results[rel] = res;
    console.log(`${rel}  echo ${res.ms.echo}ms csg ${res.ms.csg}ms mesh ${res.ms.mesh}ms  exit ${Object.values(res.exit).join('/')}  ${res.mesh?.kind ?? res.error}`);
  }
  const queue = [...files], t = performance.now();
  await Promise.all(Array.from({ length: Math.min(Number(opts.jobs ?? 6), 6) }, async () => { while (queue.length) await one(queue.shift()); }));
  mkdirSync(outDir, { recursive: true });
  writeFileSync(join(outDir, 'index.json'), JSON.stringify({ version, engine, wallMs: Math.round(performance.now() - t), cases: Object.fromEntries(Object.entries(results).sort()) }, null, 1));
  console.log(`${files.length} cases, ${((performance.now() - t) / 1000).toFixed(1)}s wall, ${version}`);
}

// Echo and csg must match exactly. Meshes match on geometry, never on triangulation.
function compare() {
  const [a, b] = pos.slice(1).map((p) => resolve(p)), tol = Number(opts.tol ?? 1e-4);
  const near = (x, y) => x === y || (typeof x === 'number' && typeof y === 'number' && Math.abs(x - y) <= tol * Math.max(1, Math.abs(x), Math.abs(y)));
  const tally = {}; let bad = 0;
  for (const f of walk(a).filter((f) => /\.(echo|csg|mesh\.json)$/.test(f))) {
    const rel = slash(relative(a, f)), kind = rel.match(/\.(echo|csg|mesh)/)[1], other = join(b, rel);
    const count = (tally[kind] ??= { pass: 0, fail: 0 });
    let why = existsSync(other) ? null : 'missing';
    if (!why && kind !== 'mesh') {
      const [p, q] = [f, other].map((n) => readFileSync(n, 'utf8').split('\n'));
      const i = p.findIndex((l, k) => l !== q[k]);
      if (i >= 0 || p.length !== q.length) { const k = i < 0 ? p.length : i; why = `line ${k + 1}\n    golden: ${(p[k] ?? '<end>').slice(0, 200)}\n    actual: ${(q[k] ?? '<end>').slice(0, 200)}`; }
    } else if (!why) {
      const [p, q] = [f, other].map((n) => JSON.parse(readFileSync(n, 'utf8')));
      const flat = (m) => ({ kind: m.kind, volume: m.volume, area: m.area, components: m.components, contours: m.contours, closed: m.openEdges === undefined ? undefined : m.openEdges === 0, ...Object.fromEntries([...(m.bbox?.min ?? []), ...(m.bbox?.max ?? [])].map((v, i) => ['bbox' + i, v])) });
      const [x, y] = [flat(p), flat(q)];
      const diff = Object.keys({ ...x, ...y }).filter((k) => !near(x[k], y[k]));
      if (diff.length) why = diff.map((k) => `${k} ${x[k]} -> ${y[k]}`).join(', ');
    }
    if (why) { count.fail++; bad++; console.log(`FAIL ${rel}: ${why}`); } else count.pass++;
  }
  console.table(tally); process.exitCode = bad ? 1 : 0;
}
if (pos[0] === 'run' && pos.length === 3) await run();
else if (pos[0] === 'compare' && pos.length === 3) compare();
else { console.error('usage: golden.mjs run <cases> <out> | compare <golden> <actual>'); process.exitCode = 2; }
