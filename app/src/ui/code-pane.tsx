import { X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Editor } from '../editor/editor.tsx';
import { fileName } from '../lib/files.ts';
import { attempt, changeSettings, closeTab, defaultSettings, goTo, messages, openFile, reload, save, useApp } from '../store.ts';
import type { LogLine } from '../host/types.ts';
import { IconButton, Splitter } from './controls.tsx';

function Tabs() {
  const { tabs, current, open, host } = useApp();
  return (
    <div className="tabs" role="tablist">
      {tabs.map((path) => (
        <div key={path} className={path === current ? 'tab current' : 'tab'}>
          <button
            role="tab"
            aria-selected={path === current}
            title={path}
            onClick={() => attempt(() => openFile(path))}
            onAuxClick={(event) => event.button === 1 && void attempt(() => closeTab(path))}
          >
            {fileName(path)}
            {open[path]?.dirty && !host.autosaves && <span className="unsaved" title="Unsaved changes" />}
          </button>
          <IconButton icon={X} label={`Close ${path}`} onClick={() => attempt(() => closeTab(path))} />
        </div>
      ))}
    </div>
  );
}

const filters = { all: 'All', echo: 'Echo', problems: 'Problems' } as const;
type Filter = keyof typeof filters;

/** Longest list to show. A loop can print far more than anyone reads. */
const MAX_LINES = 2000;

function Console() {
  const state = useApp();
  const [filter, setFilter] = useState<Filter>('all');
  const list = useRef<HTMLDivElement>(null);
  const { run } = state;
  const log = messages(state);
  const matches = (line: LogLine) => filter === 'all' || (filter === 'echo' ? line.kind === 'echo' : line.kind !== 'echo');
  const lines = log.filter(matches);
  const problems = log.filter((line) => line.kind === 'error' || line.kind === 'warning' || line.kind === 'deprecated').length;
  useEffect(() => {
    list.current?.scrollTo({ top: list.current.scrollHeight });
  }, [run.report, state.exported, filter]);
  return (
    <section className="console" aria-label="Console">
      <div className="panel-title">
        {(Object.keys(filters) as Filter[]).map((key) => (
          <button key={key} className="choice" aria-pressed={filter === key} onClick={() => setFilter(key)}>
            {filters[key]}
            {key === 'problems' && problems > 0 && <span className="count">{problems}</span>}
          </button>
        ))}
        <span className="gap" />
        <IconButton icon={X} label="Hide the console" onClick={() => changeSettings({ showConsole: false })} />
      </div>
      <div className="log" ref={list} role="log">
        {run.problem && <div className="error">{run.problem}</div>}
        {lines.length > MAX_LINES && <div>{lines.length - MAX_LINES} earlier lines are not shown.</div>}
        {lines.slice(-MAX_LINES).map((line, index) => {
          const { path, line: number } = line;
          const link = line.kind !== 'echo' && path && number && !path.startsWith('/');
          return (
            <div key={index} className={line.kind}>
              {link ? <button onClick={() => goTo({ path, line: number })}>{line.text}</button> : line.text}
            </div>
          );
        })}
        {!lines.length && !run.problem && (
          <div className="hint">{log.length ? 'Nothing of this kind.' : 'Output of echo(), warnings and errors appear here.'}</div>
        )}
      </div>
    </section>
  );
}

export function CodePane() {
  const { project, current, open, settings } = useApp();
  const file = current ? open[current] : undefined;
  return (
    <div className="code-pane">
      <Tabs />
      {file?.conflict && (
        <div className="banner" role="alert">
          <span>{fileName(current!)} was changed by another program.</span>
          <button onClick={() => attempt(() => reload(current!))}>Load that version</button>
          <button onClick={() => attempt(() => save(current!, true))}>Keep mine</button>
        </div>
      )}
      <div className="editor-holder" style={{ fontSize: settings.fontSize }}>
        {current && file ? (
          <Editor key={project!.id} path={current} />
        ) : (
          <p className="empty">Choose a file on the left, or start with an example.</p>
        )}
      </div>
      {settings.showConsole && (
        <>
          <Splitter
            direction="horizontal"
            label="Height of the console"
            onMove={(by) =>
              changeSettings({ consoleHeight: Math.max(60, Math.min(innerHeight * 0.7, useApp.getState().settings.consoleHeight - by)) })
            }
            onReset={() => changeSettings({ consoleHeight: defaultSettings.consoleHeight })}
          />
          <div style={{ height: settings.consoleHeight }} className="console-holder">
            <Console />
          </div>
        </>
      )}
    </div>
  );
}
