import { Fragment, useEffect, useMemo, useRef, useState } from 'react';
import { commands, execute, isAvailable, shareLink } from '../commands.ts';
import { inserter } from '../editor/editor.tsx';
import type { FileData, ProjectInfo, ReferenceEntry } from '../host/types.ts';
import { encode, freeName, isSource, unzip, withoutTopFolder, zip } from '../lib/files.ts';
import { Folder, FolderOpen, History } from 'lucide-react';
import { examples, loadExample, origin, preview, type Example } from '../lib/examples.ts';
import { catalog, downloadLibrary, githubSource, downloadGithub } from '../lib/libraries.ts';
import {
  ask,
  attempt,
  changeSettings,
  confirmed,
  createProject,
  defaultSettings,
  embedded,
  goTo,
  notify,
  openProject,
  saveAll,
  scheduleRun,
  useApp,
  type Settings,
} from '../store.ts';
import { Dialog } from './controls.tsx';

const repository = 'github.com/MakerWorkbox/makerworkbox-scad';

const close = () => useApp.setState({ dialog: undefined });

function FilePicker({ label, accept, onPick }: { label: string; accept: string; onPick(file: File): unknown }) {
  const input = useRef<HTMLInputElement>(null);
  return (
    <>
      <button type="button" className="quiet" onClick={() => input.current!.click()}>
        {label}
      </button>
      <input
        ref={input}
        type="file"
        accept={accept}
        hidden
        onChange={(event) => {
          const file = event.target.files?.[0];
          event.target.value = '';
          if (file) void attempt(() => onPick(file));
        }}
      />
    </>
  );
}

const bytesOf = async (file: File) => new Uint8Array(await file.arrayBuffer());

function matches(query: string, ...fields: string[]) {
  const text = fields.join(' ').toLowerCase();
  return query
    .toLowerCase()
    .trim()
    .split(/\s+/)
    .every((word) => text.includes(word));
}

function Projects({ samples = false }: { samples?: boolean }) {
  const [query, setQuery] = useState('');
  const [folder, setFolder] = useState('');
  const [sort, setSort] = useState('recent');
  const [opening, setOpening] = useState(false);
  const groups = [...new Set(examples.map((example) => example.group))];
  const filtered = examples.filter((e) => (!folder || e.group === folder) && matches(query, e.title, e.group, e.file, origin(e)));
  const openExample = (example: Example) =>
    attempt(async () => {
      setOpening(true);
      try {
        await createProject(example.title, await loadExample(example, true), example.file, true);
      } finally {
        setOpening(false);
      }
    });
  const { host, project } = useApp();
  const [list, setList] = useState<ProjectInfo[]>();
  const [name, setName] = useState('');
  const refresh = () => attempt(async () => setList(await host.projects()));
  useEffect(() => void refresh(), []);
  const isDesktop = host.platform === 'desktop';
  const create = () => attempt(() => createProject(name.trim() || 'Untitled', { 'main.scad': encode('cube([20, 30, 10]);\n') }));
  const rename = (info: ProjectInfo) =>
    attempt(async () => {
      const wanted = await ask({ text: 'Name of the project', action: 'Rename', initial: info.name });
      if (!wanted) return;
      await host.renameProject!(info.id, wanted);
      if (info.id === project?.id) await openProject(info.id);
      else await refresh();
    });
  const forget = async (info: ProjectInfo) => {
    const question = isDesktop
      ? `Remove ${info.name} from this list? The files stay where they are.`
      : `Delete the project ${info.name} and its files? This cannot be undone.`;
    if (await confirmed(question, isDesktop ? 'Remove' : 'Delete')) await attempt(() => host.forget(info.id).then(refresh));
  };
  const importFile = async (file: File) => {
    const data = await bytesOf(file);
    if (isSource(file.name)) return createProject(file.name.replace(/\.scad$/i, ''), { [file.name]: data });
    const { folder, files } = withoutTopFolder(unzip(data));
    if (!Object.keys(files).some(isSource)) throw Error('The archive has no .scad files.');
    await createProject(folder ?? file.name.replace(/\.zip$/i, ''), files);
  };
  const recent = list?.filter((info) => matches(query, info.name, info.location ?? ''));
  if (sort === 'name') recent?.sort((a, b) => a.name.localeCompare(b.name));
  const browse = (examplesOnly: boolean, group = '') => {
    setQuery('');
    setFolder(group);
    useApp.setState({ dialog: examplesOnly ? 'examples' : 'projects' });
  };
  return (
    <Dialog title={samples ? 'Examples' : 'Projects'} wide onClose={close}>
      <div className="project-browser">
        <nav aria-label="Project folders">
          <button aria-pressed={!samples} onClick={() => browse(false)}>
            <History size={16} />
            Recent projects
          </button>
          <button aria-pressed={samples && !folder} onClick={() => browse(true)}>
            <FolderOpen size={16} />
            Examples<small>{examples.length}</small>
          </button>
          {groups.map((group) => (
            <button className="subfolder" key={group} aria-pressed={samples && folder === group} onClick={() => browse(true, group)}>
              <Folder size={14} />
              {group}
            </button>
          ))}
        </nav>
        <div className="browser-view">
          <div className="row">
            <input
              type="search"
              aria-label={samples ? 'Search examples' : 'Search projects'}
              placeholder={samples ? 'Search examples in ' + (folder || 'all folders') : 'Search projects by name or path'}
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.key !== 'Enter') return;
                if (samples && filtered.length === 1 && !opening) void openExample(filtered[0]!);
                if (!samples && recent?.length === 1) void attempt(() => openProject(recent[0]!.id));
              }}
            />
            {!samples && (
              <select aria-label="Sort projects" value={sort} onChange={(event) => setSort(event.target.value)}>
                <option value="recent">Recent first</option>
                <option value="name">Name A–Z</option>
              </select>
            )}
          </div>
          {samples ? (
            <>
              <div className="browser-caption">
                Examples / {folder || 'All projects'} · {filtered.length}
              </div>
              <div className="tiles" key={folder + query}>
                {filtered.map((example) => (
                  <button
                    disabled={opening}
                    key={example.file}
                    aria-label={example.title}
                    title={'Open a copy of ' + example.file}
                    onClick={() => openExample(example)}
                  >
                    <img src={preview(example)} alt="" />
                    <strong>
                      <Folder size={14} />
                      {example.title}
                    </strong>
                    <small>{example.file}</small>
                  </button>
                ))}
                {!filtered.length && <p>No matching examples.</p>}
              </div>
              <p className="note">
                {isDesktop ? 'Open a copy in Documents / Maker Workbox SCAD Examples.' : 'Open an editable copy in this browser.'} Each copy
                includes a preview and the CC0 license. Sources include OpenSCAD and Maker Workbox SCAD.
              </p>
            </>
          ) : (
            <>
              <form
                className="row"
                onSubmit={(event) => {
                  event.preventDefault();
                  void create();
                }}
              >
                <input
                  aria-label="Name of the new project"
                  placeholder="Name of a new project"
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                />
                <button className="primary">Create</button>
                <FilePicker label="Import .scad or .zip" accept=".scad,.zip" onPick={importFile} />
                {isDesktop && (
                  <button
                    type="button"
                    className="quiet"
                    onClick={() => {
                      close();
                      execute('open-folder');
                    }}
                  >
                    Open folder
                  </button>
                )}
              </form>
              <div className="browser-caption">Recent projects</div>
              <ul className="list project-results">
                {recent?.length === 0 && <li>{query ? 'No matching projects.' : 'No recent projects.'}</li>}
                {recent?.map((info) => (
                  <li key={info.id} className={info.id === project?.id ? 'selected' : undefined}>
                    <button className="main" onClick={() => attempt(() => openProject(info.id))}>
                      <strong>
                        {info.name}
                        {info.id === project?.id && <small> · Current</small>}
                      </strong>
                      <span>{info.location ?? new Date(info.modified).toLocaleString()}</span>
                    </button>
                    {host.renameProject && (
                      <button className="quiet" onClick={() => rename(info)}>
                        Rename
                      </button>
                    )}
                    {info.id !== project?.id && (
                      <button className="quiet" onClick={() => forget(info)}>
                        {isDesktop ? 'Forget' : 'Delete'}
                      </button>
                    )}
                  </li>
                ))}
              </ul>
              {!isDesktop && (
                <p className="note">
                  Projects are stored in this browser only. Save important ones as ZIP, or make a backup in the settings.
                </p>
              )}
            </>
          )}
        </div>
      </div>
    </Dialog>
  );
}

function Libraries() {
  const { host } = useApp();
  const [installed, setInstalled] = useState<string[]>([]);
  const [progress, setProgress] = useState<{ name: string; text: string }>();
  const refresh = () => attempt(async () => setInstalled(await host.libraries()));
  useEffect(() => void refresh(), []);
  const add = async (name: string, files: FileData) => {
    await host.addLibrary(name, files);
    await refresh();
    notify(`Added ${name}`);
    scheduleRun(0);
  };
  const download = (name: string, source: string) =>
    attempt(async () => {
      setProgress({ name, text: 'Starting…' });
      try {
        await add(name, await downloadLibrary(source, (done, total) => setProgress({ name, text: `${done} of ${total} files` })));
      } finally {
        setProgress(undefined);
      }
    });
  const [repo, setRepo] = useState('');
  const [revision, setRevision] = useState('');
  const [error, setError] = useState('');
  const importRepo = async () => {
    setError('');
    try {
      const { name: initial } = githubSource(repo);
      const name = (await ask({ text: 'Library folder name', initial, action: 'Add library' }))?.trim();
      if (!name) return;
      if (!/^[\w. -]+$/.test(name) || name.endsWith('.'))
        throw Error('Use letters, digits, spaces, dots, and dashes. Remove any trailing dot.');
      setProgress({ name: 'GitHub import', text: 'Connecting to GitHub…' });
      const files = await downloadGithub(repo, revision, (done, total) =>
        setProgress({ name: 'GitHub import', text: `${done} of ${total} files` }),
      );
      if ((await host.libraries()).some((folder) => folder.toLowerCase() === name.toLowerCase()))
        throw Error('This library already exists. Choose another folder name.');
      await add(name, files);
      setRepo('');
      setRevision('');
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setProgress(undefined);
    }
  };
  const importZip = async (file: File) => {
    const { folder, files } = withoutTopFolder(unzip(await bytesOf(file)));
    const suggestion = (folder ?? file.name.replace(/\.zip$/i, '')).replace(/-(master|main|v?\d[\d.]*)$/, '');
    const name = await ask({ text: 'Folder name of the library, as used in include <name/file.scad>', action: 'Add', initial: suggestion });
    if (name && /^[\w. -]+$/.test(name) && !/^\.+$/.test(name)) await add(name, files);
    else if (name) throw Error('Use letters, digits, spaces, dots and dashes for the name.');
  };
  const remove = (name: string) =>
    attempt(async () => {
      const question = `Delete the library ${name}?`;
      // OpenSCAD uses the same folder.
      const text = host.platform === 'desktop' ? question + ' OpenSCAD will not find it any more either.' : question;
      if (!(await confirmed(text, 'Delete'))) return;
      await host.removeLibrary(name);
      await refresh();
    });
  return (
    <Dialog title="Libraries" onClose={close}>
      <ul className="list">
        {catalog.map(({ name, source, description }) => (
          <li key={name}>
            <div className="main">
              <strong>{name}</strong>
              <span>{description}</span>
            </div>
            {progress?.name === name ? (
              <output>{progress.text}</output>
            ) : installed.includes(name) ? (
              <button className="quiet" onClick={() => remove(name)}>
                Remove
              </button>
            ) : (
              <button className="quiet" disabled={progress !== undefined} onClick={() => download(name, source)}>
                Add
              </button>
            )}
          </li>
        ))}
        {installed
          .filter((name) => !catalog.some((entry) => entry.name === name))
          .map((name) => (
            <li key={name}>
              <div className="main">
                <strong>{name}</strong>
              </div>
              <button className="quiet" onClick={() => remove(name)}>
                Remove
              </button>
            </li>
          ))}
      </ul>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void importRepo();
        }}
      >
        <label htmlFor="repo">Public GitHub repository</label>
        <div className="row">
          <input
            id="repo"
            placeholder="https://github.com/owner/repository"
            value={repo}
            onChange={(e) => setRepo(e.target.value)}
            required
          />
          <input
            aria-label="Branch, tag, or commit"
            placeholder="Default branch"
            value={revision}
            onChange={(e) => setRevision(e.target.value)}
          />
          <button disabled={!!progress || !repo.trim()}>Add from GitHub</button>
        </div>
        {progress?.name === 'GitHub import' && <output>{progress.text}</output>}
        {error && <p role="alert">{error}</p>}
      </form>
      <div className="row">
        <FilePicker label="Add from a ZIP file" accept=".zip" onPick={importZip} />
      </div>
      <p className="note">
        Use a library with <code>include &lt;BOSL2/std.scad&gt;</code>. Catalog downloads use jsDelivr. Repository imports download directly
        from GitHub.
      </p>
    </Dialog>
  );
}

function Reference() {
  const { host } = useApp();
  const [entries, setEntries] = useState<ReferenceEntry[]>([]);
  const [query, setQuery] = useState('');
  useEffect(() => void attempt(async () => setEntries(await host.engine.ask<ReferenceEntry[]>({ op: 'reference' }))), []);
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const found = entries.filter((entry) => {
    const text = `${entry.signature} ${entry.description} ${entry.group}`.toLowerCase();
    return words.every((word) => text.includes(word));
  });
  const insert = (example: string) => {
    close();
    inserter.insert?.(example + '\n');
  };
  return (
    <Dialog title="Language reference" wide onClose={close}>
      <input
        type="search"
        aria-label="Search the reference"
        placeholder="Search, for example: round corners"
        value={query}
        onChange={(event) => setQuery(event.target.value)}
      />
      <div className="reference">
        {[...Map.groupBy(found, (entry) => entry.group)].map(([group, members]) => (
          <section key={group}>
            <h3>{group}</h3>
            {members.map((entry) => (
              <details key={entry.kind + entry.name} open={found.length < 4}>
                <summary>
                  <code>{entry.name}</code> <span>{entry.description}</span>
                </summary>
                <code className="doc-signature">{entry.signature}</code>
                <dl className="doc-parameters">
                  {entry.parameters
                    .filter((parameter) => parameter.description)
                    .map((parameter) => (
                      <div key={parameter.name}>
                        <dt>{parameter.name}</dt>
                        <dd>{parameter.description}</dd>
                      </div>
                    ))}
                </dl>
                <div className="example">
                  <code>{entry.example}</code>
                  <button className="quiet" onClick={() => insert(entry.example)}>
                    Insert
                  </button>
                </div>
              </details>
            ))}
          </section>
        ))}
        {!found.length && entries.length > 0 && <p className="empty">Nothing found. Try another word.</p>}
      </div>
    </Dialog>
  );
}

/** Where shared links open: this page, or the public one when the app runs on the desktop. */
const linkBase = () =>
  location.protocol.startsWith('http') && location.hostname !== 'tauri.localhost' ? location.href.replace(/[?#].*$/, '') : undefined;

function Share() {
  const [link, setLink] = useState<string>();
  const [leftOut, setLeftOut] = useState<string[]>([]);
  useEffect(
    () =>
      void attempt(async () => {
        const { hash, leftOut } = await shareLink();
        setLink(`${linkBase() ?? ''}#${hash}`);
        setLeftOut(leftOut);
      }),
    [],
  );
  const copy = () =>
    attempt(async () => {
      await navigator.clipboard.writeText(link!);
      notify('Copied the link');
      close();
    });
  return (
    <Dialog title="Share a link" onClose={close}>
      <p>The link contains the project itself. Nothing is uploaded, and later changes do not reach people who have the link.</p>
      <div className="row">
        <input readOnly aria-label="Link" value={link ?? ''} onFocus={(event) => event.target.select()} />
        <button className="primary" disabled={!link} onClick={copy}>
          Copy
        </button>
      </div>
      {link && link.length > 16_000 && (
        <p className="note">
          This link is long ({link.length.toLocaleString('en')} characters). Some chat and mail programs shorten such links. A ZIP file is
          safer.
        </p>
      )}
      {leftOut.length > 0 && <p className="note">Not included, because only text fits in a link: {leftOut.join(', ')}</p>}
      {!linkBase() && <p className="note">Add this to the address where you host the web version.</p>}
    </Dialog>
  );
}

function Backup() {
  const { host } = useApp();
  const backup = () =>
    attempt(async () => {
      await saveAll();
      const all: FileData = {};
      const folders: string[] = [];
      for (const info of await host.projects()) {
        const folder = freeName(info.name.replace(/[/\\]/g, '-'), folders);
        folders.push(folder);
        const files = await host.open(info.id);
        for (const path of await files.list()) all[`${folder}/${path}`] = await files.read(path);
      }
      if (await host.save(`makerworkbox-scad backup ${new Date().toISOString().slice(0, 10)}.zip`, zip(all))) notify('Saved the backup');
    });
  const restore = async (file: File) => {
    const projects = new Map<string, FileData>();
    for (const [path, data] of Object.entries(unzip(await bytesOf(file)))) {
      const slash = path.indexOf('/');
      if (slash <= 0) continue;
      const name = path.slice(0, slash);
      projects.set(name, { ...projects.get(name), [path.slice(slash + 1)]: data });
    }
    if (!projects.size) throw Error('This file is not a backup.');
    const taken = (await host.projects()).map((info) => info.name);
    for (const [name, files] of projects) {
      const free = freeName(name, taken);
      taken.push(free);
      await host.create(free, files);
    }
    notify(projects.size === 1 ? 'Restored 1 project' : `Restored ${projects.size} projects`);
  };
  return (
    <div className="row">
      <button className="quiet" onClick={backup}>
        Back up all projects
      </button>
      <FilePicker label="Restore a backup" accept=".zip" onPick={restore} />
    </div>
  );
}

function SettingsDialog() {
  const { settings, host } = useApp();
  const check = (key: { [K in keyof Settings]: Settings[K] extends boolean ? K : never }[keyof Settings], label: string) => (
    <label className="check">
      <input type="checkbox" checked={settings[key]} onChange={(event) => changeSettings({ [key]: event.target.checked })} /> {label}
    </label>
  );
  const [query, setQuery] = useState('');
  const rows: [string, string, React.ReactNode][] = [
    [
      'Appearance',
      'Theme system light dark',
      <label>
        Theme
        <select value={settings.theme} onChange={(event) => changeSettings({ theme: event.target.value as Settings['theme'] })}>
          <option value="system">Same as the system</option>
          <option value="light">Light</option>
          <option value="dark">Dark</option>
        </select>
      </label>,
    ],
    [
      'Appearance',
      'Colour color of models',
      <label>
        Colour of models
        <input type="color" value={settings.modelColor} onChange={(event) => changeSettings({ modelColor: event.target.value })} />
      </label>,
    ],
    [
      'Editor',
      'Text size font',
      <label>
        Text size
        <input
          type="number"
          min={9}
          max={28}
          value={settings.fontSize}
          onChange={(event) => event.target.valueAsNumber >= 9 && changeSettings({ fontSize: Math.min(28, event.target.valueAsNumber) })}
        />
      </label>,
    ],
    ['Editor', 'Wrap long lines', check('wrapLines', 'Wrap long lines')],
    ['Editor', 'Preview while typing live auto run', check('autoRun', 'Preview while typing')],
    ['Editor', 'Show handles for the call at the cursor gizmo', check('followCode', 'Show handles for the call at the cursor')],
    [
      'View',
      'Zoom speed mouse wheel',
      <label>
        Zoom speed
        <input
          type="range"
          min={0.25}
          max={3}
          step={0.25}
          value={settings.zoomSpeed}
          onChange={(event) => changeSettings({ zoomSpeed: event.target.valueAsNumber })}
        />
      </label>,
    ],
    ['View', 'Without perspective orthographic projection', check('orthographic', 'Without perspective')],
    ['View', 'Edges outlines', check('edges', 'Edges')],
    ['View', 'Grid', check('grid', 'Grid')],
    ['View', 'Axes xyz', check('axes', 'Axes')],
    ['View', 'Wireframe', check('wireframe', 'Wireframe')],
    ['Panels', 'Files sidebar outline', check('showSidebar', 'Files and outline')],
    ['Panels', 'Parameters customizer', check('showParameters', 'Parameters')],
    ['Panels', 'Console messages', check('showConsole', 'Console')],
  ];
  if (host.platform === 'web' && embedded === undefined) rows.push(['Data', 'Back up backup restore all projects', <Backup />]);
  const filtered = rows.filter(([group, key]) => matches(query, group, key));
  return (
    <Dialog title="Settings" onClose={close}>
      <input
        type="search"
        aria-label="Search settings"
        placeholder="Search settings"
        value={query}
        onChange={(event) => setQuery(event.target.value)}
      />
      <div className="settings">
        {!filtered.length && <p>No settings match your search.</p>}
        {filtered.map(([group, key, control], i) => (
          <Fragment key={key}>
            {filtered[i - 1]?.[0] !== group && <h3>{group}</h3>}
            {control}
          </Fragment>
        ))}
      </div>
      <button className="quiet" onClick={() => changeSettings(defaultSettings)}>
        Reset all settings
      </button>
      <p className="note">
        <a href={`${import.meta.env.BASE_URL}licenses.txt`} target="_blank" rel="noreferrer">
          AGPLv3 or later and third-party notices
        </a>
        . Source code:{' '}
        {host.platform === 'web' ? (
          <a href={`https://${repository}`} target="_blank" rel="noreferrer">
            {repository}
          </a>
        ) : (
          repository
        )}
      </p>
    </Dialog>
  );
}

function Commands() {
  const [query, setQuery] = useState('');
  const [selected, setSelected] = useState(0);
  const available = useMemo(() => commands.filter((command) => command.id !== 'commands' && isAvailable(command)), []);
  const found = available.filter((command) =>
    query
      .toLowerCase()
      .split(/\s+/)
      .every((word) => command.title.toLowerCase().includes(word)),
  );
  const run = (id: string) => {
    close();
    // Commands may open another dialog, which has to come after this one is gone.
    setTimeout(() => execute(id));
  };
  return (
    <Dialog title="All commands" onClose={close}>
      <input
        type="search"
        aria-label="Search commands"
        placeholder="Search commands"
        value={query}
        onChange={(event) => {
          setQuery(event.target.value);
          setSelected(0);
        }}
        onKeyDown={(event) => {
          if (event.key === 'ArrowDown') setSelected(Math.min(selected + 1, found.length - 1));
          else if (event.key === 'ArrowUp') setSelected(Math.max(selected - 1, 0));
          else if (event.key === 'Enter' && found[selected]) run(found[selected].id);
          else return;
          event.preventDefault();
        }}
      />
      <ul className="list commands">
        {found.map((command, index) => (
          <li
            key={command.id}
            className={index === selected ? 'selected' : undefined}
            ref={(node) => void (index === selected && node?.scrollIntoView({ block: 'nearest' }))}
          >
            <button className="main" onClick={() => run(command.id)}>
              {command.title}
              {command.shortcut && <kbd>{command.shortcut}</kbd>}
            </button>
          </li>
        ))}
      </ul>
    </Dialog>
  );
}

/** Shows how AI assistants can work on the open project over the Model Context Protocol. */
function Assistant() {
  const { host, project } = useApp();
  const [program, setProgram] = useState<string>();
  useEffect(() => void attempt(async () => setProgram(await host.assistantProgram!())), []);
  if (!program || !project) return null;
  const server = { command: program, args: ['mcp', project.id] };
  const variants = [
    { title: 'Claude Code', text: `claude mcp add makerworkbox-scad -- "${program}" mcp "${project.id}"` },
    { title: 'Codex', text: `codex mcp add makerworkbox-scad -- "${program}" mcp "${project.id}"` },
    { title: 'Other programs', text: JSON.stringify({ mcpServers: { 'makerworkbox-scad': server } }, null, 2) },
  ];
  const copy = (text: string) =>
    attempt(async () => {
      await navigator.clipboard.writeText(text);
      notify('Copied');
    });
  return (
    <Dialog title="Connect an AI assistant" onClose={close}>
      <p>
        An assistant can read, change, run and look at the files in <strong>{project.name}</strong>. Outside that folder, models can use the
        installed libraries, and nothing else. Changes show up here at once.
      </p>
      {variants.map(({ title, text }) => (
        <section key={title}>
          <h3>{title}</h3>
          <div className="example">
            <code>{text}</code>
            <button className="quiet" onClick={() => copy(text)}>
              Copy
            </button>
          </div>
        </section>
      ))}
    </Dialog>
  );
}

/** Where a name is used. */
function Places() {
  const references = useApp((state) => state.references);
  if (!references) return null;
  const { name, places } = references;
  return (
    <Dialog title={`${places.length} ${places.length === 1 ? 'place' : 'places'} with '${name}'`} onClose={close}>
      <ul className="list places">
        {places.map(({ path, line, column, text, at, definition }, index) => (
          <li key={index}>
            <button
              className="main"
              autoFocus={index === 0}
              onClick={() => {
                close();
                void goTo({ path, line, column });
              }}
            >
              <code>
                {text.slice(0, at).trimStart()}
                <mark>{name}</mark>
                {text.slice(at + name.length)}
              </code>
              <span>
                {path}, line {line}
                {definition && ', definition'}
              </span>
            </button>
          </li>
        ))}
      </ul>
    </Dialog>
  );
}

function Question({ question }: { question: NonNullable<ReturnType<typeof useApp.getState>['question']> }) {
  const { text, action, danger, initial, options, answer } = question;
  const [value, setValue] = useState(initial ?? options?.[0] ?? '');
  const asksText = initial !== undefined;
  return (
    <Dialog title={text} onClose={() => answer(undefined)}>
      <form
        className="question"
        onSubmit={(event) => {
          event.preventDefault();
          answer(value);
        }}
      >
        {question.details && <p style={{ whiteSpace: 'pre-wrap', maxHeight: '35vh', overflow: 'auto' }}>{question.details}</p>}
        {asksText && <input aria-label={text} value={value} onChange={(event) => setValue(event.target.value)} autoFocus />}
        {options && (
          <select aria-label={text} value={value} onChange={(event) => setValue(event.target.value)}>
            {options.map((option) => (
              <option key={option}>{option}</option>
            ))}
          </select>
        )}
        <div className="answers">
          <button type="button" className="quiet" onClick={() => answer(undefined)}>
            Cancel
          </button>
          <button className={danger ? 'primary dangerous' : 'primary'} disabled={asksText && !value.trim()}>
            {action}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

export function Questions() {
  const question = useApp((state) => state.question);
  return question ? <Question key={question.text} question={question} /> : null;
}

export function Dialogs() {
  const dialog = useApp((state) => state.dialog);
  if (dialog === 'projects') return <Projects />;
  if (dialog === 'examples') return <Projects samples />;
  if (dialog === 'libraries') return <Libraries />;
  if (dialog === 'reference') return <Reference />;
  if (dialog === 'share') return <Share />;
  if (dialog === 'settings') return <SettingsDialog />;
  if (dialog === 'commands') return <Commands />;
  if (dialog === 'assistant') return <Assistant />;
  if (dialog === 'places') return <Places />;
  return null;
}
