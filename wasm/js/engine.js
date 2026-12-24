// Loads the engine and talks to it. Works in browsers, workers and Node, without dependencies.

const encoder = new TextEncoder();
const decoder = new TextDecoder();

/** Compiles `engine.wasm` next to this file, or the module at `url`. */
export async function compile(url = new URL('./engine.wasm', import.meta.url)) {
  if (new URL(url).protocol === 'file:') {
    const { readFile } = await import('node:fs/promises');
    return WebAssembly.compile(await readFile(new URL(url)));
  }
  const response = await fetch(url);
  if (!response.ok) throw Error(`Could not load the engine (HTTP ${response.status}).`);
  return WebAssembly.compile(await response.arrayBuffer());
}

/** An absolute path without `.` and `..`. */
export function absolute(path) {
  const parts = [];
  for (const part of path.replaceAll('\\', '/').split('/')) {
    if (part === '..') parts.pop();
    else if (part && part !== '.') parts.push(part);
  }
  return '/' + parts.join('/');
}

export class Engine {
  /** Files by absolute path. Libraries are below `/libraries`. */
  files = new Map();
  #module;
  #print;
  #fonts = [];
  #wasm;

  /** `print(line, stream)` gets command line output; `stream` is 1 for output and 2 for messages. */
  constructor(module, print = () => {}) {
    this.#module = module;
    this.#print = print;
  }

  /** Adds a font file. Without fonts, `text()` is empty. */
  addFont(bytes) {
    this.#fonts.push(bytes);
    if (this.#wasm) this.#wasm.scad_add_font(...this.#pass(bytes));
  }

  /**
   * Sends a request, for example `{ op: 'render', path: '/main.scad' }`.
   * Returns `{ json, data }`, where `data` is an ArrayBuffer.
   */
  request(request) {
    return this.#guard(() => {
      const wasm = this.#start();
      const pointer = wasm.scad_request(...this.#pass(encoder.encode(JSON.stringify(request))));
      const [ok, json, jsonLength, data, dataLength] = new Uint32Array(wasm.memory.buffer, pointer, 5);
      const reply = JSON.parse(this.#text(json, jsonLength));
      if (!ok) throw Error(reply);
      return { json: reply, data: wasm.memory.buffer.slice(data, data + dataLength) };
    });
  }

  /** Runs an OpenSCAD command line and returns its exit code. */
  command(args) {
    return this.#guard(() => {
      const wasm = this.#start();
      return wasm.scad_command(...this.#pass(encoder.encode(JSON.stringify(args))));
    });
  }

  /** After a crash the memory of the module cannot be trusted, so the next call starts a new one. */
  #guard(action) {
    try {
      return action();
    } catch (error) {
      if (error instanceof RangeError || error instanceof WebAssembly.RuntimeError) {
        this.#wasm = undefined;
        const reason = error instanceof RangeError ? 'The program is nested too deeply.' : 'The engine stopped: ' + error.message;
        throw Error(reason, { cause: error });
      }
      throw error;
    }
  }

  #start() {
    if (this.#wasm) return this.#wasm;
    let selected;
    const host = {
      file_size: (path, length) => {
        selected = this.files.get(absolute(this.#text(path, length)));
        return selected ? selected.length : -1;
      },
      copy_file: (target) => new Uint8Array(this.#wasm.memory.buffer).set(selected, target),
      write_file: (path, pathLength, data, length) => {
        this.files.set(absolute(this.#text(path, pathLength)), new Uint8Array(this.#wasm.memory.buffer).slice(data, data + length));
      },
      print: (stream, text, length) => this.#print(this.#text(text, length), stream),
    };
    this.#wasm = new WebAssembly.Instance(this.#module, { host }).exports;
    this.#wasm.__wasm_call_ctors();
    this.#wasm.scad_start();
    for (const font of this.#fonts) this.#wasm.scad_add_font(...this.#pass(font));
    return this.#wasm;
  }

  #text(pointer, length) {
    return decoder.decode(new Uint8Array(this.#wasm.memory.buffer, pointer, length));
  }

  #pass(bytes) {
    const pointer = this.#wasm.scad_alloc(bytes.length);
    new Uint8Array(this.#wasm.memory.buffer).set(bytes, pointer);
    return [pointer, bytes.length];
  }
}
