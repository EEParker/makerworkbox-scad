import { Check, X } from 'lucide-react';
import { useEffect, useState } from 'react';
import { applyChange } from '../editor/changes.ts';
import { Cancelled, type ChangeReport, type Place } from '../host/types.ts';
import { askModel, attempt, goTo, mainFile, runModel, textForEditor, useApp } from '../store.ts';
import type { Curve } from '../viewport/features.ts';
import type { Surface, Viewport } from '../viewport/viewport.ts';
import { IconButton } from './controls.tsx';

type Form = 'fillet' | 'chamfer';

/** A change of the code, with positions in the text of the editor. */
export interface Answer {
  change: ChangeReport['change'];
  /** The text that the change belongs to. */
  before: string;
}

/** Asks for a change of the code that the view can show before it is made. */
export async function askForChange<T extends ChangeReport>(request: { op: string } & Record<string, unknown>) {
  const path = mainFile();
  if (!path) throw Error('Open a .scad file first.');
  const isOpen = () => path in useApp.getState().open;
  const wasOpen = isOpen();
  const { text, position } = await textForEditor(path);
  const { json, data } = await askModel<T>(request);
  if (isOpen() !== wasOpen) throw new Cancelled();
  const edits = json.change.edits.map(({ from, to, text }) => {
    return { from: position(from), to: position(to), text: text.replaceAll('\r\n', '\n') };
  });
  return { json, answer: { change: { ...json.change, edits }, before: text }, preview: { parts: json.scene.parts, data } };
}

/** Rounds or slants the selected edges. The view shows the result before it becomes code. */
export function EdgeBar({ viewport, edges, onClose }: { viewport: Viewport; edges: Curve[]; onClose(): void }) {
  const [form, setForm] = useState<Form>('fillet');
  const [text, setText] = useState('1');
  const [answer, setAnswer] = useState<Answer>();
  const [problem, setProblem] = useState<string>();
  const isBusy = useApp(({ run, check }) => run.status === 'running' || check?.status === 'running');
  const size = Number(text);

  useEffect(() => {
    let isCurrent = true;
    setAnswer(undefined);
    setProblem(undefined);
    // Asked again when the engine is free.
    if (!edges.length || isBusy) return viewport.setPreview(undefined);
    const ask = async () => {
      try {
        const picked = edges.map(({ line, convex }) => ({ points: line.map((point) => point.toArray()), convex }));
        const { answer, preview } = await askForChange({ op: 'blendEdges', form, size, edges: picked });
        if (!isCurrent) return;
        viewport.setPreview(preview);
        setAnswer(answer);
      } catch (error) {
        if (!isCurrent) return;
        viewport.setPreview(undefined);
        if (error instanceof Cancelled) setProblem('The preview was stopped. Change the size to try again.');
        else setProblem(error instanceof Error ? error.message : String(error));
      }
    };
    // While a number is typed there is nothing to show yet.
    const timer = setTimeout(() => void ask(), 150);
    return () => {
      isCurrent = false;
      clearTimeout(timer);
    };
  }, [viewport, edges, form, size, isBusy]);

  const fitting = problem && /largest that fits is ([\d.]+)|, but ([\d.]+) fits/.exec(problem);
  const best = fitting ? (fitting[1] ?? fitting[2]) : undefined;
  const apply = () =>
    answer &&
    void attempt(async () => {
      await applyChange(answer.change, answer.before);
      if (!useApp.getState().settings.autoRun) await runModel('preview');
    });
  return (
    <form
      className="float-bar"
      aria-label="Round or slant edges"
      onSubmit={(event) => {
        event.preventDefault();
        apply();
      }}
    >
      {(['fillet', 'chamfer'] as const).map((name) => (
        <button key={name} type="button" className="choice" aria-pressed={form === name} onClick={() => setForm(name)}>
          {name === 'fillet' ? 'Fillet' : 'Chamfer'}
        </button>
      ))}
      <label>
        {form === 'fillet' ? 'Radius' : 'Distance'}
        <input type="number" min={0.1} step="any" value={text} onChange={(event) => setText(event.target.value)} />
      </label>
      <button type="submit" className="primary" disabled={!answer}>
        <Check size={14} /> Apply
      </button>
      <IconButton icon={X} label="Close" onClick={onClose} />
      <p role="status" className={problem ? 'problem' : undefined}>
        {problem ? (
          <>
            {problem}
            {best && (
              <button type="button" className="link" onClick={() => setText(best)}>
                Use {best}
              </button>
            )}
          </>
        ) : answer ? (
          answer.change.calls.map((call) => <code key={call}>{call}</code>)
        ) : edges.length ? (
          'Computing the preview'
        ) : (
          'Click the edges to round. Click one again to leave it out.'
        )}
      </p>
    </form>
  );
}

/** The calls that made the clicked surface, the innermost last. */
export function CodeBar({ places, onClose }: { places: Place[] | undefined; onClose(): void }) {
  const files = useApp((state) => state.files);
  return (
    <div className="float-bar" aria-label="Code of the surface">
      {!places && <p>Click a surface to see the code that made it.</p>}
      {places?.length === 0 && <p>This surface was not found in the code. Run the model again.</p>}
      {places?.map(({ path, from, line, name }, i) => (
        <button
          key={i}
          className="choice"
          title={files.includes(path) ? `Line ${line} of ${path}` : `Line ${line} of ${path}, in a library`}
          disabled={!files.includes(path)}
          onClick={() => void goTo({ path, offset: from })}
        >
          {name}
        </button>
      ))}
      <IconButton icon={X} label="Close" onClick={onClose} />
    </div>
  );
}

/** Asks which calls made a surface. The positions are those in the editor. */
export async function findCode({ point, normal }: Surface) {
  const { json: places } = await askModel<Place[]>({ op: 'trace', point, normal });
  return Promise.all(
    places.map(async (place) => {
      if (!isOwn(place)) return place;
      const { position } = await textForEditor(place.path);
      return { ...place, from: position(place.from), to: position(place.to) };
    }),
  );
}

/** Whether a place is in a file of the project, not in a library. */
export const isOwn = ({ path }: Place) => useApp.getState().files.includes(path);
