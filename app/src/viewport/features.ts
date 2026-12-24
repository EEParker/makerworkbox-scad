import { Vector3, type Plane } from 'three';

/** What can be selected on a model. Triangles are nine coordinates each. */
export type Feature =
  | { kind: 'corner' | 'point'; at: Vector3 }
  | { kind: 'edge'; from: Vector3; to: Vector3 }
  | { kind: 'circle'; center: Vector3; radius: number; line: Vector3[] }
  | { kind: 'plane'; normal: Vector3; triangles: Float32Array }
  /** `from` and `to` are the ends of the axis. */
  | { kind: 'cylinder'; from: Vector3; to: Vector3; radius: number; triangles: Float32Array }
  | { kind: 'sphere'; center: Vector3; radius: number; triangles: Float32Array }
  | { kind: 'surface'; triangles: Float32Array };

/** An edge up to the corners where it ends. */
export interface Curve {
  line: Vector3[];
  convex: boolean;
}

/** A feature and the triangles that are part of it. */
type Face = { feature: Feature; inside: number[] };

/** Sides of a circle meet at a smaller angle than this. The edges of the engine have a similar limit. */
export const ROUND = Math.cos((35 * Math.PI) / 180);

/** Four corners of an ellipse can be on a circle, but never five. */
const MIN_CORNERS = 5;

/** So many edges of a face are searched for corners and circles. */
const MAX_EDGES = 4000;

/** Parts of circles and cylinders must turn more than this. */
const SMALL_ARC = Math.cos((12 * Math.PI) / 180);

/**
 * Whether a curve goes on after the end of an arc almost as before, up to the point `next`. Then the
 * arc is only a part of something else, such as an ellipse.
 */
function goesOn(center: Vector3, radius: number, end: Vector3, next: Vector3) {
  const tangent = Math.hypot(radius, next.distanceTo(end)) - radius;
  return Math.abs(next.distanceTo(center) - radius) < 0.2 * tangent;
}

/** For each of `count` places the items that are there, one after the other. */
function group(places: ArrayLike<number>, count: number, itemSize: number) {
  const starts = new Uint32Array(count + 1);
  for (let i = 0; i < places.length; i++) starts[places[i]! + 1]!++;
  for (let i = 0; i < count; i++) starts[i + 1]! += starts[i]!;
  const next = starts.slice();
  const items = new Uint32Array(places.length);
  for (let i = 0; i < places.length; i++) items[next[places[i]!]!++] = Math.floor(i / itemSize);
  return (place: number) => items.subarray(starts[place], starts[place + 1]);
}

/** The circle through three points, or nothing if they are on a line. */
function circleThrough(a: Vector3, b: Vector3, c: Vector3) {
  const [u, v] = [b.clone().sub(a), c.clone().sub(a)];
  const normal = u.clone().cross(v);
  const area = normal.lengthSq();
  if (area <= 1e-12 * u.lengthSq() * v.lengthSq()) return undefined;
  const offset = normal
    .clone()
    .cross(u)
    .multiplyScalar(v.lengthSq())
    .add(v.clone().cross(normal).multiplyScalar(u.lengthSq()))
    .divideScalar(2 * area);
  return { center: a.clone().add(offset), radius: offset.length(), normal: normal.normalize() };
}

/** Finds the corners, edges and faces of a mesh. Indices are those of the mesh. */
export class Features {
  #trianglesAt: (vertex: number) => Uint32Array;
  #edgesAt: (vertex: number) => Uint32Array;
  /** How far points may be from where they should be. The coordinates have seven digits. */
  #tolerance: number;
  /** How far points may be from a circle. Files with few digits are less exact than the engine. */
  #limit: number;
  /** The direction of each triangle, and the triangles beside it that no edge separates, or -1. */
  #sides: { normals: Float64Array; beside: Int32Array } | undefined;
  /** Triangles that continue each other smoothly, by each of them. */
  #regions = new Map<number, { triangles: number[]; sphere: Face | undefined; surface?: Feature }>();
  /** The number of the last search that found a triangle. */
  #seen: Int32Array;
  #search = 0;
  /** The faces that were asked for, by triangle. */
  #faces = new Map<number, Feature>();
  /** The curves that were asked for, by edge. */
  #curves = new Map<number, Curve>();

  constructor(
    readonly positions: Float32Array,
    readonly triangles: Uint32Array,
    /** Edges between faces that meet at an angle. */
    readonly edges: Uint32Array,
  ) {
    const count = positions.length / 3;
    this.#trianglesAt = group(triangles, count, 3);
    this.#edgesAt = group(edges, count, 2);
    this.#seen = new Int32Array(triangles.length / 3);
    this.#tolerance = positions.reduce((largest, x) => Math.max(largest, Math.abs(x)), 0) * 5e-7;
    this.#limit = 10 * this.#tolerance;
  }

  point(vertex: number) {
    return new Vector3().fromArray(this.positions, vertex * 3);
  }

  #corners(triangle: number) {
    return [0, 1, 2].map((i) => this.triangles[triangle * 3 + i]!) as [number, number, number];
  }

  #normal(triangle: number) {
    this.#sides ??= this.#findSides();
    return new Vector3().fromArray(this.#sides.normals, triangle * 3);
  }

  #findSides() {
    const { positions, triangles } = this;
    const count = triangles.length / 3;
    const [normals, beside] = [new Float64Array(count * 3), new Int32Array(count * 3).fill(-1)];
    const [a, b, c] = [new Vector3(), new Vector3(), new Vector3()];
    for (let triangle = 0; triangle < count; triangle++) {
      const corners = this.#corners(triangle);
      [a, b, c].forEach((point, i) => point.fromArray(positions, corners[i]! * 3));
      b.sub(a)
        .cross(c.sub(a))
        .normalize()
        .toArray(normals, triangle * 3);
      for (let side = 0; side < 3; side++) {
        const [from, to] = [corners[side]!, corners[(side + 1) % 3]!];
        if (this.#isSharp(from, to)) continue;
        const [some, more] = [this.#trianglesAt(from), this.#trianglesAt(to)];
        const [few, other] = some.length < more.length ? [some, to] : [more, from];
        for (const next of few) {
          if (next === triangle) continue;
          if (triangles[next * 3] !== other && triangles[next * 3 + 1] !== other && triangles[next * 3 + 2] !== other) continue;
          beside[triangle * 3 + side] = next;
          break;
        }
      }
    }
    return { normals, beside };
  }

  // --- Edges ---

  #otherEnd(edge: number, vertex: number) {
    const [a, b] = [this.edges[edge * 2]!, this.edges[edge * 2 + 1]!];
    return a === vertex ? b : a;
  }

  /** The vertices of the edges that follow `edge` at its end `vertex`, as long as `accept` agrees. */
  #follow(edge: number, vertex: number, accept: (next: Vector3) => boolean, overCorners = true) {
    const found: number[] = [];
    let current = edge;
    for (let at = vertex; found.length <= this.edges.length;) {
      const here = this.#edgesAt(at);
      if (here.length !== 2 || (!overCorners && this.isCorner(at))) break;
      const next = here[0] === current ? here[1]! : here[0]!;
      const end = this.#otherEnd(next, at);
      if (next === edge || !accept(this.point(end))) break;
      found.push(end);
      [current, at] = [next, end];
    }
    return found;
  }

  /** Whether an edge goes on at a vertex almost in the same direction. Then the vertex is no corner. */
  isCorner(vertex: number) {
    const here = this.#edgesAt(vertex);
    if (here.length !== 2) return here.length > 0;
    const [u, v] = [...here].map((edge) => this.point(this.#otherEnd(edge, vertex)).sub(this.point(vertex)).normalize());
    return -u!.dot(v!) < ROUND;
  }

  /** The vertices on both sides of an edge that are in line with it. */
  #straight(edge: number) {
    const [a, b] = [this.edges[edge * 2]!, this.edges[edge * 2 + 1]!];
    const from = this.point(a);
    const direction = this.point(b).sub(from).normalize();
    const isStraight = (point: Vector3) => {
      const offset = point.sub(from);
      const length = offset.length();
      return offset.cross(direction).length() <= 2 * this.#tolerance + 1e-5 * length;
    };
    return [this.#follow(edge, a, isStraight), this.#follow(edge, b, isStraight)] as const;
  }

  /** The edges along a row of vertices. */
  #pieces(vertices: number[]) {
    return vertices.slice(1).flatMap((vertex, i) => {
      const piece = this.#edgesAt(vertex).find((each) => this.#otherEnd(each, vertex) === vertices[i]);
      return piece === undefined ? [] : [piece];
    });
  }

  /** The whole straight edge or circle that a piece of an edge belongs to. */
  edge(edge: number): Feature {
    const [a, b] = [this.edges[edge * 2]!, this.edges[edge * 2 + 1]!];
    const [before, after] = this.#straight(edge);
    if (before.length + after.length === 0) {
      const circle = this.#circle(edge, a, b);
      if (circle) return circle;
    }
    return { kind: 'edge', from: this.point(before.at(-1) ?? a), to: this.point(after.at(-1) ?? b) };
  }

  /** An edge with all that follows without a corner. Each piece of it gives the same object. */
  curve(edge: number): Curve {
    const known = this.#curves.get(edge);
    if (known) return known;
    const [a, b] = [this.edges[edge * 2]!, this.edges[edge * 2 + 1]!];
    const after = this.#follow(edge, b, () => true, false);
    const isClosed = after.at(-1) === a;
    const vertices = [...(isClosed ? [] : this.#follow(edge, a, () => true, false).reverse()), a, b, ...after];
    const curve = { line: vertices.map((vertex) => this.point(vertex)), convex: this.#isConvex(a, b) };
    for (const piece of this.#pieces(vertices)) this.#curves.set(piece, curve);
    return curve;
  }

  /** The corners and the centres of circles that are in a plane. */
  pointsOn(plane: Plane) {
    const found = new Map<string, Vector3>();
    const add = (point: Vector3) => found.set(point.toArray().map(Math.fround).join(), point);
    const isOn = (vertex: number) => Math.abs(plane.distanceToPoint(this.point(vertex))) <= this.#limit;
    const known = new Set<number>();
    const round = new Set<string>();
    for (let edge = 0, count = 0; edge < this.edges.length / 2 && count < MAX_EDGES; edge++) {
      const ends = [this.edges[edge * 2]!, this.edges[edge * 2 + 1]!];
      if (known.has(edge) || !ends.every(isOn)) continue;
      count++;
      const points = ends.map((vertex) => this.point(vertex));
      const [before, after] = this.#straight(edge);
      if (before.length + after.length) {
        const vertices = [...before.reverse(), ends[0]!, ends[1]!, ...after];
        for (const vertex of [vertices[0]!, vertices.at(-1)!]) if (this.isCorner(vertex)) add(this.point(vertex));
        for (const piece of this.#pieces(vertices)) known.add(piece);
        continue;
      }
      points.forEach((point, i) => this.isCorner(ends[i]!) && add(point));
      if (points.every((point) => round.has(point.toArray().join()))) continue;
      const feature = this.edge(edge);
      if (feature.kind !== 'circle') continue;
      add(feature.center);
      feature.line.forEach((point) => round.add(point.toArray().join()));
    }
    return [...found.values()];
  }

  #isConvex(a: number, b: number) {
    const beside = this.#trianglesAt(a).filter((triangle) => this.#corners(triangle).includes(b));
    if (beside.length < 2) return true;
    const other = this.#corners(beside[1]!).find((vertex) => vertex !== a && vertex !== b)!;
    return this.#normal(beside[0]!).dot(this.point(other).sub(this.point(a))) < 0;
  }

  #circle(edge: number, a: number, b: number): Feature | undefined {
    for (const [start, end] of [
      [a, b],
      [b, a],
    ] as const) {
      const beside = this.#follow(edge, end, () => true).slice(0, 1);
      if (!beside.length || this.isCorner(end)) continue;
      const circle = circleThrough(this.point(start), this.point(end), this.point(beside[0]!));
      if (!circle) continue;
      const near = this.#isOnCircle(circle, this.#guess(circle.radius, this.point(start).distanceTo(this.point(end))));
      const [before, after] = [this.#follow(edge, start, near, false), this.#follow(edge, end, near, false)];
      if (before.length + after.length + 2 < MIN_CORNERS) continue;
      const isClosed = after.at(-1) === start;
      const vertices = isClosed ? [start, end, ...after] : [...before.reverse(), start, end, ...after];
      const line = vertices.map((vertex) => this.point(vertex));
      // Points that are far from each other give the exact circle.
      const spread = [0, 1, 2].map((i) => line[Math.floor((i * (line.length - 1)) / (isClosed ? 3 : 2))]!);
      const exact = circleThrough(...(spread as [Vector3, Vector3, Vector3]));
      if (!exact || !line.every(this.#isOnCircle(exact, this.#limit))) continue;
      // Any short curve is almost a part of a circle.
      const length = line.slice(1).reduce((sum, point, i) => sum + point.distanceTo(line[i]!), 0);
      if (Math.cos(Math.min(Math.PI, length / exact.radius)) > SMALL_ARC) continue;
      const isPart = ([last, beforeLast]: number[]) => {
        const here = this.#edgesAt(last!);
        const next = here.length === 2 && [...here].map((each) => this.#otherEnd(each, last!)).find((vertex) => vertex !== beforeLast);
        return next !== false && goesOn(exact.center, exact.radius, this.point(last!), this.point(next!));
      };
      if (!isClosed && (isPart(vertices) || isPart(vertices.slice(-2).reverse()))) continue;
      return { kind: 'circle', center: exact.center, radius: exact.radius, line };
    }
    return undefined;
  }

  #isOnCircle({ center, radius, normal }: { center: Vector3; radius: number; normal: Vector3 }, limit: number) {
    return (point: Vector3) => {
      const offset = point.clone().sub(center);
      return Math.abs(offset.length() - radius) <= limit && Math.abs(offset.dot(normal)) <= limit;
    };
  }

  /** How far points can be from a circle that was found from three points of it with this distance. */
  #guess(radius: number, distance: number) {
    const height = distance ** 2 / (2 * radius);
    return this.#limit + Math.min(0.1 * radius, (4 * this.#tolerance * radius) / height);
  }

  // --- Faces ---

  #isSharp(a: number, b: number) {
    return this.#edgesAt(a).some((edge) => this.#otherEnd(edge, a) === b);
  }

  /** Triangles that are connected to the first ones and that `accept` agrees to, and those around them. */
  #flood(first: number[], accept: (triangle: number) => boolean) {
    const { beside } = (this.#sides ??= this.#findSides());
    const search = ++this.#search;
    const inside = [...first];
    const around: number[] = [];
    for (const triangle of inside) this.#seen[triangle] = search;
    for (const triangle of inside) {
      for (let side = 0; side < 3; side++) {
        const next = beside[triangle * 3 + side]!;
        if (next < 0 || this.#seen[next] === search) continue;
        this.#seen[next] = search;
        (accept(next) ? inside : around).push(next);
      }
    }
    return { inside, around };
  }

  #region(triangle: number) {
    if (!this.#regions.has(triangle)) {
      const triangles = this.#flood([triangle], () => true).inside;
      const region: { triangles: number[]; sphere: Face | undefined } = { triangles, sphere: this.#sphere(triangles) };
      for (const each of triangles) this.#regions.set(each, region);
    }
    return this.#regions.get(triangle)!;
  }

  /** The part around a triangle that is in one plane. */
  #flat(triangle: number) {
    const at = this.point(this.triangles[triangle * 3]!);
    const collect = (normal: Vector3, limit: number) => {
      const accept = (next: number) =>
        this.#normal(next).dot(normal) > 0.99 &&
        this.#corners(next).every((vertex) => Math.abs(this.point(vertex).sub(at).dot(normal)) <= limit * this.#tolerance);
      return { normal, ...this.#flood([triangle], accept) };
    };
    // The direction of a single thin triangle is not exact. That of all of them together is.
    const { inside } = collect(this.#normal(triangle), 10);
    const sum = new Vector3();
    for (const each of inside) {
      const [a, b, c] = this.#corners(each).map((vertex) => this.point(vertex)) as [Vector3, Vector3, Vector3];
      sum.add(b.sub(a).cross(c.sub(a)));
    }
    return collect(sum.normalize(), 6);
  }

  /** The two corners farthest from each other that two parts have in common. */
  #shared(some: number[], others: number[]): [Vector3, Vector3] | undefined {
    const known = new Set(others.flatMap((triangle) => this.#corners(triangle)));
    const points = [...new Set(some.flatMap((triangle) => this.#corners(triangle)))]
      .filter((vertex) => known.has(vertex))
      .map((vertex) => this.point(vertex));
    const farthest = (from: Vector3) => points.reduce((best, point) => (point.distanceTo(from) > best.distanceTo(from) ? point : best));
    if (points.length < 2) return undefined;
    const end = farthest(points[0]!);
    return [farthest(end), end];
  }

  /** How many directions triangles have, up to one more than `MIN_CORNERS`. */
  #countSides(triangles: number[]) {
    const directions: Vector3[] = [];
    for (const triangle of triangles) {
      const normal = this.#normal(triangle);
      if (directions.every((other) => other.dot(normal) < 0.999995)) directions.push(normal);
      if (directions.length > MIN_CORNERS) break;
    }
    return directions.length;
  }

  /** The corners where triangles in at least `count` different planes meet. */
  #between(triangles: number[], count: number) {
    const normals = new Map<number, Vector3[]>();
    for (const triangle of triangles) {
      const normal = this.#normal(triangle);
      for (const vertex of this.#corners(triangle)) {
        const others = normals.get(vertex);
        if (!others) normals.set(vertex, [normal]);
        else if (others.length < count && others.every((other) => other.dot(normal) < 0.999995)) others.push(normal);
      }
    }
    return [...normals].filter(([, { length }]) => length >= count).map(([vertex]) => this.point(vertex));
  }

  #coordinates(triangles: number[]) {
    return new Float32Array(
      triangles.flatMap((triangle) =>
        this.#corners(triangle).flatMap((vertex) => [...this.positions.subarray(vertex * 3, vertex * 3 + 3)]),
      ),
    );
  }

  #points(triangles: number[]) {
    return [...new Set(triangles.flatMap((triangle) => this.#corners(triangle)))].map((vertex) => this.point(vertex));
  }

  /** The face that a triangle belongs to. */
  face(triangle: number) {
    if (!this.#faces.has(triangle)) {
      const { feature, inside } = this.#find(triangle);
      for (const each of inside) this.#faces.set(each, feature);
    }
    return this.#faces.get(triangle)!;
  }

  #find(triangle: number): Face {
    const { normal, inside, around } = this.#flat(triangle);
    if (around.length) {
      const region = this.#region(triangle);
      if (region.sphere) return region.sphere;
      for (const next of around) {
        const cylinder = this.#cylinder(inside, normal, this.#flat(next));
        if (cylinder) return cylinder;
      }
      // A part of something round, such as a cone, has only few triangles in one plane.
      const size = area(this.#coordinates(inside));
      const others = around.map((next) => area(this.#coordinates(this.#flat(next).inside)));
      if (around.length > 1 && inside.length <= 8 && size < 2 * Math.max(...others)) {
        region.surface ??= { kind: 'surface', triangles: this.#coordinates(region.triangles) };
        return { feature: region.surface, inside };
      }
    }
    return { feature: { kind: 'plane', normal, triangles: this.#coordinates(inside) }, inside };
  }

  /** The cylinder of which two flat sides are parts, if the sides beside them are too. */
  #cylinder(side: number[], normal: Vector3, other: { normal: Vector3; inside: number[] }): Face | undefined {
    const shared = this.#shared(side, other.inside);
    if (!shared) return undefined;
    const axis = shared[1].clone().sub(shared[0]).normalize();
    if (Math.abs(axis.dot(normal)) > 0.01 || normal.dot(other.normal) > 0.999999) return undefined;
    const across = axis.clone().cross(normal);
    // Seen along the axis, each side is a line. These are the ends of the two lines.
    const ends = (triangles: number[], direction: Vector3) => {
      const seen = this.#points(triangles).map((point) => point.addScaledVector(axis, -point.dot(axis)));
      seen.sort((a, b) => a.dot(direction) - b.dot(direction));
      return [seen[0]!, seen.at(-1)!] as const;
    };
    const [a, b] = ends(side, across);
    const [c, d] = ends(other.inside, axis.clone().cross(other.normal));
    const [first, middle, last] = a.distanceTo(d) < b.distanceTo(c) ? [b, a, c] : [a, b, d];
    const circle = circleThrough(first, middle, last);
    if (!circle) return undefined;
    const width = Math.max(first.distanceTo(middle), middle.distanceTo(last));
    const collect = ({ center, radius }: { center: Vector3; radius: number }, limit: number) => {
      // Where something else cuts a side, its corners are between the circle and the middle of the side.
      const lowest = Math.sqrt(Math.max(0, radius ** 2 - (width / 2) ** 2));
      const isRound = (triangle: number) =>
        Math.abs(this.#normal(triangle).dot(axis)) < 0.005 &&
        this.#corners(triangle).every((vertex) => {
          const distance = this.point(vertex).sub(center).cross(axis).length();
          return distance <= radius + limit && distance >= lowest - limit;
        });
      return side.every(isRound) ? this.#flood(side, isRound) : { inside: [], around: [] };
    };
    const nearest = Math.min(first.distanceTo(middle), middle.distanceTo(last));
    const guessed = collect(circle, this.#guess(circle.radius, nearest)).inside;
    // The corners between two sides are on the circle, and those that are far from each other give the exact one.
    const corners = this.#between(guessed, 2).map((point) => point.addScaledVector(axis, -point.dot(axis)));
    if (corners.length < 3) return undefined;
    const opposite = corners.reduce((best, point) => (point.distanceTo(corners[0]!) > best.distanceTo(corners[0]!) ? point : best));
    const share = (point: Vector3) => Math.min(point.distanceTo(corners[0]!), point.distanceTo(opposite));
    const exact = circleThrough(
      corners[0]!,
      corners.reduce((best, point) => (share(point) > share(best) ? point : best)),
      opposite,
    );
    if (!exact) return undefined;
    const { center, radius } = exact;
    const { inside, around } = collect(exact, this.#limit);
    const known = new Set([...side, ...other.inside]);
    if (inside.every((triangle) => known.has(triangle))) return undefined;
    // On other round things, a few sides can be almost on a circle.
    if (inside.every((triangle) => this.#normal(triangle).dot(normal) > SMALL_ARC)) return undefined;
    const isOff = (point: Vector3) => Math.abs(point.sub(center).projectOnPlane(axis).length() - radius) > this.#limit;
    if (this.#between(inside, 2).some(isOff) || this.#countSides(inside) <= MIN_CORNERS) return undefined;
    const isPart = around.some((next) => {
      if (Math.abs(this.#normal(next).dot(axis)) > 0.005) return false;
      const points = this.#points(this.#flat(next).inside).map((point) => point.sub(center).projectOnPlane(axis));
      const end = points.reduce((best, point) => (Math.abs(point.length() - radius) < Math.abs(best.length() - radius) ? point : best));
      const last = points.reduce((best, point) => (point.distanceTo(end) > best.distanceTo(end) ? point : best));
      return goesOn(new Vector3(), radius, end, last);
    });
    if (isPart) return undefined;
    const heights = this.#points(inside).map((point) => point.sub(center).dot(axis));
    const along = (height: number) => center.clone().addScaledVector(axis, height);
    const range = heights.reduce(([low, high], x) => [Math.min(low!, x), Math.max(high!, x)], [Infinity, -Infinity]);
    const triangles = this.#coordinates(inside);
    return { feature: { kind: 'cylinder', from: along(range[0]!), to: along(range[1]!), radius, triangles }, inside };
  }

  #sphere(inside: number[]): Face | undefined {
    // Where something else cuts a side, its corners are inside the sphere.
    const points = this.#between(inside, 3);
    if (points.length < 12) return undefined;
    // The centre is where the middle planes of three connections meet.
    const base = points[0]!;
    const others = [0.31, 0.57, 0.83].map((share) => points[Math.floor(share * points.length)]!.clone().sub(base));
    const [u, v, w] = others as [Vector3, Vector3, Vector3];
    const volume = u.dot(v.clone().cross(w));
    if (Math.abs(volume) < 1e-6 * u.length() * v.length() * w.length()) return undefined;
    const offset = v.clone().cross(w).multiplyScalar(u.lengthSq());
    offset.add(w.clone().cross(u).multiplyScalar(v.lengthSq())).add(u.clone().cross(v).multiplyScalar(w.lengthSq()));
    offset.divideScalar(2 * volume);
    const [center, radius] = [base.clone().add(offset), offset.length()];
    // The ends of a cylinder or cone are on a sphere, too, but the directions of its sides are on a circle.
    if (isInPlane(inside.map((triangle) => this.#normal(triangle)))) return undefined;
    const isRound =
      points.every((point) => Math.abs(point.distanceTo(center) - radius) <= this.#limit) &&
      this.#points(inside).every((point) => {
        const distance = point.distanceTo(center);
        return distance <= radius + this.#limit && distance > 0.96 * radius;
      });
    return isRound ? { feature: { kind: 'sphere', center, radius, triangles: this.#coordinates(inside) }, inside } : undefined;
  }
}

/** Whether directions end in one plane, as those of a cylinder or a cone do. */
function isInPlane(directions: Vector3[]) {
  const farthest = (distance: (point: Vector3) => number) =>
    directions.reduce((best, point) => (distance(point) > distance(best) ? point : best));
  const first = directions[0]!;
  const second = farthest((point) => point.distanceToSquared(first))
    .clone()
    .sub(first);
  const third = farthest((point) => point.clone().sub(first).cross(second).lengthSq())
    .clone()
    .sub(first);
  const normal = second.cross(third).normalize();
  return directions.every((point) => Math.abs(point.clone().sub(first).dot(normal)) < 0.01);
}

/** The area of triangles. */
export function area(triangles: Float32Array) {
  let sum = 0;
  for (let i = 0; i < triangles.length; i += 9) {
    const [a, b, c] = [0, 3, 6].map((offset) => new Vector3().fromArray(triangles, i + offset)) as [Vector3, Vector3, Vector3];
    sum += b.sub(a).cross(c.sub(a)).length() / 2;
  }
  return sum;
}

/** Whether two features are the same place on the model. Between two points of a surface there is a distance. */
export function isSame(a: Feature, b: Feature) {
  if (a.kind === 'edge' && b.kind === 'edge') {
    return (a.from.equals(b.from) && a.to.equals(b.to)) || (a.from.equals(b.to) && a.to.equals(b.from));
  }
  if (a.kind === 'circle' && b.kind === 'circle') return a.center.distanceTo(b.center) + Math.abs(a.radius - b.radius) < 1e-4 * a.radius;
  return a === b && a.kind !== 'surface';
}
