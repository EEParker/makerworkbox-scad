import { Matrix3, Matrix4, Vector3 } from 'three';
import type { Handle, Made } from '../host/types.ts';

export interface Grip extends Handle {
  label?: string;
  axis?: number;
  proportional?: Handle[];
}

/** Work in the selected call's box, which can be rotated, reflected or sheared.
 * Opposite faces change the same argument in opposite drag directions.
 * The SCAD call determines the pivot, even when one face stays fixed. */
export function sizeGrips(part: Made): Grip[] {
  const { sizes, corners, transform } = part;
  if (!sizes.length || transform === 'rotate') return sizes;
  const origin = new Vector3(...corners[0]!);
  const center = origin.clone().lerp(new Vector3(...corners[7]!), 0.5);
  const edges = [1, 2, 4].map((bit) => new Vector3(...corners[bit]!).sub(origin));
  const grips: Grip[] = [];
  const box = transform === 'scale' || transform === 'resize' || part.place.name === 'cube';
  const sphere = part.place.name === 'sphere';
  const scalar = sizes[0]!.name === 'Factor';
  // Recover the displacement along each box edge for a uniform scale.
  const basis = new Matrix3().setFromMatrix4(new Matrix4().makeBasis(edges[0]!, edges[1]!, edges[2]!)).invert();
  const scalarRates = scalar ? new Vector3(...sizes[0]!.along).applyMatrix3(basis).toArray() : [];
  const rates: Vector3[] = [];
  function faces(handle: Handle, axis: number, primary: boolean) {
    const half = edges[axis]!.clone().multiplyScalar(0.5);
    const along = scalar
      ? edges[axis]!.clone().multiplyScalar(scalarRates[axis]!)
      : primary
        ? new Vector3(...handle.along)
        : half.clone().divideScalar(handle.value);
    // Anchor sensitivity to the far face, including an off-centre or mirrored call.
    if (along.dot(half) * handle.value < 0) half.negate();
    const rate = along.clone().multiplyScalar(handle.value);
    if (rate.dot(edges[axis]!) < 0) rate.negate();
    rates[axis] = rate;
    for (const sign of [1, -1]) {
      const label = primary && sign === 1 ? undefined : handle.name + ' ' + (sign === 1 ? '' : 'opposite ') + 'XYZ'[axis];
      grips.push({
        ...handle,
        axis,
        label,
        at: center.clone().addScaledVector(half, sign).toArray(),
        along: along.clone().multiplyScalar(sign).toArray(),
      });
    }
  }
  for (const handle of sizes) {
    const axis = ['Width', 'Depth', 'Height'].indexOf(handle.name);
    if (scalar || sphere || ['Diameter', 'Radius'].includes(handle.name)) {
      for (let i = 0; i < (scalar || sphere ? 3 : 2); i++) faces(handle, i, !scalar && i === 0);
    } else if (axis >= 0) faces(handle, axis, true);
    else if (transform === 'scale') faces(handle, 'XYZ'.indexOf(handle.name), true);
    else {
      // A cone's two radii belong to different end planes.
      grips.push(handle);
      const along = new Vector3(...handle.along);
      grips.push({
        ...handle,
        label: handle.name + ' opposite',
        at: new Vector3(...handle.at).addScaledVector(along, -2 * handle.value).toArray(),
        along: along.negate().toArray(),
      });
    }
  }
  // A corner scales all three dimensions in one edit. Never partially scale a formula-driven box.
  if ((box && (scalar || sizes.length === 3)) || sphere) {
    const explicit = sizes.filter((h) => !part.automatic.includes(h.name));
    const first = explicit[0]!;
    if (!first) return grips;
    corners.forEach((at, i) => {
      const diagonal = new Vector3();
      rates.forEach((rate, axis) => diagonal.addScaledVector(rate, i & (1 << axis) ? 1 : -1));
      const along = diagonal.divideScalar(first.value).toArray();
      grips.push({ ...first, at, along, label: 'Proportional corner ' + (i + 1), proportional: explicit });
    });
  }
  return grips;
}

export function gripValues(handle: Grip, value: number): [string, number][] {
  if (!handle.proportional) return [[handle.name, value]];
  return handle.proportional.map((member) => [member.name, member.value * (value / handle.value)]);
}
