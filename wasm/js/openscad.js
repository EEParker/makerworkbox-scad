// The interface of OpenSCAD's own WebAssembly build, for programs written against that.
//
//   const openscad = await createOpenSCAD({ print, printErr });
//   openscad.FS.writeFile('/a.scad', 'cube();');
//   openscad.callMain(['/a.scad', '-o', '/a.stl']);
//   openscad.FS.readFile('/a.stl');

import { Engine, absolute, compile } from './engine.js';

let compiled;

const missing = (path) => Object.assign(Error(`No such file or directory: ${path}`), { name: 'ErrnoError', errno: 44 });

class FileSystem {
  #files;
  #folders = new Set(['/', '/tmp', '/home']);

  constructor(files) {
    this.#files = files;
  }

  #parent(path) {
    return path.slice(0, path.lastIndexOf('/')) || '/';
  }

  mkdir(path) {
    path = absolute(path);
    if (!this.#folders.has(this.#parent(path))) throw missing(path);
    this.#folders.add(path);
  }

  mkdirTree(path) {
    for (path = absolute(path); path !== '/'; path = this.#parent(path)) this.#folders.add(path);
  }

  writeFile(path, data) {
    path = absolute(path);
    if (!this.#folders.has(this.#parent(path))) throw missing(path);
    const bytes = typeof data === 'string' ? new TextEncoder().encode(data) : ArrayBuffer.isView(data)
      ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength).slice()
      : Uint8Array.from(data);
    this.#files.set(path, bytes);
  }

  readFile(path, { encoding } = {}) {
    const bytes = this.#files.get(absolute(path));
    if (!bytes) throw missing(path);
    return encoding === 'utf8' ? new TextDecoder().decode(bytes) : bytes.slice();
  }

  unlink(path) {
    if (!this.#files.delete(absolute(path))) throw missing(path);
  }

  readdir(path) {
    const folder = absolute(path);
    if (!this.#folders.has(folder)) throw missing(path);
    const inside = [...this.#folders, ...this.#files.keys()].filter((p) => p !== '/' && this.#parent(p) === folder);
    return ['.', '..', ...inside.map((p) => p.slice(p.lastIndexOf('/') + 1))];
  }

  analyzePath(path) {
    path = absolute(path);
    return { exists: this.#files.has(path) || this.#folders.has(path), path };
  }
}

/**
 * Creates an engine with an empty file system.
 *
 * `print` and `printErr` receive lines of output. A host that compiled the module itself can pass
 * `instantiateWasm` as for Emscripten builds; only the module it hands over is used.
 */
export default async function createOpenSCAD({ print = console.log, printErr = console.warn, wasmModule } = {}) {
  const module = wasmModule ?? (await (compiled ??= compile().catch((error) => {
    compiled = undefined;
    throw error;
  })));
  const engine = new Engine(module, (line, stream) => (stream === 1 ? print : printErr)(line));
  const FS = new FileSystem(engine.files);
  const ENV = {};
  let fontsLoaded = false;

  function loadFonts() {
    if (fontsLoaded || !ENV.FONTCONFIG_FILE) return;
    fontsLoaded = true;
    const config = FS.readFile(ENV.FONTCONFIG_FILE, { encoding: 'utf8' });
    for (const [, name] of config.matchAll(/<dir[^>]*>([^<]*)<\/dir>/g)) {
      const folder = absolute(name) + '/';
      for (const [path, bytes] of engine.files) {
        if (path.startsWith(folder) && /\.(ttf|otf|ttc)$/i.test(path)) engine.addFont(bytes);
      }
    }
  }

  return {
    FS,
    ENV,
    callMain(args = []) {
      try {
        loadFonts();
        return engine.command(args);
      } catch (error) {
        for (const line of String(error.message).split('\n')) printErr('ERROR: ' + line);
        return 1;
      }
    },
  };
}
