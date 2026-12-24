import { Vector3 } from 'three';
import type { Vec3 } from '../host/types.ts';
import { area, type Feature } from './features.ts';

/** A feature and the point where it was clicked. */
export interface Pick {
  feature: Feature;
  at: Vector3;
}

export interface Measurement {
  /** What the numbers are. */
  text: string;
  /** The two points whose distance is shown. */
  between?: [Vec3, Vec3];
  /** The position of a single point. */
  at?: Vec3;
  diameter?: number;
  /** Degrees from 0 to 90. */
  angle?: number;
}

type Shape =
  { kind: 'point'; at: Vector3 } | { kind: 'line'; from: Vector3; to: Vector3 } | { kind: 'plane'; at: Vector3; normal: Vector3 };

const names: Record<Feature['kind'], string> = {
  corner: 'corner',
  point: 'point',
  edge: 'edge',
  circle: 'centre',
  plane: 'flat face',
  cylinder: 'axis',
  sphere: 'centre',
  surface: 'point',
};

const PARALLEL = 1e-4;

/** What a distance is measured to: of round things it is the centre or the axis. */
function shapeOf({ feature, at }: Pick): Shape {
  switch (feature.kind) {
    case 'corner':
    case 'point':
      return { kind: 'point', at: feature.at };
    case 'circle':
    case 'sphere':
      return { kind: 'point', at: feature.center };
    case 'edge':
    case 'cylinder':
      return { kind: 'line', from: feature.from, to: feature.to };
    case 'plane':
      return { kind: 'plane', at, normal: feature.normal };
    case 'surface':
      return { kind: 'point', at };
  }
}

const mix = (a: Vector3, b: Vector3, share: number) => a.clone().lerp(b, share);
const clamp = (x: number) => Math.min(1, Math.max(0, x));
const direction = (line: { from: Vector3; to: Vector3 }) => line.to.clone().sub(line.from).normalize();

function onLine(point: Vector3, { from, to }: { from: Vector3; to: Vector3 }) {
  const along = to.clone().sub(from);
  return mix(from, to, clamp(point.clone().sub(from).dot(along) / (along.lengthSq() || 1)));
}

const onPlane = (point: Vector3, { at, normal }: { at: Vector3; normal: Vector3 }) =>
  point.clone().addScaledVector(normal, at.clone().sub(point).dot(normal));

/** The closest points of two lines that are not parallel. */
function betweenLines(a: { from: Vector3; to: Vector3 }, b: { from: Vector3; to: Vector3 }): [Vector3, Vector3] {
  const [u, v, w] = [a.to.clone().sub(a.from), b.to.clone().sub(b.from), a.from.clone().sub(b.from)];
  const [uu, uv, vv, uw, vw] = [u.dot(u), u.dot(v), v.dot(v), u.dot(w), v.dot(w)];
  const start = mix(a.from, a.to, clamp((uv * vw - vv * uw) / (uu * vv - uv * uv)));
  const end = onLine(start, b);
  return [onLine(end, a), end];
}

const degrees = (cosine: number) => (Math.acos(Math.min(1, Math.abs(cosine))) * 180) / Math.PI;

/** The two points between which the distance is measured, and the angle where there is one. */
function relate(a: Pick, b: Pick): { from: Vector3; to: Vector3; angle?: number; isClicked?: boolean } {
  const [first, second] = [shapeOf(a), shapeOf(b)];
  if (first.kind === 'point') {
    if (second.kind === 'point') return { from: first.at, to: second.at };
    return { from: first.at, to: second.kind === 'line' ? onLine(first.at, second) : onPlane(first.at, second) };
  }
  if (second.kind === 'point' || (first.kind === 'plane' && second.kind === 'line')) {
    const { from, to, ...rest } = relate(b, a);
    return { from: to, to: from, ...rest };
  }
  if (first.kind === 'line' && second.kind === 'line') {
    const cosine = direction(first).dot(direction(second));
    if (1 - Math.abs(cosine) > PARALLEL ** 2) {
      const [from, to] = betweenLines(first, second);
      return { from, to, angle: degrees(cosine) };
    }
    const to = onLine(onLine(a.at, first), second);
    return { from: onLine(to, first), to };
  }
  const facing = second as Extract<Shape, { kind: 'plane' }>;
  if (first.kind === 'line') {
    const sine = direction(first).dot(facing.normal);
    if (Math.abs(sine) > PARALLEL) return { from: onLine(a.at, first), to: b.at, angle: 90 - degrees(sine), isClicked: true };
    const from = onLine(a.at, first);
    return { from, to: onPlane(from, facing) };
  }
  const cosine = first.normal.dot(facing.normal);
  if (first.normal.clone().cross(facing.normal).length() > PARALLEL) {
    return { from: a.at, to: b.at, angle: degrees(cosine), isClicked: true };
  }
  return { from: a.at, to: onPlane(a.at, facing) };
}

const array = (point: Vector3) => point.toArray() as Vec3;

/** What one or two picked features measure. */
export function measure(picks: Pick[]): Measurement {
  const [a, b] = picks;
  if (!a) return { text: 'Click a corner, an edge or a face.' };
  if (b) {
    const { from, to, angle, isClicked } = relate(a, b);
    const [first, second] = [names[a.feature.kind], names[b.feature.kind]];
    const pair = first === second ? `the two ${first === 'axis' ? 'axes' : first + 's'}` : `${first} and ${second}`;
    return { text: isClicked ? 'Between the clicked points' : `Between ${pair}`, between: [array(from), array(to)], angle };
  }
  const { feature } = a;
  switch (feature.kind) {
    case 'edge':
      return { text: 'Length of the edge', between: [array(feature.from), array(feature.to)] };
    case 'circle':
      return { text: 'Circle and its centre', at: array(feature.center), diameter: 2 * feature.radius };
    case 'sphere':
      return { text: 'Sphere and its centre', at: array(feature.center), diameter: 2 * feature.radius };
    case 'cylinder':
      return { text: 'Cylinder and its axis', between: [array(feature.from), array(feature.to)], diameter: 2 * feature.radius };
    case 'plane':
      return { text: `Flat face of ${area(feature.triangles).toFixed(1)} mm²`, at: array(a.at) };
    case 'corner':
      return { text: 'Position of the corner', at: array(feature.at) };
    default:
      return { text: 'Position', at: array(a.at) };
  }
}
