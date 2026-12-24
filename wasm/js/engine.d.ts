/** Compiles `engine.wasm` next to `engine.js`, or the module at `url`. */
export function compile(url?: URL | string): Promise<WebAssembly.Module>;

/** An absolute path without `.` and `..`. */
export function absolute(path: string): string;

export class Engine {
  /** Files by absolute path. Libraries are below `/libraries`. */
  files: Map<string, Uint8Array>;
  /** `print(line, stream)` gets command line output; `stream` is 1 for output and 2 for messages. */
  constructor(module: WebAssembly.Module, print?: (line: string, stream: 1 | 2) => void);
  /** Adds a font file. Without fonts, `text()` is empty. */
  addFont(bytes: Uint8Array): void;
  /** Sends a request, for example `{ op: 'render', path: '/main.scad' }`. */
  request(request: object): { json: unknown; data: ArrayBuffer };
  /** Runs an OpenSCAD command line and returns its exit code. */
  command(args: string[]): number;
}
