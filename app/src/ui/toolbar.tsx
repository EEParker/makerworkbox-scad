import {
  ArrowDownToLine,
  BookOpen,
  Box,
  ChevronDown,
  Command,
  Download,
  FolderOpen,
  Save,
  Library,
  Link,
  Play,
  Settings,
  Shapes,
  Square,
  SquareCheck,
} from 'lucide-react';
import { commands, execute, isAvailable, modelFormats, tip } from '../commands.ts';
import { ask, attempt, changeSettings, createProject, embedded, useApp } from '../store.ts';
import { encode } from '../lib/files.ts';
import { CommandButton, Menu } from './controls.tsx';

const formatNames: Record<string, string> = {
  stl: 'STL for 3D printing',
  '3mf': '3MF with colours',
  step: 'STEP for CAD programs',
  obj: 'OBJ',
  off: 'OFF',
  amf: 'AMF',
  svg: 'SVG for laser cutting',
  dxf: 'DXF for laser cutting',
  csg: 'CSG tree',
};

export function Toolbar() {
  const { project, host, settings, run, pageActions } = useApp();
  const available = useApp((state) => state.availableUpdate);
  const check = () => void import('../host/updates.ts').then(({ checkUpdates }) => checkUpdates());
  const running = run.status === 'running';
  const dirty = useApp((state) => Object.values(state.open).some((file) => file.dirty));
  const newProject = () =>
    attempt(async () => {
      const name = await ask({ text: 'New project', initial: 'Untitled', action: 'Create' });
      if (name) await createProject(name, { 'main.scad': encode('cube([20, 30, 10]);\n') });
    });

  const projectMenu = () => [
    { label: 'New project', onSelect: newProject },
    ...['projects', 'open-scad', 'open-folder', 'new-file', 'save', 'export-project', 'share', 'examples', 'libraries', 'settings']
      .map((id) => commands.find((command) => command.id === id)!)
      .filter(isAvailable)
      .map((command) => ({ label: command.title, hint: command.shortcut, onSelect: () => execute(command.id) })),
    ...(import.meta.env.MODE === 'desktop' ? [{ label: 'Check for updates', onSelect: check }] : []),
  ];

  return (
    <header className="toolbar">
      {embedded === undefined && (
        <>
          <Menu
            className="project-button"
            label="File"
            button={
              <>
                <img src="./icon.svg" alt="" width={20} height={20} />
                <b>File</b>
                <span>{project?.name}</span>
                {dirty && !host.autosaves && <span className="unsaved" title="Unsaved changes" />}
                <ChevronDown size={14} />
              </>
            }
            entries={projectMenu}
          />
          <span className="extra">
            {host.platform === 'desktop' && <CommandButton id="save" icon={Save} />}
            <button
              className="quiet browse"
              aria-label="Open or create a project"
              title={tip('projects')}
              onClick={() => execute('projects')}
            >
              <FolderOpen size={16} />
              <span>Projects</span>
            </button>
            <button className="quiet browse" aria-label="Examples" onClick={() => execute('examples')}>
              <Shapes size={16} />
              <span>Examples</span>
            </button>
            <CommandButton id="libraries" icon={Library} />
          </span>
        </>
      )}
      <span className="gap" />
      {running ? (
        <button className="run stop" title={tip('stop')} onClick={() => execute('stop')}>
          <Square size={13} fill="currentColor" /> Stop
        </button>
      ) : (
        <button className="run" title={tip('preview')} onClick={() => execute('preview')}>
          <Play size={14} fill="currentColor" /> Preview
        </button>
      )}
      <span className="extra">
        <button className="quiet" title={tip('render')} onClick={() => execute('render')}>
          <Box size={15} /> Render
        </button>
        <button
          className="quiet"
          role="switch"
          aria-checked={settings.autoRun}
          title="Preview while typing"
          onClick={() => changeSettings({ autoRun: !settings.autoRun })}
        >
          {settings.autoRun ? <SquareCheck size={15} /> : <Square size={15} />} Live
        </button>
      </span>
      <Menu
        className="quiet"
        label={tip('export')}
        button={
          <>
            <Download size={15} /> Export <ChevronDown size={13} />
          </>
        }
        entries={() => [
          ...pageActions.map(({ label, run }) => ({ label, onSelect: () => attempt(run) })),
          ...modelFormats().map((format, index) => ({
            label: formatNames[format]!,
            hint: index ? undefined : 'F7',
            onSelect: () => execute('export-' + format),
          })),
          { label: 'PNG picture of the view', onSelect: () => execute('export-picture') },
        ]}
      />
      <span className="gap" />
      <span className="extra">
        {embedded === undefined && <CommandButton id="share" icon={Link} />}
        <CommandButton id="reference" icon={BookOpen} />
      </span>
      <CommandButton id="commands" icon={Command} />
      {import.meta.env.MODE === 'desktop' && (
        <button
          className={available ? 'run' : 'icon-button'}
          title="Check for updates"
          aria-label={available ? `Update to ${available}` : 'Check for updates'}
          onClick={check}
        >
          <ArrowDownToLine size={16} />
          {available && `Update ${available}`}
        </button>
      )}
      <CommandButton id="settings" icon={Settings} />
    </header>
  );
}
