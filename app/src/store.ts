import { create } from 'zustand';
import { applyEdits, decodeExactly, encode, fileName, freeName, isSource, isText } from './lib/files.ts';
import { active } from './lib/values.ts';
import {
  Cancelled,
  type Analysis,
  type CheckReport,
  type EngineReply,
  type FileData,
  type FileEdits,
  type Host,
  type Finding,
  type LogLine,
  type Overrides,
  type Printer,
  type Project,
  type References,
  type RunReport,
} from './host/types.ts';

export interface OpenFile {
  text: string;
  /** The file on disk, as far as this app knows. */
  stored: string;
  /** Differs from the stored file. */
  dirty: boolean;
  /** Changed on disk while there are unsaved changes here. */
  conflict: boolean;
  /** Lines end with CR LF in the file. In the app they end with LF. */
  crlf: boolean;
}

/** Goes to a place in the editor. A new object is a new request. */
export interface Target {
  path: string;
  /** Position in the text, or a line counted from 1. */
  offset?: number;
  line?: number;
  /** Characters before the place in its line. */
  column?: number;
}

export interface Notice {
  id: number;
  text: string;
  kind: 'info' | 'error';
}

/** Something the user has to decide or type before the app goes on. */
export interface Question {
  details?: string;
  text: string;
  /** What the button says. */
  action: string;
  danger?: boolean;
  /** Asks for text, starting with this. */
  initial?: string;
  /** Asks to choose one of these. */
  options?: string[];
  /** Called with the text, or with `undefined` when the user backs out. */
  answer(text: string | undefined): void;
}

export interface Settings {
  theme: 'system' | 'light' | 'dark';
  autoRun: boolean;
  fontSize: number;
  wrapLines: boolean;
  followCode: boolean;
  orthographic: boolean;
  wireframe: boolean;
  edges: boolean;
  grid: boolean;
  axes: boolean;
  modelColor: string;
  zoomSpeed: number;
  showSidebar: boolean;
  showConsole: boolean;
  showParameters: boolean;
  sidebarWidth: number;
  editorShare: number;
  consoleHeight: number;
  parametersWidth: number;
  showCheck: boolean;
  checkHeight: number;
  printer: Printer;
}

export const defaultSettings: Settings = {
  theme: 'system',
  autoRun: true,
  fontSize: 13,
  wrapLines: false,
  followCode: true,
  orthographic: false,
  wireframe: false,
  edges: true,
  grid: true,
  axes: true,
  modelColor: '#d6a93c',
  zoomSpeed: 1,
  showSidebar: true,
  showConsole: true,
  showParameters: true,
  sidebarWidth: 220,
  editorShare: 0.42,
  consoleHeight: 150,
  parametersWidth: 270,
  showCheck: false,
  checkHeight: 210,
  printer: { nozzle: 0.4, wall: 0.8, angle: 45, bed: [220, 220, 250] },
};

export type Mode = 'preview' | 'render';

export interface RunState {
  status: 'idle' | 'running' | 'done' | 'failed';
  mode: Mode;
  /** The file that was run. */
  path?: string;
  report?: RunReport;
  /** Operations hidden in this preview only. */
  hidden?: number[][];
  data?: ArrayBuffer;
  milliseconds?: number;
  startedAt?: number;
  /** The run itself broke down, as opposed to errors in the program. */
  problem?: string;
  /** The count of changes to the model when it was run. */
  version?: number;
}

/** A search for what makes the model hard to print. */
export interface CheckState {
  status: 'running' | 'done' | 'failed';
  findings: Finding[];
  /** Findings that are not listed because there are too many. */
  omitted: number;
  /** For each finding the corners of its triangles. */
  marks: Float32Array[];
  selected?: number;
  /** The model or the printer changed since. */
  outdated: boolean;
  problem?: string;
}

interface State {
  host: Host;
  project?: Project;
  /** All files of the project. */
  files: string[];
  open: Record<string, OpenFile>;
  tabs: string[];
  current?: string;
  /** The file to run when it is not the current one. */
  pinned?: string;
  analysis: Record<string, Analysis>;
  overrides: Record<string, Overrides>;
  run: RunState;
  /** What the last export said about its file, until the model changes. */
  exported: LogLine[];
  check?: CheckState;
  time: number;
  target?: Target;
  availableUpdate?: string;
  notices: Notice[];
  dialog?: 'projects' | 'examples' | 'libraries' | 'settings' | 'reference' | 'share' | 'commands' | 'assistant' | 'places';
  /** What the dialog with places shows. */
  references?: References;
  question?: Question;
  phonePane: 'code' | 'model' | 'parameters';
  /** The call that is selected, as the way to it in the model. */
  selected?: { nodes: number[]; by: 'code' | 'outline' | 'view' };
  /** The last call that the view was asked to select. A new object is a new request. */
  wanted?: { nodes: number[]; by: 'code' | 'outline' };
  /** What the page around the app can do with a model. */
  pageActions: { label: string; run(): Promise<void> }[];
  settings: Settings;
}

const settingsKey = 'makerworkbox-scad settings';
const sessionKey = (id: string) => 'makerworkbox-scad session ' + id;
const unsavedKey = (id: string) => 'makerworkbox-scad unsaved ' + id;
const lastProjectKey = 'makerworkbox-scad last project';

const embed = new URLSearchParams(location.search).get('embed') ?? undefined;

/** Part of a site: projects stay in the browser as usual, and a page of the same site can open models and add actions. */
export const isGuest = embed === 'site' && window.parent !== window;

/** Inside another page nothing is stored: that page decides what is shown. */
export const embedded = embed === 'site' ? undefined : embed;

function stored<T extends object>(key: string, fallback: T): T {
  if (embedded !== undefined) return fallback;
  try {
    return { ...fallback, ...JSON.parse(localStorage.getItem(key) ?? '{}') };
  } catch {
    return fallback;
  }
}

function remember(key: string, value: unknown) {
  if (embedded !== undefined) return;
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Storage can be full or switched off. The app works without it.
  }
}

export const useApp = create<State>(() => ({
  host: undefined as unknown as Host,
  files: [],
  open: {},
  tabs: [],
  analysis: {},
  overrides: {},
  run: { status: 'idle', mode: 'preview' },
  exported: [],
  pageActions: [],
  time: 0,
  notices: [],
  phonePane: 'code',
  settings: stored(settingsKey, defaultSettings),
}));

const { getState: get, setState: set } = useApp;

/** The camera of the viewport, for `$vpr` and its relatives. The viewport fills this in. */
export const camera: {
  read?: () => { rotation: [number, number, number]; target: [number, number, number]; distance: number; angle: number };
} = {};

export function changeSettings(change: Partial<Settings>) {
  const settings = { ...get().settings, ...change };
  set({ settings });
  remember(settingsKey, settings);
}

let nextNotice = 1;
export function notify(text: string, kind: Notice['kind'] = 'info') {
  const notice = { id: nextNotice++, text, kind };
  set({ notices: [...get().notices.slice(-3), notice] });
  setTimeout(() => dismiss(notice.id), kind === 'error' ? 12_000 : 4000);
}
export const dismiss = (id: number) => set({ notices: get().notices.filter((notice) => notice.id !== id) });

/** Runs an action and shows what went wrong. */
export async function attempt(action: () => Promise<unknown> | unknown) {
  try {
    await action();
  } catch (error) {
    notify(error instanceof Error ? error.message : String(error), 'error');
  }
}

export function ask(question: Omit<Question, 'answer'>) {
  return new Promise<string | undefined>((resolve) => {
    // A second question replaces the first, which counts as backing out of it.
    get().question?.answer(undefined);
    const answer = (text: string | undefined) => {
      set({ question: undefined });
      resolve(text?.trim());
    };
    set({ question: { ...question, answer } });
  });
}

export const confirmed = async (text: string, action: string) => (await ask({ text, action, danger: true })) !== undefined;

/** The file that running and exporting use. */
export const mainFile = (state = get()) => state.pinned ?? (state.current && isSource(state.current) ? state.current : undefined);

export const goTo = (target: Target) =>
  attempt(async () => {
    await openFile(target.path);
    set({ target, phonePane: 'code' });
  });

// Projects

function forget(key: string) {
  if (embedded !== undefined) return;
  try {
    localStorage.removeItem(key);
  } catch {
    // See `remember`.
  }
}

/** Text that could not be saved before the page was closed, and what was stored then. */
type Unsaved = Record<string, { text: string; stored: string }>;

async function recover(project: Project) {
  const unsaved = Object.entries(stored<Unsaved>(unsavedKey(project.id), {}));
  if (!unsaved.length) return;
  const files = await project.list();
  for (const [path, { text, stored }] of unsaved) {
    const current = files.includes(path) ? decodeExactly(await project.read(path)) : undefined;
    if (current === text) continue;
    // If it was changed elsewhere in the meantime, both versions are kept.
    const name = current === undefined || current === stored ? path : freeName(path, files);
    await project.write(name, encode(text));
    if (name !== path) notify(`Changes to ${fileName(path)} that were not saved are now in ${fileName(name)}.`);
  }
  forget(unsavedKey(project.id));
}

function rememberSession() {
  const { project, tabs, current, pinned, overrides } = get();
  if (project) remember(sessionKey(project.id), { tabs, current, pinned, overrides });
}

let stopWatching: (() => void) | undefined;

export async function showProject(project: Project, wanted?: string) {
  stopWatching?.();
  clearTimeout(runTimer);
  get().host.engine.cancel();
  await recover(project);
  await project.show();
  const files = await project.list();
  const session = stored<Partial<Pick<State, 'tabs' | 'current' | 'pinned' | 'overrides'>>>(sessionKey(project.id), {});
  const exists = (path: string | undefined) => path !== undefined && files.includes(path);
  const sources = files.filter(isSource);
  const current = [wanted, session.current, sources.find((path) => !path.includes('/')), sources[0]].find(exists);
  const tabs = [...new Set([...(session.tabs ?? []).filter(exists), ...(current ? [current] : [])])];
  set({
    project,
    files,
    open: {},
    tabs,
    current: undefined,
    pinned: exists(session.pinned) ? session.pinned : undefined,
    analysis: {},
    overrides: session.overrides ?? {},
    run: { status: 'idle', mode: 'preview' },
    exported: [],
    selected: undefined,
    wanted: undefined,
    check: undefined,
    dialog: undefined,
    time: 0,
  });
  remember(lastProjectKey, { id: project.id });
  document.title = `${project.name} – makerworkbox-scad`;
  stopWatching = project.watch((paths) => void attempt(() => filesChanged(paths)));
  if (current) await openFile(current);
}

export const lastProject = () => stored<{ id?: string }>(lastProjectKey, {}).id;

/** Whether nothing would be lost by leaving the project. */
export async function mayLeave() {
  await flush();
  const { open } = get();
  const unsaved = Object.keys(open).filter((path) => open[path]!.dirty);
  return !unsaved.length || (await confirmed(`Discard the changes to ${unsaved.map(fileName).join(', ')}?`, 'Discard'));
}

export async function createProject(name: string, files: FileData, wanted?: string, example = false) {
  if (!(await mayLeave())) return;
  const project = await get().host.create(name, files, example);
  if (project) await showProject(project, wanted);
}

export async function openProject(id: string) {
  if (!(await mayLeave())) return;
  await showProject(await get().host.open(id));
}

/** Reacts to files that another program changed. */
async function filesChanged(paths: string[]) {
  const { project } = get();
  if (!project) return;
  const files = await project.list();
  set({ files });
  let changed = false;
  for (const path of paths) {
    if (!get().open[path] || !files.includes(path)) {
      // The text of a file that was deleted stays in the editor, from where it can be saved again.
      replaceOpen(path, { dirty: true });
      changed = true;
      continue;
    }
    const read = await readText(path);
    const { stored } = read;
    // More may have been typed while the file was read.
    const file = get().open[path];
    // Files that this app wrote are reported too.
    if (!file || stored === file.stored) continue;
    changed = true;
    if (stored === file.text) replaceOpen(path, { stored, dirty: false, conflict: false });
    else if (file.dirty) replaceOpen(path, { stored, conflict: true });
    else showStored(path, read);
  }
  if (changed) scheduleRun();
}

// Files

function replaceOpen(path: string, change: Partial<OpenFile>) {
  const { open } = get();
  const file = open[path];
  if (file) set({ open: { ...open, [path]: { ...file, ...change } } });
}

/** Lets the engine use the stored file, unless its line ends would move all positions. */
function useStoredText(path: string) {
  const file = get().open[path];
  get().host.engine.setText(path, file?.crlf ? file.text : undefined);
}

type StoredText = Pick<OpenFile, 'text' | 'stored' | 'crlf'>;

function textOf(data: Uint8Array): StoredText {
  const text = decodeExactly(data);
  const lines = text.replaceAll('\r\n', '\n');
  return { text: lines, stored: lines, crlf: text.includes('\r\n') };
}

const readText = async (path: string) => textOf(await get().project!.read(path));

function showStored(path: string, read: StoredText) {
  replaceOpen(path, { ...read, dirty: false, conflict: false });
  useStoredText(path);
  if (isSource(path)) void analyze(path);
}

/** Shows the stored text instead of the text in the editor. */
export async function reload(path: string) {
  showStored(path, await readText(path));
  scheduleRun(0);
}

/**
 * The text of a file as the editor has it, and what turns the positions that the engine counts into positions
 * there. The engine reads the stored text of a closed file, where a line end can have two characters.
 */
export async function textForEditor(path: string) {
  const file = get().open[path];
  if (file) return { text: file.text, position: (offset: number) => offset };
  const stored = decodeExactly(await get().project!.read(path));
  const position = (offset: number) => stored.slice(0, offset).replaceAll('\r\n', '\n').length;
  return { text: stored.replaceAll('\r\n', '\n'), position };
}

export async function openFile(path: string) {
  const { project, open, tabs, files } = get();
  if (!project || !files.includes(path) || !isText(path)) return;
  if (!open[path]) {
    const file = { ...(await readText(path)), dirty: false, conflict: false };
    set({ open: { ...get().open, [path]: file } });
    if (file.crlf) useStoredText(path);
  }
  set({ current: path, tabs: tabs.includes(path) ? tabs : [...tabs, path] });
  rememberSession();
  if (isSource(path)) await analyze(path);
  scheduleRun(0, false);
}

export async function closeTab(path: string) {
  await flush();
  const { tabs, current, open, host } = get();
  if (open[path]?.dirty && !(await confirmed(`Discard the changes to ${fileName(path)}?`, 'Discard'))) return;
  if (open[path]?.dirty) changes++;
  host.engine.setText(path, undefined);
  const index = tabs.indexOf(path);
  const left = tabs.filter((tab) => tab !== path);
  const { [path]: _, ...rest } = get().open;
  set({ tabs: left, open: rest });
  const next = left[Math.min(index, left.length - 1)];
  if (current === path) {
    if (next) await openFile(next);
    else set({ current: undefined });
  }
  rememberSession();
}

let saveTimer: ReturnType<typeof setTimeout> | undefined;

export function edit(path: string, text: string) {
  const { open, host } = get();
  if (open[path]?.text === text) return;
  replaceOpen(path, { text, dirty: true });
  host.engine.setText(path, text);
  if (host.autosaves) {
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => void flush(), 500);
  }
  if (isSource(path)) void analyze(path);
  scheduleRun();
}

/**
 * Applies changes to several files, all or none. Files that were closed are opened, so that the
 * changes can be seen before they are saved. `inEditor` changes a file that is on the screen and
 * returns whether it was that.
 */
export async function editFiles(changes: FileEdits[], replaced: string, inEditor: (file: FileEdits) => boolean) {
  const read: Record<string, Uint8Array> = {};
  for (const { path } of changes) if (!get().open[path]) read[path] = await get().project!.read(path);
  const { open, tabs } = get();
  const added = Object.fromEntries(
    Object.entries(read)
      .filter(([path]) => !open[path])
      .map(([path, data]) => [path, { ...textOf(data), dirty: false, conflict: false }]),
  );
  const files = { ...open, ...added };
  const texts = changes.map((change) => {
    const { path, edits } = change;
    // The engine read the stored text of a closed file, where a line end can have two characters.
    const text = added[path] ? decodeExactly(read[path]!) : files[path]!.text;
    if (edits.some(({ from, to }) => text.slice(from, to) !== replaced)) throw Error(`${path} has changed in the meantime. Try again.`);
    return { change, text: applyEdits(text, edits).replaceAll('\r\n', '\n') };
  });
  set({ open: files, tabs: [...tabs, ...Object.keys(added)] });
  for (const { change, text } of texts) if (!inEditor(change)) edit(change.path, text);
  rememberSession();
}

/** The text with the line ends that the file had. */
const toStore = (file: OpenFile) => (file.crlf ? file.text.replaceAll('\n', '\r\n') : file.text);

/** What was stored before the writes that are going on now. */
const replacing = new Map<string, string>();

/**
 * Asks first when that would undo a change by another program, unless `replace` is set.
 * Returns whether the file was saved.
 */
export async function save(path: string, replace = false) {
  const { project, open, files } = get();
  const file = open[path];
  if (!project || !file) return false;
  if (
    file.conflict &&
    !replace &&
    !(await confirmed(`Another program changed ${fileName(path)}. Replace its version with yours?`, 'Replace'))
  )
    return false;
  // Known before it is written, so that the change is not taken for that of another program.
  replacing.set(path, file.stored);
  replaceOpen(path, { stored: file.text });
  try {
    await project.write(path, encode(toStore(file)));
  } catch (error) {
    replaceOpen(path, { stored: file.stored });
    throw error;
  } finally {
    replacing.delete(path);
  }
  // More may have been typed while the file was written.
  const unchanged = get().open[path]?.text === file.text;
  if (unchanged) {
    replaceOpen(path, { dirty: false, conflict: false });
    useStoredText(path);
  }
  if (!files.includes(path)) set({ files: await project.list() });
  return true;
}

/** Stores pending changes where the app saves by itself. */
async function flush() {
  clearTimeout(saveTimer);
  const { host, open } = get();
  if (!host.autosaves) return;
  await attempt(async () => {
    for (const path of Object.keys(open)) if (get().open[path]?.dirty) await save(path);
  });
}

export const saveAll = () =>
  attempt(async () => {
    const { open } = get();
    for (const path of Object.keys(open)) if (open[path]!.dirty) await save(path);
  });

export async function addFiles(added: FileData, show?: string) {
  const { project } = get();
  if (!project) return;
  for (const [path, data] of Object.entries(added)) {
    // Shown first, so that nothing is lost that is typed while the file is written.
    if (get().open[path]) showStored(path, textOf(data));
    await project.write(path, data);
  }
  set({ files: await project.list() });
  if (show) await openFile(show);
  else scheduleRun(0);
}

export async function renameFile(from: string, to: string) {
  await flush();
  const { project, files } = get();
  if (!project || from === to) return;
  if (files.includes(to)) throw Error(`There is already a file '${to}'.`);
  if (get().open[from]?.dirty && !(await save(from))) return;
  await project.rename(from, to);
  const move = <T>(record: Record<string, T>) =>
    Object.fromEntries(Object.entries(record).map(([path, value]) => [path === from ? to : path, value]));
  const renamed = await project.list();
  // Read last, because more may have been typed in the meantime.
  const state = get();
  set({
    files: renamed,
    open: move(state.open),
    analysis: move(state.analysis),
    overrides: move(state.overrides),
    tabs: state.tabs.map((tab) => (tab === from ? to : tab)),
    current: state.current === from ? to : state.current,
    pinned: state.pinned === from ? to : state.pinned,
  });
  rememberSession();
  scheduleRun(0);
}

export async function removeFile(path: string) {
  const { project, open } = get();
  if (!project) return;
  if (open[path]) {
    replaceOpen(path, { dirty: false });
    await closeTab(path);
  }
  await project.remove(path);
  set({ files: await project.list(), pinned: get().pinned === path ? undefined : get().pinned });
  scheduleRun(0);
}

export function pin(path: string | undefined) {
  set({ pinned: path });
  rememberSession();
  if (path) void analyze(path);
  scheduleRun(0, false);
}

export async function newFile() {
  const name = freeName('untitled.scad', get().files);
  await addFiles({ [name]: encode('') }, name);
}

// Engine

let analysisNumber = 0;
const latestAnalysis: Record<string, number> = {};

async function analyze(path: string) {
  const number = (latestAnalysis[path] = ++analysisNumber);
  const analysis = await get()
    .host.engine.ask<Analysis>({ op: 'analyze', path })
    .catch(() => undefined);
  // An answer about older text would put marks in the wrong places.
  if (analysis && latestAnalysis[path] === number) set({ analysis: { ...get().analysis, [path]: analysis } });
}

let runTimer: ReturnType<typeof setTimeout> | undefined;
/** Something changed during a run, so that another one is needed. */
let stale = false;

/** Longest time to let an outdated run finish. Finished runs make later ones faster. */
const PATIENCE = 1500;

/** Counts what can change the model. */
let changes = 0;

/** Reacts to a change of the model, or of the file that is run, and runs it soon if the user wants that. */
export function scheduleRun(delay = 350, isChanged = true) {
  if (isChanged) changes++;
  outdateCheck();
  if (get().exported.length) set({ exported: [] });
  runSoon(delay);
}

function runSoon(delay: number) {
  if (!get().settings.autoRun) return;
  clearTimeout(runTimer);
  runTimer = setTimeout(() => {
    const { run } = get();
    if (run.status !== 'running') return void runModel('preview');
    stale = true;
    const left = PATIENCE - (performance.now() - run.startedAt!);
    if (left <= 0) get().host.engine.cancel();
    else runTimer = setTimeout(() => stale && get().host.engine.cancel(), left);
  }, delay);
}

function runRequest(path: string, mode: Mode) {
  const { overrides, analysis, time } = get();
  return {
    path,
    overrides: active(overrides[path] ?? {}, analysis[path]?.parameters ?? []),
    preview: mode === 'preview',
    time,
    view: camera.read?.(),
  };
}

/** Resolves to the new state, or to nothing when it was stopped or another run took over. */
export async function runModel(mode: Mode, visibility?: number[][]): Promise<RunState | undefined> {
  const { host, analysis } = get();
  const path = mainFile();
  if (!path) return;
  clearTimeout(runTimer);
  if (get().run.status === 'running' || get().check?.status === 'running' || asking) host.engine.cancel();
  if (!analysis[path]) await analyze(path);
  const startedAt = performance.now();
  const version = changes;
  const previous = get().run;
  const hidden =
    visibility ??
    (mode === 'preview' && previous.mode === mode && previous.version === version && previous.path === path ? previous.hidden : undefined);
  const mine: RunState = { ...previous, status: 'running', mode, startedAt, problem: undefined };
  stale = false;
  set({ run: mine });
  let next: RunState;
  let isStopped = false;
  try {
    const reply: EngineReply<RunReport> = await host.engine.run({ op: 'render', ...runRequest(path, mode), hidden });
    next = {
      status: reply.json.ok ? 'done' : 'failed',
      mode,
      path,
      report: reply.json,
      hidden,
      data: reply.data,
      milliseconds: performance.now() - startedAt,
      version,
    };
  } catch (error) {
    isStopped = error instanceof Cancelled;
    if (isStopped) next = { ...previous, status: previous.report ? previous.status : 'idle' };
    else next = { status: 'failed', mode, path, problem: error instanceof Error ? error.message : String(error) };
    if (next.status === 'running') next.status = 'idle';
  }
  // A newer run took over.
  if (get().run !== mine) return;
  set({ run: next });
  if (stale) runSoon(0);
  return isStopped ? undefined : next;
}

/** The question about the model that is being answered. */
let asking: Promise<unknown> | undefined;
let questions = 0;

/**
 * Asks something about the model on the screen. The engine answers one question at a time. Of those that
 * wait, only the last is asked, and the others reject with `Cancelled`.
 */
/** Whether the model on the screen is the one of the code. */
export function isUpToDate() {
  const { run } = get();
  return run.status !== 'running' && run.path === mainFile() && run.version === changes;
}

export async function askModel<T>(request: { op: string } & Record<string, unknown>): Promise<EngineReply<T>> {
  const number = ++questions;
  while (asking) {
    await asking.catch(() => {});
    if (number !== questions) throw new Cancelled();
  }
  const { host, run, check } = get();
  const path = mainFile();
  if (!path) throw Error('Open a .scad file first.');
  if (run.status === 'running' || check?.status === 'running') throw Error('The model is not ready yet. Try again in a moment.');
  if (!isUpToDate()) throw Error('The model on the screen is older than the code. Run it first.');
  const answer = host.engine.run<T>({ ...request, ...runRequest(path, run.mode), hidden: run.hidden });
  asking = answer;
  try {
    return await answer;
  } finally {
    asking = undefined;
  }
}

function outdateCheck() {
  const { check } = get();
  if (check && !check.outdated) set({ check: { ...check, outdated: true } });
}

export function changePrinter(change: Partial<Printer>) {
  changeSettings({ printer: { ...get().settings.printer, ...change } });
  outdateCheck();
}

/** What the console shows: the messages of the last run and of the last export. */
export const messages = ({ run, exported }: State) => [...(run.report?.log ?? []), ...exported];

/** Counts the checks, because only the last one may show its result. */
let checks = 0;

/** Looks for what makes the model hard to print. Shows it at full quality, because that is what will be printed. */
export async function checkModel() {
  const path = mainFile();
  if (!path) return;
  changeSettings({ showCheck: true });
  const number = ++checks;
  const rendering = runModel('render');
  const mine: CheckState = { status: 'running', findings: [], omitted: 0, marks: [], outdated: false };
  set({ check: mine, phonePane: 'model' });
  const run = await rendering;
  if (number !== checks) return;
  if (run?.status !== 'done') {
    const problem = 'The model has errors. The console lists them.';
    set({ check: run && { ...mine, status: 'failed', problem } });
    return;
  }
  const { host, settings } = get();
  let next: CheckState | undefined;
  try {
    const request = { op: 'check', printer: settings.printer, ...runRequest(path, 'render') };
    const { json, data } = await host.engine.run<CheckReport>(request);
    next = { ...mine, ...json.check, status: 'done', marks: json.marks.map((mark) => new Float32Array(data, ...mark)) };
  } catch (error) {
    if (!(error instanceof Cancelled)) {
      next = { ...mine, status: 'failed', problem: error instanceof Error ? error.message : String(error) };
    }
  }
  // What was changed since the check began may or may not be in the result.
  if (number === checks) set({ check: next && { ...next, outdated: get().check?.outdated ?? true } });
}

export function stopRun() {
  stale = false;
  clearTimeout(runTimer);
  get().host.engine.cancel();
}

export function setTime(time: number) {
  set({ time });
  outdateCheck();
  return runModel('preview', []);
}

export function setOverrides(path: string, overrides: Overrides) {
  set({ overrides: { ...get().overrides, [path]: overrides } });
  rememberSession();
  scheduleRun(120);
}

/** The model at full quality as a file. */
export async function modelFile(format: string) {
  const { host } = get();
  const path = mainFile();
  if (!path) throw Error('Open a .scad file first.');
  if (!get().analysis[path]) await analyze(path);
  if (get().run.status === 'running') stopRun();
  const kind = format === 'stl' ? 'binstl' : format;
  const { json, data } = await host.engine.run<RunReport>({ op: 'export', format: kind, ...runRequest(path, 'render') });
  const flat = json.flat ?? 0;
  set({ exported: flat ? json.log.slice(-flat) : [] });
  return { flat, name: fileName(path).replace(/\.scad$/i, '') + '.' + format, data };
}

export async function exportModel(format: string) {
  const { name, data, flat } = await modelFile(format);
  const note = flat ? '. Some faces are flat in it. The console lists them.' : '';
  if (await get().host.save(name, data)) notify(`Exported ${name}${note}`);
}

window.addEventListener('pagehide', () => {
  const { project, open, host } = get();
  if (!project || !host.autosaves) return;
  // The page may be gone before its files are saved. What is still here next time is put back then.
  const unsaved = Object.entries(open).filter(([, file]) => file.dirty);
  if (!unsaved.length) return;
  const entry = ([path, file]: [string, OpenFile]) => [
    path,
    { text: toStore(file), stored: toStore({ ...file, text: replacing.get(path) ?? file.stored }) },
  ];
  remember(unsavedKey(project.id), Object.fromEntries(unsaved.map(entry)) satisfies Unsaved);
  void flush().then(() => {
    if (!Object.values(get().open).some((file) => file.dirty)) forget(unsavedKey(project.id));
  });
});
document.addEventListener('visibilitychange', () => document.visibilityState === 'hidden' && void flush());
