import { MathUtils, OrthographicCamera, PerspectiveCamera, Quaternion, Euler, Vector3, type Box3 } from 'three';
import type { Vec3 } from '../host/types.ts';

/** Field of view of OpenSCAD's viewer in degrees, `$vpf`. */
const FIELD_OF_VIEW = 22.5;

/** Views by name, as rotations like `$vpr`. */
export const views = {
  diagonal: [55, 0, 25],
  front: [90, 0, 0],
  back: [90, 0, 180],
  left: [90, 0, 270],
  right: [90, 0, 90],
  top: [0, 0, 0],
  bottom: [180, 0, 0],
} satisfies Record<string, Vec3>;
export type ViewName = keyof typeof views;

/** What `rotate()` with these angles does. */
export function quaternionOf(rotation: Vec3) {
  const [x, y, z] = rotation.map(MathUtils.degToRad) as Vec3;
  return new Quaternion().setFromEuler(new Euler(x, y, z, 'ZYX'));
}

/** A camera that is described the way OpenSCAD does: rotation, target and distance. */
export class OrbitCamera {
  rotation = new Vector3(...views.diagonal);
  target = new Vector3();
  distance = 140;
  orthographic = false;
  #perspective = new PerspectiveCamera(FIELD_OF_VIEW);
  #flat = new OrthographicCamera();
  #width = 1;
  #height = 1;

  get camera() {
    return this.orthographic ? this.#flat : this.#perspective;
  }

  get quaternion() {
    return quaternionOf(this.rotation.toArray() as Vec3);
  }

  resize(width: number, height: number) {
    this.#width = width;
    this.#height = height;
  }

  /** Millimetres per pixel at the target. */
  get scale() {
    return (2 * this.distance * Math.tan(MathUtils.degToRad(FIELD_OF_VIEW / 2))) / this.#height;
  }

  update() {
    const { camera, quaternion, distance } = this;
    camera.quaternion.copy(quaternion);
    // Without perspective the eye is moved back, so that nothing is behind it.
    const back = this.orthographic ? distance * 20 : distance;
    camera.position.set(0, 0, back).applyQuaternion(quaternion).add(this.target);
    camera.near = distance / 200;
    camera.far = distance * 200;
    const aspect = this.#width / this.#height;
    this.#perspective.aspect = aspect;
    const half = (this.scale * this.#height) / 2;
    Object.assign(this.#flat, { left: -half * aspect, right: half * aspect, top: half, bottom: -half });
    camera.updateProjectionMatrix();
    camera.updateMatrixWorld();
  }

  rotate(dx: number, dy: number) {
    this.rotation.x = MathUtils.clamp(this.rotation.x - dy * 0.4, 0, 180);
    this.rotation.z = MathUtils.euclideanModulo(this.rotation.z - dx * 0.4, 360);
  }

  turnAround() {
    const { x } = this.rotation;
    // Straight from above and below, behind is the other of the two.
    if (x < 5 || x > 175) this.rotation.x = 180 - x;
    else this.rotation.z = (this.rotation.z + 180) % 360;
  }

  pan(dx: number, dy: number) {
    this.target.add(new Vector3(-dx, dy, 0).multiplyScalar(this.scale).applyQuaternion(this.quaternion));
  }

  /** Moves closer by `factor` while the point under the cursor stays where it is. */
  zoom(factor: number, x = this.#width / 2, y = this.#height / 2) {
    const distance = MathUtils.clamp(this.distance * factor, 0.05, 100_000);
    const [dx, dy] = [x - this.#width / 2, y - this.#height / 2];
    const before = this.scale;
    this.distance = distance;
    const shift = (before - this.scale) / this.scale;
    this.pan(-dx * shift, -dy * shift);
  }

  fit(box: Box3) {
    if (box.isEmpty()) return;
    this.#enclose(box, 0.01);
  }

  /** Looks straight at a face that is turned like this. */
  straight(box: Box3, [tilt, , turn]: Vec3) {
    this.rotation.set(tilt, 0, MathUtils.euclideanModulo(turn, 360));
    this.#enclose(box, 0.01);
  }

  /** Looks at a part of the model that faces in the direction `facing`, no closer than `smallest`. */
  face(box: Box3, facing: Vector3, smallest: number) {
    // From above and below, any side is as good as the one that is shown.
    if (Math.hypot(facing.x, facing.y) > 0.1) this.rotation.z = MathUtils.radToDeg(Math.atan2(facing.x, -facing.y));
    // A little from above or below shows more than looking straight at it.
    const tilt = MathUtils.radToDeg(Math.acos(MathUtils.clamp(facing.z, -1, 1)));
    this.rotation.x = tilt > 91 ? MathUtils.clamp(tilt, 110, 145) : MathUtils.clamp(tilt, 35, 70);
    this.#enclose(box, smallest);
  }

  #enclose(box: Box3, smallest: number) {
    box.getCenter(this.target);
    const radius = Math.max(box.getSize(new Vector3()).length() / 2, smallest);
    const narrow = Math.min(1, this.#width / this.#height);
    this.distance = (radius / Math.sin(MathUtils.degToRad(FIELD_OF_VIEW / 2)) / narrow) * 1.08;
  }

  read() {
    return {
      rotation: this.rotation.toArray() as Vec3,
      target: this.target.toArray() as Vec3,
      distance: this.distance,
      angle: FIELD_OF_VIEW,
    };
  }
}
