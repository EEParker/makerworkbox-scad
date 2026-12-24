use crate::exact::Surfaces;
use rustc_hash::FxHashMap;
use scad_eval::Matrix;

pub type Point3 = [f64; 3];

/// A packed RGBA colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Color(pub u32);

impl Color {
    /// No colour was given; the viewer picks its default.
    pub const NONE: Color = Color(0);

    pub fn from_components(components: [f64; 4]) -> Self {
        let bytes = components.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        if bytes[3] == 0 { Self(0xffff_ff00) } else { Self(u32::from_be_bytes(bytes)) }
    }

    pub fn components(self) -> [u8; 4] {
        self.0.to_be_bytes()
    }
}

/// A closed triangle mesh. Triangles are counter-clockwise when seen from outside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Point3>,
    pub triangles: Vec<[u32; 3]>,
    /// One colour per triangle.
    pub colors: Vec<Color>,
    /// What the triangles stand for, when the mesh was made with [`crate::Renderer::render_exact`].
    pub surfaces: Option<Surfaces>,
}

/// Axis-aligned extents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Point3,
    pub max: Point3,
}

impl Bounds {
    pub fn of(points: impl IntoIterator<Item = Point3>) -> Option<Self> {
        let mut points = points.into_iter();
        let first = points.next()?;
        Some(points.fold(Self { min: first, max: first }, |mut bounds, point| {
            for axis in 0..3 {
                bounds.min[axis] = bounds.min[axis].min(point[axis]);
                bounds.max[axis] = bounds.max[axis].max(point[axis]);
            }
            bounds
        }))
    }

    pub fn size(&self) -> Point3 {
        [0, 1, 2].map(|axis| self.max[axis] - self.min[axis])
    }

    pub fn overlaps(&self, other: &Bounds) -> bool {
        (0..3).all(|axis| self.min[axis] <= other.max[axis] && other.min[axis] <= self.max[axis])
    }
}

pub fn sub(a: Point3, b: Point3) -> Point3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn cross(a: Point3, b: Point3) -> Point3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn dot(a: Point3, b: Point3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn transform_point(m: &Matrix, [x, y, z]: Point3) -> Point3 {
    [0, 1, 2].map(|row| m[row][0] * x + m[row][1] * y + m[row][2] * z + m[row][3])
}

/// The transformation that does `inner` first and then `outer`.
pub(crate) fn product(outer: &Matrix, inner: &Matrix) -> Matrix {
    [0, 1, 2, 3].map(|row| [0, 1, 2, 3].map(|column| (0..4).map(|i| outer[row][i] * inner[i][column]).sum()))
}

pub(crate) fn determinant(m: &Matrix) -> f64 {
    let row = |r: usize| [m[r][0], m[r][1], m[r][2]];
    dot(row(0), cross(row(1), row(2)))
}

/// More points than this need gigabytes, which is always a mistake such as a mistyped `$fn`.
const MAX_POINTS: f64 = 16_777_216.0;

/// An object would have this many points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TooLarge(pub f64);

pub(crate) fn check_size(points: f64) -> Result<(), TooLarge> {
    if points > MAX_POINTS { Err(TooLarge(points)) } else { Ok(()) }
}

impl Mesh {
    /// Builds an uncoloured mesh.
    pub fn new(vertices: Vec<Point3>, triangles: Vec<[u32; 3]>) -> Self {
        let colors = vec![Color::NONE; triangles.len()];
        Self { vertices, triangles, colors, surfaces: None }
    }

    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    /// Leaves only the points, which hulls of a solid without height still need.
    pub fn flatten(&mut self) {
        self.triangles.clear();
        self.colors.clear();
        self.surfaces.iter_mut().for_each(|surfaces| *surfaces = Surfaces::default());
    }

    pub fn corners(&self, triangle: [u32; 3]) -> [Point3; 3] {
        triangle.map(|index| self.vertices[index as usize])
    }

    pub fn bounds(&self) -> Option<Bounds> {
        Bounds::of(self.triangles.iter().flat_map(|t| self.corners(*t)))
    }

    pub fn volume(&self) -> f64 {
        // Measured from a point on the mesh to keep the terms small.
        let Some(&origin) = self.vertices.first() else { return 0.0 };
        let signed = self.triangles.iter().map(|t| {
            let [a, b, c] = self.corners(*t).map(|p| sub(p, origin));
            dot(a, cross(b, c))
        });
        signed.sum::<f64>() / 6.0
    }

    pub fn area(&self) -> f64 {
        let doubled = self.triangles.iter().map(|t| {
            let [a, b, c] = self.corners(*t);
            let normal = cross(sub(b, a), sub(c, a));
            dot(normal, normal).sqrt()
        });
        doubled.sum::<f64>() / 2.0
    }

    /// Applies an affine transformation, keeping the surface oriented outwards.
    pub fn transform(&mut self, matrix: &Matrix) {
        for vertex in &mut self.vertices {
            *vertex = transform_point(matrix, *vertex);
        }
        if let Some(surfaces) = &mut self.surfaces {
            surfaces.transform(matrix);
        }
        if determinant(matrix) < 0.0 {
            self.flip();
        }
    }

    pub fn flip(&mut self) {
        self.triangles.iter_mut().for_each(|triangle| triangle.swap(1, 2));
    }

    pub fn paint(&mut self, color: Color) {
        self.colors.fill(color);
    }

    /// Adds another mesh without computing a union.
    pub fn append(&mut self, other: &Mesh) {
        self.surfaces = self.surfaces.take().zip(other.surfaces.as_ref()).map(|(mut surfaces, others)| {
            surfaces.append(others);
            surfaces
        });
        let offset = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&other.vertices);
        self.triangles.extend(other.triangles.iter().map(|t| t.map(|index| index + offset)));
        self.colors.extend_from_slice(&other.colors);
    }

    /// Merges vertices with identical coordinates and drops triangles that collapse.
    pub fn weld(&mut self) {
        let mut index_of: FxHashMap<[u64; 3], u32> = FxHashMap::default();
        let mut vertices = Vec::with_capacity(self.vertices.len());
        // Adding zero turns -0 into 0, which would otherwise count as a different coordinate.
        let remap: Vec<u32> = self
            .vertices
            .iter()
            .map(|vertex| {
                *index_of.entry(vertex.map(|x| (x + 0.0).to_bits())).or_insert_with(|| {
                    vertices.push(*vertex);
                    vertices.len() as u32 - 1
                })
            })
            .collect();
        let mut colors = Vec::with_capacity(self.colors.len());
        let mut triangles = Vec::with_capacity(self.triangles.len());
        let mut surfaces = self.surfaces.take();
        let old = surfaces.as_mut().map(|surfaces| std::mem::take(&mut surfaces.of)).unwrap_or_default();
        for (index, (triangle, color)) in self.triangles.iter().zip(&self.colors).enumerate() {
            let [a, b, c] = triangle.map(|index| remap[index as usize]);
            if a != b && b != c && a != c {
                triangles.push([a, b, c]);
                colors.push(*color);
                if let Some(surfaces) = &mut surfaces {
                    surfaces.of.push(old[index]);
                }
            }
        }
        *self = Self { vertices, triangles, colors, surfaces };
    }

    /// True when every edge is shared by triangles in opposite directions.
    pub fn is_closed(&self) -> bool {
        let mut balance: FxHashMap<(u32, u32), i32> = FxHashMap::default();
        for &[a, b, c] in &self.triangles {
            for (from, to) in [(a, b), (b, c), (c, a)] {
                let (key, step) = if from < to { ((from, to), 1) } else { ((to, from), -1) };
                *balance.entry(key).or_default() += step;
            }
        }
        balance.values().all(|count| *count == 0)
    }

    /// Splits the mesh into parts that share no vertices.
    pub fn components(&self) -> Vec<Mesh> {
        let mut parent: Vec<u32> = (0..self.vertices.len() as u32).collect();
        fn find(parent: &mut [u32], mut index: u32) -> u32 {
            while parent[index as usize] != index {
                parent[index as usize] = parent[parent[index as usize] as usize];
                index = parent[index as usize];
            }
            index
        }
        for &[a, b, c] in &self.triangles {
            let root = find(&mut parent, a);
            for other in [b, c] {
                let other = find(&mut parent, other);
                parent[other as usize] = root;
            }
        }
        let mut part_of: FxHashMap<u32, usize> = FxHashMap::default();
        let mut parts: Vec<Mesh> = Vec::new();
        let mut local: Vec<u32> = vec![u32::MAX; self.vertices.len()];
        for (triangle, color) in self.triangles.iter().zip(&self.colors) {
            let root = find(&mut parent, triangle[0]);
            let part = *part_of.entry(root).or_insert_with(|| {
                parts.push(Mesh::default());
                parts.len() - 1
            });
            let part = &mut parts[part];
            part.triangles.push(triangle.map(|index| {
                let slot = &mut local[index as usize];
                if *slot == u32::MAX {
                    *slot = part.vertices.len() as u32;
                    part.vertices.push(self.vertices[index as usize]);
                }
                *slot
            }));
            part.colors.push(*color);
        }
        parts
    }
}
/// The length of a line through some points.
pub(crate) fn length_of(line: &[Point3]) -> f64 {
    line.windows(2).map(|ends| sub(ends[1], ends[0])).map(|along| dot(along, along).sqrt()).sum()
}
