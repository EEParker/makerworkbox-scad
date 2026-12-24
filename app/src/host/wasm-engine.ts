import { compile } from '../../../wasm/dist/engine.js';
import type { FromWorker, ToWorker } from './engine-worker.ts';
import { Cancelled, type EngineHost, type EngineReply, type FileData } from './types.ts';

const fontFiles = import.meta.glob<string>('../../../crates/scad-engine/fonts/*.ttf', {
  query: '?url',
  import: 'default',
  eager: true,
});

type Pending = { resolve(reply: EngineReply<never>): void; reject(error: Error): void };

/** One engine in a worker of its own. */
class Runner {
  #worker: Worker | undefined;
  #pending = new Map<number, Pending>();
  #next = 1;
  /** Requests wait for everything that was sent before them. */
  #ready: Promise<unknown>;

  constructor(
    private readonly module: Promise<WebAssembly.Module>,
    private readonly files: () => [string, Uint8Array][],
    private readonly fonts: () => Uint8Array[],
  ) {
    this.#ready = this.#start();
  }

  async #start() {
    const module = await this.module;
    const worker = new Worker(new URL('./engine-worker.ts', import.meta.url), { type: 'module' });
    worker.onmessage = ({ data }: MessageEvent<FromWorker>) => {
      const pending = this.#pending.get(data.id);
      this.#pending.delete(data.id);
      if (data.error !== undefined) pending?.reject(Error(data.error));
      else pending?.resolve({ json: data.json as never, data: data.data! });
    };
    worker.onerror = (event) => this.stop(Error('The engine stopped: ' + event.message));
    worker.postMessage({ type: 'start', module } satisfies ToWorker);
    worker.postMessage({ type: 'files', files: this.files() } satisfies ToWorker);
    worker.postMessage({ type: 'fonts', fonts: this.fonts() } satisfies ToWorker);
    this.#worker = worker;
  }

  send(message: ToWorker) {
    // A worker that is still starting gets the current files and fonts when it is ready.
    this.#worker?.postMessage(message);
  }

  async request<T>(request: object): Promise<EngineReply<T>> {
    await this.#ready;
    return new Promise<EngineReply<T>>((resolve, reject) => {
      const id = this.#next++;
      this.#pending.set(id, { resolve, reject });
      this.send({ type: 'request', id, request });
    });
  }

  /** Ends the worker, which is the only way to interrupt it, and starts a new one. */
  stop(reason: Error) {
    if (this.#pending.size) this.restart(reason);
  }

  restart(reason: Error) {
    // A worker that is still starting will get everything that is current then.
    if (!this.#worker) return;
    this.#worker.terminate();
    this.#worker = undefined;
    this.#pending.forEach(({ reject }) => reject(reason));
    this.#pending.clear();
    this.#ready = this.#start();
  }
}

/** The WebAssembly engine, twice: one answers the editor while the other runs models. */
export class WasmEngine implements EngineHost {
  /** What the engine sees: unsaved text, else the project's file, else that of a library. */
  #files = new Map<string, Uint8Array>();
  #saved = new Map<string, Uint8Array>();
  #libraries = new Map<string, Uint8Array>();
  /** Fonts by the path or address they came from. */
  #fonts = new Map<string, Uint8Array>();
  #loadingFonts: Promise<void> | undefined;
  #cancellations = 0;
  #editor: Runner;
  #models: Runner;

  constructor() {
    const module = compile();
    const files = () => [...this.#files];
    this.#editor = new Runner(module, files, () => []);
    this.#models = new Runner(module, files, () => [...this.#fonts.values()]);
  }

  #send(files: [string, Uint8Array | undefined][]) {
    for (const [path, data] of files) {
      if (data) this.#files.set(path, data);
      else this.#files.delete(path);
    }
    this.#editor.send({ type: 'files', files });
    this.#models.send({ type: 'files', files });
  }

  /** Adds, replaces or, with `undefined`, removes fonts. */
  #setFonts(fonts: [string, Uint8Array | undefined][]) {
    const changed = fonts.filter(([path, data]) => this.#fonts.get(path) !== data);
    if (!changed.length) return;
    const isNew = changed.every(([path]) => !this.#fonts.has(path));
    for (const [path, data] of changed) {
      if (data) this.#fonts.set(path, data);
      else this.#fonts.delete(path);
    }
    // An engine cannot forget a font.
    if (isNew) this.#models.send({ type: 'fonts', fonts: changed.map(([, data]) => data!) });
    else this.#models.restart(new Cancelled());
  }

  /** Puts the stored files at these paths in front of the engine. */
  #update(paths: Iterable<string>) {
    const files = [...new Set(paths)].map((path): [string, Uint8Array | undefined] => [
      path,
      this.#saved.get(path) ?? this.#libraries.get(path),
    ]);
    this.#send(files);
    this.#setFonts(files.filter(([path]) => /\.(ttf|otf)$/i.test(path)));
  }

  /** Replaces all files of the project. */
  setProject(files: FileData) {
    const before = [...this.#saved.keys()];
    this.#saved = new Map(Object.entries(files).map(([path, data]) => ['/' + path, data]));
    this.#update([...before, ...this.#saved.keys()]);
  }

  /** Replaces all files of a library. Without files, it is removed. */
  setLibrary(name: string, files: FileData) {
    const folder = `/libraries/${name}/`;
    const before = [...this.#libraries.keys()].filter((path) => path.startsWith(folder));
    before.forEach((path) => this.#libraries.delete(path));
    for (const [path, data] of Object.entries(files)) this.#libraries.set(folder + path, data);
    this.#update([...before, ...Object.keys(files).map((path) => folder + path)]);
  }

  setSaved(path: string, data: Uint8Array | undefined) {
    if (data) this.#saved.set('/' + path, data);
    else this.#saved.delete('/' + path);
    this.#update(['/' + path]);
  }

  setText(path: string, text: string | undefined) {
    if (text === undefined) this.#update(['/' + path]);
    else this.#send([['/' + path, new TextEncoder().encode(text)]]);
  }

  /** Loads the 4 MB of standard fonts when a project mentions text for the first time. */
  async #loadFonts() {
    if (!this.#loadingFonts) {
      const decoder = new TextDecoder();
      const mentionsText = [...this.#files].some(
        ([path, data]) => path.endsWith('.scad') && !this.#libraries.has(path) && /text|fontmetrics/i.test(decoder.decode(data)),
      );
      if (!mentionsText) return;
      this.#loadingFonts = Promise.all(
        Object.values(fontFiles).map(async (url): Promise<[string, Uint8Array]> => {
          const response = await fetch(url);
          if (!response.ok) throw Error(`Could not load the fonts (HTTP ${response.status}).`);
          return [url, new Uint8Array(await response.arrayBuffer())];
        }),
      ).then((fonts) => this.#setFonts(fonts));
      this.#loadingFonts.catch(() => (this.#loadingFonts = undefined));
    }
    await this.#loadingFonts;
  }

  async ask<T>(request: object) {
    return (await this.#editor.request<T>(request)).json;
  }

  async run<T>(request: object) {
    const cancellations = this.#cancellations;
    await this.#loadFonts();
    if (cancellations !== this.#cancellations) throw new Cancelled();
    return this.#models.request<T>(request);
  }

  cancel() {
    this.#cancellations++;
    this.#models.stop(new Cancelled());
  }
}
