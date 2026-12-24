// Copies the web app, the engine and the source they come from into another site:
//
//   node tools/site.mjs <folder>
//
// Run tools\build-wasm.ps1 and `npm run build` in app before. What the folder has from the last time is replaced.
import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const [target] = process.argv.slice(2);
if (!target) throw Error('Usage: node tools/site.mjs <folder>');
const root = resolve(import.meta.dirname, '..');
const from = (path) => join(root, path);
const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8', maxBuffer: 1 << 28 }).trim();

// The licence asks for the source of exactly this program.
if (git('status', '--porcelain')) throw Error('Commit the changes first.');
const [commit, time] = git('log', '-1', '--format=%H %ct').split(' ');
const engine = ['wasm/dist/openscad.js', 'wasm/dist/engine.js', 'wasm/dist/engine.wasm'];
const assets = readdirSync(from('app/dist/assets'));
const wasm = assets.find((name) => name.endsWith('.wasm'));
if (!readFileSync(from('app/dist/assets/' + wasm)).equals(readFileSync(from(engine[2]))))
  throw Error('The app was built with another engine. Run `npm run build` in app.');
const sources = git('ls-files', 'app/src', 'app/index.html', 'crates', 'wasm/src', 'wasm/js', 'Cargo.lock').split('\n');
const old = sources.find((path) => existsSync(from(path)) && statSync(from(path)).mtimeMs > statSync(from('app/dist/index.html')).mtimeMs);
if (old) throw Error(`${old} is newer than the app. Build it first.`);

mkdirSync(target, { recursive: true });
for (const name of ['app', 'engine']) rmSync(join(target, name), { recursive: true, force: true });
cpSync(from('app/dist'), join(target, 'app'), { recursive: true });
for (const path of engine) cpSync(from(path), join(target, 'engine', path.split('/').at(-1)));
git('archive', '--format=zip', '--prefix=makerworkbox-scad/', '--output=' + resolve(target, 'source.zip'), commit);
writeFileSync(join(target, 'version.json'), JSON.stringify({ commit, date: new Date(time * 1000).toISOString() }, null, 2) + '\n');
console.log(`makerworkbox-scad ${commit.slice(0, 7)} is in ${target}`);
