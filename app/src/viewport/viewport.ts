import {
  AlwaysStencilFunc,
  AmbientLight,
  BackSide,
  Box3,
  BufferAttribute,
  BufferGeometry,
  Color,
  DecrementWrapStencilOp,
  DirectionalLight,
  DoubleSide,
  FrontSide,
  Group,
  IncrementWrapStencilOp,
  LineBasicMaterial,
  LineSegments,
  Mesh,
  MeshBasicMaterial,
  MeshStandardMaterial,
  NotEqualStencilFunc,
  Plane,
  PlaneGeometry,
  Points,
  PointsMaterial,
  Raycaster,
  ReplaceStencilOp,
  Scene,
  ShaderMaterial,
  Vector2,
  Vector3,
  WebGLRenderer,
} from 'three';
import { LineMaterial } from 'three/examples/jsm/lines/LineMaterial.js';
import { LineSegments2 } from 'three/examples/jsm/lines/LineSegments2.js';
import { LineSegmentsGeometry } from 'three/examples/jsm/lines/LineSegmentsGeometry.js';
import { MeshBVH, acceleratedRaycast } from 'three-mesh-bvh';
import type { Finding, Part, Vec3 } from '../host/types.ts';
import { OrbitCamera, views, type ViewName } from './camera.ts';
import { Features, isSame, type Curve, type Feature } from './features.ts';
import { measure, type Measurement, type Pick } from './measure.ts';
import type { FacePlane, Point } from './plane.ts';
import { cut, isCornerOf } from './section.ts';

export interface Display {
  orthographic: boolean;
  wireframe: boolean;
  edges: boolean;
  grid: boolean;
  axes: boolean;
  modelColor: string;
  zoomSpeed: number;
}

export interface Section {
  axis: 0 | 1 | 2;
  /** Position between the lowest and the highest point, from 0 to 1. */
  position: number;
  flip: boolean;
}

/** What a click in the view does. */
export type Tool = 'measure' | 'edges' | 'parts' | 'sketch' | 'code';

/** A place on the model. `normal` points away from the solid. */
export interface Surface {
  point: Vec3;
  normal: Vec3;
  feature: Feature;
}

/** What draws while the left button is used for that. The places are pixels on the canvas. */
export interface Pen {
  down(x: number, y: number): void;
  move(x: number, y: number): void;
  up(x: number, y: number): void;
  /** The press does not count. */
  cancel(): void;
}

/** Parts and the bytes that their numbers are in. */
export interface Model {
  parts: Part[];
  data: ArrayBuffer;
}

/** Triangles to mark, as nine coordinates each. */
export interface Mark {
  corners: Float32Array;
  severity: Finding['severity'];
  selected: boolean;
}

const HIGHLIGHT = 0xff5151;
const BACKGROUND = 0x9aa3ad;
/** How far from the cursor corners and edges are taken, in pixels. */
const REACH = 9;
export const axisColors = ['#d14b4b', '#3f9a53', '#4a74d8'] as const;

const cssColor = (name: string) => new Color(getComputedStyle(document.documentElement).getPropertyValue(name).trim());

/** A piece of an edge, or of the outline of a cut, near the cursor. */
interface Line {
  /** Pixels from the cursor, and millimetres from the eye. */
  distance: number;
  depth: number;
  /** The point nearest to the cursor, also as a share of the length. */
  at: Vector3;
  share: number;
  ends: [Vector3, Vector3];
  of: { features: Features; edge: number } | undefined;
}

/** Draws models. It knows nothing about the rest of the app. */
export class Viewport {
  readonly orbit = new OrbitCamera();
  #renderer: WebGLRenderer;
  #scene = new Scene();
  #model = new Group();
  #grid = new Group();
  #axes = new Group();
  #marks = new Group();
  #faults = new Group();
  #faultMarks: Mark[] = [];
  #light = new DirectionalLight(0xffffff, 2.6);
  #box = new Box3();
  #display: Display;
  #parts: Model | undefined;
  /** What is shown instead of the model. Selecting still finds the model, which is in `#hidden`. */
  #preview: Model | undefined;
  #hidden = new Group();
  #section: Section | undefined;
  /** What fills the cut of a section. */
  #cuts = new Group();
  /** The lines where the section cuts the model, two points each. */
  #cutLines = new Float32Array();
  #plane = new Plane();
  #gridStep = 0;
  #frame = 0;
  #resize: ResizeObserver;
  #tool: Tool | undefined;
  /** Whether the whole model is shown, and stays so when the size changes. */
  #fitted = true;
  #picks: Pick[] = [];
  #hovered: Pick | undefined;
  /** Selected edges, and the one below the cursor. */
  #curves: Curve[] = [];
  #hoveredCurve: Curve | undefined;
  #cursor: { x: number; y: number } | undefined;
  #features = new Map<Mesh, Features>();
  /** Where the vertices of each mesh are on the canvas, in pixels, and how far away. For one view. */
  #places = new Map<ArrayLike<number>, Float32Array>();
  #placesFor = '';
  /** Called after each frame, to move what is drawn on top. */
  readonly onFrame = new Set<() => void>();
  onMeasure: (measurement: Measurement) => void = () => {};
  onEdges: (edges: Curve[]) => void = () => {};
  /** Called with the surface that was clicked, and the tool that it was clicked for. */
  onSurface: (surface: Surface, tool: 'parts' | 'sketch' | 'code') => void = () => {};
  /** Draws instead of turning the view. */
  pen: Pen | undefined;

  constructor(
    private readonly canvas: HTMLCanvasElement,
    display: Display,
  ) {
    this.#display = display;
    this.#renderer = new WebGLRenderer({ canvas, antialias: true, alpha: false, stencil: true });
    this.#renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
    this.#scene.add(
      this.#cuts,
      this.#model,
      this.#grid,
      this.#axes,
      this.#faults,
      this.#marks,
      this.#light,
      this.#light.target,
      new AmbientLight(0xffffff, 1.1),
    );
    this.#resize = new ResizeObserver(() => this.#fitCanvas());
    this.#resize.observe(canvas.parentElement!);
    this.#listen();
    this.setTheme();
    this.setDisplay(display);
  }

  dispose() {
    cancelAnimationFrame(this.#frame);
    this.#resize.disconnect();
    this.#clear(this.#cuts);
    this.#clear(this.#model);
    this.#clear(this.#hidden);
    this.#clear(this.#grid);
    this.#clear(this.#axes);
    this.#clear(this.#marks);
    this.#clear(this.#faults);
    this.#renderer.dispose();
  }

  get isEmpty() {
    return this.#box.isEmpty();
  }

  #fitCanvas() {
    const { clientWidth: width, clientHeight: height } = this.canvas.parentElement!;
    if (!width || !height) return;
    this.#renderer.setSize(width, height, false);
    this.orbit.resize(width, height);
    if (this.#fitted) this.orbit.fit(this.#box);
    // Drawing at once avoids a blank canvas while a splitter is dragged.
    this.#draw();
  }

  redraw() {
    this.#frame ||= requestAnimationFrame(() => this.#draw());
  }

  #draw() {
    cancelAnimationFrame(this.#frame);
    this.#frame = 0;
    this.orbit.update();
    const { camera } = this.orbit;
    this.#light.position.set(-0.5, 0.75, 1).applyQuaternion(camera.quaternion).add(this.orbit.target);
    this.#light.target.position.copy(this.orbit.target);
    this.#light.target.updateMatrixWorld();
    this.#updateGrid();
    if (this.#tool) this.#updateHovered();
    this.#renderer.render(this.#scene, camera);
    this.onFrame.forEach((listener) => listener());
  }

  setTheme() {
    this.#scene.background = cssColor('--viewport');
    this.#gridStep = 0;
    this.setMarks(this.#faultMarks);
  }

  setDisplay(display: Display) {
    const rebuild = display.modelColor !== this.#display.modelColor || display.wireframe !== this.#display.wireframe;
    this.#display = display;
    this.orbit.orthographic = display.orthographic;
    this.#grid.visible = display.grid;
    this.#axes.visible = display.axes;
    if (rebuild) {
      this.#build();
      this.#setCurves([]);
    }
    for (const object of [...this.#model.children, ...this.#hidden.children])
      if (object instanceof LineSegments) object.visible = display.edges && !display.wireframe;
    this.redraw();
  }

  /** Shows a model. The camera moves only when `fit` is set. */
  setModel(parts: Part[], data: ArrayBuffer, fit: boolean) {
    this.#parts = { parts, data };
    this.#preview = undefined;
    this.#build();
    this.#updateAxes();
    this.#setPicks([]);
    this.#setCurves([]);
    if (fit) this.fit();
    this.redraw();
  }

  /** Shows what the model would become, or the model again. */
  setPreview(preview: Model | undefined) {
    if (!preview && !this.#preview) return;
    if (this.#preview) this.#clear(this.#model);
    else this.#hidden.add(...this.#model.children);
    this.#preview = preview;
    if (preview) this.#add(preview, false);
    else this.#model.add(...this.#hidden.children);
    this.#applySection();
    this.redraw();
  }

  #build() {
    this.#clear(this.#model);
    this.#clear(this.#hidden);
    this.#features.clear();
    this.#places.clear();
    this.#box.makeEmpty();
    if (!this.#parts) return;
    this.#add(this.#parts, true);
    if (this.#preview) {
      this.#hidden.add(...this.#model.children);
      this.#add(this.#preview, false);
    }
    this.#applySection();
  }

  /** Adds parts to what is shown. Only the model itself can be selected. */
  #add({ parts, data }: Model, isModel: boolean) {
    const { modelColor, wireframe, edges } = this.#display;
    for (const part of parts) {
      const geometry = new BufferGeometry();
      geometry.setAttribute('position', new BufferAttribute(new Float32Array(data, ...part.positions), 3));
      geometry.setIndex(new BufferAttribute(new Uint32Array(data, ...part.triangles), 1));
      geometry.computeBoundingBox();
      if (isModel && part.role === 'model') this.#box.union(geometry.boundingBox!);
      let color = new Color(modelColor);
      let opacity = 1;
      if (part.role === 'highlight') [color, opacity] = [new Color(HIGHLIGHT), 0.45];
      else if (part.role === 'background') [color, opacity] = [new Color(BACKGROUND), 0.3];
      else if (part.color) {
        const [r, g, b, a] = part.color;
        color = new Color().setRGB(r / 255, g / 255, b / 255, 'srgb');
        opacity = a / 255;
      }
      const material = new MeshStandardMaterial({
        color,
        opacity,
        transparent: opacity < 1,
        depthWrite: opacity >= 1,
        side: DoubleSide,
        flatShading: true,
        roughness: 0.65,
        metalness: 0.05,
        wireframe,
        // Leaves room for the edges in front of the faces.
        polygonOffset: true,
        polygonOffsetFactor: part.role === 'highlight' ? -1 : 1,
        polygonOffsetUnits: 1,
      });
      const mesh = new Mesh(geometry, material);
      // What is invisible can neither be selected nor cut.
      const isVisible = part.role === 'model' && opacity > 0;
      if (isVisible && isModel) {
        const read = () => new Uint32Array(data, ...part.edges);
        this.#features.set(
          mesh,
          new Features(geometry.getAttribute('position').array as Float32Array, geometry.index!.array as Uint32Array, read()),
        );
      }
      mesh.userData.isSolid = isVisible && !part.flat;
      if (opacity < 1) mesh.renderOrder = 1;
      this.#model.add(mesh);
      if (part.role !== 'model' || !part.edges[1]) continue;
      const outline = new BufferGeometry();
      outline.setAttribute('position', geometry.getAttribute('position'));
      outline.setIndex(new BufferAttribute(new Uint32Array(data, ...part.edges), 1));
      const lines = new LineSegments(outline, new LineBasicMaterial({ color: 0x14181d, transparent: true, opacity: 0.55 * opacity }));
      lines.visible = edges && !wireframe;
      this.#model.add(lines);
    }
  }

  /** Colours triangles of the model. The selected ones shine through what is in front of them. */
  setMarks(marks: Mark[]) {
    this.#faultMarks = marks;
    this.#clear(this.#faults);
    const colors = { error: cssColor('--mark-error'), warning: cssColor('--mark-warning'), note: cssColor('--mark-note') };
    for (const { corners, severity, selected } of marks) {
      const geometry = new BufferGeometry().setAttribute('position', new BufferAttribute(corners, 3));
      const add = (opacity: number, depthTest: boolean) => {
        const material = new MeshBasicMaterial({
          color: colors[severity],
          opacity,
          transparent: true,
          depthTest,
          depthWrite: false,
          side: DoubleSide,
          polygonOffset: true,
          polygonOffsetFactor: -1,
          polygonOffsetUnits: -1,
        });
        const mesh = new Mesh(geometry, material);
        mesh.renderOrder = 1;
        this.#faults.add(mesh);
      };
      add(selected ? 0.8 : 0.5, true);
      if (selected) add(0.3, false);
    }
    this.#applySection();
    this.redraw();
  }

  /** Moves the view to a finding. */
  show({ min, max, facing }: Finding) {
    this.#fitted = false;
    const box = new Box3(new Vector3(...min), new Vector3(...max));
    this.orbit.face(box, new Vector3(...facing), this.#box.getSize(new Vector3()).length() / 6);
    this.redraw();
  }

  #clear(group: Group) {
    for (const object of [...group.children]) {
      if (object instanceof Mesh || object instanceof LineSegments || object instanceof Points) {
        if (!object.userData.isShared) object.geometry.dispose();
        (object.material as LineBasicMaterial).dispose();
      }
      group.remove(object);
    }
  }

  #lines(points: number[], color: Color | string, opacity = 1) {
    const geometry = new BufferGeometry().setAttribute('position', new BufferAttribute(new Float32Array(points), 3));
    return new LineSegments(geometry, new LineBasicMaterial({ color, transparent: opacity < 1, opacity, depthWrite: opacity >= 1 }));
  }

  /** The grid has ten lines per step, and the step follows the zoom. */
  #updateGrid() {
    const step = 10 ** Math.floor(Math.log10(this.orbit.distance / 12));
    if (step === this.#gridStep) return;
    this.#gridStep = step;
    this.#clear(this.#grid);
    const color = cssColor('--grid');
    const lines = (spacing: number, half: number, skip: number, opacity: number) => {
      const points: number[] = [];
      for (let i = -half; i <= half; i++) {
        if (skip && i % skip === 0) continue;
        const [at, end] = [i * spacing, half * spacing];
        points.push(-end, at, 0, end, at, 0, at, -end, 0, at, end, 0);
      }
      return this.#lines(points, color, opacity);
    };
    this.#grid.add(lines(step, 100, 10, 0.35), lines(step * 10, 30, 0, 0.8));
  }

  #updateAxes() {
    this.#clear(this.#axes);
    const size = this.#box.isEmpty() ? 50 : Math.max(...this.#box.min.toArray().map(Math.abs), ...this.#box.max.toArray().map(Math.abs));
    axisColors.forEach((color, axis) => {
      const end = [0, 0, 0];
      end[axis] = size * 1.35;
      this.#axes.add(this.#lines([0, 0, 0, ...end], color));
    });
  }

  setSection(section: Section | undefined) {
    this.#section = section;
    this.#applySection();
    this.#places.clear();
    this.#drawMarks(measure(this.#picks));
    this.redraw();
  }

  #applySection() {
    const section = this.#section;
    this.#renderer.localClippingEnabled = section !== undefined;
    if (section) {
      const { axis, position, flip } = section;
      const [low, high] = [this.#box.min.getComponent(axis), this.#box.max.getComponent(axis)];
      const normal = new Vector3().setComponent(axis, flip ? 1 : -1);
      const at = low + (high - low) * position;
      this.#plane.set(normal, flip ? -at : at);
    }
    this.#fillCut();
    for (const object of [...this.#model.children, ...this.#faults.children]) {
      const { material } = object as Mesh<BufferGeometry, MeshStandardMaterial | MeshBasicMaterial>;
      material.clippingPlanes = section ? [this.#plane] : [];
      material.needsUpdate = true;
    }
  }

  /**
   * Fills what the section cuts, so that solid objects look solid. Counting the back and front faces
   * behind the plane at each pixel says where the inside is.
   */
  #fillCut() {
    this.#clear(this.#cuts);
    this.#cutLines = new Float32Array();
    if (!this.#section || this.#box.isEmpty()) return;
    const solids = this.#model.children.filter((object) => object.userData.isSolid) as Mesh<BufferGeometry>[];
    this.#cutLines = cut(
      solids.map(({ geometry }) => [geometry.getAttribute('position').array as Float32Array, geometry.index!.array as Uint32Array]),
      this.#plane,
    );
    if (this.#display.wireframe || !solids.length) return;
    for (const { geometry } of solids) {
      for (const [side, operation] of [
        [BackSide, IncrementWrapStencilOp],
        [FrontSide, DecrementWrapStencilOp],
      ] as const) {
        const material = new MeshBasicMaterial({
          side,
          colorWrite: false,
          depthWrite: false,
          depthTest: false,
          stencilWrite: true,
          stencilFunc: AlwaysStencilFunc,
          stencilZPass: operation,
          clippingPlanes: [this.#plane],
        });
        const counter = new Mesh(geometry, material);
        counter.renderOrder = -2;
        // The geometry belongs to the model.
        counter.userData.isShared = true;
        this.#cuts.add(counter);
      }
    }
    const size = this.#box.getSize(new Vector3()).length() * 1.1;
    const fill = new Mesh(new PlaneGeometry(size, size), hatching(new Color(this.#display.modelColor), this.#renderer.getPixelRatio()));
    this.#plane.projectPoint(this.#box.getCenter(new Vector3()), fill.position);
    fill.quaternion.setFromUnitVectors(new Vector3(0, 0, 1), this.#plane.normal);
    fill.renderOrder = -1;
    const lines = new LineSegments(
      new BufferGeometry().setAttribute('position', new BufferAttribute(this.#cutLines, 3)),
      new LineBasicMaterial({ color: 0x14181d }),
    );
    this.#cuts.add(fill, lines);
  }

  /** The position of the section in millimetres. */
  sectionAt({ axis, position }: Section) {
    const [low, high] = [this.#box.min.getComponent(axis), this.#box.max.getComponent(axis)];
    return low + (high - low) * position;
  }

  fit() {
    this.#fitted = true;
    this.orbit.fit(this.#box);
    this.redraw();
  }

  /** The view that new models are shown in. */
  home() {
    this.look('diagonal');
    this.fit();
  }

  /** Turns the view as if it was dragged by so many pixels. */
  turn(dx: number, dy: number) {
    this.#fitted = false;
    this.orbit.rotate(dx, dy);
    this.redraw();
  }

  /** Looks at the model from behind. */
  turnAround() {
    this.orbit.turnAround();
    this.redraw();
  }

  look(view: ViewName) {
    this.orbit.rotation.set(...(views[view] as Vec3));
    this.redraw();
  }

  setTool(tool: Tool | undefined) {
    this.#tool = tool;
    this.canvas.style.cursor = tool ? 'crosshair' : '';
    this.#hovered = this.#hoveredCurve = undefined;
    this.setPreview(undefined);
    this.#setPicks([]);
    this.#setCurves([]);
  }

  #setCurves(curves: Curve[]) {
    if (!curves.length && !this.#curves.length) return;
    this.#curves = curves;
    this.#drawMarks(measure(this.#picks));
    this.onEdges(curves);
    this.redraw();
  }

  /** Where a point of the model is on the canvas, in pixels. */
  project(point: Vec3) {
    const { x, y } = new Vector3(...point).project(this.orbit.camera);
    return { x: ((x + 1) / 2) * this.canvas.clientWidth, y: ((1 - y) / 2) * this.canvas.clientHeight };
  }

  /** Millimetres per pixel at a point. This is negative behind the eye. */
  scaleAt(point: Vec3) {
    const { camera, scale, distance, orthographic } = this.orbit;
    const depth = -new Vector3(...point).applyMatrix4(camera.matrixWorldInverse).z;
    return orthographic ? scale : (scale * depth) / distance;
  }

  /**
   * The place on a line that is nearest to what is at a place on the canvas, in units of `along` from `at`.
   * There is none if the line points at the eye.
   */
  slide({ at, along }: { at: Vec3; along: Vec3 }, x: number, y: number) {
    const { origin, direction } = this.#caster(x, y).ray;
    const [from, line] = [new Vector3(...at).sub(origin), new Vector3(...along)];
    const slanted = line.dot(direction);
    const across = line.lengthSq() - slanted ** 2;
    if (across < 1e-3 * line.lengthSq()) return undefined;
    return (slanted * direction.dot(from) - line.dot(from)) / across;
  }

  /** The place on a face below a place on the canvas. */
  onPlane({ plane, fromModel }: { plane: Plane; fromModel: FacePlane['fromModel'] }, x: number, y: number) {
    const hit = this.#caster(x, y).ray.intersectPlane(plane, new Vector3());
    return hit ? fromModel(hit) : undefined;
  }

  /** Corners and centres of the model on a face, which a drawing can start from. */
  pointsOn(face: FacePlane): Point[] {
    return [...this.#features.values()].flatMap((features) => features.pointsOn(face.plane)).map(face.fromModel);
  }

  /** Looks straight at a face. `triangles` are nine coordinates each. */
  lookAt(face: FacePlane, triangles: Float32Array) {
    this.#fitted = false;
    const box = new Box3().setFromArray(triangles);
    this.orbit.straight(box, face.placement.rotation);
    this.redraw();
  }

  #setPicks(picks: Pick[]) {
    this.#picks = picks;
    const measurement = measure(picks);
    this.#drawMarks(measurement);
    this.onMeasure(measurement);
    this.redraw();
  }

  #updateHovered() {
    const at = this.#cursor;
    const curve = at && this.#tool === 'edges' ? this.#pickCurve(at.x, at.y) : undefined;
    const hovered = at && this.#tool !== 'edges' && !this.pen ? this.#pick(at.x, at.y) : undefined;
    if (hovered?.feature === this.#hovered?.feature && curve === this.#hoveredCurve) return;
    [this.#hovered, this.#hoveredCurve] = [hovered, curve];
    this.#drawMarks(measure(this.#picks));
  }

  /** Shows what is selected and below the cursor, and the distance with its parts along X, Y and Z. */
  #drawMarks({ between }: Measurement) {
    this.#clear(this.#marks);
    const accent = cssColor('--accent');
    if (this.#hovered && this.#picks.every(({ feature }) => feature !== this.#hovered!.feature))
      this.#mark(this.#hovered, accent, 0.35, true);
    for (const pick of this.#picks) this.#mark(pick, accent, 0.6);
    for (const curve of this.#curves) this.#markLine(curve.line, accent, 4);
    if (this.#hoveredCurve && !this.#curves.includes(this.#hoveredCurve)) this.#markLine(this.#hoveredCurve.line, accent, 6);
    if (!between) return;
    const [from, to] = between;
    legs(between).forEach(([a, b], axis) => this.#wide([...a, ...b], new Color(axisColors[axis]!), 2.5));
    // A distance along one axis keeps the colour of the axis.
    if (from.filter((value, axis) => Math.abs(value - to[axis]!) > 5e-4).length > 1) this.#wide([...from, ...to], cssColor('--text'), 2);
    this.#dots([...from, ...to], cssColor('--text'));
  }

  #mark({ feature, at }: Pick, color: Color, opacity: number, isHovered = false) {
    switch (feature.kind) {
      case 'corner':
      case 'point':
        return this.#dots(feature.at.toArray(), color);
      case 'edge':
        return this.#wide([...feature.from.toArray(), ...feature.to.toArray()], color, 5);
      case 'circle':
        this.#markLine(feature.line, color, 5);
        return this.#dots(feature.center.toArray(), color);
      case 'surface':
        if (!isHovered) this.#dots(at.toArray(), color);
    }
    const material = new MeshBasicMaterial({
      color,
      opacity,
      transparent: true,
      depthWrite: false,
      side: DoubleSide,
      polygonOffset: true,
      polygonOffsetFactor: -1,
      polygonOffsetUnits: -1,
      clippingPlanes: this.#section ? [this.#plane] : [],
    });
    const mesh = new Mesh(new BufferGeometry().setAttribute('position', new BufferAttribute(feature.triangles, 3)), material);
    mesh.renderOrder = 2;
    this.#marks.add(mesh);
  }

  #markLine(line: Vector3[], color: Color, width: number) {
    const points = line.slice(1).flatMap((point, i) => [...line[i]!.toArray(), ...point.toArray()]);
    this.#wide(points, color, width);
  }

  #dots(points: number[], color: Color) {
    const geometry = new BufferGeometry().setAttribute('position', new BufferAttribute(new Float32Array(points), 3));
    const dots = new Points(geometry, new PointsMaterial({ color, size: 9, sizeAttenuation: false, depthTest: false, transparent: true }));
    dots.renderOrder = 4;
    this.#marks.add(dots);
  }

  /** Lines of a width in pixels that nothing hides. */
  #wide(points: number[], color: Color, width: number) {
    const material = new LineMaterial({ linewidth: width, depthTest: false, transparent: true });
    material.color = color;
    const lines = new LineSegments2(new LineSegmentsGeometry().setPositions(points), material);
    lines.renderOrder = 3;
    this.#marks.add(lines);
  }

  // --- Selecting ---

  /** The corner, edge or face at a place on the canvas. Corners come before edges, and edges before faces. */
  #pick(x: number, y: number): Pick | undefined {
    const line = this.#tool === 'measure' && this.#pickLine(x, y);
    if (line) return line;
    const hit = this.#hit(this.#caster(x, y));
    if (!hit) return undefined;
    if (!('mesh' in hit)) return { feature: { kind: 'point', at: hit.point }, at: hit.point };
    return { feature: this.#features.get(hit.mesh)!.face(hit.triangle), at: hit.point };
  }

  /** The edge of the model at a place on the canvas, up to its corners. */
  #pickCurve(x: number, y: number) {
    const of = this.#nearestLine(x, y, false)?.of;
    return of?.features.curve(of.edge);
  }

  #caster(x: number, y: number) {
    const caster = new Raycaster();
    const { clientWidth, clientHeight } = this.canvas;
    caster.setFromCamera(new Vector2((x / clientWidth) * 2 - 1, 1 - (y / clientHeight) * 2), this.orbit.camera);
    return caster;
  }

  /** What a ray hits first: a triangle, or the filled cut of the section. */
  #hit(
    caster: Raycaster,
  ):
    { point: Vector3; distance: number; mesh: Mesh; triangle: number; normal: Vector3 } | { point: Vector3; distance: number } | undefined {
    const isShown = (point: Vector3) => !this.#section || this.#plane.distanceToPoint(point) >= 0;
    for (const mesh of this.#features.keys()) {
      if (mesh.geometry.boundsTree) continue;
      // Finds what a ray hits without looking at every triangle. The order of the triangles stays.
      mesh.geometry.boundsTree = new MeshBVH(mesh.geometry, { indirect: true });
      mesh.raycast = acceleratedRaycast;
    }
    const hit = caster.intersectObjects([...this.#features.keys()], false).find(({ point }) => isShown(point));
    if (!hit) return undefined;
    const isInside = hit.object.userData.isSolid && hit.face!.normal.dot(caster.ray.direction) > 0;
    const onCut = this.#section && isInside && !this.#display.wireframe && caster.ray.intersectPlane(this.#plane, new Vector3());
    if (onCut) return { point: onCut, distance: onCut.distanceTo(caster.ray.origin) };
    return { point: hit.point, distance: hit.distance, mesh: hit.object as Mesh, triangle: hit.faceIndex!, normal: hit.face!.normal };
  }

  /** Pixels from the left and from the top, and distance from the eye, for points of three coordinates. */
  #placesOf(positions: ArrayLike<number>) {
    const { camera } = this.orbit;
    const { clientWidth, clientHeight } = this.canvas;
    const m = camera.projectionMatrix.clone().multiply(camera.matrixWorldInverse).elements;
    const view = `${m} ${clientWidth} ${clientHeight}`;
    if (view !== this.#placesFor) this.#places.clear();
    this.#placesFor = view;
    let places = this.#places.get(positions);
    if (places) return places;
    places = new Float32Array(positions.length);
    for (let i = 0; i < positions.length; i += 3) {
      const [x, y, z] = [positions[i]!, positions[i + 1]!, positions[i + 2]!];
      const w = m[3]! * x + m[7]! * y + m[11]! * z + m[15]!;
      places[i] = (((m[0]! * x + m[4]! * y + m[8]! * z + m[12]!) / w + 1) / 2) * clientWidth;
      places[i + 1] = ((1 - (m[1]! * x + m[5]! * y + m[9]! * z + m[13]!) / w) / 2) * clientHeight;
      places[i + 2] = w;
    }
    this.#places.set(positions, places);
    return places;
  }

  /** The nearest piece of an edge within reach that nothing hides, or of the outline of the cut. */
  #nearestLine(x: number, y: number, withCuts: boolean): Line | undefined {
    const { camera, scale } = this.orbit;
    const found: Line[] = [];
    const visit = (positions: ArrayLike<number>, places: Float32Array, a: number, b: number, of?: Line['of']) => {
      const [ax, ay, bx, by] = [places[a]! - x, places[a + 1]! - y, places[b]! - x, places[b + 1]! - y];
      if (Math.min(ax, bx) > REACH || Math.max(ax, bx) < -REACH || Math.min(ay, by) > REACH || Math.max(ay, by) < -REACH) return;
      const [aw, bw] = [places[a + 2]!, places[b + 2]!];
      if (aw <= 0 || bw <= 0) return;
      const [dx, dy] = [bx - ax, by - ay];
      const share = Math.min(1, Math.max(0, -(ax * dx + ay * dy) / (dx * dx + dy * dy || 1)));
      const distance = Math.hypot(ax + dx * share, ay + dy * share);
      if (distance > REACH) return;
      const ends = [new Vector3().fromArray(positions, a), new Vector3().fromArray(positions, b)] as [Vector3, Vector3];
      // Further away, things are smaller.
      const along = share / bw / ((1 - share) / aw + share / bw);
      const at = ends[0].clone().lerp(ends[1], along);
      found.push({ distance, depth: -at.clone().applyMatrix4(camera.matrixWorldInverse).z, at, share: along, ends, of });
    };
    const cuts = this.#placesOf(this.#cutLines);
    for (let i = 0; withCuts && i < this.#cutLines.length; i += 6) visit(this.#cutLines, cuts, i, i + 3);
    for (const features of this.#features.values()) {
      const { positions, edges } = features;
      const places = this.#placesOf(positions);
      for (let i = 0; i < edges.length; i += 2) visit(positions, places, edges[i]! * 3, edges[i + 1]! * 3, { features, edge: i / 2 });
    }
    const isVisible = (point: Vector3) => {
      const { x: right, y: down } = this.project(point.toArray() as Vec3);
      const caster = this.#caster(right, down);
      const hit = this.#hit(caster);
      return !hit || hit.distance > caster.ray.origin.distanceTo(point) - 3 * scale;
    };
    // At the same place on screen, the front one counts. So thin parts do not show what is behind them.
    const kept = found.filter(({ at }) => this.#isKept(at)).sort((a, b) => a.distance - b.distance);
    let line: Line | undefined;
    for (let checks = 0; kept.length && !line && checks < 30;) {
      const beside = kept.findIndex(({ distance }) => distance >= kept[0]!.distance + 1.5);
      const together = kept.splice(0, beside < 0 ? kept.length : beside).sort((a, b) => a.depth - b.depth);
      line = together.slice(0, 10).find(({ at }) => isVisible(at));
      checks += Math.min(10, together.length);
    }
    return line;
  }

  /** Whether the section leaves a point. */
  #isKept(point: Vector3) {
    return !this.#section || this.#plane.distanceToPoint(point) >= -1e-3 * this.orbit.scale;
  }

  /** The nearest corner or edge within reach. */
  #pickLine(x: number, y: number): Pick | undefined {
    const line = this.#nearestLine(x, y, true);
    if (!line) return undefined;
    const cornerAt = (i: 0 | 1) => {
      const place = this.project(line.ends[i].toArray() as Vec3);
      if (Math.hypot(place.x - x, place.y - y) > REACH || !this.#isKept(line.ends[i])) return undefined;
      const { of, ends } = line;
      const isCorner = of ? of.features.isCorner(of.features.edges[of.edge * 2 + i]!) : isCornerOf(this.#cutLines, ends[i], ends[1 - i]!);
      return isCorner ? ends[i] : undefined;
    };
    const corner = line.share < 0.5 ? (cornerAt(0) ?? cornerAt(1)) : (cornerAt(1) ?? cornerAt(0));
    if (corner) return { feature: { kind: 'corner', at: corner }, at: corner };
    if (!line.of) return { feature: { kind: 'point', at: line.at }, at: line.at };
    return { feature: line.of.features.edge(line.of.edge), at: line.at };
  }

  /** The picture as a PNG file. */
  async picture() {
    this.#draw();
    const blob = await new Promise<Blob | null>((resolve) => this.canvas.toBlob(resolve));
    if (!blob) throw Error('The picture could not be created.');
    return blob.arrayBuffer();
  }

  #listen() {
    const { canvas, orbit } = this;
    const pointers = new Map<number, { x: number; y: number }>();
    let moved = 0;
    /** The pointer that the pen follows. */
    let drawing: number | undefined;
    canvas.addEventListener('contextmenu', (event) => event.preventDefault());
    canvas.addEventListener('pointerdown', (event) => {
      // More fingers do nothing while one draws.
      if (drawing !== undefined) return;
      canvas.setPointerCapture(event.pointerId);
      moved = 0;
      if (this.pen && event.button === 0 && !event.shiftKey && !event.ctrlKey && !event.metaKey && !pointers.size) {
        drawing = event.pointerId;
        return this.pen.down(event.offsetX, event.offsetY);
      }
      pointers.set(event.pointerId, { x: event.offsetX, y: event.offsetY });
    });
    canvas.addEventListener('pointermove', (event) => {
      if (this.pen && (drawing === event.pointerId || !event.buttons)) this.pen.move(event.offsetX, event.offsetY);
      const last = pointers.get(event.pointerId);
      this.#cursor = event.buttons ? undefined : { x: event.offsetX, y: event.offsetY };
      if (!last) {
        if (this.#tool) this.redraw();
        return;
      }
      const [dx, dy] = [event.offsetX - last.x, event.offsetY - last.y];
      this.#fitted = false;
      moved += Math.abs(dx) + Math.abs(dy);
      const other = [...pointers].find(([id]) => id !== event.pointerId)?.[1];
      if (other) {
        const distance = (p: { x: number; y: number }) => Math.max(1, Math.hypot(p.x - other.x, p.y - other.y));
        orbit.zoom(distance(last) / distance({ x: event.offsetX, y: event.offsetY }));
        orbit.pan(dx / 2, dy / 2);
      } else if (event.buttons & 1 && !event.shiftKey) orbit.rotate(dx, dy);
      else orbit.pan(dx, dy);
      pointers.set(event.pointerId, { x: event.offsetX, y: event.offsetY });
      this.redraw();
    });
    const release = (event: PointerEvent) => {
      if (drawing === event.pointerId) {
        drawing = undefined;
        if (event.type === 'pointerup') this.pen?.up(event.offsetX, event.offsetY);
        else this.pen?.cancel();
        return;
      }
      if (!pointers.delete(event.pointerId) || event.type === 'pointercancel') return;
      if (moved > 4 || event.button !== 0) return;
      const tool = event.ctrlKey || event.metaKey ? 'code' : this.#tool;
      if (tool === 'code' || tool === 'parts' || tool === 'sketch') {
        const hit = this.#hit(this.#caster(event.offsetX, event.offsetY));
        if (!hit || !('mesh' in hit)) return;
        const feature = this.#features.get(hit.mesh)!.face(hit.triangle);
        this.onSurface({ point: hit.point.toArray() as Vec3, normal: hit.normal.toArray() as Vec3, feature }, tool);
        return;
      }
      if (this.#tool === 'edges') {
        const curve = this.#pickCurve(event.offsetX, event.offsetY);
        if (!curve) return;
        const others = this.#curves.filter((other) => other !== curve);
        return this.#setCurves(others.length < this.#curves.length ? others : [...others, curve]);
      }
      if (!this.#tool) return;
      const pick = this.#pick(event.offsetX, event.offsetY);
      const [first] = this.#picks;
      const isSecond = pick && first && this.#picks.length === 1 && !isSame(first.feature, pick.feature);
      this.#setPicks(isSecond ? [first, pick] : pick ? [pick] : []);
    };
    canvas.addEventListener('pointerleave', () => {
      this.#cursor = undefined;
      if (this.#tool) this.redraw();
    });
    canvas.addEventListener('pointerup', release);
    canvas.addEventListener('pointercancel', release);
    canvas.addEventListener('dblclick', () => !this.#tool && this.fit());
    canvas.addEventListener(
      'wheel',
      (event) => {
        event.preventDefault();
        this.#fitted = false;
        const lines = event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 33 : 1;
        const delta = Math.max(-300, Math.min(300, event.deltaY * lines));
        orbit.zoom(Math.exp(delta * 0.0012 * this.#display.zoomSpeed), event.offsetX, event.offsetY);
        this.redraw();
      },
      { passive: false },
    );
    canvas.addEventListener('keydown', (event) => {
      const steps: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
      if (event.key === 'Escape' && this.#picks.length) return this.#setPicks([]);
      if (event.key === 'Escape' && this.#curves.length) return this.#setCurves([]);
      const step = steps[event.key];
      if (step) (event.shiftKey ? orbit.pan : orbit.rotate).call(orbit, step[0] * 25, step[1] * 25);
      else if (event.key === '+' || event.key === '=') orbit.zoom(0.85);
      else if (event.key === '-') orbit.zoom(1 / 0.85);
      else return;
      this.#fitted = false;
      event.preventDefault();
      this.redraw();
    });
  }
}

/** The parts of a distance along X, Y and Z, one after the other. */
export function legs([from, to]: [Vec3, Vec3]): [Vec3, Vec3][] {
  const corners: Vec3[] = [from, [to[0], from[1], from[2]], [to[0], to[1], from[2]], to];
  return [0, 1, 2].map((axis) => [corners[axis]!, corners[axis + 1]!]);
}

/** The slanted lines that drawings have where a part is cut. They keep their width on screen. */
function hatching(color: Color, pixelRatio: number) {
  const stencil = {
    stencilWrite: true,
    stencilRef: 0,
    stencilFunc: NotEqualStencilFunc,
    stencilFail: ReplaceStencilOp,
    stencilZFail: ReplaceStencilOp,
    stencilZPass: ReplaceStencilOp,
  };
  return new ShaderMaterial({
    ...stencil,
    side: DoubleSide,
    // Leaves room for the outline in front.
    polygonOffset: true,
    polygonOffsetFactor: 1,
    polygonOffsetUnits: 1,
    uniforms: { color: { value: color }, spacing: { value: 9 * pixelRatio } },
    vertexShader: 'void main() { gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }',
    fragmentShader: `
      uniform vec3 color;
      uniform float spacing;
      void main() {
        float at = abs(fract((gl_FragCoord.x + gl_FragCoord.y) / spacing / 1.414) - 0.5) * spacing;
        float line = 1.0 - smoothstep(spacing * 0.06, spacing * 0.06 + 1.0, at);
        gl_FragColor = vec4(mix(color, color * 0.25, line * 0.8), 1.0);
        #include <colorspace_fragment>
      }`,
  });
}
