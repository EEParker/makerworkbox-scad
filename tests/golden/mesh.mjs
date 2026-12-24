// Mesh / outline summaries. No dependencies.
const r = (x) => (Number.isFinite(x) ? Number(x.toPrecision(9)) : null);

class DSU {
  constructor(n) { this.p = new Int32Array(n).map((_, i) => i); }
  find(i) { while (this.p[i] !== i) { this.p[i] = this.p[this.p[i]]; i = this.p[i]; } return i; }
  join(a, b) { a = this.find(a); b = this.find(b); if (a !== b) this.p[Math.max(a, b)] = Math.min(a, b); }
}

// Binary STL -> volume, area, bbox, welded vertices, components and an edge-manifold check.
export function summarizeStl(buf) {
  if (buf.length < 84) return { kind: '3d', error: 'short STL' };
  const n = buf.readUInt32LE(80);
  if (84 + 50 * n !== buf.length) return { kind: '3d', error: 'not a binary STL' };
  const ids = new Map(), pts = [], tri = new Int32Array(3 * n);
  for (let t = 0; t < n; t++) for (let k = 0; k < 3; k++) {
    const o = 84 + 50 * t + 12 + 12 * k;
    // + 0 folds -0 into 0 so welding by value works
    const x = buf.readFloatLE(o) + 0, y = buf.readFloatLE(o + 4) + 0, z = buf.readFloatLE(o + 8) + 0;
    const key = x + ',' + y + ',' + z;
    let id = ids.get(key);
    if (id === undefined) { id = pts.length; ids.set(key, id); pts.push([x, y, z]); }
    tri[3 * t + k] = id;
  }
  const dsu = new DSU(pts.length), edges = new Map();
  let vol = 0, area = 0, degenerate = 0;
  const min = [Infinity, Infinity, Infinity], max = [-Infinity, -Infinity, -Infinity];
  for (const p of pts) for (let k = 0; k < 3; k++) { min[k] = Math.min(min[k], p[k]); max[k] = Math.max(max[k], p[k]); }
  const per = new Map();
  for (let t = 0; t < n; t++) { dsu.join(tri[3 * t], tri[3 * t + 1]); dsu.join(tri[3 * t], tri[3 * t + 2]); }
  for (let t = 0; t < n; t++) {
    const [ia, ib, ic] = [tri[3 * t], tri[3 * t + 1], tri[3 * t + 2]];
    if (ia === ib || ib === ic || ia === ic) { degenerate++; continue; }
    const [a, b, c] = [pts[ia], pts[ib], pts[ic]];
    const cx = b[1] * c[2] - b[2] * c[1], cy = b[2] * c[0] - b[0] * c[2], cz = b[0] * c[1] - b[1] * c[0];
    const v = (a[0] * cx + a[1] * cy + a[2] * cz) / 6;
    const u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]], w = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    const s = Math.hypot(u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]) / 2;
    vol += v; area += s;
    const root = dsu.find(ia);
    const e = per.get(root) ?? per.set(root, { volume: 0, triangles: 0, vertices: 0, min: [Infinity, Infinity, Infinity], max: [-Infinity, -Infinity, -Infinity] }).get(root);
    e.volume += v; e.triangles++;
    // directed edges must cancel in a closed oriented surface
    for (const [p, q] of [[ia, ib], [ib, ic], [ic, ia]]) {
      const key = p < q ? p * 67108864 + q : q * 67108864 + p;
      edges.set(key, (edges.get(key) ?? 0) + (p < q ? 1 : -1));
    }
  }
  pts.forEach((p, i) => { const e = per.get(dsu.find(i)); if (!e) return; e.vertices++; for (let k = 0; k < 3; k++) { e.min[k] = Math.min(e.min[k], p[k]); e.max[k] = Math.max(e.max[k], p[k]); } });
  let openEdges = 0; for (const v of edges.values()) if (v) openEdges++;
  const parts = [...per.values()].map((e) => ({ volume: r(e.volume), triangles: e.triangles, vertices: e.vertices, min: e.min.map(r), max: e.max.map(r) }))
    .sort((a, b) => a.min[0] - b.min[0] || a.min[1] - b.min[1] || a.min[2] - b.min[2] || a.volume - b.volume);
  return { kind: '3d', volume: r(vol), area: r(area), bbox: n ? { min: min.map(r), max: max.map(r) } : null,
    vertices: pts.length, triangles: n, components: per.size, openEdges, degenerate, parts: parts.length <= 64 ? parts : undefined };
}

// OpenSCAD's own SVG export (one path, M/L/z only, y flipped) -> area, bbox, contours.
export function summarizeSvg(text) {
  const contours = [];
  for (const m of text.matchAll(/<path d="([^"]*)"/g)) for (const sub of m[1].split(/z/i)) {
    const nums = [...sub.matchAll(/(-?[\d.]+(?:e[+-]?\d+)?),(-?[\d.]+(?:e[+-]?\d+)?)/gi)].map((p) => [Number(p[1]), -Number(p[2])]);
    if (nums.length) contours.push(nums);
  }
  let area = 0, vertices = 0; const min = [Infinity, Infinity], max = [-Infinity, -Infinity];
  const parts = contours.map((c) => {
    let a = 0; const lo = [Infinity, Infinity], hi = [-Infinity, -Infinity];
    c.forEach((p, i) => { const q = c[(i + 1) % c.length]; a += (p[0] * q[1] - q[0] * p[1]) / 2; for (let k = 0; k < 2; k++) { lo[k] = Math.min(lo[k], p[k]); hi[k] = Math.max(hi[k], p[k]); } });
    area += a; vertices += c.length;
    for (let k = 0; k < 2; k++) { min[k] = Math.min(min[k], lo[k]); max[k] = Math.max(max[k], hi[k]); }
    return { area: r(a), vertices: c.length, min: lo.map(r), max: hi.map(r) };
  }).sort((a, b) => a.min[0] - b.min[0] || a.min[1] - b.min[1] || a.area - b.area);
  return { kind: '2d', area: r(area), bbox: contours.length ? { min: min.map(r), max: max.map(r) } : null, vertices, contours: contours.length, parts: parts.length <= 64 ? parts : undefined };
}
