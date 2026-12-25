/// Checks what can be selected on models from the engine.
import { readFile } from 'node:fs/promises';
import { Vector3 } from 'three';
import { expect, test } from 'vitest';
import { Engine } from '../../wasm/dist/engine.js';
import type { RunReport } from '../src/host/types.ts';
import { Features, type Feature } from '../src/viewport/features.ts';
import { measure, type Pick } from '../src/viewport/measure.ts';
import { cut } from '../src/viewport/section.ts';
import { Plane } from 'three';

const module = await WebAssembly.compile(await readFile(new URL('../../wasm/dist/engine.wasm', import.meta.url)));

function model(source: string) {
  const engine = new Engine(module);
  engine.files.set('/main.scad', new TextEncoder().encode(source));
  const { json, data } = engine.request({ op: 'render', path: '/main.scad' }) as { json: RunReport; data: ArrayBuffer };
  const { positions, triangles, edges } = json.scene!.parts[0]!;
  return new Features(new Float32Array(data, ...positions), new Uint32Array(data, ...triangles), new Uint32Array(data, ...edges));
}

/** Every different face or edge, by kind. */
function all(features: Features, what: 'edges' | 'faces') {
  const count = (what === 'edges' ? features.edges.length / 2 : features.triangles.length / 3) | 0;
  const found = new Map<string, Feature>();
  for (let i = 0; i < count; i++) {
    const feature = what === 'edges' ? features.edge(i) : features.face(i);
    const round = (point: Vector3) => point.toArray().map((x) => Math.round(x * 100) + 0);
    const key =
      feature.kind === 'edge'
        ? [round(feature.from), round(feature.to)].map(String).sort().join()
        : feature.kind === 'circle'
          ? `${round(feature.center)},${feature.radius.toFixed(2)}`
          : `${i}`;
    if (what === 'edges') found.set(`${feature.kind} ${key}`, feature);
    else if (![...found.values()].includes(feature)) found.set(key, feature);
  }
  const kinds: Record<string, number> = {};
  for (const { kind } of found.values()) kinds[kind] = (kinds[kind] ?? 0) + 1;
  return { kinds, features: [...found.values()] };
}

test('finds the faces and edges of a plate with holes', () => {
  const plate = model(`$fn = 48; difference() {
    cube([40, 30, 10]);
    translate([10, 15, -1]) cylinder(h = 12, d = 8);
    translate([30, 15, 5]) cylinder(h = 12, d = 6);
  }`);
  const edges = all(plate, 'edges');
  expect(edges.kinds).toEqual({ edge: 12, circle: 4 });
  expect(edges.features.flatMap((edge) => (edge.kind === 'circle' ? [edge.radius.toFixed(3)] : [])).sort()).toEqual([
    '3.000',
    '3.000',
    '4.000',
    '4.000',
  ]);
  const faces = all(plate, 'faces');
  expect(faces.kinds).toEqual({ plane: 7, cylinder: 2 });
  const hole = faces.features.find((face) => face.kind === 'cylinder')!;
  expect(hole.from.distanceTo(hole.to)).toBeCloseTo(hole.radius > 3.5 ? 10 : 5, 4);
});

test('finds round shapes that are cut, joined and turned', () => {
  expect(all(model('sphere(10, $fn = 48);'), 'faces').kinds).toEqual({ sphere: 1 });
  expect(all(model('cylinder(h = 10, r1 = 5, r2 = 2, $fn = 48);'), 'faces').kinds).toEqual({ plane: 2, surface: 1 });
  expect(all(model('rotate([20, 30, 40]) translate([100, 0, 0]) cylinder(h = 10, r = 5, $fn = 100);'), 'faces').kinds).toEqual({
    plane: 2,
    cylinder: 1,
  });
  expect(all(model('cylinder(h = 10, r = 5, $fn = 6);'), 'faces').kinds).toEqual({ plane: 8 });
  // The four rounded corners and the four sides between them continue each other smoothly.
  const rounded = model('linear_extrude(5) offset(3, $fn = 48) square([20, 10], center = true);');
  expect(all(rounded, 'faces').kinds).toEqual({ plane: 6, cylinder: 4 });
  // A cross hole cuts pieces out of the sides of a rod.
  const rod = all(
    model(
      '$fn = 64; difference() { cylinder(h = 40, r = 10); translate([0, 0, 20]) rotate([90, 0, 0]) cylinder(h = 30, r = 4, center = true); }',
    ),
    'faces',
  );
  expect(rod.kinds).toEqual({ plane: 2, cylinder: 2 });
  const bowl = all(model('$fn = 64; difference() { cube(20); translate([10, 10, 10]) { sphere(8); cylinder(h = 20, r = 6); } }'), 'faces');
  expect(bowl.kinds).toEqual({ plane: 6, sphere: 1, cylinder: 1 });
  expect(bowl.features.find((face) => face.kind === 'sphere')!.radius).toBeCloseTo(8, 4);
});

test('takes only true circles for circles', () => {
  for (const sides of [24, 30, 40, 64, 66, 96, 200]) {
    const ellipse = model(`scale([2, 1, 1]) cylinder(h = 10, r = 5, $fn = ${sides});`);
    expect([sides, all(ellipse, 'faces').kinds.cylinder, all(ellipse, 'edges').kinds.circle]).toEqual([sides, undefined, undefined]);
  }
  const almost = model('scale([1.1, 1, 1]) cylinder(h = 10, r = 5, $fn = 96);');
  expect(all(almost, 'edges').kinds.circle).toBeUndefined();
  expect(all(almost, 'faces').kinds.cylinder).toBeUndefined();
  expect(all(model('cylinder(h = 10, r = 5, $fn = 512);'), 'faces').kinds).toEqual({ plane: 2, cylinder: 1 });
  // A fillet of a quarter circle with six sides.
  expect(all(model('linear_extrude(5) hull() { square(10); translate([20, 5]) circle(5, $fn = 24); }'), 'edges').kinds.circle).toBe(2);
  const twisted = model('linear_extrude(5, twist = 300, slices = 400) square(20);');
  expect(all(twisted, 'faces').kinds.cylinder).toBeUndefined();
  expect(all(twisted, 'edges').kinds.circle).toBeUndefined();
  // Outlines with corners are none, although a circle goes through all of them.
  expect(all(model('square(20);'), 'edges').kinds).toEqual({ edge: 4 });
  expect(all(model('circle(9, $fn = 3);'), 'edges').kinds).toEqual({ edge: 3 });
  expect(all(model('circle(9, $fn = 48);'), 'edges').kinds).toEqual({ circle: 1 });
  // Arcs from offset() are a little uneven at their ends.
  expect(
    all(model('$fn = 64; linear_extrude(3) offset(-2) offset(4) offset(-2) { square(20); square([40, 10]); }'), 'faces').kinds,
  ).toEqual({
    plane: 8,
    cylinder: 6,
    surface: 1,
  });
});

test('a face stays the same whatever was looked at before', () => {
  const features = model('linear_extrude(5) offset(3, $fn = 512) resize([20, 10]) circle(5, $fn = 6);');
  const kinds = () => Array.from({ length: features.triangles.length / 3 }, (_, i) => features.face(i).kind);
  expect(kinds()).toEqual(kinds());
});

test('measures between points, edges, axes and faces', () => {
  const v = (x: number, y: number, z: number) => new Vector3(x, y, z);
  const triangles = new Float32Array();
  const corner = (at: Vector3): Pick => ({ feature: { kind: 'corner', at }, at });
  const edge = (from: Vector3, to: Vector3): Pick => ({ feature: { kind: 'edge', from, to }, at: from.clone().lerp(to, 0.5) });
  const plane = (at: Vector3, normal: Vector3): Pick => ({ feature: { kind: 'plane', normal, triangles }, at });
  const axis = (from: Vector3, to: Vector3): Pick => ({ feature: { kind: 'cylinder', from, to, radius: 2, triangles }, at: from });
  const distance = (...picks: Pick[]) => {
    const { between, angle } = measure(picks);
    const length = v(...between![0]).distanceTo(v(...between![1]));
    return angle === undefined ? [length] : [length, +angle.toFixed(6)];
  };

  expect(distance(corner(v(0, 0, 0)), corner(v(2, 3, 6)))).toEqual([7]);
  expect(distance(edge(v(0, 0, 0), v(10, 0, 0)))).toEqual([10]);
  expect(distance(corner(v(4, 3, 0)), edge(v(0, 0, 0), v(10, 0, 0)))).toEqual([3]);
  expect(distance(edge(v(0, 0, 0), v(10, 0, 0)), edge(v(5, -5, 4), v(5, 5, 4)))).toEqual([4, 90]);
  expect(distance(axis(v(0, 0, 0), v(0, 0, 10)), axis(v(25, 0, 3), v(25, 0, 8)))).toEqual([25]);
  expect(distance(plane(v(1, 2, 0), v(0, 0, -1)), plane(v(7, 9, 5), v(0, 0, 1)))).toEqual([5]);
  expect(distance(plane(v(0, 0, 0), v(0, 0, 1)), axis(v(0, 0, 8), v(10, 0, 8)))).toEqual([8]);
  expect(distance(plane(v(0, 0, 0), v(0, 0, 1)), plane(v(3, 4, 0), v(1, 0, 1).normalize()))).toEqual([5, 45]);
  expect(measure([axis(v(0, 0, 0), v(0, 0, 10))]).diameter).toBe(4);
});

test('a section cuts a tube in two rings', () => {
  const tube = model('difference() { cylinder(h = 10, r = 5, $fn = 32); translate([0, 0, -1]) cylinder(h = 12, r = 3, $fn = 32); }');
  const lines = cut([[tube.positions, tube.triangles]], new Plane(new Vector3(0, 0, 1), -4));
  let length = 0;
  for (let i = 0; i < lines.length; i += 6) length += Math.hypot(lines[i + 3]! - lines[i]!, lines[i + 4]! - lines[i + 1]!);
  expect(length).toBeCloseTo(2 * 32 * Math.sin(Math.PI / 32) * (5 + 3), 3);
});

test('proportional grips respect the source pivot and automatic resize axes', async () => {
  const { sizeGrips, gripValues } = await import('../src/viewport/size-grips.ts');
  const engine = new Engine(module);
  const select = (source: string) => {
    engine.files.set('/box.scad', new TextEncoder().encode(source));
    const { json } = engine.request({ op: 'select', path: '/box.scad', nodes: [0] }) as { json: import('../src/host/types.ts').Selection };
    return sizeGrips(json.parts[0]!);
  };
  const corner = select('cube(20);').at(-1)!;
  expect(corner.along).toEqual([1, 1, 1]);
  expect(gripValues(corner, 25)).toEqual([
    ['Width', 25],
    ['Depth', 25],
    ['Height', 25],
  ]);
  expect(gripValues(select('resize([40,0,0],auto=true) cube(20);').at(-1)!, 50)).toEqual([['Width', 50]]);
  const offset = select('resize([20,20,20]) translate([-30,0,0]) cube(20);');
  expect(offset[1]!.along[0]).toBeGreaterThan(0);
  expect(select('scale(2) cube(20);').at(-1)!.along).toEqual([20, 20, 20]);
});
