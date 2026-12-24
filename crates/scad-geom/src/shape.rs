//! 2D shapes and their boolean operations and offsets.

use crate::exact::Curve;
use crate::mesh::{Color, Mesh, Point3, transform_point};
use crate::triangulate::triangulate;
use clipper2_rust::core::{FillRule, Path64, Paths64, Point64};
use clipper2_rust::engine::ClipType;
use clipper2_rust::offset::{EndType, JoinType};
use clipper2_rust::{boolean_op_64, inflate_paths_64, minkowski_sum};
use scad_eval::{Matrix, cos_degrees, sin_degrees};

pub type Point2 = [f64; 2];

/// Coordinates are clipped as integers in units of 1/2^24, about 6e-8 mm.
const SCALE: f64 = 16_777_216.0;
/// Larger coordinates would overflow the clipper's integers.
const MAX_COORDINATE: f64 = 1e10;
pub(crate) const MITER_LIMIT: f64 = 1e6;

/// How a line is drawn.
pub(crate) struct Line {
    pub width: f64,
    pub cap: Cap,
    pub join: Join,
}

pub(crate) enum Cap {
    Butt,
    Round,
    Square,
}

pub(crate) enum Join {
    Miter,
    Round,
    Bevel,
}

/// A 2D region: outer outlines counter-clockwise, holes clockwise, none of them crossing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub outlines: Vec<Vec<Point2>>,
    pub color: Color,
    /// For each corner the exact curve of the side after it, when the shape was made with
    /// [`crate::Renderer::render_exact`].
    pub curves: Option<Vec<Vec<Curve>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BooleanOp {
    Union,
    Difference,
    Intersection,
}

fn to_path(outline: &[Point2]) -> Path64 {
    let scale = |x: f64| (x.clamp(-MAX_COORDINATE, MAX_COORDINATE) * SCALE).round() as i64;
    outline.iter().map(|[x, y]| Point64::new(scale(*x), scale(*y))).collect()
}

fn to_paths(outlines: &[Vec<Point2>]) -> Paths64 {
    outlines.iter().map(|outline| to_path(outline)).collect()
}

fn from_paths(paths: &Paths64) -> Vec<Vec<Point2>> {
    paths
        .iter()
        .filter(|path| path.len() >= 3)
        .map(|path| path.iter().map(|p| [p.x as f64 / SCALE, p.y as f64 / SCALE]).collect())
        .collect()
}

pub(crate) fn signed_area(outline: &[Point2]) -> f64 {
    let next = outline.iter().cycle().skip(1);
    outline.iter().zip(next).map(|([x0, y0], [x1, y1])| x0 * y1 - x1 * y0).sum::<f64>() / 2.0
}

impl Shape {
    fn new(outlines: Vec<Vec<Point2>>) -> Self {
        Self { outlines, ..Self::default() }
    }

    /// Resolves overlaps so that points inside an odd number of outlines are filled.
    pub fn from_even_odd(outlines: &[Vec<Point2>]) -> Self {
        Self::clean(outlines, FillRule::EvenOdd)
    }

    /// Resolves overlaps so that every point with a nonzero winding number is filled.
    pub fn from_nonzero(outlines: &[Vec<Point2>]) -> Self {
        Self::clean(outlines, FillRule::NonZero)
    }

    /// Resolves overlaps so that points with a positive winding number are filled.
    pub(crate) fn from_positive(outlines: &[Vec<Point2>]) -> Self {
        Self::clean(outlines, FillRule::Positive)
    }

    fn clean(outlines: &[Vec<Point2>], rule: FillRule) -> Self {
        let paths = boolean_op_64(ClipType::Union, rule, &to_paths(outlines), &Paths64::new());
        Self::new(from_paths(&paths))
    }

    pub fn rectangle(size: Point2, center: bool) -> Self {
        let [w, h] = size;
        if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite()) {
            return Self::default();
        }
        let [x, y] = if center { [-w / 2.0, -h / 2.0] } else { [0.0; 2] };
        Self::new(vec![vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]]])
    }

    pub fn circle(radius: f64, segments: usize) -> Self {
        if !(radius > 0.0 && radius.is_finite()) {
            return Self::default();
        }
        Self::new(vec![circle_points(radius, segments)])
    }

    pub fn is_empty(&self) -> bool {
        self.outlines.is_empty()
    }

    /// The number of corners.
    pub fn points(&self) -> usize {
        self.outlines.iter().map(Vec::len).sum()
    }

    pub fn area(&self) -> f64 {
        self.outlines.iter().map(|outline| signed_area(outline)).sum()
    }

    /// Minimum and maximum corner.
    pub fn bounds(&self) -> Option<(Point2, Point2)> {
        let mut points = self.outlines.iter().flatten().copied();
        let first = points.next()?;
        Some(points.fold((first, first), |(min, max), [x, y]| {
            ([min[0].min(x), min[1].min(y)], [max[0].max(x), max[1].max(y)])
        }))
    }

    pub fn transform(&mut self, matrix: &Matrix) {
        for point in self.outlines.iter_mut().flatten() {
            let [x, y, _]: Point3 = transform_point(matrix, [point[0], point[1], 0.0]);
            *point = [x, y];
        }
        for curve in self.curves.iter_mut().flatten().flatten() {
            *curve = curve.transformed(matrix);
        }
        let determinant = matrix[0][0] * matrix[1][1] - matrix[0][1] * matrix[1][0];
        if determinant < 0.0 {
            self.outlines.iter_mut().for_each(|outline| outline.reverse());
            for curves in self.curves.iter_mut().flatten() {
                // The side after a corner was the one before it.
                curves.reverse();
                curves.rotate_left(1);
            }
        } else if determinant == 0.0 {
            self.outlines.clear();
            self.curves.iter_mut().for_each(Vec::clear);
        }
    }

    pub fn boolean(op: BooleanOp, subject: &Shape, clip: &[&Shape]) -> Self {
        let kind = match op {
            BooleanOp::Union => ClipType::Union,
            BooleanOp::Difference => ClipType::Difference,
            BooleanOp::Intersection => ClipType::Intersection,
        };
        let mut result = to_paths(&subject.outlines);
        if op == BooleanOp::Intersection {
            for shape in clip {
                result = boolean_op_64(kind, FillRule::NonZero, &result, &to_paths(&shape.outlines));
            }
        } else {
            let clips = clip.iter().flat_map(|shape| to_paths(&shape.outlines)).collect();
            result = boolean_op_64(kind, FillRule::NonZero, &result, &clips);
        }
        let result = Self { outlines: from_paths(&result), color: subject.color, curves: None };
        if subject.curves.is_none() {
            return result;
        }
        let sides: Vec<_> = std::iter::once(&subject).chain(clip).flat_map(|shape| shape.sides()).collect();
        result.traced(&sides)
    }

    /// Grows or shrinks the shape with rounded corners.
    pub fn offset_round(&self, radius: f64, segments: usize) -> Self {
        // The largest distance between the true arc and its polygon.
        let tolerance = radius.abs() * SCALE * (1.0 - cos_degrees(180.0 / segments as f64));
        self.inflate(radius, JoinType::Round, tolerance)
    }

    /// Grows or shrinks the shape with sharp or chamfered corners.
    pub fn offset_delta(&self, delta: f64, chamfer: bool) -> Self {
        self.inflate(delta, if chamfer { JoinType::Square } else { JoinType::Miter }, 0.0)
    }

    fn inflate(&self, delta: f64, join: JoinType, tolerance: f64) -> Self {
        let paths = to_paths(&self.outlines);
        let result = inflate_paths_64(&paths, delta * SCALE, join, EndType::Polygon, MITER_LIMIT, tolerance);
        Self { outlines: from_paths(&result), color: self.color, curves: None }
    }

    /// The area covered by a line drawn along the points.
    pub(crate) fn stroke(points: &[Point2], line: &Line) -> Self {
        let end = match line.cap {
            Cap::Butt => EndType::Butt,
            Cap::Round => EndType::Round,
            Cap::Square => EndType::Square,
        };
        let join = match line.join {
            Join::Miter => JoinType::Miter,
            Join::Round => JoinType::Round,
            Join::Bevel => JoinType::Square,
        };
        let paths = vec![to_path(points)];
        let result = inflate_paths_64(&paths, line.width / 2.0 * SCALE, join, end, 4.0, 0.0);
        Self::new(from_paths(&result))
    }

    /// Triangles covering the shape at height zero, for display.
    pub fn to_mesh(&self) -> Mesh {
        let flat = triangulate(self);
        let mut mesh = Mesh::new(flat.points.iter().map(|[x, y]| [*x, *y, 0.0]).collect(), flat.triangles);
        mesh.paint(self.color);
        mesh
    }

    /// Removes holes.
    pub fn fill(&self) -> Self {
        let outer: Vec<_> = self.outlines.iter().filter(|outline| signed_area(outline) > 0.0).cloned().collect();
        Self { color: self.color, ..Self::from_nonzero(&outer) }
    }

    pub fn minkowski(&self, other: &Shape) -> Self {
        let mut swept = Vec::new();
        for a in &to_paths(&self.outlines) {
            for b in &to_paths(&other.outlines) {
                swept.extend(from_paths(&minkowski_sum(a, b, true)));
            }
        }
        // The sweep covers the outline's surroundings; copies of one operand at a point of each
        // part of the other cover the interior.
        let mut parts = vec![Shape::from_nonzero(&swept)];
        let shifted = |shape: &Shape, by: Point2| {
            let outlines = shape.outlines.iter().map(|o| o.iter().map(|p| [p[0] + by[0], p[1] + by[1]]).collect());
            Shape::new(outlines.collect())
        };
        for (shape, by) in [(self, other), (other, self)] {
            let outer = by.outlines.iter().filter(|outline| signed_area(outline) > 0.0);
            parts.extend(outer.map(|outline| shifted(shape, outline[0])));
        }
        let rest: Vec<&Shape> = parts.iter().skip(1).collect();
        Self { color: self.color, ..Self::boolean(BooleanOp::Union, &parts[0], &rest) }
    }
}

/// Points of a regular polygon, starting on the positive X axis.
pub(crate) fn circle_points(radius: f64, segments: usize) -> Vec<Point2> {
    let angles = (0..segments).map(|i| 360.0 * i as f64 / segments as f64);
    angles.map(|angle| [radius * cos_degrees(angle), radius * sin_degrees(angle)]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-5, "{a} != {b}");
    }

    #[test]
    fn booleans() {
        let square = Shape::rectangle([10.0, 10.0], false);
        let small = Shape::rectangle([5.0, 5.0], true);
        close(Shape::boolean(BooleanOp::Union, &square, &[&small]).area(), 118.75);
        close(Shape::boolean(BooleanOp::Difference, &square, &[&small]).area(), 93.75);
        close(Shape::boolean(BooleanOp::Intersection, &square, &[&small]).area(), 6.25);
    }

    #[test]
    fn offsets() {
        let square = Shape::rectangle([10.0, 10.0], false);
        close(square.offset_delta(1.0, false).area(), 144.0);
        close(square.offset_delta(-1.0, false).area(), 64.0);
        let round = square.offset_round(1.0, 64).area();
        assert!((143.0..143.15).contains(&round), "{round}");
        assert!(square.offset_delta(-6.0, false).is_empty());
    }

    #[test]
    fn holes_and_minkowski() {
        let ring = Shape::from_even_odd(&[
            vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
            vec![[2.0, 2.0], [8.0, 2.0], [8.0, 8.0], [2.0, 8.0]],
        ]);
        close(ring.area(), 64.0);
        close(ring.fill().area(), 100.0);
        close(ring.minkowski(&Shape::rectangle([1.0, 1.0], false)).area(), 121.0 - 25.0);
    }
}
