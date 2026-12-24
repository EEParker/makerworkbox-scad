use crate::exact;
use crate::mesh::{Mesh, Point3, TooLarge, check_size, cross, dot, sub};
use crate::shape::{Point2, Shape};
use crate::triangulate::{Triangulation, triangulate};
use scad_eval::{Fragments, LinearExtrude, RotateExtrude, cos_degrees, sin_degrees};
use std::cmp::Ordering;

/// Side length below which a shape counts as a point when choosing slices.
const TINY: f64 = 1.0 / 1_048_576.0;
/// Straight edges are split up to this many points per outline. The time for more grows quadratically.
const MAX_OUTLINE_POINTS: usize = 10_000;

pub(crate) fn linear_extrude(shape: &Shape, params: &LinearExtrude) -> Result<Mesh, TooLarge> {
    if shape.is_empty() || !(params.height > 0.0 && params.height.is_finite()) {
        return Ok(Mesh::default());
    }
    let twisted = params.twist != 0.0;
    let curved = twisted || params.scale[0] != params.scale[1];
    let slices = match params.slices {
        Some(slices) if slices >= 1.0 => slices as usize,
        _ if curved => slice_count(shape, params),
        _ => 1,
    };
    check_size(shape.points() as f64 * (slices as f64 + 1.0))?;
    let sides = shape.curves.is_some().then(|| shape.sides());
    let refined = curved_outlines(shape, params, slices, curved);
    let shape = refined.as_ref().unwrap_or(shape);
    check_size(shape.points() as f64 * (slices as f64 + 1.0))?;
    let flat = triangulate(shape);

    let direction = params.direction.unwrap_or([0.0, 0.0, 1.0]);
    let base = if params.center { -0.5 } else { 0.0 };
    let mut layers = Vec::with_capacity(slices + 1);
    for slice in 0..=slices {
        let t = slice as f64 / slices as f64;
        let [sx, sy] = params.scale.map(|scale| 1.0 + (scale - 1.0) * t);
        let (sin, cos) = (sin_degrees(-params.twist * t), cos_degrees(-params.twist * t));
        let [ox, oy, oz] = direction.map(|d| d * params.height * (t + base));
        layers.push(move |[x, y]: Point2| {
            let (x, y) = (x * cos - y * sin, x * sin + y * cos);
            [x * sx + ox, y * sy + oy, oz]
        });
    }
    // Diagonals of equal length follow the twist. Where the top shrinks to a line, the longer
    // diagonal keeps flat flaps from sticking out.
    let mirrored = params.twist <= 0.0;
    let collapses = params.scale.contains(&0.0);
    let mut mesh = sweep(&flat, &layers, false, |step, [from, to], difference| {
        let on_hole = flat.on_hole[from as usize] && flat.on_hole[to as usize];
        let first = difference.map_or(mirrored == on_hole, Ordering::is_lt);
        first != (collapses && step + 1 == slices)
    });
    if let Some(sides) = sides {
        let walls = exact::as_sides(&flat.points, &flat.boundary, &sides);
        mesh.surfaces = Some(exact::linear_walls(&walls, slices, flat.triangles.len(), params));
    }
    mesh.weld();
    Ok(mesh)
}

fn slice_count(shape: &Shape, params: &LinearExtrude) -> usize {
    let Fragments { count, angle, size } = params.fragments;
    let points = || shape.outlines.iter().flatten();
    let radius = largest_radius(shape);
    let twist = params.twist.abs();
    let [sx, sy] = params.scale;
    if twist == 0.0 {
        // The longest straight line a corner travels along.
        let travel = points().map(|[x, y]| (x * (sx - 1.0)).hypot(y * (sy - 1.0))).fold(0.0, f64::max);
        let slices = if count > 0.0 { count } else { (travel.hypot(params.height) / size).ceil() };
        return (slices as usize).max(1);
    }
    let minimum = (twist / 120.0).ceil().max(1.0);
    if radius < TINY || !count.is_finite() {
        return minimum as usize;
    }
    let slices = if count > 0.0 {
        (twist / 360.0 * count).ceil()
    } else {
        let sweep = if sx == sy {
            helix_length(radius, radius * sx, params.height, twist)
        } else {
            helix_length(radius, radius, params.height, twist)
        };
        (twist / angle).ceil().min((sweep / size).ceil())
    };
    slices.max(minimum) as usize
}

/// Length of a helix whose radius changes linearly, by numeric integration.
fn helix_length(start: f64, end: f64, height: f64, twist: f64) -> f64 {
    const STEPS: usize = 256;
    let turn = twist.to_radians();
    let speed = |t: f64| {
        let radius = start + (end - start) * t;
        ((radius * turn).powi(2) + (end - start).powi(2) + height * height).sqrt()
    };
    (0..STEPS).map(|i| speed((i as f64 + 0.5) / STEPS as f64)).sum::<f64>() / STEPS as f64
}

/// Adds points along straight edges so that twisted walls are approximated evenly.
fn curved_outlines(shape: &Shape, params: &LinearExtrude, slices: usize, curved: bool) -> Option<Shape> {
    if params.segments.is_none() && !curved {
        return None;
    }
    let Fragments { count, angle, size } = params.fragments;
    let split = |outline: &Vec<Point2>| {
        let edges = Edges::new(outline, params, slices);
        let parts = match params.segments {
            Some(segments) => edges.split_longest(segments as usize),
            None if count > 0.0 => edges.split_longest(count.max(3.0) as usize),
            None => {
                let total = (360.0 / angle).ceil() as usize;
                let by_size: Vec<usize> =
                    edges.lengths.iter().map(|length| (length / size).ceil().max(1.0) as usize).collect();
                let points = by_size.iter().fold(0, |sum: usize, parts| sum.saturating_add(*parts));
                if points < total.min(MAX_OUTLINE_POINTS) { by_size } else { edges.split_longest(total) }
            }
        };
        edges.subdivide(&parts)
    };
    Some(Shape { outlines: shape.outlines.iter().map(split).collect(), color: shape.color, curves: None })
}

fn largest_radius(shape: &Shape) -> f64 {
    shape.outlines.iter().flatten().map(|[x, y]| x.hypot(*y)).fold(0.0, f64::max)
}

/// The edges of an outline.
struct Edges {
    ends: Vec<[Point2; 2]>,
    /// The greatest length that each edge reaches in any slice.
    lengths: Vec<f64>,
}

impl Edges {
    fn new(outline: &[Point2], params: &LinearExtrude, slices: usize) -> Self {
        let next = outline.iter().skip(1).chain(outline.first());
        let ends: Vec<[Point2; 2]> = outline.iter().zip(next).map(|(a, b)| [*a, *b]).collect();
        let [sx, sy] = params.scale;
        // Turning an edge only matters where the scale differs between the axes.
        let steps = if sx == sy { 1 } else { slices };
        let twist = if sx == sy { 0.0 } else { params.twist };
        let slices: Vec<[f64; 4]> = (0..=steps)
            .map(|step| {
                let t = step as f64 / steps as f64;
                let (sin, cos) = (sin_degrees(-twist * t), cos_degrees(-twist * t));
                [1.0 + (sx - 1.0) * t, 1.0 + (sy - 1.0) * t, sin, cos]
            })
            .collect();
        let longest = |[a, b]: &[Point2; 2]| {
            let (x, y) = (b[0] - a[0], b[1] - a[1]);
            let length = |[sx, sy, sin, cos]: &[f64; 4]| (sx * (x * cos - y * sin)).hypot(sy * (x * sin + y * cos));
            slices.iter().map(length).fold(0.0, f64::max)
        };
        let lengths = ends.iter().map(longest).collect();
        Self { ends, lengths }
    }

    /// Splits the longest edges until the outline has `total` points, and returns the parts of
    /// each edge. Edges of equal length are split together or not at all, which keeps symmetric
    /// outlines symmetric.
    fn split_longest(&self, total: usize) -> Vec<usize> {
        let count = self.lengths.len();
        let mut parts = vec![1usize; count];
        let mut points = count;
        loop {
            let part = |i: usize| self.lengths[i] / parts[i] as f64;
            let longest = (0..count).map(part).fold(0.0, f64::max);
            let group: Vec<usize> = (0..count).filter(|&i| part(i) >= longest * (1.0 - 1e-9)).collect();
            if longest == 0.0 || points + group.len() > total.min(MAX_OUTLINE_POINTS) {
                return parts;
            }
            points += group.len();
            group.into_iter().for_each(|i| parts[i] += 1);
        }
    }

    fn subdivide(&self, parts: &[usize]) -> Vec<Point2> {
        let points = self.ends.iter().zip(parts).flat_map(|(&[a, b], &parts)| {
            (0..parts).map(move |i| {
                let t = i as f64 / parts as f64;
                [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
            })
        });
        points.collect()
    }
}

pub(crate) fn rotate_extrude(shape: &Shape, params: &RotateExtrude) -> Result<Mesh, TooLarge> {
    let Some((min, max)) = shape.bounds() else { return Ok(Mesh::default()) };
    let angle = params.angle.clamp(-360.0, 360.0);
    if angle == 0.0 || !angle.is_finite() {
        return Ok(Mesh::default());
    }
    let full = angle.abs() == 360.0;
    let radius = max[0].max(-min[0]);
    let circle = params.fragments.segments(radius) as f64;
    let steps = if full { circle } else { (circle * angle.abs() / 360.0).ceil().max(1.0) } as usize;
    check_size(shape.points() as f64 * (steps as f64 + 1.0))?;
    let count = if full { steps } else { steps + 1 };
    let layers: Vec<_> = (0..count)
        .map(|step| {
            let at = params.start + angle * step as f64 / steps as f64;
            let (sin, cos) = (sin_degrees(at), cos_degrees(at));
            move |[x, y]: Point2| [x * cos, x * sin, y]
        })
        .collect();
    let flat = triangulate(shape);
    let mut mesh = sweep(&flat, &layers, full, |_, _, difference| difference.is_none_or(Ordering::is_lt));
    if shape.curves.is_some() {
        let walls = exact::as_sides(&flat.points, &flat.boundary, &shape.sides());
        let caps = if full { 0 } else { flat.triangles.len() };
        mesh.surfaces = Some(exact::round_walls(&walls, steps, caps, [params.start, params.start + angle]));
    }
    mesh.weld();
    if mesh.volume() < 0.0 {
        mesh.flip();
    }
    Ok(mesh)
}

/// Connects copies of an outline placed by `layers`. A closed sweep returns to its first layer.
/// The caller welds the result. Its triangles are both ends, if there are any, and then two for each
/// edge of the boundary, step by step.
///
/// Each wall is split along one of its diagonals. `rising` tells whether that is the one going up
/// along the edge. It gets the number of the step, the edge, and how the length of that diagonal
/// compares with the other one, unless they are equal.
fn sweep(
    flat: &Triangulation,
    layers: &[impl Fn(Point2) -> Point3],
    closed: bool,
    rising: impl Fn(usize, [u32; 2], Option<Ordering>) -> bool,
) -> Mesh {
    let count = flat.points.len() as u32;
    let mut vertices: Vec<Point3> = Vec::with_capacity(flat.points.len() * layers.len());
    for place in layers {
        vertices.extend(flat.points.iter().map(|point| place(*point)));
    }
    let mut triangles = Vec::new();
    let last = layers.len() as u32 - 1;
    if !closed {
        triangles.extend(flat.triangles.iter().map(|[a, b, c]| [*a, *c, *b]));
        triangles.extend(flat.triangles.iter().map(|t| t.map(|i| i + last * count)));
    }
    let steps = if closed { last + 1 } else { last };
    for step in 0..steps {
        let (lower, upper) = (step * count, (step + 1) % (last + 1) * count);
        for &[from, to] in &flat.boundary {
            let [a, b, c, d] = [lower + from, lower + to, upper + to, upper + from];
            let squared = |i: u32, j: u32| {
                let edge = sub(vertices[i as usize], vertices[j as usize]);
                dot(edge, edge)
            };
            let (first, second) = (squared(a, c), squared(b, d));
            let equal = (first - second).abs() <= 1e-9 * first.max(second);
            if rising(step as usize, [from, to], (!equal).then(|| first.total_cmp(&second))) {
                triangles.extend([[a, b, c], [a, c, d]]);
            } else {
                triangles.extend([[a, b, d], [b, c, d]]);
            }
        }
    }
    Mesh::new(vertices, triangles)
}

/// Unit normal of a triangle, or zero if it has no area.
pub(crate) fn unit_normal([a, b, c]: [Point3; 3]) -> Point3 {
    let normal = cross(sub(b, a), sub(c, a));
    let length = dot(normal, normal).sqrt();
    if length > 0.0 { normal.map(|x| x / length) } else { [0.0; 3] }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTO: Fragments = Fragments { count: 0.0, angle: 12.0, size: 2.0 };

    fn extrude(height: f64) -> LinearExtrude {
        LinearExtrude {
            height,
            direction: None,
            center: false,
            twist: 0.0,
            scale: [1.0, 1.0],
            slices: None,
            segments: None,
            convexity: None,
            fragments: AUTO,
        }
    }

    #[test]
    fn linear() {
        let square = Shape::rectangle([10.0, 10.0], false);
        let mesh = linear_extrude(&square, &extrude(5.0)).unwrap();
        assert!(mesh.is_closed());
        assert_eq!(mesh.volume(), 500.0);
        let cone = linear_extrude(&square, &LinearExtrude { scale: [0.0, 0.0], ..extrude(6.0) }).unwrap();
        assert!(cone.is_closed());
        assert!((cone.volume() - 200.0).abs() < 1e-9);
        let twisted = linear_extrude(&square, &LinearExtrude { twist: 90.0, ..extrude(6.0) }).unwrap();
        assert!(twisted.is_closed());
        assert!((twisted.volume() - 600.0).abs() < 10.0, "{}", twisted.volume());
    }

    #[test]
    fn rotate() {
        let square = Shape::rectangle([5.0, 10.0], false);
        for (angle, expected) in [(360.0, 785.4), (90.0, 196.35), (-90.0, 196.35)] {
            let fragments = Fragments { count: 360.0, ..AUTO };
            let mesh =
                rotate_extrude(&square, &RotateExtrude { angle, start: 0.0, convexity: 2.0, fragments }).unwrap();
            assert!(mesh.is_closed(), "{angle}");
            assert!((mesh.volume() - expected).abs() < 0.1, "{angle}: {}", mesh.volume());
        }
    }
}
