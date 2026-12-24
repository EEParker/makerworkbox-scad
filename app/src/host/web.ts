import { Database } from './database.ts';
import { MemoryProject, download } from './memory.ts';
import type { FileData, Host, ProjectInfo } from './types.ts';
import { WasmEngine } from './wasm-engine.ts';

const database = new Database('makerworkbox-scad', ['projects', 'files', 'libraries']);

type StoredProject = Omit<ProjectInfo, 'id'>;

/** Stores each change of a project in the browser. */
const storing = (id: string) => async (path: string, data: Uint8Array | undefined) => {
  if (data) await database.set('files', { [`${id}/${path}`]: data });
  else await database.remove('files', `${id}/${path}`);
  const project = await database.get<StoredProject>('projects', id);
  if (project) await database.set('projects', { [id]: { ...project, modified: Date.now() } });
};

export function webHost(): Host {
  const engine = new WasmEngine();
  const libraries = database.within<FileData>('libraries', '');
  const sendLibrary = (name: string, files: FileData) => engine.setLibrary(name, files);
  const librariesReady = libraries.then((all) => Object.entries(all).forEach(([name, files]) => sendLibrary(name, files)));

  return {
    platform: 'web',
    autosaves: true,
    engine,

    async projects() {
      const stored = await database.within<StoredProject>('projects', '');
      const list = Object.entries(stored).map(([id, project]) => ({ id, ...project }));
      return list.sort((a, b) => b.modified - a.modified);
    },

    async open(id) {
      const stored = await database.get<StoredProject>('projects', id);
      if (!stored) throw Error('This project no longer exists.');
      await librariesReady;
      return new MemoryProject(id, stored.name, await database.within('files', id + '/'), engine, storing(id));
    },

    async create(name, files) {
      const id = crypto.randomUUID();
      await database.set('files', Object.fromEntries(Object.entries(files).map(([path, data]) => [`${id}/${path}`, data])));
      await database.set('projects', { [id]: { name, modified: Date.now() } satisfies StoredProject });
      await librariesReady;
      return new MemoryProject(id, name, { ...files }, engine, storing(id));
    },

    async renameProject(id, name) {
      await database.set('projects', { [id]: { name, modified: Date.now() } satisfies StoredProject });
    },

    async forget(id) {
      await database.remove('projects', id);
      await database.removeWithin('files', id + '/');
    },

    async save(name, data) {
      download(name, data);
      return true;
    },

    async libraries() {
      return Object.keys(await database.within('libraries', '')).sort();
    },

    async addLibrary(name, files) {
      await database.set('libraries', { [name]: files });
      sendLibrary(name, files);
    },

    async removeLibrary(name) {
      await database.remove('libraries', name);
      sendLibrary(name, {});
    },
  };
}
