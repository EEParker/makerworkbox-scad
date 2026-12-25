import { findReferences, formatFile, renameSymbol } from './editor/changes.ts';
import { decode, fileName, isSource, isText, packLink, zip } from './lib/files.ts';
import type { Finding } from './host/types.ts';
import {
  attempt,
  changeSettings,
  checkModel,
  embedded,
  exportModel,
  mainFile,
  mayLeave,
  newFile,
  notify,
  runModel,
  saveAll,
  showProject,
  stopRun,
  useApp,
} from './store.ts';

export interface Command {
  id: string;
  title: string;
  /** Like `Ctrl+Shift+P`. `Ctrl` also stands for the command key on a Mac. */
  shortcut?: string;
  run(): unknown;
  available?(): boolean;
}

const { getState: get, setState: set } = useApp;

/** Actions of the viewport, which only exist while it is shown. */
export const viewportActions: {
  fit?: () => void;
  picture?: () => Promise<ArrayBuffer>;
  show?: (finding: Finding) => void;
} = {};

export function modelFormats(): string[] {
  const dimensions = get().run.report?.summary?.dimensions;
  return dimensions === 2 ? ['svg', 'dxf', 'csg'] : ['stl', '3mf', 'step', 'obj', 'off', 'amf', 'csg'];
}

async function exportPicture() {
  if (!viewportActions.picture) throw Error('Show the model first.');
  const name = fileName(mainFile() ?? 'model').replace(/\.scad$/i, '') + '.png';
  if (await get().host.save(name, await viewportActions.picture())) notify(`Exported ${name}`);
}

/** Packs the project's files into a ZIP archive. */
async function exportProject() {
  const { project, files, host } = get();
  if (!project) return;
  await saveAll();
  // Without them the archive would not contain what is on the screen.
  if (Object.values(get().open).some((file) => file.dirty)) return;
  const entries = await Promise.all(files.map(async (path) => [path, await project.read(path)] as const));
  if (await host.save(`${project.name}.zip`, zip(Object.fromEntries(entries)))) notify(`Saved ${project.name}.zip`);
}

/** A link that contains the text files of the project. */
export async function shareLink() {
  const { project, files, open, overrides } = get();
  const main = mainFile();
  if (!project || !main) throw Error('Open a .scad file first.');
  const texts: Record<string, string> = {};
  for (const path of files.filter(isText)) texts[path] = open[path]?.text ?? decode(await project.read(path));
  const shared = { name: project.name, main, files: texts, overrides: overrides[main] };
  return { hash: packLink(shared), leftOut: files.filter((path) => !isText(path)) };
}

async function pickFolder() {
  if (!(await mayLeave())) return;
  const project = await get().host.pick?.();
  if (project) await showProject(project);
}

const toggle =
  (
    key:
      'showSidebar' | 'showConsole' | 'showParameters' | 'orthographic' | 'wireframe' | 'edges' | 'grid' | 'axes' | 'autoRun' | 'wrapLines',
  ) =>
  () =>
    changeSettings({ [key]: !get().settings[key] });
const isStandalone = () => embedded === undefined;
const hasModel = () => mainFile() !== undefined;
const editsSource = () => isSource(get().current ?? '');
const isDesktop = () => get().host.platform === 'desktop';

export const commands: Command[] = [
  { id: 'preview', title: 'Preview', shortcut: 'F5', run: () => runModel('preview'), available: hasModel },
  { id: 'render', title: 'Render at full quality', shortcut: 'F6', run: () => runModel('render'), available: hasModel },
  { id: 'stop', title: 'Stop', shortcut: 'Shift+F5', run: stopRun, available: () => get().run.status === 'running' },
  { id: 'export', title: 'Export', shortcut: 'F7', run: () => exportModel(modelFormats()[0]!), available: hasModel },
  ...['stl', '3mf', 'step', 'obj', 'off', 'amf', 'svg', 'dxf', 'csg'].map((format) => ({
    id: 'export-' + format,
    title: `Export ${format.toUpperCase()}`,
    run: () => exportModel(format),
    available: () => hasModel() && modelFormats().includes(format),
  })),
  {
    id: 'export-picture',
    title: 'Export a picture of the view',
    run: exportPicture,
    available: () => viewportActions.picture !== undefined,
  },
  { id: 'check', title: 'Check for printing', run: checkModel, available: hasModel },
  { id: 'save', title: 'Save', shortcut: 'Ctrl+S', run: saveAll },
  { id: 'format', title: 'Format', shortcut: 'Shift+Alt+F', run: formatFile, available: editsSource },
  { id: 'rename', title: 'Rename the name at the cursor', shortcut: 'F2', run: renameSymbol, available: editsSource },
  {
    id: 'references',
    title: 'Find where the name at the cursor is used',
    shortcut: 'Shift+F12',
    run: findReferences,
    available: editsSource,
  },
  { id: 'new-file', title: 'New file', run: newFile },
  {
    id: 'projects',
    title: 'Open or create a project',
    shortcut: 'Ctrl+O',
    run: () => set({ dialog: 'projects' }),
    available: isStandalone,
  },
  {
    id: 'open-scad',
    title: 'Open SCAD file…',
    shortcut: 'Ctrl+Shift+O',
    available: isDesktop,
    run: async () => {
      if (!(await mayLeave())) return;
      const picked = await get().host.pickScad?.();
      if (picked) await showProject(picked.project, picked.file);
    },
  },
  { id: 'open-folder', title: 'Open a folder', run: pickFolder, available: isDesktop },
  { id: 'export-project', title: 'Save the project as ZIP', run: exportProject },
  { id: 'examples', title: 'Examples', run: () => set({ dialog: 'examples' }), available: isStandalone },
  { id: 'reference', title: 'Language reference', shortcut: 'F1', run: () => set({ dialog: 'reference' }) },
  { id: 'libraries', title: 'Libraries', run: () => set({ dialog: 'libraries' }), available: isStandalone },
  { id: 'assistant', title: 'Connect an AI assistant', run: () => set({ dialog: 'assistant' }), available: isDesktop },
  { id: 'share', title: 'Share a link', run: () => set({ dialog: 'share' }), available: () => isStandalone() && hasModel() },
  { id: 'settings', title: 'Settings', shortcut: 'Ctrl+,', run: () => set({ dialog: 'settings' }) },
  { id: 'commands', title: 'All commands', shortcut: 'Ctrl+Shift+P', run: () => set({ dialog: 'commands' }) },
  { id: 'fit', title: 'Show the whole model', shortcut: 'Ctrl+0', run: () => viewportActions.fit?.() },
  { id: 'sidebar', title: 'Show or hide the files', shortcut: 'Ctrl+B', run: toggle('showSidebar') },
  { id: 'console', title: 'Show or hide the console', shortcut: 'Ctrl+J', run: toggle('showConsole') },
  { id: 'parameters', title: 'Show or hide the parameters', run: toggle('showParameters') },
  { id: 'orthographic', title: 'Switch perspective on or off', run: toggle('orthographic') },
  { id: 'wireframe', title: 'Switch wireframe on or off', run: toggle('wireframe') },
  { id: 'edges', title: 'Show or hide edges', run: toggle('edges') },
  { id: 'grid', title: 'Show or hide the grid', run: toggle('grid') },
  { id: 'axes', title: 'Show or hide the axes', run: toggle('axes') },
  { id: 'auto-run', title: 'Switch running while typing on or off', run: toggle('autoRun') },
  { id: 'wrap-lines', title: 'Switch wrapping of long lines on or off', run: toggle('wrapLines') },
];

export const isAvailable = (command: Command) => command.available?.() ?? true;

export function execute(id: string) {
  const command = commands.find((command) => command.id === id);
  if (command && isAvailable(command)) void attempt(command.run);
}

/** The tooltip of a button: what it does and its shortcut. */
export function tip(id: string) {
  const { title, shortcut } = commands.find((command) => command.id === id)!;
  return shortcut ? `${title} (${shortcut})` : title;
}

export function handleKey(event: KeyboardEvent) {
  // On a Mac, Alt turns letters into other characters.
  const letter = event.altKey && !/^[a-z]$/i.test(event.key) ? /^Key(.)$/.exec(event.code)?.[1] : undefined;
  const key = letter ?? (event.key.length === 1 ? event.key.toUpperCase() : event.key);
  const modifiers = [(event.ctrlKey || event.metaKey) && 'Ctrl', event.shiftKey && 'Shift', event.altKey && 'Alt'].filter(Boolean);
  const pressed = [...modifiers, key].join('+');
  const command = commands.find((command) => command.shortcut === pressed);
  if (!command) return;
  event.preventDefault();
  if ((get().dialog || get().question) && command.id !== 'save') return;
  execute(command.id);
}
