use crate::{Bounds, Color, Geometry, Mesh, Rendered};
use serde::Serialize;
use std::collections::HashMap;

/// Edges between faces that meet at a smaller angle than this are not drawn.
const SHARP_EDGE_DEGREES: f64 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Model,
    Highlight,
    Background,
}

/// Byte offset in the scene's data, and number of 4-byte values.
type Slice = (usize, usize);

/// Triangles of one colour.
#[derive(Clone, Debug, Serialize)]
pub struct Part {
    pub role: Role,
    pub flat: bool,
    /// Red, green, blue and alpha from 0 to 255; nothing for the default colour.
    pub color: Option<[u8; 4]>,
    /// `f32` coordinates.
    pub positions: Slice,
    /// `u32` vertex indices, three per triangle.
    pub triangles: Slice,
    /// `u32` vertex indices, two per line.
    pub edges: Slice,
}

/// What a viewport draws. The numbers are in a separate block of bytes.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Scene {
    pub parts: Vec<Part>,
}

impl Scene {
    pub fn new(rendered: &Rendered) -> (Self, Vec<u8>) {
        let mut scene = Self::default();
        let mut data = Vec::new();
        for geometry in rendered.geometry.iter() {
            scene.add(geometry, Role::Model, &mut data);
        }
        for geometry in &rendered.highlighted {
            scene.add(geometry, Role::Highlight, &mut data);
        }
        for geometry in &rendered.background {
            scene.add(geometry, Role::Background, &mut data);
        }
        (scene, data)
    }

    /// The extents of everything in the scene.
    pub fn bounds(&self, data: &[u8]) -> Option<Bounds> {
        Bounds::of(self.parts.iter().flat_map(|part| part.points(data)))
    }

    fn add(&mut self, geometry: &Geometry, role: Role, data: &mut Vec<u8>) {
        let flat_mesh;
        let (mesh, flat) = match geometry {
            Geometry::Solid(mesh) => (mesh, false),
            Geometry::Flat(shape) => {
                flat_mesh = shape.to_mesh();
                (&flat_mesh, true)
            }
        };
        let mut by_color: Vec<(Color, Vec<[u32; 3]>)> = Vec::new();
        let mut group_of: HashMap<u32, usize> = HashMap::new();
        for (triangle, color) in mesh.triangles.iter().zip(&mesh.colors) {
            let group = *group_of.entry(color.0).or_insert_with(|| {
                by_color.push((*color, Vec::new()));
                by_color.len() - 1
            });
            by_color[group].1.push(*triangle);
        }
        for (color, triangles) in by_color {
            let (positions, triangles) = compact(mesh, &triangles);
            let edges = sharp_edges(&positions, &triangles);
            let positions = write(data, positions.iter().flatten().map(|x| (*x as f32).to_le_bytes()));
            let triangles = write(data, triangles.iter().flatten().map(|i| i.to_le_bytes()));
            let edges = write(data, edges.iter().flatten().map(|i| i.to_le_bytes()));
            let color = (color != Color::NONE).then(|| color.components());
            self.parts.push(Part { role, flat, color, positions, triangles, edges });
        }
    }
}

impl Part {
    pub(crate) fn points(&self, data: &[u8]) -> Vec<[f64; 3]> {
        let values: Vec<f64> = read(data, self.positions).map(|bytes| f64::from(f32::from_le_bytes(bytes))).collect();
        values.as_chunks().0.to_vec()
    }
}

/// The 4-byte values that a slice refers to.
pub(crate) fn read(data: &[u8], (start, count): Slice) -> impl Iterator<Item = [u8; 4]> {
    data[start..start + count * 4].as_chunks().0.iter().copied()
}

fn write(data: &mut Vec<u8>, values: impl Iterator<Item = [u8; 4]>) -> Slice {
    let start = data.len();
    data.extend(values.flatten());
    (start, (data.len() - start) / 4)
}

/// The vertices that `triangles` use, and the triangles with new indices.
fn compact(mesh: &Mesh, triangles: &[[u32; 3]]) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let mut positions = Vec::new();
    let mut new_index = vec![u32::MAX; mesh.vertices.len()];
    let triangles = triangles.iter().map(|triangle| {
        triangle.map(|old| {
            let slot = &mut new_index[old as usize];
            if *slot == u32::MAX {
                *slot = positions.len() as u32;
                positions.push(mesh.vertices[old as usize]);
            }
            *slot
        })
    });
    let triangles = triangles.collect();
    (positions, triangles)
}

/// Edges at a border, or where two faces meet at an angle.
fn sharp_edges(positions: &[[f64; 3]], triangles: &[[u32; 3]]) -> Vec<[u32; 2]> {
    let normal = |triangle: &[u32; 3]| {
        let [a, b, c] = triangle.map(|i| positions[i as usize]);
        let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let length = n[0].hypot(n[1]).hypot(n[2]);
        n.map(|x| x / length)
    };
    // Sorting puts the two sides of an edge next to each other.
    let mut sides: Vec<([u32; 2], u32)> = Vec::with_capacity(triangles.len() * 3);
    for (index, &[a, b, c]) in triangles.iter().enumerate() {
        sides.extend([[a, b], [b, c], [c, a]].map(|[p, q]| ([p.min(q), p.max(q)], index as u32)));
    }
    sides.sort_unstable();
    let normals: Vec<[f64; 3]> = triangles.iter().map(normal).collect();
    let limit = SHARP_EDGE_DEGREES.to_radians().cos();
    let is_sharp = |side: &&[([u32; 2], u32)]| {
        let [(_, first), (_, second)] = side else { return true };
        let (n, m) = (normals[*first as usize], normals[*second as usize]);
        // A triangle without area has no direction to compare.
        n[0] * m[0] + n[1] * m[1] + n[2] * m[2] < limit
    };
    sides.chunk_by(|a, b| a.0 == b.0).filter(is_sharp).map(|side| side[0].0).collect()
}
