import { FileBox, FileCode, FileImage, FilePlus, FileText, FileType, Pin, Upload } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { execute } from '../commands.ts';
import { fileName, isSource, isText, problemWithName } from '../lib/files.ts';
import { addFiles, attempt, confirmed, goTo, notify, openFile, pin, removeFile, renameFile, useApp } from '../store.ts';
import type { FileData } from '../host/types.ts';
import { IconButton, Menu } from './controls.tsx';
import { Outline } from './outline.tsx';

function iconOf(path: string) {
  if (isSource(path)) return FileCode;
  if (/\.(stl|off|obj|amf|3mf|csg)$/i.test(path)) return FileBox;
  if (/\.(png|svg|dxf)$/i.test(path)) return FileImage;
  if (/\.(ttf|otf)$/i.test(path)) return FileType;
  return FileText;
}

export async function addPicked(picked: Iterable<File>) {
  const files: FileData = {};
  for (const file of picked) files[file.name] = new Uint8Array(await file.arrayBuffer());
  const names = Object.keys(files);
  if (!names.length) return;
  const taken = names.filter((name) => useApp.getState().files.includes(name));
  if (taken.length && !(await confirmed(`Replace ${taken.join(', ')}?`, 'Replace'))) return;
  await addFiles(files, names.find(isSource));
}

function FileRow({ path }: { path: string }) {
  const { current, pinned } = useApp();
  const dirty = useApp((state) => state.open[path]?.dirty && !state.host.autosaves);
  const [renaming, setRenaming] = useState(false);
  const Icon = iconOf(path);
  const open = () => {
    if (isText(path)) void attempt(() => openFile(path));
    else if (/\.(ttf|otf)$/i.test(path)) notify('Use this font with text("…", font = "its name").');
    else notify(`Use this file with ${/\.(png|dat)$/i.test(path) ? 'surface' : 'import'}("${path}").`);
  };
  if (renaming) {
    const finish = (name: string) => {
      setRenaming(false);
      const problem = problemWithName(name);
      if (problem) notify(problem, 'error');
      else void attempt(() => renameFile(path, name.trim()));
    };
    return (
      <input
        className="rename"
        aria-label="New name"
        defaultValue={path}
        autoFocus
        onFocus={(event) => event.target.setSelectionRange(path.lastIndexOf('/') + 1, path.lastIndexOf('.'))}
        onBlur={(event) => finish(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === 'Enter') event.currentTarget.blur();
          if (event.key === 'Escape') setRenaming(false);
        }}
      />
    );
  }
  const folder = path.slice(0, -fileName(path).length);
  return (
    <div className={path === current ? 'file current' : 'file'}>
      <button className="file-name" onClick={open} onDoubleClick={() => setRenaming(true)} title={path}>
        <Icon size={14} />
        <span>
          {folder && <span className="folder">{folder}</span>}
          {fileName(path)}
        </span>
        {pinned === path && <Pin size={12} aria-label="Always run this file" />}
        {dirty && <span className="unsaved" title="Unsaved changes" />}
      </button>
      <Menu
        label={`Actions for ${path}`}
        className="more"
        button="⋯"
        entries={() => [
          ...(isSource(path)
            ? [
                pinned === path
                  ? { label: 'Run the open file again', onSelect: () => pin(undefined) }
                  : { label: 'Always run this file', onSelect: () => pin(path) },
              ]
            : []),
          { label: 'Rename', onSelect: () => setRenaming(true) },
          {
            label: 'Delete',
            danger: true,
            onSelect: () =>
              attempt(async () => {
                if (await confirmed(`Delete ${path}? This cannot be undone.`, 'Delete')) await removeFile(path);
              }),
          },
        ]}
      />
    </div>
  );
}

export function Sidebar() {
  const { files, current, analysis } = useApp();
  const [filter, setFilter] = useState('');
  const projectId = useApp((state) => state.project?.id);
  useEffect(() => setFilter(''), [projectId]);
  const visible = files.filter((path) => path.toLowerCase().includes(filter.trim().toLowerCase()));
  const picker = useRef<HTMLInputElement>(null);
  const outline = (current && analysis[current]?.outline) || [];
  const definitions = outline.filter((item) => item.kind !== 'variable');
  return (
    <nav className="sidebar" aria-label="Project">
      <div className="panel-title">
        <h2>Files</h2>
        <IconButton icon={FilePlus} label="New file" onClick={() => execute('new-file')} />
        <IconButton icon={Upload} label="Add files" onClick={() => picker.current!.click()} />
        <input
          ref={picker}
          type="file"
          multiple
          hidden
          onChange={(event) => {
            const picked = [...(event.target.files ?? [])];
            event.target.value = '';
            void attempt(() => addPicked(picked));
          }}
        />
      </div>
      {(files.length > 4 || filter) && (
        <input
          className="filter-files"
          type="search"
          aria-label="Filter files"
          placeholder="Filter files"
          value={filter}
          onChange={(event) => setFilter(event.target.value)}
        />
      )}
      <div className="files">
        {filter && !visible.length && <p className="note">No matching files.</p>}
        {visible.map((path) => (
          <FileRow key={path} path={path} />
        ))}
      </div>
      <Outline />
      {definitions.length > 0 && (
        <>
          <div className="panel-title">
            <h2>Modules and functions</h2>
          </div>
          <div className="definitions">
            {definitions.map((item) => (
              <button
                key={item.from}
                className={item.kind}
                style={{ paddingLeft: 12 + item.depth * 12 }}
                onClick={() => goTo({ path: current!, offset: item.from })}
              >
                {item.name}
              </button>
            ))}
          </div>
        </>
      )}
    </nav>
  );
}
