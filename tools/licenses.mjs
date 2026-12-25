// Collects the licences of everything that is part of the web and desktop apps.
//
//   node tools/licenses.mjs
//
// Writes app/public/licenses.txt, which also has the licence of the program itself. Run it after
// dependencies changed.
import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
/** Licence text to the names of the packages that use it. */
const texts = new Map();
/** Packages that leave out their licence text, and where to find it: in another one, or in tools/licenses. */
const elsewhere = {
  'libappindicator-sys': 'libappindicator',
  dlopen2: 'dlopen2.txt',
  dlopen2_derive: 'dlopen2.txt',
  block2: 'objc2.txt',
  dispatch2: 'objc2.txt',
  'alloc-stdlib': 'alloc-no-stdlib',
  selectors: 'cssparser',
  'webview2-com': 'webview2-rs.txt',
  'webview2-com-macros': 'webview2-rs.txt',
  'webview2-com-sys': 'webview2-rs.txt',
};
const withoutText = [];

function add(name, licence, folder) {
  const files = readdirSync(folder).filter((file) => /^(licen[cs]e|copying|notice|copyright)/i.test(file) && !/\.(rs|js|ts|json)$/i.test(file));
  const read = (file) => {
    try {
      return [readFileSync(join(folder, file), 'utf8').replaceAll('\r\n', '\n').trim()];
    } catch {
      return []; // A folder of licences, which the package names in its metadata too.
    }
  };
  const found = files.flatMap(read).filter(Boolean);
  // The C and C++ libraries that manifold3d-sys builds into the WebAssembly engine.
  const nested = join(folder, 'wasm32-uu/LICENSES');
  if (existsSync(nested)) for (const file of readdirSync(nested).filter((file) => file.startsWith('LICENSE'))) texts.set(readFileSync(join(nested, file), 'utf8').trim(), [`${name}, ${file}`]);
  if (!found.length) withoutText.push([name, licence]);
  for (const text of found) texts.set(text, [...(texts.get(text) ?? []), name]);
}

function addCrates(manifest, platform) {
  const metadata = JSON.parse(
    execFileSync('cargo', ['metadata', '--format-version', '1', '--manifest-path', manifest, '--filter-platform', platform], {
      maxBuffer: 1 << 28,
      encoding: 'utf8',
    }),
  );
  const packages = new Map(metadata.packages.map((entry) => [entry.id, entry]));
  const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]));
  const seen = new Set();
  const visit = (id) => {
    if (seen.has(id)) return;
    seen.add(id);
    const { name, version, license, manifest_path, source } = packages.get(id);
    if (source) crates.set(`${name} ${version}`, { license, folder: dirname(manifest_path) });
    // Build scripts and tests are not part of the result.
    for (const dependency of nodes.get(id).deps) if (dependency.dep_kinds.some(({ kind }) => kind === null)) visit(dependency.pkg);
  };
  metadata.workspace_members.forEach(visit);
}

const crates = new Map();
for (const target of ['x86_64-pc-windows-msvc', 'x86_64-unknown-linux-gnu', 'aarch64-apple-darwin', 'x86_64-apple-darwin']) {
  addCrates(join(root, 'Cargo.toml'), target);
}
addCrates(join(root, 'wasm/Cargo.toml'), 'wasm32-unknown-unknown');
for (const [name, { license, folder }] of [...crates].sort(([a], [b]) => a.localeCompare(b))) add(name, license, folder);

const modules = join(root, 'app/node_modules');
const visited = new Set();
function addModule(name) {
  if (visited.has(name)) return;
  visited.add(name);
  const folder = join(modules, name);
  if (!existsSync(folder)) throw Error(`${name} is not installed. Run npm install in app.`);
  const { version, license, dependencies = {} } = JSON.parse(readFileSync(join(folder, 'package.json'), 'utf8'));
  add(`${name} ${version}`, license, folder);
  Object.keys(dependencies).forEach(addModule);
}
Object.keys(JSON.parse(readFileSync(join(root, 'app/package.json'), 'utf8')).dependencies).forEach(addModule);
add('Liberation fonts', 'OFL-1.1', join(root, 'crates/scad-engine/fonts'));

const missing = [];
for (const [name, licence] of withoutText) {
  const source = /^objc2[- ]/.test(name) ? 'objc2.txt' : elsewhere[name.split(' ')[0]];
  const own = join(root, 'tools/licenses', source ?? '');
  const text = source?.endsWith('.txt')
    ? readFileSync(own, 'utf8').trim()
    : [...texts].find(([, names]) => names.some((other) => other.startsWith(source + ' ')))?.[0];
  if (text) texts.set(text, [...(texts.get(text) ?? []), name]);
  else missing.push(`${name}: ${licence ?? 'see its repository'}`);
}
if (missing.length) throw Error(`Find the licence text of these, and add it to \`elsewhere\`:\n${missing.join('\n')}`);

const line = '='.repeat(80);
const parts = [...texts].map(([text, names]) => `${line}\n${names.join(', ')}\n${line}\n\n${text}\n`);
writeFileSync(
  join(root, 'app/public/licenses.txt'),
  `makerworkbox-scad: a CAD program for the OpenSCAD language
Copyright (C) 2026 EEParker

This program is free software: you can redistribute it and/or modify it under the terms of the GNU
General Public License as published by the Free Software Foundation, either version 2 of the License,
or (at your option) any later version. It comes without any warranty.

Built programs contain software under the Apache License 2.0, which fits version 3 but not version 2.
They are therefore distributed under version 3, whose text follows.

Source code: https://github.com/MakerWorkbox/makerworkbox-scad

${line}
GNU General Public License, version 3
${line}

${readFileSync(join(root, 'tools/licenses/GPL-3.0.txt'), 'utf8').trim()}

${line}
Software and fonts in this program
${line}

${parts.join('\n').replace(/[ \t]+$/gm, '')}`,
);
console.log(`${crates.size} crates, ${visited.size} npm packages, ${texts.size} licence texts`);
