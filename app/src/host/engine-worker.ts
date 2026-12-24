import { Engine } from '../../../wasm/dist/engine.js';

/** Messages from the page. */
export type ToWorker =
  | { type: 'start'; module: WebAssembly.Module }
  | { type: 'files'; files: [path: string, data: Uint8Array | undefined][] }
  | { type: 'fonts'; fonts: Uint8Array[] }
  | { type: 'request'; id: number; request: object };

export type FromWorker = { id: number; json?: unknown; data?: ArrayBuffer; error?: string };

let engine: Engine;

self.onmessage = ({ data: message }: MessageEvent<ToWorker>) => {
  if (message.type === 'start') {
    engine = new Engine(message.module, (line) => console.error(line));
  } else if (message.type === 'files') {
    for (const [path, data] of message.files) {
      if (data) engine.files.set(path, data);
      else engine.files.delete(path);
    }
  } else if (message.type === 'fonts') {
    message.fonts.forEach((font) => engine.addFont(font));
  } else {
    const { id, request } = message;
    try {
      const { json, data } = engine.request(request);
      self.postMessage({ id, json, data } satisfies FromWorker, { transfer: [data] });
    } catch (error) {
      self.postMessage({ id, error: error instanceof Error ? error.message : String(error) } satisfies FromWorker);
    }
  }
};
