import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { Cancelled, type EngineHost, type EngineReply, type FileData, type Host, type Project, type ProjectInfo } from './types.ts';

/** Sends bytes. Headers carry the rest, and take only simple characters. */
const upload = <T>(command: string, data: Uint8Array | ArrayBuffer, headers: Record<string, string>) =>
  invoke<T>(command, data, {
    headers: Object.fromEntries(Object.entries(headers).map(([key, value]) => [key, encodeURIComponent(value)])),
  });

/** The engine in the desktop app's own process. `desktop/src/engine.rs` is the other side. */
class DesktopEngine implements EngineHost {
  /** Requests see everything that was typed before them. */
  #typed: Promise<unknown> = Promise.resolve();
  #run = 0;
  #interrupt: ((reason: Error) => void) | undefined;

  setText(path: string, text: string | undefined) {
    this.#typed = this.#typed.then(() => invoke('set_text', { path, text }));
  }

  async #request<T>(request: object, run?: number): Promise<EngineReply<T>> {
    await this.#typed;
    const reply = await invoke<ArrayBuffer>('request', { request, run });
    const end = 4 + new DataView(reply).getUint32(0, true);
    return { json: JSON.parse(new TextDecoder().decode(reply.slice(4, end))), data: reply.slice(end) };
  }

  async ask<T>(request: object) {
    return (await this.#request<T>(request)).json;
  }

  async run<T>(request: object) {
    const interrupted = new Promise<never>((_, reject) => (this.#interrupt = reject));
    const run = ++this.#run;
    try {
      return await Promise.race([this.#request<T>(request, run), interrupted]);
    } finally {
      if (run === this.#run) this.#interrupt = undefined;
    }
  }

  cancel() {
    if (!this.#interrupt) return;
    void invoke('cancel', { run: this.#run });
    this.#interrupt(new Cancelled());
    this.#interrupt = undefined;
  }
}

/** A folder on disk. */
class FolderProject implements Project {
  readonly id: string;
  readonly name: string;

  constructor(info: ProjectInfo) {
    this.id = info.id;
    this.name = info.name;
  }

  async show() {
    await invoke('show_project', { id: this.id });
    await getCurrentWindow().setTitle(`${this.name} – makerworkbox-scad`);
  }

  list() {
    return invoke<string[]>('list_files', { project: this.id });
  }

  async read(path: string) {
    return new Uint8Array(await invoke<ArrayBuffer>('read_file', { project: this.id, path }));
  }

  async write(path: string, data: Uint8Array) {
    await upload('write_file', data, { project: this.id, path });
  }

  async remove(path: string) {
    await invoke('remove_file', { project: this.id, path });
  }

  async rename(from: string, to: string) {
    await invoke('rename_file', { project: this.id, from, to });
  }

  watch(changed: (paths: string[]) => void) {
    const listening = listen<{ project: string; paths: string[] }>('files-changed', ({ payload }) => {
      if (payload.project === this.id) changed(payload.paths);
    });
    return () => void listening.then((stop) => stop());
  }
}

export function desktopHost(): Host {
  let shown = '';
  const project = (info: ProjectInfo) => {
    shown = info.id;
    return new FolderProject(info);
  };
  return {
    platform: 'desktop',
    autosaves: false,
    engine: new DesktopEngine(),
    projects: () => invoke('projects'),
    open: async (id) => project(await invoke('open_project', { id })),

    async create(name, files, example = false) {
      const created = project(await invoke('create_project', { name, example }));
      for (const [path, data] of Object.entries(files)) await created.write(path, data);
      return created;
    },

    async pickScad() {
      const picked = await invoke<{ project: ProjectInfo; file: string } | null>('pick_scad');
      return picked ? { project: project(picked.project), file: picked.file } : undefined;
    },

    async pick() {
      const info = await invoke<ProjectInfo | null>('pick_project');
      return info ? project(info) : undefined;
    },

    forget: (id) => invoke('forget_project', { id }),
    save: (name, data) => upload('save_export', data, { name, project: shown }),
    libraries: () => invoke('libraries'),

    async addLibrary(name: string, files: FileData) {
      for (const [path, data] of Object.entries(files)) await upload('write_library_file', data, { library: name, path });
    },

    removeLibrary: (name) => invoke('remove_library', { name }),

    async initial() {
      const initial = await invoke<{ project: ProjectInfo; file: string | null } | null>('initial_project');
      return initial ? { project: project(initial.project), file: initial.file ?? undefined } : undefined;
    },

    onClose(mayClose) {
      const window = getCurrentWindow();
      void window.onCloseRequested(async (event) => {
        // Decided here, because the answer can take a while.
        event.preventDefault();
        if (await mayClose()) await window.destroy();
      });
    },

    assistantProgram: () => invoke('program_path'),
  };
}
