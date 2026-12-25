import { Plane, Vector3 } from 'three';
import type { Handle, Vec3 } from '../host/types.ts';
import type { Point } from './plane.ts';
import type { Viewport } from './viewport.ts';

const pixels = 116;
const rad = Math.PI / 180;

export function angleStep(radius: number, fine: boolean) {
  return fine ? 0.1 : radius < 0.7 ? 45 : radius <= 1.15 ? 5 : 1;
}

/** Unwrap successive samples before snapping so a drag can cross zero or make several turns. */
export function turn(previous: number, next: number, edgeOn: boolean) {
  if (edgeOn) return next;
  const delta = (next - previous) * rad;
  return previous + Math.atan2(Math.sin(delta), Math.cos(delta)) / rad;
}

export function snappedAngle(initial: number, delta: number, step: number) {
  return Math.abs(delta) < step / 2 ? initial : Math.round((initial + delta) / step) * step;
}

/** One world-space circle, in units of its radius. Keep the same plane for the entire drag. */
export function rotationRing(view: Viewport, handle: Handle) {
  const origin = new Vector3(...handle.at);
  const normal = new Vector3(...handle.along).normalize();
  const radius = view.scaleAt(handle.at) * pixels;
  if (radius <= 0 || !normal.lengthSq()) return;
  const u = (Math.abs(normal.x) < 0.9 ? new Vector3(1, 0, 0) : new Vector3(0, 1, 0)).projectOnPlane(normal).normalize();
  const v = normal.clone().cross(u);
  const plane = new Plane().setFromNormalAndCoplanarPoint(normal, origin);
  const fromModel = (hit: Vector3): Point => {
    const offset = hit.clone().sub(origin);
    return [offset.dot(u) / radius, offset.dot(v) / radius];
  };
  const point = (angle: number, r = 1) =>
    view.project(
      origin
        .clone()
        .addScaledVector(u, radius * r * Math.cos(angle * rad))
        .addScaledVector(v, radius * r * Math.sin(angle * rad))
        .toArray() as Vec3,
    );
  const center = view.project(handle.at);
  const a = point(0),
    b = point(90);
  const area = (a.x - center.x) * (b.y - center.y) - (a.y - center.y) * (b.x - center.x);
  const edgeOn = Math.abs(area) < pixels ** 2 * 0.06;
  const sample = (x: number, y: number) => {
    // An edge-on ring has no unique intersection. Drag along its visible diameter.
    if (edgeOn) {
      const tangent = normal.clone().cross(view.orbit.camera.getWorldDirection(new Vector3())).normalize();
      const end = view.project(origin.clone().addScaledVector(tangent, radius).toArray() as Vec3);
      const dx = end.x - center.x,
        dy = end.y - center.y;
      return {
        angle: (((x - center.x) * dx + (y - center.y) * dy) / Math.hypot(dx, dy)) * 0.5,
        radius: Math.hypot(x - center.x, y - center.y) / pixels,
      };
    }
    const local = view.onPlane({ plane, fromModel }, x, y);
    if (!local || Math.hypot(...local) < 0.06) return;
    return { angle: Math.atan2(local[1], local[0]) / rad, radius: Math.hypot(...local) };
  };
  const xy = (angle: number, r = 1) => {
    const p = point(angle, r);
    return p.x + ' ' + p.y;
  };
  const path = Array.from({ length: 120 }, (_, i) => (i ? 'L' : 'M') + xy(i * 3)).join('') + 'Z';
  function dial(zero: number, value: number) {
    const ticks = Array.from({ length: 72 }, (_, i) => {
      const angle = zero + i * 5;
      return 'M' + xy(angle) + 'L' + xy(angle, i % 3 ? 1.05 : 1.11) + (i % 9 ? '' : 'M' + xy(angle, 0.36) + 'L' + xy(angle, 0.67));
    }).join('');
    return ticks + 'M' + center.x + ' ' + center.y + 'L' + xy(zero + value, 1.14);
  }
  return { sample, point, path, dial, edgeOn };
}

export type Ring = NonNullable<ReturnType<typeof rotationRing>>;
