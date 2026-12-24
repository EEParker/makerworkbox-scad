import { memoryHost } from './host/memory.ts';
import type { FileData, Value } from './host/types.ts';
import { decode, encode, isText } from './lib/files.ts';
import {
  changeSettings,
  edit,
  embedded,
  isGuest,
  mainFile,
  mayLeave,
  modelFile,
  notify,
  setOverrides,
  showProject,
  useApp,
} from './store.ts';

/** What the page around the app can ask for. `docs/embedding.md` describes it. */
type Theme = 'system' | 'light' | 'dark';
type Command = { id?: unknown } & (
  | {
      type: 'open';
      files: Record<string, string | Uint8Array>;
      main?: string;
      name?: string;
      theme?: Theme;
      parameters?: Record<string, Value>;
    }
  | { type: 'theme'; theme: Theme }
  | { type: 'actions'; actions: { action: string; label: string; format: string }[] }
  | { type: 'write'; path: string; text: string }
  | { type: 'parameters'; values: Record<string, Value> }
  | { type: 'export'; format: string }
);

async function execute(command: Command, send: (message: Record<string, unknown>) => void): Promise<unknown> {
  switch (command.type) {
    case 'open': {
      const files: FileData = {};
      for (const [path, data] of Object.entries(command.files))
        files[path] = typeof data === 'string' ? encode(data) : new Uint8Array(data);
      if (command.theme) changeSettings({ theme: command.theme });
      if (!(await mayLeave())) throw Error('The open project has changes that are not saved.');
      const project = await useApp.getState().host.create(command.name ?? 'Untitled', files);
      await showProject(project!, command.main);
      const main = mainFile();
      if (command.parameters && main) setOverrides(main, command.parameters);
      return;
    }
    case 'theme':
      return changeSettings({ theme: command.theme });
    case 'actions': {
      const pageActions = command.actions.map(({ action, label, format }) => ({
        label: String(label),
        run: async () => {
          const { project } = useApp.getState();
          send({ type: 'action', action, project: project?.name, ...(await modelFile(format)) });
        },
      }));
      return useApp.setState({ pageActions });
    }
    case 'write':
      if (!useApp.getState().open[command.path]) throw Error(`The file '${command.path}' is not open.`);
      return edit(command.path, command.text);
    case 'parameters': {
      const path = mainFile();
      if (!path) throw Error('No .scad file is open.');
      return setOverrides(path, command.values);
    }
    case 'export':
      return modelFile(command.format);
    default:
      throw Error(`Unknown request '${(command as { type: unknown }).type}'.`);
  }
}

/** Lets the page around the app drive it with messages. */
export function startEmbedding() {
  // Set by the first message, so that models go to no other page than the one that sent them.
  // Projects that are stored here are only for pages of the same site.
  let origin = isGuest ? location.origin : undefined;
  const send = (message: Record<string, unknown>) =>
    origin && window.parent.postMessage({ source: 'makerworkbox-scad', ...message }, origin);

  if (embedded !== undefined) {
    const changed = (path: string, data: Uint8Array | undefined) =>
      send({ type: 'changed', path, content: data && (isText(path) ? decode(data) : data) });
    useApp.setState({ host: memoryHost(changed) });
  }
  if (window.parent === window) return notify('This address is for use inside another page.', 'error');

  // One after another, because most of them are about the project that an earlier one opened.
  let last: Promise<unknown> = Promise.resolve();
  window.addEventListener('message', (event: MessageEvent<Command>) => {
    if (event.source !== window.parent || typeof event.data?.type !== 'string') return;
    origin ??= event.origin;
    if (event.origin !== origin) return;
    const { id, type } = event.data;
    last = last
      .then(() => execute(event.data, send))
      .then(
        (result) => send({ type: 'reply', id, request: type, ok: true, ...(result as object | undefined) }),
        (error: Error) => send({ type: 'reply', id, request: type, ok: false, error: error.message }),
      );
  });
  useApp.subscribe((state, before) => {
    const { report, status } = state.run;
    if (report && report !== before.run.report) send({ type: 'model', ok: status === 'done', summary: report.summary, log: report.log });
    const path = mainFile(state);
    if (path && state.overrides[path] !== before.overrides[path]) send({ type: 'parameters', values: state.overrides[path] });
  });
  // Says only that the app is there, so any page may see it.
  window.parent.postMessage({ source: 'makerworkbox-scad', type: 'ready' }, origin ?? '*');
}
