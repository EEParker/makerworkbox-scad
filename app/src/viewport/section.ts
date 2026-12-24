import { Vector3, type Plane } from 'three';
import { ROUND } from './features.ts';

/** The lines where a plane cuts meshes, as two points of three coordinates each. */
export function cut(meshes: [positions: Float32Array, triangles: Uint32Array][], { normal, constant }: Plane) {
  const points: number[] = [];
  for (const [positions, triangles] of meshes) {
    const heights = new Float64Array(positions.length / 3);
    for (let i = 0; i < heights.length; i++) {
      heights[i] = positions[i * 3]! * normal.x + positions[i * 3 + 1]! * normal.y + positions[i * 3 + 2]! * normal.z + constant;
    }
    for (let i = 0; i < triangles.length; i += 3) {
      // A corner in the plane counts as above, so a line is found once.
      const above =
        (heights[triangles[i]!]! >= 0 ? 1 : 0) + (heights[triangles[i + 1]!]! >= 0 ? 1 : 0) + (heights[triangles[i + 2]!]! >= 0 ? 1 : 0);
      if (above === 0 || above === 3) continue;
      for (let side = 0; side < 3; side++) {
        const [a, b] = [triangles[i + side]!, triangles[i + ((side + 1) % 3)]!];
        if (heights[a]! >= 0 === heights[b]! >= 0) continue;
        const share = heights[a]! / (heights[a]! - heights[b]!);
        for (let axis = 0; axis < 3; axis++) {
          points.push(positions[a * 3 + axis]! + share * (positions[b * 3 + axis]! - positions[a * 3 + axis]!));
        }
      }
    }
  }
  return new Float32Array(points);
}

/** Whether the lines of a cut turn at `end`, the end of a line that comes from `start`. */
export function isCornerOf(lines: Float32Array, end: Vector3, start: Vector3) {
  const direction = end.clone().sub(start);
  const reach = 1e-6 * (1 + Math.max(...end.toArray().map(Math.abs)));
  let isEnd = true;
  for (let i = 0; i < lines.length; i += 3) {
    if (Math.abs(lines[i]! - end.x) > reach || Math.abs(lines[i + 1]! - end.y) > reach || Math.abs(lines[i + 2]! - end.z) > reach) continue;
    const next = new Vector3().fromArray(lines, i % 6 ? i - 3 : i + 3).sub(end);
    // Neither the line itself nor points without a length say anything.
    if (next.length() <= 2 * reach || next.angleTo(direction) > 3.1) continue;
    isEnd = false;
    if (Math.cos(next.angleTo(direction)) < ROUND) return true;
  }
  return isEnd;
}
