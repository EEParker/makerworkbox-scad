import { Matrix4, Plane, Vector3 } from 'three';
import type { Vec3 } from '../host/types.ts';
import { quaternionOf } from './camera.ts';

export type Point = [x: number, y: number];

/** The place of a flat face, as the numbers of `translate()` and `rotate()`. */
export interface Placement {
  origin: Vec3;
  rotation: Vec3;
}

/** A plane with coordinates of its own, as a sketch on a face has them. */
export class FacePlane {
  readonly plane: Plane;
  #out: Matrix4;
  #in: Matrix4;

  constructor(readonly placement: Placement) {
    const { origin, rotation } = placement;
    this.#out = new Matrix4().makeRotationFromQuaternion(quaternionOf(rotation)).setPosition(...origin);
    this.#in = this.#out.clone().invert();
    const normal = new Vector3(0, 0, 1).applyQuaternion(quaternionOf(rotation));
    this.plane = new Plane().setFromNormalAndCoplanarPoint(normal, new Vector3(...origin));
  }

  toModel([x, y]: Point) {
    return new Vector3(x, y, 0).applyMatrix4(this.#out).toArray() as Vec3;
  }

  readonly fromModel = (point: Vector3): Point => {
    const { x, y } = point.clone().applyMatrix4(this.#in);
    return [x, y];
  };
}
