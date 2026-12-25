/** What the engine sends and what the app needs from the platform it runs on. */

export type Value = boolean | number | string | number[];
export type Overrides = Record<string, Value>;

export interface LogLine {
  kind: 'echo' | 'warning' | 'deprecated' | 'error' | 'trace';
  text: string;
  path: string | null;
  line: number | null;
}

export type Vec3 = [number, number, number];

export interface Summary {
  dimensions: 2 | 3;
  min: number[] | null;
  max: number[] | null;
  area: number;
  volume?: number;
  triangles?: number;
  vertices?: number;
  closed?: boolean;
  outlines?: number;
}

/** Byte offset in the data and number of 4-byte values. */
type Slice = [start: number, count: number];

export interface Part {
  role: 'model' | 'highlight' | 'background';
  flat: boolean;
  color: [number, number, number, number] | null;
  positions: Slice;
  triangles: Slice;
  edges: Slice;
}

export interface RunReport {
  log: LogLine[];
  ok: boolean;
  summary: Summary | null;
  files: string[];
  /** With an export, how many warnings at the end of the log are about the file. */
  flat?: number;
  scene?: { parts: Part[] };
  outline?: { calls: Call[]; complete: boolean };
}

/** What the printer can do, in millimetres. The angle is the steepest overhang, in degrees from vertical. */
export interface Printer {
  nozzle: number;
  wall: number;
  angle: number;
  bed: Vec3;
}

/** Something that makes the model hard to print. */
export interface Finding {
  kind: 'open' | 'bed' | 'floating' | 'thinWall' | 'overhang' | 'bridge' | 'parts';
  severity: 'error' | 'warning' | 'note';
  message: string;
  /** The worst place. */
  position: Vec3;
  min: Vec3;
  max: Vec3;
  /** The way the surface looks there. */
  facing: Vec3;
  value: number;
}

export interface CheckReport {
  check: { findings: Finding[]; omitted: number };
  /** For each finding the corners of its triangles. */
  marks: Slice[];
}

export type Widget =
  | { type: 'plain' }
  | { type: 'range'; min: number | null; max: number; step: number | null }
  | { type: 'options'; options: { value: Value; label: string }[] }
  | { type: 'text'; maxLength: number }
  | { type: 'step'; step: number };

export interface Parameter {
  name: string;
  value: Value;
  description: string;
  group: string;
  widget: Widget;
  from: number;
  to: number;
}

export type NameKind = 'module' | 'function' | 'variable' | 'keyword' | 'parameter' | 'color';

export interface Analysis {
  diagnostics: { severity: 'error' | 'warning'; message: string; from: number; to: number }[];
  parameters: Parameter[];
  outline: { name: string; kind: NameKind; depth: number; from: number; to: number }[];
  folds: { from: number; to: number }[];
}

export interface ParameterInfo {
  name: string;
  default: string;
  description: string;
}

export interface Completions {
  from: number;
  to: number;
  items: { label: string; kind: NameKind; detail: string; description: string; snippet: string | null; rank: number }[];
}

export interface Hover {
  from: number;
  to: number;
  kind: NameKind;
  signature: string;
  description: string;
  parameters: ParameterInfo[];
  example: string;
  definition: { name: string; path: string; offset: number; line: number } | null;
}

export interface Signature {
  name: string;
  description: string;
  parameters: ParameterInfo[];
  active: number | null;
}

/** A replacement. Positions are those before any change of the same list. */
export interface TextEdit {
  from: number;
  to: number;
  text: string;
}

export interface FileEdits {
  path: string;
  edits: TextEdit[];
}

/** What an operation in the view would change in the code, and the model after it. */
export interface ChangeReport extends RunReport {
  scene: { parts: Part[] };
  change: FileEdits & { calls: string[] };
}

/** A call in the main file, and those that it made something with. */
export interface Call {
  /** The way to it from the call around it. */
  nodes: number[];
  from: number;
  to: number;
  line: number;
  name: string;
  arguments: string;
  children: Call[];
}

/** A call that made a part of the model. */
export interface Place {
  path: string;
  from: number;
  to: number;
  line: number;
  name: string;
}

/** Something that is drawn on a face, in the coordinates of its plane. A rectangle has two opposite corners. */
export type Shape =
  | { kind: 'rectangle'; from: [number, number]; to: [number, number] }
  | { kind: 'circle'; center: [number, number]; radius: number }
  | { kind: 'polygon'; points: [number, number][] };

/** A number in the code that can be changed by dragging. */
export interface Handle {
  name: string;
  value: number;
  at: Vec3;
  /** Displacement per unit, or the oriented normal of a rotation ring. */
  along: Vec3;
}

/** A call, and what can be changed about the object that it makes. */
export interface Made {
  place: Place;
  /** How many of the `nodes` of the selection lead to it. */
  depth: number;
  /** The corners of a box around it. Each bit of the index stands for an axis. */
  corners: Vec3[];
  /** Along X, Y and Z. There are none if the call is in another file than the one that runs. */
  moves: Handle[];
  /** For transforms, sizes holds angles or scale factors. */
  transform: 'rotate' | 'scale' | 'resize' | null;
  sizes: Handle[];
  automatic: string[];
  /** Sizes that are formulas, with their code. */
  computed: [name: string, code: string][];
}

/** The calls that made a part of the model, the outermost first. */
export interface Selection {
  nodes: number[];
  parts: Made[];
}

/** The answer after a change also has the same selection in the new code. */
export interface AdjustReport extends ChangeReport {
  selection: Selection;
  depth: number;
}

/** Where a name is used. Lines count from 1, columns from 0. */
export interface References {
  name: string;
  /** `text` is a part of the line, in which the name begins at `at`. */
  places: { path: string; line: number; column: number; text: string; at: number; definition: boolean }[];
}

export interface ReferenceEntry {
  name: string;
  kind: NameKind;
  group: string;
  signature: string;
  description: string;
  parameters: ParameterInfo[];
  example: string;
}

export interface RunSettings {
  overrides: [name: string, source: string][];
  preview: boolean;
  time?: number;
  view?: { rotation: Vec3; target: Vec3; distance: number; angle: number };
}

export interface EngineReply<T> {
  json: T;
  data: ArrayBuffer;
}

export class Cancelled extends Error {}

/** The engine. Paths are relative to the open project; libraries are below `/libraries`. */
export interface EngineHost {
  /** Makes unsaved text visible to the engine. `undefined` returns to the saved file. */
  setText(path: string, text: string | undefined): void;
  /** Questions from the editor. They are answered while a model is running. */
  ask<T>(request: { op: string } & Record<string, unknown>): Promise<T>;
  /** Runs a model. Only one runs at a time. Rejects with `Cancelled` after `cancel()`. */
  run<T>(request: { op: string } & Record<string, unknown>): Promise<EngineReply<T>>;
  cancel(): void;
}

export type FileData = Record<string, Uint8Array>;

/** A folder of files with paths such as `parts/lid.scad`. */
export interface Project {
  id: string;
  name: string;
  /** Makes this the project that the engine works on. */
  show(): Promise<void>;
  list(): Promise<string[]>;
  read(path: string): Promise<Uint8Array>;
  write(path: string, data: Uint8Array): Promise<void>;
  remove(path: string): Promise<void>;
  rename(from: string, to: string): Promise<void>;
  /** Calls back when files change outside the app. Returns a function that stops this. */
  watch(changed: (paths: string[]) => void): () => void;
}

export interface ProjectInfo {
  id: string;
  name: string;
  /** Milliseconds since 1970. */
  modified: number;
  /** Shown to tell projects with the same name apart. */
  location?: string;
}

export interface Host {
  platform: 'web' | 'desktop';
  /** Changes are stored as they are typed, so there is nothing to save by hand. */
  autosaves: boolean;
  engine: EngineHost;
  projects(): Promise<ProjectInfo[]>;
  open(id: string): Promise<Project>;
  /** Asks where to put it if the platform has folders. `undefined` when the user backs out. */
  create(name: string, files: FileData, example?: boolean): Promise<Project | undefined>;
  pickScad?(): Promise<{ project: Project; file: string } | undefined>;
  pick?(): Promise<Project | undefined>;
  renameProject?(id: string, name: string): Promise<void>;
  forget(id: string): Promise<void>;
  /** Hands a file to the user. Returns whether it was saved. */
  save(name: string, data: Uint8Array<ArrayBuffer> | ArrayBuffer): Promise<boolean>;
  libraries(): Promise<string[]>;
  addLibrary(name: string, files: FileData): Promise<void>;
  removeLibrary(name: string): Promise<void>;
  /** A file or folder that the app was started with. */
  initial?(): Promise<{ project: Project; file?: string } | undefined>;
  /** Asks before the window closes. */
  onClose?(mayClose: () => Promise<boolean>): void;
  /** The program that AI assistants can start to work on a project. */
  assistantProgram?(): Promise<string>;
}
