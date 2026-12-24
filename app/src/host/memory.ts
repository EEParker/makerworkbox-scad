import type { FileData, Host, Project } from './types.ts';
import { WasmEngine } from './wasm-engine.ts';

/** A project whose files are in memory. */
export class MemoryProject implements Project {
  constructor(
    readonly id: string,
    readonly name: string,
    protected readonly files: FileData,
    private readonly engine: WasmEngine,
    /** Called after a file changed, with `undefined` when it was removed. */
    private readonly changed: (path: string, data: Uint8Array | undefined) => unknown,
  ) {}

  async show() {
    this.engine.setProject(this.files);
  }

  async list() {
    return Object.keys(this.files).sort();
  }

  async read(path: string) {
    const data = this.files[path];
    if (!data) throw Error(`There is no file '${path}'.`);
    return data;
  }

  async write(path: string, data: Uint8Array) {
    this.files[path] = data;
    this.engine.setSaved(path, data);
    await this.changed(path, data);
  }

  async remove(path: string) {
    delete this.files[path];
    this.engine.setSaved(path, undefined);
    await this.changed(path, undefined);
  }

  async rename(from: string, to: string) {
    const data = await this.read(from);
    await this.write(to, data);
    await this.remove(from);
  }

  watch() {
    return () => {};
  }
}

export function download(name: string, data: BlobPart) {
  const url = URL.createObjectURL(new Blob([data]));
  const link = Object.assign(document.createElement('a'), { href: url, download: name });
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

/**
 * Keeps everything in memory. For pages that embed the app: they can put files in and take files
 * out, so nothing that the user stored in the app itself may be within reach.
 */
export function memoryHost(changed: (path: string, data: Uint8Array | undefined) => void): Host {
  const engine = new WasmEngine();
  return {
    platform: 'web',
    autosaves: true,
    engine,
    projects: async () => [],
    open: async () => {
      throw Error('This project no longer exists.');
    },
    create: async (name, files) => new MemoryProject('embedded', name, { ...files }, engine, changed),
    forget: async () => {},
    save: async (name, data) => {
      download(name, data);
      return true;
    },
    libraries: async () => [],
    addLibrary: async () => {},
    removeLibrary: async () => {},
  };
}
