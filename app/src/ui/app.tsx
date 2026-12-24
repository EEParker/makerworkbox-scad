import { X } from 'lucide-react';
import { useEffect, useRef, useState, type DragEvent } from 'react';
import { handleKey } from '../commands.ts';
import { cursor } from '../editor/editor.tsx';
import { attempt, changeSettings, defaultSettings, dismiss, embedded, messages, useApp } from '../store.ts';
import { CheckPane } from './check-pane.tsx';
import { CodePane } from './code-pane.tsx';
import { Splitter } from './controls.tsx';
import { Dialogs, Questions } from './dialogs.tsx';
import { ModelPane } from './model-pane.tsx';
import { Parameters } from './parameters.tsx';
import { Sidebar, addPicked } from './sidebar.tsx';
import { Toolbar } from './toolbar.tsx';

function StatusBar() {
  const state = useApp();
  const { run, settings } = state;
  const position = useRef<HTMLSpanElement>(null);
  const [now, setNow] = useState(0);
  const running = run.status === 'running';
  useEffect(() => {
    cursor.show = (line, column) => position.current && (position.current.textContent = `Line ${line}, column ${column}`);
    return () => void (cursor.show = undefined);
  }, []);
  useEffect(() => {
    if (!running) return;
    const timer = setInterval(() => setNow(performance.now()), 100);
    return () => clearInterval(timer);
  }, [running]);
  const log = messages(state);
  const count = (kind: string) => log.filter((line) => line.kind === kind).length;
  const [errors, warnings] = [count('error') + (run.problem ? 1 : 0), count('warning') + count('deprecated')];
  const seconds = (milliseconds: number) =>
    milliseconds < 1000 ? `${Math.round(milliseconds)} ms` : `${(milliseconds / 1000).toFixed(1)} s`;
  const text = {
    idle: 'Ready',
    running: `Running ${seconds(Math.max(0, now - (run.startedAt ?? 0)))}`,
    done: `${run.mode === 'render' ? 'Rendered' : 'Previewed'} in ${seconds(run.milliseconds ?? 0)}`,
    failed: 'Stopped by an error',
  }[run.status];
  return (
    <footer className="status">
      <span role="status" className={run.status}>
        {text}
      </span>
      {(errors > 0 || warnings > 0) && (
        <button onClick={() => changeSettings({ showConsole: true })}>
          {errors > 0 && <span className="error">{errors === 1 ? '1 error' : `${errors} errors`}</span>}
          {warnings > 0 && <span className="warning">{warnings === 1 ? '1 warning' : `${warnings} warnings`}</span>}
        </button>
      )}
      <span className="gap" />
      {!settings.showConsole && <button onClick={() => changeSettings({ showConsole: true })}>Console</button>}
      <span ref={position} />
    </footer>
  );
}

function Notices() {
  const notices = useApp((state) => state.notices);
  return (
    <div className="notices" aria-live="polite">
      {notices.map((notice) => (
        <div key={notice.id} className={`notice ${notice.kind}`}>
          {notice.text}
          <button aria-label="Dismiss" onClick={() => dismiss(notice.id)}>
            <X size={14} />
          </button>
        </div>
      ))}
    </div>
  );
}

const between = (low: number, value: number, high: number) => Math.max(low, Math.min(value, high));

export function App() {
  const { settings, phonePane } = useApp();
  const main = useRef<HTMLElement>(null);
  const [dropping, setDropping] = useState(false);

  useEffect(() => {
    window.addEventListener('keydown', handleKey);
    return () => window.removeEventListener('keydown', handleKey);
  }, []);
  useEffect(() => {
    if (settings.theme === 'system') delete document.documentElement.dataset.theme;
    else document.documentElement.dataset.theme = settings.theme;
  }, [settings.theme]);

  const moveEditor = (pixels: number) => {
    const { editorShare, sidebarWidth, showSidebar } = useApp.getState().settings;
    const width = main.current!.clientWidth - (showSidebar ? sidebarWidth : 0);
    changeSettings({ editorShare: between(0.2, editorShare + pixels / width, 0.8) });
  };
  const drag = {
    onDragOver: (event: DragEvent) => {
      if (!event.dataTransfer.types.includes('Files')) return;
      event.preventDefault();
      setDropping(true);
    },
    onDragLeave: (event: DragEvent) => event.currentTarget === event.target && setDropping(false),
    onDropCapture: (event: DragEvent) => {
      setDropping(false);
      const files = [...event.dataTransfer.files];
      if (!files.length) return;
      event.preventDefault();
      event.stopPropagation();
      void attempt(() => addPicked(files));
    },
  };

  return (
    <div className="app" data-pane={phonePane} data-embed={embedded} {...drag}>
      <Toolbar />
      <main ref={main}>
        {settings.showSidebar && (
          <>
            <div style={{ width: settings.sidebarWidth }} className="sidebar-holder">
              <Sidebar />
            </div>
            <Splitter
              direction="vertical"
              label="Width of the file list"
              onMove={(by) => changeSettings({ sidebarWidth: between(120, useApp.getState().settings.sidebarWidth + by, 420) })}
              onReset={() => changeSettings({ sidebarWidth: defaultSettings.sidebarWidth })}
            />
          </>
        )}
        <div className="code-holder" style={{ flexGrow: settings.editorShare }}>
          <CodePane />
        </div>
        <Splitter
          direction="vertical"
          label="Width of the editor"
          onMove={moveEditor}
          onReset={() => changeSettings({ editorShare: defaultSettings.editorShare })}
        />
        <div className="model-holder" style={{ flexGrow: 1 - settings.editorShare }}>
          <div className="model-column">
            <ModelPane />
            {settings.showCheck && (
              <>
                <Splitter
                  direction="horizontal"
                  label="Height of the print check"
                  onMove={(by) =>
                    changeSettings({ checkHeight: between(90, useApp.getState().settings.checkHeight - by, innerHeight * 0.7) })
                  }
                  onReset={() => changeSettings({ checkHeight: defaultSettings.checkHeight })}
                />
                <div style={{ height: settings.checkHeight }} className="check-holder">
                  <CheckPane />
                </div>
              </>
            )}
          </div>
          {settings.showParameters && (
            <>
              <Splitter
                direction="vertical"
                label="Width of the parameters"
                onMove={(by) => changeSettings({ parametersWidth: between(180, useApp.getState().settings.parametersWidth - by, 480) })}
                onReset={() => changeSettings({ parametersWidth: defaultSettings.parametersWidth })}
              />
              <div style={{ width: settings.parametersWidth }} className="parameters-holder">
                <Parameters />
              </div>
            </>
          )}
        </div>
      </main>
      <nav className="phone-tabs" aria-label="Panes">
        {(['code', 'model', 'parameters'] as const).map((pane) => (
          <button
            key={pane}
            aria-pressed={phonePane === pane}
            onClick={() => {
              if (pane === 'parameters') changeSettings({ showParameters: true });
              useApp.setState({ phonePane: pane });
            }}
          >
            {pane.charAt(0).toUpperCase() + pane.slice(1)}
          </button>
        ))}
      </nav>
      <StatusBar />
      <Dialogs />
      <Questions />
      <Notices />
      {dropping && <div className="drop">Drop to add the files to the project</div>}
    </div>
  );
}
