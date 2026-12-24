//! Meshes that know the surfaces they stand for.

use super::curves::{Curve, Side};
use crate::mesh::{Mesh, Point3, cross, determinant, dot, sub, transform_point};
use crate::primitives::stack;
use crate::shape::{Point2, Shape, circle_points};
use meshbrep::{BSplineSurface, Surface};
use scad_eval::{LinearExtrude, Matrix, cos_degrees, sin_degrees};
use scad_syntax::Span;

/// Lengths and angles below this are rounding errors.
const TINY: f64 = 1e-9;

/// A surface and the call in the source that made it.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    pub surface: Surface,
    pub span: Span,
}

/// The exact surfaces of a mesh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surfaces {
    pub table: Vec<Known>,
    /// For each triangle its place in the table.
    pub of: Vec<u32>,
}

impl Surfaces {
    pub(crate) fn new(surfaces: Vec<Surface>, of: Vec<u32>) -> Self {
        let known = |surface| Known { surface, span: Span::default() };
        Self { table: surfaces.into_iter().map(known).collect(), of }
    }

    /// Leaves out the surfaces that no triangle has any more.
    pub(crate) fn without_unused(self) -> Self {
        let mut place = vec![u32::MAX; self.table.len()];
        self.of.iter().for_each(|&index| place[index as usize] = 0);
        let mut table = Vec::new();
        for (place, known) in place.iter_mut().zip(self.table).filter(|(place, _)| **place == 0) {
            *place = table.len() as u32;
            table.push(known);
        }
        Self { table, of: self.of.into_iter().map(|index| place[index as usize]).collect() }
    }

    pub(crate) fn append(&mut self, other: &Surfaces) {
        let offset = self.table.len() as u32;
        self.table.extend_from_slice(&other.table);
        self.of.extend(other.of.iter().map(|index| index + offset));
    }

    pub(crate) fn transform(&mut self, matrix: &Matrix) {
        self.table.iter_mut().for_each(|known| known.surface = transformed(&known.surface, matrix));
    }
}

pub(crate) fn is_curved(surface: &Surface) -> bool {
    !matches!(surface, Surface::Plane { .. } | Surface::Faceted)
}

impl Mesh {
    /// The mesh as triangles of which nothing more is known.
    pub(crate) fn with_facets(mut self) -> Self {
        self.surfaces = Some(Surfaces::new(vec![Surface::Faceted], vec![0; self.triangles.len()]));
        self
    }

    /// Notes which call made all the surfaces.
    pub(crate) fn made_at(mut self, span: Span) -> Self {
        self.surfaces.iter_mut().flat_map(|surfaces| &mut surfaces.table).for_each(|known| known.span = span);
        self
    }

    pub(crate) fn has_surface(&self, kind: impl Fn(&Surface) -> bool) -> bool {
        self.surfaces.iter().flat_map(|surfaces| &surfaces.table).any(|known| kind(&known.surface))
    }
}

pub(super) fn unit(a: Point3) -> Point3 {
    let length = dot(a, a).sqrt();
    a.map(|x| x / length)
}

/// How much larger a transformation makes everything, if that is the same in all directions.
fn even_scale(m: &Matrix) -> Option<f64> {
    let [x, y, z] = [0, 1, 2].map(|column| [m[0][column], m[1][column], m[2][column]]);
    let squared = dot(x, x);
    let same = |a: f64, b: f64| (a - b).abs() <= TINY * squared;
    let even = same(dot(y, y), squared) && same(dot(z, z), squared);
    let square = [dot(x, y), dot(y, z), dot(z, x)].into_iter().all(|product| same(product, 0.0));
    (even && square && squared > 0.0).then(|| squared.sqrt())
}

/// Whether a transformation leaves every surface of a mesh in a form that has a name.
pub(crate) fn keeps_surfaces(mesh: &Mesh, matrix: &Matrix) -> bool {
    determinant(matrix) == 0.0 || even_scale(matrix).is_some() || !mesh.has_surface(is_curved)
}

fn transformed(surface: &Surface, m: &Matrix) -> Surface {
    let point = |p: &Point3| transform_point(m, *p);
    let turned = |[x, y, z]: Point3| [0, 1, 2].map(|row| m[row][0] * x + m[row][1] * y + m[row][2] * z);
    if let Surface::Plane { origin, normal } = surface {
        // Two directions in the plane, because uneven scaling does not keep right angles.
        let least = (0..3).min_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs())).unwrap_or(0);
        let mut axis = [0.0; 3];
        axis[least] = 1.0;
        let first = cross(*normal, axis);
        let normal = unit(cross(turned(first), turned(cross(*normal, first))));
        return Surface::Plane { origin: point(origin), normal };
    }
    if let Surface::BSpline(spline) = surface {
        let control = spline.control.iter().map(|row| row.iter().map(point).collect()).collect();
        return Surface::BSpline(BSplineSurface { control, ..spline.clone() });
    }
    let Some(scale) = even_scale(m) else { return Surface::Faceted };
    let direction = |axis: &Point3| unit(turned(*axis));
    match surface {
        Surface::Cylinder { origin, axis, radius } => {
            Surface::Cylinder { origin: point(origin), axis: direction(axis), radius: radius * scale }
        }
        Surface::Cone { apex, axis, slope } => {
            Surface::Cone { apex: point(apex), axis: direction(axis), slope: *slope }
        }
        Surface::Sphere { center, radius } => Surface::Sphere { center: point(center), radius: radius * scale },
        Surface::Torus { center, axis, major_radius, minor_radius } => Surface::Torus {
            center: point(center),
            axis: direction(axis),
            major_radius: major_radius * scale,
            minor_radius: minor_radius * scale,
        },
        _ => Surface::Faceted,
    }
}

/// A solid with flat faces, whose triangles are listed face by face.
pub(crate) fn facets(mut mesh: Mesh) -> Mesh {
    let mut surfaces: Vec<Surface> = Vec::new();
    let mut of = Vec::with_capacity(mesh.triangles.len());
    let size = mesh.bounds().map_or(0.0, |bounds| bounds.size().into_iter().fold(0.0, f64::max));
    for triangle in &mesh.triangles {
        let corners = mesh.corners(*triangle);
        let normal = cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]));
        let continues = surfaces.last().is_some_and(|last| match last {
            Surface::Plane { origin, normal: known } => {
                dot(normal, *known) >= 0.0
                    && corners.iter().all(|corner| dot(sub(*corner, *origin), *known).abs() <= TINY * size)
            }
            _ => false,
        });
        if !continues {
            surfaces.push(Surface::Plane { origin: corners[0], normal: unit(normal) });
        }
        of.push(surfaces.len() as u32 - 1);
    }
    mesh.surfaces = Some(Surfaces::new(surfaces, of));
    mesh
}

const UP: Point3 = [0.0, 0.0, 1.0];
const DOWN: Point3 = [0.0, 0.0, -1.0];

/// The surface that a line through two points, each a radius and a height, leaves when it turns
/// around the Z axis. `height` is that of any point which is part of the surface.
fn turned_line(a: Point2, b: Point2, height: f64) -> Surface {
    let (across, up) = (b[0] - a[0], b[1] - a[1]);
    if up.abs() <= TINY * across.abs() {
        return Surface::Plane { origin: [0.0, 0.0, a[1]], normal: UP };
    }
    if across.abs() <= TINY * up.abs() {
        return Surface::Cylinder { origin: [0.0; 3], axis: UP, radius: a[0].abs() };
    }
    let apex = a[1] - a[0] * up / across;
    // The cone opens to the side where the line is.
    let axis = if height > apex { UP } else { DOWN };
    Surface::Cone { apex: [0.0, 0.0, apex], axis, slope: (across / up).abs() }
}

/// Gives a cylinder or cone from [`crate::primitives::cylinder`] its surfaces.
pub(crate) fn cone_or_cylinder(mut mesh: Mesh, bottom: f64, top: f64) -> Mesh {
    let Some(bounds) = mesh.bounds() else { return mesh.with_facets() };
    let (low, high) = (bounds.min[2], bounds.max[2]);
    let side = turned_line([bottom, low], [top, high], (low + high) / 2.0);
    let cap = |z, normal| Surface::Plane { origin: [0.0, 0.0, z], normal };
    let place = |triangle: &[u32; 3]| {
        let heights = mesh.corners(*triangle).map(|corner| corner[2]);
        if heights == [low; 3] {
            1
        } else if heights == [high; 3] {
            2
        } else {
            0
        }
    };
    let of = mesh.triangles.iter().map(place).collect();
    mesh.surfaces = Some(Surfaces::new(vec![side, cap(low, DOWN), cap(high, UP)], of).without_unused());
    mesh
}

/// A sphere with points at the poles and on the equator. Without them a cylinder of the same radius
/// would not meet it along an edge. `segments` is a multiple of 4.
pub(crate) fn sphere(radius: f64, segments: usize) -> Mesh {
    let rings = segments / 2;
    let layer = |i: usize| {
        let angle = 180.0 * i as f64 / rings as f64;
        let points =
            if i == 0 || i == rings { vec![[0.0; 2]] } else { circle_points(radius * sin_degrees(angle), segments) };
        (points, -radius * cos_degrees(angle))
    };
    let mut mesh = stack(&(0..=rings).map(layer).collect::<Vec<_>>());
    let surface = Surface::Sphere { center: [0.0; 3], radius };
    mesh.surfaces = Some(Surfaces::new(vec![surface], vec![0; mesh.triangles.len()]));
    mesh
}

/// Whether the walls of an extrusion have a form that has a name.
pub(crate) fn can_extrude(shape: &Shape, params: &LinearExtrude) -> bool {
    let direction = params.direction.unwrap_or(UP);
    let [scale, other] = params.scale;
    let straight = params.twist == 0.0 && scale == other && scale >= 0.0 && direction[2] > TINY;
    let upright = direction[0].abs() < TINY && direction[1].abs() < TINY;
    // Circles that lean or move while they shrink leave slanted cones.
    straight && (!shape.has_circles() || (upright && (scale == 1.0 || shape.is_concentric())))
}

/// Surfaces for the triangles of a straight extrusion: both ends with `caps` triangles each, then for
/// each step two triangles for each side.
pub(crate) fn linear_walls(sides: &[Side], steps: usize, caps: usize, params: &LinearExtrude) -> Surfaces {
    let base = if params.center { -0.5 } else { 0.0 };
    let direction = params.direction.unwrap_or(UP);
    let [low, high] = [base, base + 1.0].map(|t| direction.map(|d| d * params.height * t));
    let scale = params.scale[0];
    let wall = |side: &Side| match side.curve {
        Curve::Line { point: [x, y], direction: [dx, dy] } => {
            let origin = [x + low[0], y + low[1], low[2]];
            let up = sub([x * scale + high[0], y * scale + high[1], high[2]], origin);
            Surface::Plane { origin, normal: unit(cross([dx, dy, 0.0], up)) }
        }
        Curve::Circle { center: [x, y], radius } if scale == 1.0 => {
            Surface::Cylinder { origin: [x, y, 0.0], axis: UP, radius }
        }
        Curve::Circle { radius, .. } => {
            turned_line([radius, low[2]], [radius * scale, high[2]], (low[2] + high[2]) / 2.0)
        }
    };
    let ends = [(low, DOWN), (high, UP)].map(|(origin, normal)| Surface::Plane { origin, normal });
    walls(sides, steps, caps, ends, wall)
}

/// The same for a round extrusion, whose ends are at two angles.
pub(crate) fn round_walls(sides: &[Side], steps: usize, caps: usize, angles: [f64; 2]) -> Surfaces {
    let wall = |side: &Side| match side.curve {
        Curve::Line { point: [x, z], direction } => {
            turned_line([x, z], [x + direction[0], z + direction[1]], (side.from[1] + side.to[1]) / 2.0)
        }
        Curve::Circle { center: [x, z], radius } if x.abs() < TINY => Surface::Sphere { center: [0.0, 0.0, z], radius },
        Curve::Circle { center: [x, z], radius } => {
            // Of a tube that crosses the axis, only the outer part has a form in STEP.
            let outside = radius < x.abs() - TINY || (side.from[0] * x > TINY && side.to[0] * x > TINY);
            let torus = Surface::Torus { center: [0.0, 0.0, z], axis: UP, major_radius: x.abs(), minor_radius: radius };
            if outside { torus } else { Surface::Faceted }
        }
    };
    let ends =
        angles.map(|angle| Surface::Plane { origin: [0.0; 3], normal: [-sin_degrees(angle), cos_degrees(angle), 0.0] });
    walls(sides, steps, caps, ends, wall)
}

fn walls(
    sides: &[Side],
    steps: usize,
    caps: usize,
    ends: [Surface; 2],
    surface: impl Fn(&Side) -> Surface,
) -> Surfaces {
    let mut surfaces = Vec::from(ends);
    let mut wall = Vec::with_capacity(sides.len() * 2);
    for side in sides {
        // The sides of an arc follow each other.
        let surface = surface(side);
        if surfaces.last() != Some(&surface) {
            surfaces.push(surface);
        }
        wall.extend([surfaces.len() as u32 - 1; 2]);
    }
    let mut of = [vec![0; caps], vec![1; caps]].concat();
    (0..steps).for_each(|_| of.extend(&wall));
    Surfaces::new(surfaces, of).without_unused()
}

/// How far a point of a triangle is from the curved surface that the triangle stands for, but no more
/// than the middle of a side when a circle has 32 of them. Zero for flat and unknown surfaces.
pub(crate) fn gap(surface: &Surface, point: Point3) -> f64 {
    let length = |a: Point3| dot(a, a).sqrt();
    // The distances from an axis and along it.
    let around = |origin: &Point3, axis: &Point3| {
        let from = sub(point, *origin);
        (length(cross(from, *axis)), dot(from, *axis))
    };
    let (gap, radius) = match surface {
        Surface::Cylinder { origin, axis, radius } => (around(origin, axis).0 - radius, *radius),
        Surface::Cone { apex, axis, slope } => {
            let (across, up) = around(apex, axis);
            (across - slope * up, across)
        }
        Surface::Sphere { center, radius } => (length(sub(point, *center)) - radius, *radius),
        Surface::Torus { center, axis, major_radius, minor_radius } => {
            let (across, up) = around(center, axis);
            (length([across - major_radius, up, 0.0]) - minor_radius, across.max(*minor_radius))
        }
        _ => return 0.0,
    };
    gap.abs().min(radius * (1.0 - cos_degrees(180.0 / 32.0)))
}
