// Runs the WebAssembly engine as a command line, with files from disk, to compare it with others.
import { readFileSync, statSync, writeFileSync } from 'node:fs';
import { readdir, readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { Engine, compile } from '../dist/engine.js';

const engine = new Engine(await compile(), (line, stream) => (stream === 1 ? console.log : console.error)(line));
// `/D:/a` is a path with a drive; everything else is below the current folder.
const onDisk = (path) => resolve(path.slice(1));
engine.files = {
  get(path) {
    const file = onDisk(path);
    return statSync(file, { throwIfNoEntry: false })?.isFile() ? readFileSync(file) : undefined;
  },
  set: (path, data) => writeFileSync(onDisk(path), data),
};
const fonts = new URL('../../crates/scad-engine/fonts/', import.meta.url);
for (const name of await readdir(fonts)) if (name.endsWith('.ttf')) engine.addFont(await readFile(new URL(name, fonts)));
process.exitCode = engine.command(process.argv.slice(2));
