import {
  Box,
  CodeXml,
  FlipHorizontal2,
  Grid3x3,
  House,
  Move3d,
  Pause,
  PencilRuler,
  Play,
  PrinterCheck,
  Redo2,
  Ruler,
  SlidersHorizontal,
  SquareRoundCorner,
  SquareSplitHorizontal,
  X,
} from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Vector3 } from 'three';
import { execute, viewportActions } from '../commands.ts';
import { Cancelled, type Place, type Vec3 } from '../host/types.ts';
import { attempt, camera, changeSettings, goTo, mainFile, setTime, useApp } from '../store.ts';
import { views, type ViewName } from '../viewport/camera.ts';
import type { Curve } from '../viewport/features.ts';
import type { Measurement } from '../viewport/measure.ts';
import { Viewport, axisColors, legs, type Section, type Tool } from '../viewport/viewport.ts';
import { CommandButton, IconButton, Menu } from './controls.tsx';
import { CodeBar, EdgeBar, findCode, isOwn } from './model-tools.tsx';
import { PartBar, PartHandles, usePartEditor } from './part-tool.tsx';
import { SketchBar, SketchLines, useSketchEditor } from './sketch-tool.tsx';

const axisNames = ['X', 'Y', 'Z'] as const;
const towards: Record<string, ViewName> = { X: 'right', '-X': 'left', Y: 'back', '-Y': 'front', Z: 'top', '-Z': 'bottom' };
const millimetres = (value: number) =>
  value.toLocaleString('en', { minimumFractionDigits: 2, maximumFractionDigits: 2, useGrouping: false });

/** Little axes that turn with the view. A click looks along an axis, and dragging turns the view. */
function Compass({ viewport }: { viewport: Viewport }) {
  const settings = useApp((state) => state.settings);
  const glyphs = { X: 'M-3.2 -4.1 3.2 4.1 M3.2 -4.1 -3.2 4.1', Y: 'M-3.4 -4.1 0 0 3.4 -4.1 M0 0V4.1', Z: 'M-3.2 -4.1H3.2L-3.2 4.1H3.2' };
  const root = useRef<SVGSVGElement>(null);
  const drag = useRef<{ pointer: number; isDown: boolean; x: number; y: number; moved: number }>(undefined);
  useEffect(() => {
    const update = () => {
      const inverse = viewport.orbit.quaternion.invert();
      const items = [...root.current!.querySelectorAll<SVGGElement>('[data-axis]')].map((group) => {
        const [axis, sign] = [Number(group.dataset.axis), Number(group.dataset.sign)];
        const end = new Vector3().setComponent(axis, sign).applyQuaternion(inverse);
        group.querySelector('line')!.setAttribute('x2', String(end.x * 26));
        group.querySelector('line')!.setAttribute('y2', String(-end.y * 26));
        group.querySelector('.end')!.setAttribute('transform', `translate(${end.x * 32} ${-end.y * 32})`);
        return { group, depth: end.z };
      });
      items.sort((a, b) => a.depth - b.depth).forEach(({ group }) => root.current!.append(group));
    };
    viewport.onFrame.add(update);
    viewport.redraw();
    return () => void viewport.onFrame.delete(update);
  }, [viewport]);
  const isClick = () => !drag.current || drag.current.moved < 4;
  const release = ({ pointerId }: { pointerId: number }) => {
    if (drag.current?.pointer === pointerId) drag.current.isDown = false;
  };
  return (
    <div className="compass" role="group" aria-label="View">
      <strong>View</strong>
      <svg
        ref={root}
        viewBox="-46 -46 92 92"
        aria-label="View direction"
        onPointerDown={({ clientX: x, clientY: y, pointerId, button }) => {
          if (button === 0 && !drag.current?.isDown) drag.current = { pointer: pointerId, isDown: true, x, y, moved: 0 };
        }}
        onPointerMove={({ clientX: x, clientY: y, pointerId, currentTarget }) => {
          const last = drag.current;
          if (!last?.isDown || last.pointer !== pointerId) return;
          const [dx, dy] = [x - last.x, y - last.y];
          drag.current = { ...last, x, y, moved: last.moved + Math.abs(dx) + Math.abs(dy) };
          if (isClick()) return;
          currentTarget.setPointerCapture(pointerId);
          viewport.turn(dx * 2, dy * 2);
        }}
        onPointerUp={release}
        onPointerCancel={release}
        onPointerLeave={release}
      >
        <circle className="disc" r={45} />
        <circle r={4} fill="#88909a" />
        {axisNames.flatMap((name, axis) =>
          [1, -1].map((sign) => (
            <g key={name + sign} data-axis={axis} data-sign={sign} style={{ color: axisColors[axis] }}>
              <line stroke="currentColor" strokeWidth={sign > 0 ? 2.5 : 1} opacity={sign > 0 ? 1 : 0.6} />
              <g className="end" onClick={() => isClick() && viewport.look(towards[(sign < 0 ? '-' : '') + name]!)}>
                <title>{`Look at the ${towards[(sign < 0 ? '-' : '') + name]}`}</title>
                <circle
                  r={sign > 0 ? 9 : 5.5}
                  fill={sign > 0 ? 'currentColor' : 'var(--viewport)'}
                  stroke="currentColor"
                  strokeWidth={1.5}
                />
                {sign > 0 && (
                  <path d={glyphs[name]} fill="none" stroke="white" strokeWidth={1.7} strokeLinecap="round" strokeLinejoin="round" />
                )}
              </g>
            </g>
          )),
        )}
      </svg>
      <Menu
        label="View options"
        className="icon-button"
        button={<Box size={16} />}
        entries={() => [
          { label: 'Perspective', hint: !settings.orthographic ? '✓' : undefined, onSelect: () => changeSettings({ orthographic: false }) },
          { label: 'Orthographic', hint: settings.orthographic ? '✓' : undefined, onSelect: () => changeSettings({ orthographic: true }) },
          {
            label: 'Isometric',
            onSelect: () => {
              changeSettings({ orthographic: true });
              viewport.orbit.rotation.set(54.735610317, 0, 45);
              viewport.redraw();
            },
          },
          {
            label: 'Shaded',
            hint: !settings.wireframe && !settings.edges ? '✓' : undefined,
            onSelect: () => changeSettings({ wireframe: false, edges: false }),
          },
          {
            label: 'Shaded with outlines',
            hint: !settings.wireframe && settings.edges ? '✓' : undefined,
            onSelect: () => changeSettings({ wireframe: false, edges: true }),
          },
          {
            label: 'Wireframe',
            hint: settings.wireframe ? '✓' : undefined,
            onSelect: () => changeSettings({ wireframe: true }),
          },
          { label: 'Show axes', hint: settings.axes ? '✓' : undefined, onSelect: () => execute('axes') },
          { label: 'Fit to view', onSelect: () => execute('fit') },
          ...(Object.keys(views) as ViewName[]).map((name) => ({
            label: name.charAt(0).toUpperCase() + name.slice(1),
            onSelect: () => viewport.look(name),
          })),
        ]}
      />
      <IconButton icon={Grid3x3} label="Ground grid" active={settings.grid} onClick={() => execute('grid')} />
      <IconButton icon={House} label="Default view" onClick={() => viewport.home()} />
      <IconButton icon={Redo2} label="Look from the other side" onClick={() => viewport.turnAround()} />
    </div>
  );
}

/** The numbers beside the lines of a measurement. */
function Dimensions({ viewport, between }: { viewport: Viewport; between: [Vec3, Vec3] }) {
  const root = useRef<HTMLDivElement>(null);
  const lines = [...legs(between), between].map(([from, to], axis) => {
    const length = Math.hypot(...from.map((value, i) => to[i]! - value));
    return { from, to, length, name: axisNames[axis] };
  });
  // A distance along one axis has its number there.
  const shown = lines.filter(({ length, name }) => length > 5e-4 && (name || lines.filter((line) => line.length > 5e-4).length > 2));
  useEffect(() => {
    const update = () => {
      const placed: { x: number; y: number }[] = [];
      shown.forEach(({ from, to, name }, i) => {
        const [a, b] = [viewport.project(from), viewport.project(to)];
        const label = root.current!.children[i] as HTMLElement;
        // There is no room beside a line that is shorter than its number. The readout has it, too.
        label.hidden = name !== undefined && Math.hypot(a.x - b.x, a.y - b.y) < 34;
        if (label.hidden) return;
        const [x, middle] = [(a.x + b.x) / 2, (a.y + b.y) / 2];
        const isFree = (y: number) => placed.every((other) => Math.abs(other.y - y) > 19 || Math.abs(other.x - x) > 76);
        const y = [0, -20, 20, -40, 40, -60, 60].map((shift) => middle + shift).find(isFree) ?? middle;
        placed.push({ x, y });
        label.style.transform = `translate(${x}px, ${y}px) translate(-50%, -50%)`;
      });
    };
    viewport.onFrame.add(update);
    viewport.redraw();
    return () => void viewport.onFrame.delete(update);
  });
  return (
    <div ref={root} className="dimensions" aria-hidden>
      {shown.map(({ name, length }) => (
        <span key={name ?? 'distance'} style={{ background: name && axisColors[axisNames.indexOf(name)] }}>
          {name} {millimetres(length)}
        </span>
      ))}
    </div>
  );
}

/** Sizes of the model, or of a measurement, like the display on a milling machine. */
function Readout({ measured }: { measured: Measurement | undefined }) {
  const report = useApp((state) => state.run.report);
  // Like the model, the sizes stay while the program has an error.
  const lastGood = useRef(report?.summary);
  if (report && (report.ok || report.summary)) lastGood.current = report.summary;
  const summary = lastGood.current;
  const { between, at, diameter, angle } = measured ?? {};
  const size = measured
    ? (at ?? (between && between[0].map((value, i) => Math.abs(between[1][i]! - value))))
    : summary?.min && summary.max && summary.max.map((value, i) => value - summary.min![i]!);
  const more: [sign: string, name: string, value: string][] = [];
  if (between) more.push(['↔', 'Distance', millimetres(Math.hypot(...between[0].map((value, i) => between[1][i]! - value)))]);
  if (diameter !== undefined) more.push(['⌀', 'Diameter', millimetres(diameter)]);
  if (angle !== undefined) more.push(['∠', 'Angle', millimetres(angle) + '°']);
  return (
    <div className="readout" aria-label={measured ? 'Measurement in millimetres' : 'Size of the model in millimetres'}>
      {axisNames.map((name, axis) => (
        <div key={name}>
          <span style={{ background: axisColors[axis] }}>{name}</span>
          <output>{size?.[axis] === undefined ? '––––' : millimetres(size[axis])}</output>
        </div>
      ))}
      {more.map(([sign, name, value]) => (
        <div key={name}>
          <span className="distance" title={name}>
            {sign}
          </span>
          <output aria-label={name}>{value}</output>
        </div>
      ))}
      <p>
        {measured
          ? measured.text
          : summary?.dimensions === 3
            ? `${summary.volume! >= 1000 ? (summary.volume! / 1000).toFixed(2) + ' cm³' : summary.volume!.toFixed(1) + ' mm³'}, ${summary.triangles!.toLocaleString('en')} triangles`
            : summary
              ? `${summary.area.toFixed(1)} mm², flat`
              : 'Size in mm'}
      </p>
    </div>
  );
}

function Animation() {
  const time = useApp((state) => state.time);
  const status = useApp((state) => state.run.status);
  const [playing, setPlaying] = useState(false);
  const [steps, setSteps] = useState(50);
  useEffect(() => {
    if (!playing || status === 'running') return;
    if (status === 'failed') return setPlaying(false);
    // The next picture is computed when this one is done.
    const timer = setTimeout(() => void setTime((Math.round(time * steps + 1) % steps) / steps), 40);
    return () => clearTimeout(timer);
  }, [playing, status, time, steps]);
  return (
    <div className="float-bar">
      <IconButton icon={playing ? Pause : Play} label={playing ? 'Pause' : 'Play'} onClick={() => setPlaying(!playing)} />
      <input
        type="range"
        aria-label="Time, $t"
        min={0}
        max={1}
        step={1 / steps}
        value={time}
        onChange={(event) => void setTime(event.target.valueAsNumber)}
      />
      <output>{time.toFixed(2)}</output>
      <label>
        Steps
        <input
          type="number"
          min={2}
          max={1000}
          value={steps}
          onChange={(event) => setSteps(Math.max(2, event.target.valueAsNumber || 2))}
        />
      </label>
    </div>
  );
}

function SectionBar({
  viewport,
  section,
  onChange,
}: {
  viewport: Viewport;
  section: Section;
  onChange(section: Section | undefined): void;
}) {
  return (
    <div className="float-bar" aria-label="Section">
      {axisNames.map((name, axis) => (
        <button
          key={name}
          className="choice"
          aria-pressed={section.axis === axis}
          onClick={() => onChange({ ...section, axis: axis as 0 | 1 | 2 })}
        >
          {name}
        </button>
      ))}
      <input
        type="range"
        aria-label="Position of the section"
        min={0}
        max={1}
        step={0.005}
        value={section.position}
        onChange={(event) => onChange({ ...section, position: event.target.valueAsNumber })}
      />
      <output>{millimetres(viewport.sectionAt(section))}</output>
      <IconButton icon={FlipHorizontal2} label="Show the other side" onClick={() => onChange({ ...section, flip: !section.flip })} />
      <IconButton icon={X} label="Close the section" onClick={() => onChange(undefined)} />
    </div>
  );
}

export function ModelPane() {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [viewport, setViewport] = useState<Viewport>();
  const [problem, setProblem] = useState<string>();
  const [section, setSection] = useState<Section>();
  const [tool, setTool] = useState<Tool>();
  const [measured, setMeasured] = useState<Measurement>();
  const [edges, setEdges] = useState<Curve[]>([]);
  const [places, setPlaces] = useState<Place[]>();
  /** Counts the questions about surfaces, because only the answer to the last one matters. */
  const lookups = useRef(0);
  const { settings, run, check } = useApp();
  const path = useApp((state) => mainFile(state));
  const usesTime = useApp((state) => (path ? /\$t\b/.test(state.open[path]?.text ?? '') : false));
  const projectId = useApp((state) => state.project?.id);
  const shownFor = useRef<string>(undefined);

  useEffect(() => {
    let created: Viewport;
    try {
      created = new Viewport(canvas.current!, useApp.getState().settings);
    } catch {
      setProblem('This view needs WebGL, which is switched off or not supported here.');
      return;
    }
    setViewport(created);
    camera.read = () => created.orbit.read();
    viewportActions.fit = () => created.fit();
    viewportActions.picture = () => created.picture();
    viewportActions.show = (finding) => created.show(finding);
    return () => {
      camera.read = viewportActions.fit = viewportActions.picture = viewportActions.show = undefined;
      created.dispose();
    };
  }, []);

  useEffect(() => viewport?.setDisplay(settings), [viewport, settings]);
  useEffect(() => {
    if (!viewport) return;
    viewport.setTheme();
    const system = matchMedia('(prefers-color-scheme: dark)');
    const update = () => viewport.setTheme();
    system.addEventListener('change', update);
    return () => system.removeEventListener('change', update);
  }, [viewport, settings.theme]);

  useEffect(() => {
    if (!viewport) return;
    const { report, data } = run;
    // A failed run keeps the last good model on screen.
    if (!report || !data || (!report.scene?.parts.length && !report.ok)) return;
    const shown = `${projectId}/${run.path}`;
    viewport.setModel(report.scene?.parts ?? [], data, shownFor.current !== shown || viewport.isEmpty);
    if (report.scene?.parts.length) shownFor.current = shown;
  }, [viewport, run.report, run.data]);

  useEffect(() => viewport?.setSection(section), [viewport, section]);

  const findings = settings.showCheck && check && !check.outdated ? check.findings : undefined;
  useEffect(() => {
    const marks = (findings ?? []).map(({ kind, severity }, index) => {
      const selected = index === check!.selected;
      // Separate parts are no fault, so they are shown on request only.
      return { corners: check!.marks[index]!, severity, selected, isShown: selected || kind !== 'parts' };
    });
    viewport?.setMarks(marks.filter(({ corners, isShown }) => corners.length && isShown));
  }, [viewport, findings, check?.selected]);

  const editor = usePartEditor(viewport, tool === 'parts');
  const sketch = useSketchEditor(viewport, tool === 'sketch');

  useEffect(() => {
    if (!viewport) return;
    viewport.onMeasure = (measurement) => setMeasured(tool === 'measure' ? measurement : undefined);
    viewport.onEdges = setEdges;
    viewport.onSurface = (surface, purpose) =>
      void attempt(async () => {
        if (purpose === 'parts') return editor?.pick(surface);
        if (purpose === 'sketch') return sketch?.pick(surface);
        try {
          const number = ++lookups.current;
          const places = await findCode(surface);
          // Another tool was chosen, or another surface.
          if (number !== lookups.current) return;
          setTool('code');
          setPlaces(places);
          const own = places.filter(isOwn).at(-1);
          if (own) await goTo({ path: own.path, offset: own.from });
        } catch (error) {
          if (!(error instanceof Cancelled)) throw error;
        }
      });
    viewport.setTool(tool);
  }, [viewport, tool, editor, sketch]);
  const wanted = useApp((state) => state.wanted);
  useEffect(() => {
    // The cursor in the code must not end what another tool does.
    if (!wanted || !editor) return;
    useApp.setState({ wanted: undefined });
    if (wanted.by === 'code' && tool && tool !== 'parts') return;
    lookups.current++;
    setPlaces(undefined);
    setTool('parts');
    void editor.select(wanted.nodes);
  }, [wanted, editor]);
  const choose = (name: Tool | undefined) => {
    lookups.current++;
    setPlaces(undefined);
    setTool(tool === name ? undefined : name);
  };
  const isSolid = run.report?.summary?.dimensions === 3;

  return (
    <section className="model-pane" aria-label="Model">
      <canvas ref={canvas} tabIndex={0} aria-label="3D view. Drag to turn, drag with the right button to move, scroll to zoom." />
      {problem && <p className="empty">{problem}</p>}
      <div className="view-tools">
        <div role="group" aria-label="Modeling">
          <strong>Modeling</strong>
          <IconButton
            icon={SquareRoundCorner}
            label="Fillet or chamfer edges"
            active={tool === 'edges'}
            disabled={!isSolid && tool !== 'edges'}
            onClick={() => choose('edges')}
          />
          <IconButton
            icon={Move3d}
            label="Move and resize parts"
            active={tool === 'parts'}
            disabled={!isSolid && tool !== 'parts'}
            onClick={() => choose('parts')}
          />
          <IconButton
            icon={PencilRuler}
            label="Draw a sketch on a face"
            active={tool === 'sketch'}
            disabled={!isSolid && tool !== 'sketch'}
            onClick={() => choose('sketch')}
          />
          <IconButton icon={SlidersHorizontal} label="Parameters" active={settings.showParameters} onClick={() => execute('parameters')} />
        </div>
        <div role="group" aria-label="Inspection">
          <strong>Inspection</strong>
          <IconButton icon={Ruler} label="Measure" active={tool === 'measure'} onClick={() => choose('measure')} />
          <IconButton
            icon={SquareSplitHorizontal}
            label="Look inside with a section"
            active={section !== undefined}
            onClick={() => setSection(section ? undefined : { axis: 1, position: 0.5, flip: true })}
          />
          <IconButton
            icon={CodeXml}
            label="Find the code of a surface (Ctrl+click)"
            active={tool === 'code'}
            disabled={!isSolid && tool !== 'code'}
            onClick={() => choose('code')}
          />
          <CommandButton id="check" icon={PrinterCheck} active={settings.showCheck} />
        </div>
      </div>
      {viewport && measured?.between && <Dimensions viewport={viewport} between={measured.between} />}
      {tool === 'parts' && viewport && editor && <PartHandles viewport={viewport} editor={editor} />}
      {tool === 'sketch' && viewport && sketch && <SketchLines viewport={viewport} editor={sketch} />}
      {viewport && <Compass viewport={viewport} />}
      <Readout measured={measured} />
      <div className="float-bars">
        {tool === 'edges' && viewport && <EdgeBar viewport={viewport} edges={edges} onClose={() => choose(undefined)} />}
        {tool === 'parts' && editor && <PartBar editor={editor} onClose={() => choose(undefined)} />}
        {tool === 'sketch' && sketch && <SketchBar editor={sketch} onClose={() => choose(undefined)} />}
        {tool === 'code' && <CodeBar places={places} onClose={() => choose(undefined)} />}
        {section && viewport && <SectionBar viewport={viewport} section={section} onChange={setSection} />}
        {usesTime && <Animation />}
      </div>
      {(run.status === 'running' || check?.status === 'running') && <div className="progress" role="progressbar" aria-label="Running" />}
    </section>
  );
}
