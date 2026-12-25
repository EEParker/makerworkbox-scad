import { CodeXml, X } from 'lucide-react';
import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';
import { createStore, useStore } from 'zustand';
import { liveEdits, previewEdits } from '../editor/selected.ts';
import { applyChange, visible } from '../editor/changes.ts';
import { Cancelled, type AdjustReport, type Call, type Handle, type Made, type Selection, type Vec3 } from '../host/types.ts';
import { askModel, attempt, goTo, mainFile, runModel, textForEditor, useApp } from '../store.ts';
import { rowsOf, rowsTo, stayHere } from '../selection.ts';
import { gripValues, sizeGrips, type Grip } from '../viewport/size-grips.ts';
import { angleStep, rotationRing, snappedAngle, turn, type Ring } from '../viewport/ring.ts';
import { axisColors, type Surface, type Viewport } from '../viewport/viewport.ts';
import { stepFor, tidy } from '../lib/values.ts';
import { IconButton } from './controls.tsx';
import { askForChange, isOwn, type Answer } from './model-tools.tsx';

/** Pixels from the start of an arrow to its tip,. */
const ARROW = 66;

type Request = { surface: { point: Vec3; normal: Vec3 } } | { nodes: number[] };

interface Target {
  nodes: number[];
  /** Its place in the code of the last run. */
  call: Call | undefined;
  text: string | undefined;
}

interface PartState {
  /** What is selected in the code, and the depth of the call that the handles belong to. */
  selection: Selection | undefined;
  depth: number;
  /** The way to a call that was asked for. What can be changed may only be around it. */
  target: Target | undefined;
  /** The run and the code that the selection belongs to. */
  report: unknown;
  text: string | undefined;
  /** The same with the numbers that are tried. */
  shown: Made | undefined;
  /** Numbers that are not in the code yet. */
  values: Record<string, number>;
  calls: string[];
  problem: string | undefined;
  isWriting: boolean;
  moving: boolean;
}

const nothing: PartState = {
  selection: undefined,
  depth: 0,
  target: undefined,
  report: undefined,
  text: undefined,
  shown: undefined,
  values: {},
  calls: [],
  problem: undefined,
  isWriting: false,
  moving: false,
};

const partOf = ({ selection, depth }: { selection: Selection | undefined; depth: number }) =>
  selection?.parts.find((part) => part.depth === depth);

/** Where a place in a text is after a change of the text, if the change is not there. */
export function placeAfter(offset: number, before: string, after: string) {
  const least = Math.min(before.length, after.length);
  let start = 0;
  while (start < least && before[start] === after[start]) start++;
  let end = 0;
  while (end < least - start && before.at(-1 - end) === after.at(-1 - end)) end++;
  if (offset <= start) return offset;
  return offset >= before.length - end ? offset + after.length - before.length : undefined;
}

const textOfMain = () => useApp.getState().open[mainFile() ?? '']?.text;

const callAt = (nodes: number[]) => rowsTo(rowsOf(useApp.getState().run.report), nodes).at(-1)?.call;

type Span = Pick<Call, 'name' | 'from' | 'to'>;

/** Whether a call is still the one that it was in another text. */
const isSameCall = (before: Span | undefined, now: Span | undefined, text = '') => {
  const after = textOfMain() ?? '';
  // Both ends, because a new call in front can start like this one.
  const isSame = (end: 'from' | 'to') => now![end] === placeAfter(before![end], text, after);
  return !!before && !!now && before.name === now.name && isSame('from') && isSame('to');
};

/** Changes the numbers of a selected part. The view shows them at once, and the code gets them in the end. */
class PartEditor {
  readonly state = createStore<PartState>(() => nothing);
  #session = 0;
  #tried: { values: PartState['values']; answer: Answer; report: AdjustReport } | undefined;

  constructor(private readonly viewport: Viewport) {
    // The outline and the code show what is selected here.
    this.state.subscribe(({ selection, depth, target }) => {
      const nodes = target?.nodes ?? selection?.nodes.slice(0, depth);
      const { selected } = useApp.getState();
      if (nodes?.join() !== selected?.nodes.join()) useApp.setState({ selected: nodes && { nodes, by: 'view' } });
    });
  }

  /** Counts selections, because answers about another one are of no use. */
  get session() {
    return this.#session;
  }

  #start(state: Partial<PartState> = {}) {
    this.#session++;
    this.#tried = undefined;
    this.#showCode();
    this.viewport.setPreview(undefined);
    this.state.setState({ ...nothing, moving: !!state.selection && this.state.getState().moving, ...state });
  }

  close() {
    this.#start();
  }

  async #ask(request: Request) {
    const { json } = await askModel<Selection>({ op: 'select', ...request });
    return { selection: json, report: useApp.getState().run.report, text: textOfMain() };
  }

  /** Selects the innermost call that can change. */
  pick({ point, normal }: Surface) {
    return this.#select({ surface: { point, normal } });
  }

  /** Selects a call of the outline. */
  select(nodes: number[]) {
    return this.#select({ nodes }, { nodes, call: callAt(nodes), text: textOfMain() });
  }

  async #select(request: Request, target?: Target) {
    stayHere();
    this.#start({ target });
    const session = this.#session;
    try {
      const { selection, ...run } = await this.#ask(request);
      if (session !== this.#session) return;
      const editable = selection.parts.filter(({ moves, transform }) => moves.length || transform);
      const last = editable.at(-1);
      const own = last?.computed.some(([, code]) => code === 'resize()')
        ? (editable.findLast((p) => p.transform === 'resize') ?? last)
        : last;
      const place = selection.parts.at(-1)?.place;
      const problem = place
        ? `This part comes from line ${place.line} of ${place.path}. Open that file to change it.`
        : target
          ? 'There is nothing to move or resize here.'
          : 'This part was not found in the code.';
      this.state.setState(own ? { selection, ...run, depth: own.depth } : { ...run, problem });
    } catch (error) {
      if (session === this.#session && !(error instanceof Cancelled)) this.#start({ target, problem: messageOf(error) });
    }
  }

  /** After a run the numbers can be others, and the part can be gone. */
  async refresh() {
    const { selection, depth, target, isWriting, report: known, text } = this.state.getState();
    if (isWriting || known === useApp.getState().run.report) return;
    // What was asked for can be a part of another one that shows the handles, or the run was not done yet.
    if (target && !isSameCall(target.call, callAt(target.nodes), target.text)) return this.#start();
    if (!selection) return target ? this.select(target.nodes) : this.#start();
    const same = target && { ...target, call: callAt(target.nodes), text: textOfMain() };
    this.#start({ selection, depth, target: same, text });
    const session = this.#session;
    const before = partOf({ selection, depth });
    try {
      const { selection: found, ...run } = await this.#ask({ nodes: selection.nodes });
      if (session !== this.#session) return;
      const place = partOf({ selection: found, depth })?.place;
      if (place?.path === before?.place.path && isSameCall(before?.place, place, text)) this.state.setState({ selection: found, ...run });
      else this.#start();
    } catch (error) {
      if (session === this.#session && !(error instanceof Cancelled)) this.#start();
    }
  }

  choose(depth: number) {
    const { selection, report, text } = this.state.getState();
    this.#start({ selection, report, text, depth, moving: false });
  }

  /** Shows the part with another number. While numbers change quickly, some of them are left out. */
  set(name: string, value: number) {
    this.setValues([[name, value]]);
  }

  setValues(changes: [string, number][]) {
    const { values } = this.state.getState();
    if (changes.every(([name, value]) => values[name] === tidy(value))) return;
    const next = { ...values };
    for (const [name, value] of changes) next[name] = tidy(value);
    this.state.setState({ values: next, problem: undefined });
    void this.#try().catch(() => {});
  }

  #showCode(answer?: Answer) {
    const { view, path } = visible;
    if (!view || !view.state.field(liveEdits, false)) return;
    const edits = answer && path === answer.change.path && view.state.doc.toString() === answer.before ? answer.change.edits : [];
    if (edits.length || view.state.field(liveEdits).size) view.dispatch({ effects: previewEdits.of(edits) });
  }

  async #try() {
    const { selection, depth, values } = this.state.getState();
    const session = this.#session;
    try {
      const request = { op: 'adjust', nodes: selection!.nodes, depth, values: Object.entries(values) };
      const { json: report, answer, preview } = await askForChange<AdjustReport>(request);
      if (session !== this.#session) return;
      this.#tried = { values, answer, report };
      this.#showCode(answer);
      this.viewport.setPreview(preview);
      this.state.setState({ shown: partOf(report), calls: report.change.calls, problem: undefined });
    } catch (error) {
      if (session === this.#session && !(error instanceof Cancelled)) {
        this.#showCode();
        this.viewport.setPreview(undefined);
        this.state.setState({ shown: undefined, calls: [], problem: messageOf(error) });
      }
      throw error;
    }
  }

  /** Goes back to the numbers in the code. */
  cancel() {
    const { selection, report, text, depth, target, isWriting } = this.state.getState();
    if (!isWriting) this.#start({ selection, report, text, depth, target });
  }

  /** Writes the numbers into the code. */
  async commit() {
    const { selection, depth, report: run, text, values, isWriting } = this.state.getState();
    const part = partOf({ selection, depth });
    if (!part || isWriting) return;
    const isNew = [...part.moves, ...part.sizes].some(({ name, value }) => (values[name] ?? value) !== value);
    if (!isNew) return this.cancel();
    const session = this.#session;
    this.state.setState({ isWriting: true });
    try {
      if (this.#tried?.values !== values) await this.#try();
      if (session !== this.#session) return;
      const { answer, report } = this.#tried!;
      await applyChange(answer.change, answer.before);
      const done = await runModel('preview');
      if (session !== this.#session) return;
      // The view has the new model now, unless the run was stopped.
      this.#start({ selection: report.selection, depth: report.depth, report: done?.report, text: textOfMain() });
      // Another run can have followed.
      void this.refresh();
    } catch (error) {
      if (session === this.#session) this.#start({ selection, depth, report: run, text, problem: messageOf(error) });
    }
  }
}

const messageOf = (error: unknown) => {
  if (error instanceof Cancelled) return 'The change was stopped. Try again.';
  return error instanceof Error ? error.message : String(error);
};

/** The state of the tool that moves and resizes parts, as long as it is used. */
export function usePartEditor(viewport: Viewport | undefined, isActive: boolean) {
  const editor = useMemo(() => viewport && new PartEditor(viewport), [viewport]);
  const report = useApp(({ run }) => run.report);
  useEffect(() => {
    if (!isActive) editor?.close();
  }, [editor, isActive]);
  useEffect(() => {
    if (isActive && report?.ok) void editor?.refresh();
  }, [report]);
  // Another project can have a call at the same place.
  const project = useApp((state) => state.project);
  useEffect(() => editor?.close(), [project]);
  return editor;
}

function usePart(editor: PartEditor) {
  const state = useStore(editor.state);
  const { run, check } = useApp();
  const isBusy = run.status === 'running' || check?.status === 'running';
  const part = state.shown ?? partOf(state);
  return { ...state, part, isReady: !isBusy && !state.isWriting && state.report === run.report };
}

const moved = (point: Vec3, by: Vec3, share = 1) => point.map((value, axis) => value + by[axis]! * share) as Vec3;

/** Axis arrows, rotation rings and sizing boxes on the selected part. Dragging them changes the numbers in the code. */
export function PartHandles({ viewport, editor }: { viewport: Viewport; editor: PartEditor }) {
  const { part, values, isReady, moving } = usePart(editor);
  const root = useRef<SVGSVGElement>(null);
  const label = useRef<HTMLSpanElement>(null);
  const [snap, setSnap] = useState(5);
  const [active, setActive] = useState<string>();
  const drag = useRef<{
    handle: Grip;
    pointer: number;
    value: number;
    from: number;
    session: number;
    rotation?: { ring: Ring; angle: number; step: number };
  }>(undefined);

  const rotating = part?.transform === 'rotate';
  const scaling = part?.transform === 'scale';
  const showMoves = part && (!part.sizes.length || moving) && part.moves.length > 0;
  const arrows = showMoves ? part.moves : [];
  const boxes = useMemo(() => (part && !showMoves ? sizeGrips(part) : []), [part, showMoves]);
  const gripId = (handle: Grip) => handle.label ?? handle.name;
  const valueOf = ({ name, value }: Handle) => values[name] ?? value;
  // What was dragged since the last answer.
  const shift = (part?.moves ?? []).reduce<Vec3>((sum, move) => moved(sum, move.along, valueOf(move) - move.value), [0, 0, 0]);
  const placeOf = (handle: Handle, isMove: boolean) =>
    moved(isMove ? handle.at : moved(handle.at, handle.along, valueOf(handle) - handle.value), shift);

  useEffect(() => {
    const update = () => {
      const svg = root.current;
      if (!svg || !part) return;
      const isVisible = (point: Vec3) => viewport.scaleAt(point) > 0;
      if (rotating) {
        const rotation = drag.current?.rotation;
        part.sizes.forEach((handle, i) => {
          const group = svg.querySelector<SVGGElement>(`[data-ring="${i}"]`)!;
          const selected = active === handle.name;
          const ring = (selected && rotation?.ring) || rotationRing(viewport, handle);
          group.style.display = ring && (!active || selected) ? '' : 'none';
          if (!ring) return;
          for (const line of group.querySelectorAll('.line,.reach')) line.setAttribute('d', ring.path);
          const zero = rotation ? drag.current!.from - drag.current!.value : handle.name === 'Z' ? 0 : 45;
          const angle = valueOf(handle);
          group.querySelector('.dial')!.setAttribute('d', selected ? ring.dial(zero, angle) : '');
          const tip = ring.point(zero + angle);
          group.querySelector('rect')!.setAttribute('transform', `translate(${tip.x} ${tip.y})`);
          if (selected) label.current!.style.transform = `translate(${tip.x + 14}px, ${tip.y - 26}px)`;
        });
        label.current!.hidden = !active;
        return;
      }
      const corners = part.corners.map((corner) => moved(corner, shift));
      const outline = corners.flatMap((from, i) =>
        [1, 2, 4].flatMap((bit) => {
          const to = corners[i | bit]!;
          if (i & bit || !isVisible(from) || !isVisible(to)) return [];
          const [a, b] = [viewport.project(from), viewport.project(to)];
          return `M${a.x} ${a.y}L${b.x} ${b.y}`;
        }),
      );
      svg.querySelector('.outline')!.setAttribute('d', outline.join(''));

      const grips = boxes.map((handle, i) => {
        const at = placeOf(handle, false);
        const place = viewport.project(at);
        const group = svg.querySelector<SVGGElement>(`[data-size="${i}"]`)!;
        group.style.display = isVisible(at) ? '' : 'none';
        group.setAttribute('transform', `translate(${place.x} ${place.y})`);
        return { ...place, name: gripId(handle) };
      });
      const tips = arrows.map((handle, i) => {
        const at = placeOf(handle, true);
        const group = svg.querySelector<SVGGElement>(`[data-move="${i}"]`)!;
        const perPixel = viewport.scaleAt(at);
        const start = viewport.project(at);
        const end = viewport.project(moved(at, handle.along, (ARROW * perPixel) / Math.hypot(...handle.along)));
        const [dx, dy] = [end.x - start.x, end.y - start.y];
        const length = Math.hypot(dx, dy);
        // An arrow that points at the eye can't be dragged.
        const isUseful = perPixel > 0 && length > 14;
        group.style.display = isUseful ? '' : 'none';
        const [x, y] = [dx / length, dy / length];
        const tip = { x: start.x + x * length, y: start.y + y * length };
        const back = (by: number, side: number) => `${tip.x - x * by - y * side} ${tip.y - y * by + x * side}`;
        for (const line of group.querySelectorAll('.line, .reach')) line.setAttribute('d', `M${start.x} ${start.y}L${back(6, 0)}`);
        group.querySelector('.tip')!.setAttribute('d', `M${tip.x} ${tip.y}L${back(13, 5)}L${back(13, -5)}Z`);
        return { ...tip, name: handle.name };
      });
      const shown = [...grips, ...tips].find(({ name }) => name === active);
      label.current!.hidden = !shown;
      if (shown) label.current!.style.transform = `translate(${shown.x + 12}px, ${shown.y - 26}px)`;
    };
    viewport.onFrame.add(update);
    viewport.redraw();
    return () => void viewport.onFrame.delete(update);
  });

  useEffect(() => {
    if (!isReady) return;
    const stop = (event: globalThis.KeyboardEvent) => {
      if (event.key !== 'Escape' || !drag.current) return;
      drag.current = undefined;
      setActive(undefined);
      editor.cancel();
    };
    window.addEventListener('keydown', stop);
    return () => window.removeEventListener('keydown', stop);
  }, [editor, isReady]);

  if (!part || (!part.moves.length && !part.sizes.length)) return null;

  const stepOf = (handle: Handle) => {
    if (rotating) return 1;
    const step = stepFor(viewport.scaleAt(handle.at) / Math.hypot(...handle.along));
    return scaling ? Math.min(step, Math.abs(handle.value) / 2) : step;
  };
  const limited = (value: number, step: number, isMove: boolean, initial: number) => {
    if (scaling) return tidy(initial < 0 ? Math.min(-step, value) : Math.max(step, value));
    return tidy(isMove || rotating ? value : Math.max(step, value));
  };
  const positionOf = (event: PointerEvent) => {
    const { left, top } = root.current!.getBoundingClientRect();
    return [event.clientX - left, event.clientY - top] as const;
  };
  const events = (handle: Grip, isMove: boolean) => ({
    role: 'slider',
    tabIndex: 0,
    'aria-label':
      handle.label ??
      (isMove ? `Move along ${handle.name}` : rotating ? `Rotate ${handle.name}` : scaling ? `Scale ${handle.name}` : handle.name),
    'aria-valuenow': valueOf(handle),
    'aria-disabled': !isReady,
    onPointerDown: (event: PointerEvent<SVGGElement>) => {
      if (!isReady || event.button !== 0 || drag.current) return;
      const ring = rotating ? rotationRing(viewport, handle) : undefined;
      const from = rotating ? ring?.sample(...positionOf(event))?.angle : viewport.slide(handle, ...positionOf(event));
      if (from === undefined) return;
      event.currentTarget.setPointerCapture(event.pointerId);
      // The handle stays the one from the start, because each answer has it at another place.
      setSnap(5);
      drag.current = {
        handle,
        pointer: event.pointerId,
        value: valueOf(handle),
        from,
        session: editor.session,
        rotation: ring && { ring, angle: from, step: 5 },
      };
      setActive(gripId(handle));
    },
    onPointerMove: (event: PointerEvent) => {
      const { current } = drag;
      // After a run or another choice, this handle belongs to other code.
      if (!current || current.pointer !== event.pointerId || current.session !== editor.session) return;
      if (current.rotation) {
        const rotation = current.rotation;
        const sample = rotation.ring.sample(...positionOf(event));
        if (!sample) return;
        rotation.angle = turn(rotation.angle, sample.angle, rotation.ring.edgeOn);
        const step = angleStep(sample.radius, event.shiftKey);
        if (rotation.step !== step) {
          rotation.step = step;
          setSnap(step);
        }
        const delta = rotation.angle - current.from;
        editor.set(handle.name, snappedAngle(current.value, delta, step));
        return;
      }
      const to = viewport.slide(current.handle, ...positionOf(event));
      if (to === undefined) return;
      // With Shift the steps are finer.
      const step = stepOf(current.handle) / (event.shiftKey ? 10 : 1);
      const value = Math.round((current.value + to - current.from) / step) * step;
      // A press without a move must not round the number.
      if (Math.abs(to - current.from) >= step / 2)
        editor.setValues(gripValues(current.handle, limited(value, step, isMove, current.value)));
      else if (handle.name in values) editor.setValues(gripValues(current.handle, current.value));
    },
    onPointerCancel: (event: PointerEvent) => {
      const { current } = drag;
      if (current?.pointer !== event.pointerId) return;
      drag.current = undefined;
      setActive(undefined);
      if (current.session === editor.session) editor.cancel();
    },
    onLostPointerCapture: (event: PointerEvent) => {
      const { current } = drag;
      if (current?.pointer !== event.pointerId) return;
      drag.current = undefined;
      setActive(undefined);
      if (current.session === editor.session) void editor.commit();
    },
    onKeyDown: (event: KeyboardEvent) => {
      const direction = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[event.key];
      if (!direction || !isReady) return;
      event.preventDefault();
      const step = stepOf(handle) / (event.shiftKey ? 10 : 1);
      setActive(gripId(handle));
      editor.setValues(gripValues(handle, limited(valueOf(handle) + direction * step, step, isMove, valueOf(handle))));
    },
    onKeyUp: (event: KeyboardEvent) => {
      if (!event.key.startsWith('Arrow')) return;
      setActive(undefined);
      void editor.commit();
    },
  });
  const current = [...boxes, ...arrows].find((handle) => gripId(handle) === active);
  return (
    <div className="part-handles" data-ready={isReady}>
      <svg ref={root}>
        {!rotating && <path className="outline" />}
        {arrows.map((handle, axis) => (
          <g key={handle.name} data-move={axis} style={{ color: axisColors[axis] }} {...events(handle, true)}>
            <path className="reach" />
            <path className="line" />
            <path className="tip" />
          </g>
        ))}
        {boxes.map((handle, i) =>
          rotating ? (
            <g
              key={'ring' + handle.name}
              data-ring={i}
              style={{ color: axisColors['XYZ'.indexOf(handle.name)] ?? 'var(--accent)' }}
              {...events(handle, false)}
            >
              <path className="reach" />
              <path className="line" />
              <path className="dial" />
              <rect x={-5} y={-5} width={10} height={10} rx={1} />
            </g>
          ) : (
            <g
              key={gripId(handle)}
              data-size={i}
              data-corner={handle.proportional ? true : undefined}
              style={{ color: handle.proportional ? '#00b7bf' : (axisColors[handle.axis ?? -1] ?? 'var(--accent)') }}
              {...events(handle, false)}
            >
              <circle className="reach" r={14} />
              <rect x={-6} y={-6} width={12} height={12} rx={1} />
            </g>
          ),
        )}
      </svg>
      <div className="dimensions" aria-hidden>
        <span ref={label} hidden>
          {current &&
            `${current.name} ${valueOf(current)}${rotating ? '°' : scaling ? '×' : ''}${drag.current?.rotation ? ' · ' + snap + '°' : ''}`}
        </span>
      </div>
    </div>
  );
}

/** A number of the part. The view follows while it is typed, and the code when it is done. */
function NumberField({
  editor,
  handle,
  value,
  disabled,
  unit,
}: {
  unit: string;
  editor: PartEditor;
  handle: Handle;
  value: number;
  disabled: boolean;
}) {
  const [text, setText] = useState<string>();
  return (
    <label style={{ color: axisColors['XYZ'.indexOf(handle.name)] }}>
      {handle.name}
      {unit}
      <input
        type="number"
        step="any"
        value={text ?? value}
        disabled={disabled && text === undefined}
        onChange={(event) => {
          setText(event.target.value);
          if (Number.isFinite(event.target.valueAsNumber)) editor.set(handle.name, event.target.valueAsNumber);
          else editor.cancel();
        }}
        onBlur={() => {
          if (text === undefined) return;
          setText(undefined);
          void editor.commit();
        }}
        onKeyDown={(event) => {
          if (event.key === 'Enter') event.currentTarget.blur();
          if (event.key !== 'Escape') return;
          setText(undefined);
          editor.cancel();
        }}
      />
    </label>
  );
}

/** The calls that made the selected part, and the numbers of one of them. */
export function PartBar({ editor, onClose }: { editor: PartEditor; onClose(): void }) {
  const { selection, depth, part, values, calls, problem, isReady, moving } = usePart(editor);
  const files = useApp((state) => state.files);
  const place = partOf({ selection, depth })?.place;
  const field = (handle: Handle) => (
    <NumberField
      unit={part?.transform === 'rotate' ? '°' : part?.transform === 'scale' ? '×' : ''}
      key={handle.name}
      editor={editor}
      handle={handle}
      value={values[handle.name] ?? handle.value}
      disabled={!isReady}
    />
  );
  const showCode = () =>
    place &&
    void attempt(async () => {
      const { position } = await textForEditor(place.path);
      await goTo({ path: place.path, offset: position(place.from) });
    });
  return (
    <div className="float-bar" role="group" aria-label="Move and resize">
      {selection?.parts.map(({ place: { path, line, name }, depth: own, moves, transform }) => (
        <button
          key={own}
          type="button"
          className="choice"
          title={moves.length || transform ? `Line ${line} of ${path}` : `Line ${line} of ${path}. Open that file to change it.`}
          aria-pressed={own === depth}
          disabled={(!moves.length && !transform) || !isReady}
          onClick={() => editor.choose(own)}
        >
          {name}
        </button>
      ))}
      {!!part?.moves.length && !!part.sizes.length && (
        <div role="group" aria-label="Handles">
          {['Resize', 'Move'].map((name) => (
            <button
              key={name}
              className="choice"
              type="button"
              aria-pressed={moving === (name === 'Move')}
              disabled={!isReady}
              onClick={() => editor.state.setState({ moving: name === 'Move' })}
            >
              {name}
            </button>
          ))}
        </div>
      )}
      {place && files.includes(place.path) && isOwn(place) && <IconButton icon={CodeXml} label="Show the code" onClick={showCode} />}
      <IconButton icon={X} label="Close" onClick={onClose} />
      {part && !part.transform && <div className="fields">{part.moves.map(field)}</div>}
      {part && part.sizes.length > 0 && <div className="fields">{part.sizes.map(field)}</div>}
      <p role="status" className={problem ? 'problem' : undefined}>
        {problem ??
          (calls.length ? (
            calls.map((call) => <code key={call}>{call}</code>)
          ) : !part ? (
            'Click a part to move or resize it.'
          ) : part.computed.length ? (
            <>Computed in the code: {part.computed.map(([name, code]) => `${name} = ${code}`).join(', ')}</>
          ) : part.transform && !part.sizes.length ? (
            'Edit this transform in the code.'
          ) : part.transform === 'rotate' ? (
            'Drag inside the ring for 45° steps, on it for 5°, or outside for 1°. Hold Shift for 0.1°.'
          ) : part.sizes.length && !moving ? (
            'Drag a face box to resize. Teal corners keep proportions. Hold Shift for finer steps.'
          ) : (
            'Drag an arrow to move. Hold Shift for finer steps.'
          ))}
      </p>
    </div>
  );
}
