import { Check, Undo2, X } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { createStore, useStore } from 'zustand';
import { applyChange } from '../editor/changes.ts';
import { Cancelled, type Shape, type Vec3 } from '../host/types.ts';
import { stepFor, tidy } from '../lib/values.ts';
import { askModel, attempt, runModel, useApp } from '../store.ts';
import { FacePlane, type Placement, type Point } from '../viewport/plane.ts';
import type { Surface, Viewport } from '../viewport/viewport.ts';
import { IconButton } from './controls.tsx';
import { askForChange, type Answer } from './model-tools.tsx';

/** Pixels from the cursor to a point that it takes. */
const NEAR = 10;
/** Pixels that a press may move and still be a click. */
const STILL = 4;

type Kind = Shape['kind'];
const kinds: [Kind, string][] = [
  ['rectangle', 'Rectangle'],
  ['circle', 'Circle'],
  ['polygon', 'Outline'],
];

interface SketchState {
  face: { surface: { point: Vec3; normal: Vec3 }; plane: FacePlane; snaps: Point[]; report: unknown } | undefined;
  shapes: Shape[];
  /** What the next clicks draw. */
  kind: Kind | undefined;
  /** The points of the unfinished shape. */
  points: Point[];
  cursor: Point | undefined;
  problem: string | undefined;
}

const nothing: SketchState = { face: undefined, shapes: [], kind: undefined, points: [], cursor: undefined, problem: undefined };

const distance = ([ax, ay]: Point, [bx, by]: Point) => Math.hypot(ax - bx, ay - by);

/** The shape that goes through these points, if it has an area. */
function shapeOf(kind: Kind, points: Point[]): Shape | undefined {
  const [first, last] = [points[0], points.at(-1)];
  if (!first || !last) return undefined;
  switch (kind) {
    case 'rectangle':
      return first[0] !== last[0] && first[1] !== last[1] ? { kind, from: first, to: last } : undefined;
    case 'circle': {
      const radius = tidy(distance(first, last));
      return radius > 0 ? { kind, center: first, radius } : undefined;
    }
    case 'polygon':
      return points.length > 2 ? { kind, points } : undefined;
  }
}

/** Draws shapes on a flat face of the model. */
class SketchEditor {
  readonly state = createStore<SketchState>(() => nothing);
  /** Where the button went down, unless that was given up. */
  #pressed: { x: number; y: number; isFirst: boolean } | undefined;
  #session = 0;

  constructor(readonly viewport: Viewport) {}

  #start(state: Partial<SketchState> = {}) {
    this.#session++;
    this.viewport.pen = undefined;
    this.viewport.setPreview(undefined);
    this.state.setState({ ...nothing, ...state });
  }

  close() {
    this.#start();
  }

  async pick({ point, normal, feature }: Surface) {
    // What is drawn stays when the view is only turned.
    if (this.state.getState().shapes.length) return;
    if (feature.kind !== 'plane') return this.#start({ problem: 'This surface is not flat. Click a flat face.' });
    this.#start();
    const session = this.#session;
    const surface = { point, normal };
    try {
      const { json } = await askModel<Placement>({ op: 'plane', surface });
      if (session !== this.#session) return;
      const plane = new FacePlane(json);
      const snaps = this.viewport.pointsOn(plane).map((at) => at.map(tidy) as Point);
      this.state.setState({ face: { surface, plane, snaps, report: useApp.getState().run.report } });
      this.viewport.lookAt(plane, feature.triangles);
      this.draw('rectangle');
    } catch (error) {
      if (session !== this.#session || error instanceof Cancelled) return;
      this.#start({ problem: error instanceof Error ? error.message : String(error) });
    }
  }

  draw(kind: Kind | undefined) {
    this.#pressed = undefined;
    this.state.setState({ kind, points: [], cursor: undefined });
    this.viewport.pen = kind && {
      down: (x, y) => this.#down(x, y),
      move: (x, y) => this.state.setState({ cursor: this.#at(x, y) }),
      up: (x, y) => this.#up(x, y),
      cancel: () => this.#giveUp(),
    };
    this.viewport.redraw();
  }

  /** The place below the cursor: a corner or a centre if one is near, or else a round number. */
  #at(x: number, y: number): Point | undefined {
    const { face, kind, points } = this.state.getState();
    const place = face && this.viewport.onPlane(face.plane, x, y);
    if (!place) return undefined;
    const pixels = (point: Point) => {
      const { x: left, y: top } = this.viewport.project(face.plane.toModel(point));
      return Math.hypot(left - x, top - y);
    };
    const own = kind === 'polygon' ? points.slice(0, 1) : [];
    const near = [...own, ...face.snaps].map((point) => ({ point, pixels: pixels(point) })).filter(({ pixels }) => pixels < NEAR);
    if (near.length) return near.reduce((best, next) => (next.pixels < best.pixels ? next : best)).point;
    const step = stepFor(this.viewport.scaleAt(face.plane.toModel(place)));
    return place.map((value) => tidy(Math.round(value / step) * step)) as Point;
  }

  #down(x: number, y: number) {
    const { points, kind } = this.state.getState();
    const at = this.#at(x, y);
    this.#pressed = { x, y, isFirst: !points.length };
    if (at && !points.length && kind !== 'polygon') this.state.setState({ points: [at], cursor: at });
  }

  /** Forgets the press, and the point that it made. */
  #giveUp() {
    const pressed = this.#pressed;
    this.#pressed = undefined;
    if (pressed?.isFirst) this.state.setState({ points: [] });
    return pressed;
  }

  #up(x: number, y: number) {
    const { points, kind } = this.state.getState();
    const pressed = this.#pressed;
    this.#pressed = undefined;
    if (!pressed) return;
    const at = this.#at(x, y);
    if (!at || !kind) return;
    if (kind === 'polygon') {
      const isClosed = points.length > 2 && distance(at, points[0]!) === 0;
      if (isClosed) this.finish();
      else if (!points.length || distance(at, points.at(-1)!) > 0) this.state.setState({ points: [...points, at], cursor: at });
      return;
    }
    // Pressing and moving draws the shape, and so do two clicks.
    const isClick = Math.hypot(x - pressed.x, y - pressed.y) < STILL;
    if (pressed.isFirst && isClick) return;
    this.finish(at);
  }

  finish(last?: Point) {
    const { kind, points, shapes } = this.state.getState();
    const shape = kind && shapeOf(kind, last ? [...points, last] : points);
    if (!shape) return;
    this.draw(undefined);
    this.state.setState({ shapes: [...shapes, shape] });
  }

  /** Gives up the press, the last point, the shape, or the drawing. */
  stepBack() {
    if (this.#giveUp()) return;
    const { points, kind } = this.state.getState();
    if (points.length > 1) this.state.setState({ points: points.slice(0, -1) });
    else if (points.length) this.state.setState({ points: [] });
    else if (kind) this.draw(undefined);
  }

  removeLast() {
    this.state.setState(({ shapes }) => ({ shapes: shapes.slice(0, -1) }));
  }

  changeLast(shape: Shape) {
    this.state.setState(({ shapes }) => ({ shapes: [...shapes.slice(0, -1), shape] }));
  }

  /** The face can be gone after a run. */
  leaveOld(report: unknown) {
    const { face } = this.state.getState();
    if (face && face.report !== report) this.#start();
  }
}

/** The state of the tool that draws on faces, as long as it is used. */
export function useSketchEditor(viewport: Viewport | undefined, isActive: boolean) {
  const editor = useMemo(() => viewport && new SketchEditor(viewport), [viewport]);
  const report = useApp(({ run }) => run.report);
  useEffect(() => {
    if (!isActive) return editor?.close();
    const listen = (event: KeyboardEvent) => {
      if (event.target instanceof HTMLElement && event.target.closest('input, .cm-editor, dialog')) return;
      if (event.key === 'Escape') editor?.stepBack();
      else if (event.key === 'Enter') editor?.finish();
    };
    window.addEventListener('keydown', listen);
    return () => window.removeEventListener('keydown', listen);
  }, [editor, isActive]);
  useEffect(() => editor?.leaveOld(report), [editor, report]);
  return editor;
}

const SIDES = 72;

/** The outline of a shape as points, closed if it is finished. */
function outlineOf(shape: Shape): Point[] {
  switch (shape.kind) {
    case 'rectangle': {
      const [[left, low], [right, high]] = [shape.from, shape.to];
      return [
        [left, low],
        [right, low],
        [right, high],
        [left, high],
        [left, low],
      ];
    }
    case 'circle': {
      const [x, y] = shape.center;
      const angles = Array.from({ length: SIDES + 1 }, (_, i) => (i * 2 * Math.PI) / SIDES);
      return angles.map((angle) => [x + shape.radius * Math.cos(angle), y + shape.radius * Math.sin(angle)]);
    }
    case 'polygon':
      return [...shape.points, shape.points[0]!];
  }
}

/** The lines that are drawn, the points that the cursor takes, and the size of what is being drawn. */
export function SketchLines({ viewport, editor }: { viewport: Viewport; editor: SketchEditor }) {
  const { face, shapes, kind, points, cursor } = useStore(editor.state);
  const root = useRef<HTMLDivElement>(null);
  const all = cursor && points.length ? [...points, cursor] : points;
  // An outline stays open until its last click.
  const growing = kind === 'polygon' ? undefined : kind && shapeOf(kind, all);
  const lines = [...shapes, ...(growing ? [growing] : [])].map(outlineOf);
  if (kind === 'polygon' && all.length > 1) lines.push(all);
  const from = points.at(-1);
  const size = !cursor
    ? ''
    : growing?.kind === 'rectangle'
      ? `${tidy(Math.abs(growing.to[0] - growing.from[0]))} × ${tidy(Math.abs(growing.to[1] - growing.from[1]))}`
      : growing?.kind === 'circle'
        ? `r ${tidy(growing.radius)}`
        : kind === 'polygon' && from
          ? `${tidy(distance(from, cursor)).toFixed(2)}`
          : cursor.join(', ');

  useEffect(() => {
    const update = () => {
      if (!root.current) return;
      if (!face) {
        for (const path of root.current.querySelectorAll('path')) path.removeAttribute('d');
        return;
      }
      const place = (point: Point) => viewport.project(face.plane.toModel(point));
      const draw = (point: Point, i: number) => {
        const { x, y } = place(point);
        return `${i ? 'L' : 'M'}${x} ${y}`;
      };
      root.current.querySelector('.lines')!.setAttribute('d', lines.map((line) => line.map(draw).join('')).join(''));
      const dots = kind ? face.snaps.map((point) => `${draw(point, 0)}h0`) : [];
      root.current.querySelector('.snaps')!.setAttribute('d', dots.join(''));
      const [dot, label] = [root.current.querySelector('circle')!, root.current.querySelector('span')!];
      label.hidden = !cursor;
      dot.style.display = cursor ? '' : 'none';
      if (!cursor) return;
      const { x, y } = place(cursor);
      dot.setAttribute('transform', `translate(${x} ${y})`);
      label.style.transform = `translate(${x + 14}px, ${y - 28}px)`;
    };
    viewport.onFrame.add(update);
    viewport.redraw();
    return () => void viewport.onFrame.delete(update);
  });
  return (
    <div className="sketch-lines" ref={root}>
      <svg>
        <path className="snaps" />
        <path className="lines" />
        <circle r={4.5} />
      </svg>
      <div className="dimensions" aria-hidden>
        <span hidden>{size}</span>
      </div>
    </div>
  );
}

function Field({ label, value, onChange }: { label: string; value: number; onChange(value: number): void }) {
  const [text, setText] = useState<string>();
  return (
    <label>
      {label}
      <input
        type="number"
        step="any"
        value={text ?? value}
        onChange={(event) => {
          setText(event.target.value);
          if (Number.isFinite(event.target.valueAsNumber)) onChange(event.target.valueAsNumber);
        }}
        onBlur={() => setText(undefined)}
      />
    </label>
  );
}

/** The position and size of a shape. A rectangle is placed by its lower left corner. */
function ShapeFields({ shape, onChange }: { shape: Shape; onChange(shape: Shape): void }) {
  if (shape.kind === 'polygon') return null;
  if (shape.kind === 'circle') {
    const { center, radius } = shape;
    return (
      <div className="fields">
        <Field label="X" value={center[0]} onChange={(x) => onChange({ ...shape, center: [x, center[1]] })} />
        <Field label="Y" value={center[1]} onChange={(y) => onChange({ ...shape, center: [center[0], y] })} />
        <Field label="Radius" value={radius} onChange={(radius) => onChange({ ...shape, radius })} />
      </div>
    );
  }
  const [x, y] = [0, 1].map((axis) => Math.min(shape.from[axis]!, shape.to[axis]!)) as Point;
  const [width, length] = [0, 1].map((axis) => tidy(Math.abs(shape.from[axis]! - shape.to[axis]!))) as Point;
  const change = (x: number, y: number, width: number, length: number) =>
    onChange({ kind: 'rectangle', from: [x, y], to: [tidy(x + width), tidy(y + length)] });
  return (
    <div className="fields">
      <Field label="X" value={x} onChange={(x) => change(x, y, width, length)} />
      <Field label="Y" value={y} onChange={(y) => change(x, y, width, length)} />
      <Field label="Width" value={width} onChange={(width) => change(x, y, width, length)} />
      <Field label="Length" value={length} onChange={(length) => change(x, y, width, length)} />
    </div>
  );
}

const hints: Record<Kind, string> = {
  rectangle: 'Press at a corner and drag to the opposite one.',
  circle: 'Press at the centre and drag to the edge.',
  polygon: 'Click the corners. Click the first one again, or press Enter, to close the outline.',
};

/** What is drawn, and whether it is added to the object or cut out. The view shows the result first. */
export function SketchBar({ editor, onClose }: { editor: SketchEditor; onClose(): void }) {
  const { viewport } = editor;
  const { face, shapes, kind, problem: refusal } = useStore(editor.state);
  const [isCut, setIsCut] = useState(false);
  const [height, setHeight] = useState('5');
  const [answer, setAnswer] = useState<Answer>();
  const [problem, setProblem] = useState<string>();
  const isBusy = useApp(({ run, check }) => run.status === 'running' || check?.status === 'running');

  useEffect(() => {
    let isCurrent = true;
    setAnswer(undefined);
    setProblem(undefined);
    if (!face || !shapes.length || isBusy) return viewport.setPreview(undefined);
    const ask = async () => {
      try {
        const request = { op: 'draw', surface: face.surface, shapes, height: Number(height), cut: isCut };
        const { answer, preview } = await askForChange(request);
        if (!isCurrent) return;
        viewport.setPreview(preview);
        setAnswer(answer);
      } catch (error) {
        if (!isCurrent) return;
        viewport.setPreview(undefined);
        if (error instanceof Cancelled) setProblem('The preview was stopped. Change the drawing to try again.');
        else setProblem(error instanceof Error ? error.message : String(error));
      }
    };
    const timer = setTimeout(() => void ask(), 150);
    return () => {
      isCurrent = false;
      clearTimeout(timer);
    };
  }, [viewport, face, shapes, height, isCut, isBusy]);

  const last = shapes.at(-1);
  const text = refusal ?? problem;
  return (
    <form
      className="float-bar"
      aria-label="Draw on a face"
      onSubmit={(event) => {
        event.preventDefault();
        if (!answer) return;
        void attempt(async () => {
          await applyChange(answer.change, answer.before);
          editor.close();
          if (!useApp.getState().settings.autoRun) await runModel('preview');
        });
      }}
    >
      {face &&
        kinds.map(([name, label]) => (
          <button
            key={name}
            type="button"
            className="choice"
            aria-pressed={kind === name}
            onClick={() => editor.draw(kind === name ? undefined : name)}
          >
            {label}
          </button>
        ))}
      {shapes.length > 0 && <IconButton icon={Undo2} label="Remove the last shape" onClick={() => editor.removeLast()} />}
      <IconButton icon={X} label="Close" onClick={onClose} />
      {last && <ShapeFields key={shapes.length} shape={last} onChange={(shape) => editor.changeLast(shape)} />}
      {last && (
        <div className="fields">
          {([false, true] as const).map((cut) => (
            <button key={String(cut)} type="button" className="choice" aria-pressed={isCut === cut} onClick={() => setIsCut(cut)}>
              {cut ? 'Cut' : 'Add'}
            </button>
          ))}
          <label>
            {isCut ? 'Depth' : 'Height'}
            <input type="number" min={0} step="any" value={height} onChange={(event) => setHeight(event.target.value)} />
          </label>
          <button type="submit" className="primary" disabled={!answer}>
            <Check size={14} /> Apply
          </button>
        </div>
      )}
      <p role="status" className={text ? 'problem' : undefined}>
        {text ??
          (!face
            ? 'Click a flat face to draw on it.'
            : kind
              ? hints[kind]
              : answer
                ? answer.change.calls.map((call) => <code key={call}>{call}</code>)
                : shapes.length
                  ? 'Computing the preview'
                  : 'Choose what to draw.')}
      </p>
    </form>
  );
}
