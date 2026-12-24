// Runs the reference OpenSCAD WASM engine on .scad files and saves what it prints and exports.
//
//   node tools/reference.mjs [--fonts <dir>] <engine dir> <format> <file.scad>...
//
// <engine dir> holds openscad.js and openscad.wasm. For each file, writes <file>.<format> and
// <file>.log next to it. The folder of the first file is mounted, so includes and imports work.
import { readFile, readdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const args = process.argv.slice(2);
const fonts = args[0] === '--fonts' ? args.splice(0, 2)[1] : null;
const [engine, format, ...files] = args;
if (!files.length) {
  console.error('usage: node tools/reference.mjs [--fonts <dir>] <engine dir> <format> <file.scad>...');
  process.exit(2);
}
const create = (await import(pathToFileURL(path.join(engine, 'openscad.js')))).default;
const module = await WebAssembly.compile(await readFile(path.join(engine, 'openscad.wasm')));

async function mount(fs, directory, target) {
  for (const entry of await readdir(directory, { withFileTypes: true })) {
    const source = path.join(directory, entry.name);
    const destination = `${target}/${entry.name}`;
    if (entry.isDirectory()) {
      fs.mkdir(destination);
      await mount(fs, source, destination);
    } else {
      fs.writeFile(destination, await readFile(source));
    }
  }
}

for (const file of files) {
  const lines = [];
  const instance = await create({
    noInitialRun: true,
    print: line => lines.push(line),
    printErr: line => lines.push(line),
    instantiateWasm(imports, receive) {
      const instance = new WebAssembly.Instance(module, imports);
      receive(instance, module);
      return instance.exports;
    },
  });
  instance.FS.mkdir('/work');
  await mount(instance.FS, path.dirname(file), '/work');
  if (fonts) {
    instance.FS.mkdir('/fonts');
    await mount(instance.FS, fonts, '/fonts');
    instance.FS.writeFile('/fonts.conf', '<fontconfig><dir>/fonts</dir></fontconfig>');
    instance.ENV.FONTCONFIG_FILE = '/fonts.conf';
  }
  instance.FS.chdir('/work');
  const base = path.basename(file, '.scad');
  const output = `/${base}.${format}`;
  let code;
  try {
    code = instance.callMain(['--backend=Manifold', '--enable=all', '-o', output, path.basename(file)]);
  } catch (error) {
    code = `crash ${error}`;
  }
  const target = path.join(path.dirname(file), base);
  if (instance.FS.analyzePath(output).exists) await writeFile(`${target}.${format}`, instance.FS.readFile(output));
  await writeFile(`${target}.log`, `${lines.join('\n')}\n`);
  console.log(`${file}: exit ${code}`);
}
