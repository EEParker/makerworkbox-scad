//! 2D shapes that know the lines and circles their outlines are made of.

use crate::shape::{MITER_LIMIT, Point2, Shape};
use scad_eval::{Fragments, Matrix, atan2_degrees, cos_degrees, outline_corners, sin_degrees};

/// The clipper rounds coordinates to 6e-8. Points closer to a curve than this may be on it.
const NEAR: f64 = 3e-7;
/// A point this close to a side is on it, without looking for a better one.
const ON_SIDE: f64 = 1e-7;
/// Lengths and angles below this are rounding errors of the exact curves.
const TINY: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    /// The direction has length one.
    Line {
        point: Point2,
        direction: Point2,
    },
    Circle {
        center: Point2,
        radius: f64,
    },
}

/// How [`Shape::offset_exact`] fills the gap at a corner.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Join {
    /// `segments` are those of a full circle. The flat ones start at the first side, as the clipper's do.
    Round {
        segments: usize,
        flat: bool,
    },
    Sharp,
    Chamfer,
}

fn sub(a: Point2, b: Point2) -> Point2 {
    [a[0] - b[0], a[1] - b[1]]
}

/// The point at `distance` from `a` in a direction.
fn along(a: Point2, direction: Point2, distance: f64) -> Point2 {
    [a[0] + direction[0] * distance, a[1] + direction[1] * distance]
}

fn dot(a: Point2, b: Point2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: Point2, b: Point2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// Unlike `hypot`, the square root gives the same result on every platform.
fn length(a: Point2) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: Point2) -> Point2 {
    let length = length(a);
    [a[0] / length, a[1] / length]
}

fn line(from: Point2, to: Point2) -> Curve {
    Curve::Line { point: from, direction: unit(sub(to, from)) }
}

/// The corners of an outline with the ones after them.
fn steps(outline: &[Point2]) -> impl Iterator<Item = (Point2, Point2)> {
    outline.iter().copied().zip(outline.iter().copied().cycle().skip(1))
}

/// A side of an outline.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Side {
    pub from: Point2,
    pub to: Point2,
    pub curve: Curve,
}

impl Side {
    /// Which way is out at a point of the side. The shape is on the left.
    fn normal(&self, at: Point2) -> Point2 {
        match self.curve {
            Curve::Line { direction: [x, y], .. } => {
                let side = sub(self.to, self.from);
                if dot([x, y], side) < 0.0 { [-y, x] } else { [y, -x] }
            }
            Curve::Circle { center, .. } => unit(sub(at, center)).map(|x| x * self.turn(center)),
        }
    }

    /// 1 when the side runs counter-clockwise around the centre, otherwise -1.
    fn turn(&self, center: Point2) -> f64 {
        cross(sub(self.from, center), sub(self.to, center)).signum()
    }

    /// The curve after it has moved outwards. An arc that shrinks to nothing has none.
    fn offset(&self, amount: f64) -> Option<Curve> {
        match self.curve {
            Curve::Line { point, direction } => {
                Some(Curve::Line { point: along(point, self.normal(point), amount), direction })
            }
            Curve::Circle { center, radius } => {
                let radius = radius + amount * self.turn(center);
                (radius > TINY).then_some(Curve::Circle { center, radius })
            }
        }
    }

    /// Where a point of the side goes when the side moves outwards.
    fn offset_point(&self, at: Point2, amount: f64) -> Point2 {
        match self.curve {
            Curve::Circle { center, .. } if self.offset(amount).is_none() => center,
            _ => along(at, self.normal(at), amount),
        }
    }
}

/// Finds the sides that others are parts of.
struct Finder<'a> {
    sides: &'a [Side],
    /// The last side found. The next one is usually beside it, which saves looking at all.
    last: usize,
}

impl Finder<'_> {
    fn find(&mut self, from: Point2, to: Point2) -> Option<Curve> {
        let count = self.sides.len();
        let middle = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
        let mut best: Option<(f64, usize)> = None;
        for step in 0..count {
            let away = step.div_ceil(2);
            let index = if step % 2 == 0 { self.last + away } else { self.last + count - away } % count;
            let side = &self.sides[index];
            let whole = sub(side.to, side.from);
            let direction = unit(whole);
            let position = dot(sub(middle, side.from), direction);
            if !(-NEAR..=length(whole) + NEAR).contains(&position) {
                continue;
            }
            let distance =
                [from, to].map(|p| cross(sub(p, side.from), direction).abs()).into_iter().fold(0.0, f64::max);
            if distance < best.map_or(NEAR, |(distance, _)| distance) {
                best = Some((distance, index));
            }
            if distance <= ON_SIDE {
                break;
            }
        }
        let (_, index) = best?;
        self.last = index;
        Some(self.sides[index].curve)
    }
}

/// Edges, given as numbers of points, as sides with the curves of the sides they are parts of.
pub(crate) fn as_sides(points: &[Point2], edges: &[[u32; 2]], sources: &[Side]) -> Vec<Side> {
    let mut finder = Finder { sides: sources, last: 0 };
    let side = |edge: &[u32; 2]| {
        let [from, to] = edge.map(|index| points[index as usize]);
        Side { from, to, curve: finder.find(from, to).unwrap_or_else(|| line(from, to)) }
    };
    edges.iter().map(side).collect()
}

/// The outlines of a sketch as they are drawn, with their curves. `fragments` gives the settings for
/// a radius.
pub(crate) fn sketched(outlines: &[Vec<scad_eval::Curve>], fragments: impl Fn(f64) -> Fragments) -> Shape {
    let mut shape = Shape::default();
    let curves = shape.curves.get_or_insert_default();
    for outline in outlines {
        let (mut corners, mut sides) = (Vec::new(), Vec::new());
        for part in outline {
            let (curve, radius) = match *part {
                scad_eval::Curve::Line { from, to } => (line(from, to), 0.0),
                scad_eval::Curve::Arc { center, radius, .. } => (Curve::Circle { center, radius }, radius),
            };
            corners.extend(outline_corners(std::slice::from_ref(part), &fragments(radius)));
            sides.resize(corners.len(), curve);
        }
        shape.outlines.push(corners);
        curves.push(sides);
    }
    shape
}

/// The crossing of two curves that is nearest to a point, or their contact when they touch. For a
/// curve with itself it is the nearest point of the curve.
fn crossing(a: Curve, b: Curve, near: Point2) -> Option<Point2> {
    match (a, b) {
        (Curve::Line { point, direction }, Curve::Line { point: other, direction: across }) => {
            let slope = cross(direction, across);
            let distance = if slope.abs() < TINY {
                dot(sub(near, point), direction)
            } else {
                cross(sub(other, point), across) / slope
            };
            Some(along(point, direction, distance))
        }
        (Curve::Line { point, direction }, Curve::Circle { center, radius })
        | (Curve::Circle { center, radius }, Curve::Line { point, direction }) => {
            let foot = along(point, direction, dot(sub(center, point), direction));
            nearest_of_two(foot, direction, length(sub(foot, center)), radius, near)
        }
        (Curve::Circle { center, radius }, Curve::Circle { center: other, radius: second }) => {
            let apart = length(sub(other, center));
            if apart < TINY {
                let same = (radius - second).abs() < NEAR;
                return same.then(|| along(center, unit(sub(near, center)), radius));
            }
            let direction = unit(sub(other, center));
            let distance = if (apart - radius - second).abs() < NEAR || (apart + second - radius).abs() < NEAR {
                radius
            } else if (apart + radius - second).abs() < NEAR {
                -radius
            } else {
                (apart * apart + radius * radius - second * second) / (2.0 * apart)
            };
            let foot = along(center, direction, distance);
            nearest_of_two(foot, [-direction[1], direction[0]], distance.abs(), radius, near)
        }
    }
}

/// The points of a circle on a chord with a known middle, of which the one nearer to `near` counts.
fn nearest_of_two(foot: Point2, direction: Point2, distance: f64, radius: f64, near: Point2) -> Option<Point2> {
    if (distance - radius).abs() < NEAR {
        return Some(foot);
    }
    let half = (radius * radius - distance * distance).sqrt();
    let side = if dot(sub(near, foot), direction) < 0.0 { -half } else { half };
    half.is_finite().then(|| along(foot, direction, side))
}

/// An outline that is being drawn: corners with the curve of the side after them.
#[derive(Default)]
struct Path(Vec<(Point2, Option<Curve>)>);

impl Path {
    /// Without a curve, the next side is a straight line to the next corner.
    fn add(&mut self, corner: Point2, curve: Option<Curve>) {
        if let Some((last, after)) = self.0.last_mut()
            && length(sub(corner, *last)) < TINY
        {
            *after = curve;
        } else {
            self.0.push((corner, curve));
        }
    }

    fn sides(&self) -> impl Iterator<Item = Side> {
        let next = self.0.iter().cycle().skip(1);
        let sides = self.0.iter().zip(next).filter(|((from, _), (to, _))| from != to);
        sides.map(|(&(from, curve), &(to, _))| Side { from, to, curve: curve.unwrap_or_else(|| line(from, to)) })
    }
}

impl Shape {
    /// The shape with outlines that are straight between the corners.
    pub(crate) fn with_lines(mut self) -> Self {
        let lines = |outline: &Vec<Point2>| steps(outline).map(|(from, to)| line(from, to)).collect();
        self.curves = Some(self.outlines.iter().map(lines).collect());
        self
    }

    /// The shape as a circle around the origin.
    pub(crate) fn with_circle(mut self, radius: f64) -> Self {
        let circle = Curve::Circle { center: [0.0; 2], radius };
        self.curves = Some(self.outlines.iter().map(|outline| vec![circle; outline.len()]).collect());
        self
    }

    /// All sides, if their curves are known.
    pub(crate) fn sides(&self) -> Vec<Side> {
        let known = self.outlines.iter().zip(self.curves.iter().flatten());
        let sides = known.flat_map(|(outline, curves)| {
            steps(outline).zip(curves).map(|((from, to), &curve)| Side { from, to, curve })
        });
        sides.filter(|side| side.from != side.to).collect()
    }

    /// Gives the sides the curves of those they are parts of, after the clipper, which only knows
    /// points. Corners move to where the curves cross, so that rounding errors do not add up.
    pub(crate) fn traced(mut self, sources: &[Side]) -> Self {
        let mut finder = Finder { sides: sources, last: 0 };
        let mut all_curves = Vec::with_capacity(self.outlines.len());
        self.outlines.retain_mut(|outline| {
            // Sides this short only come from rounding, and their directions mean nothing.
            outline.dedup_by(|b, a| length(sub(*b, *a)) < NEAR);
            while outline.len() > 1 && length(sub(outline[0], outline[outline.len() - 1])) < NEAR {
                outline.pop();
            }
            let count = outline.len();
            if count < 3 {
                return false;
            }
            let curves: Vec<Curve> =
                steps(outline).map(|(from, to)| finder.find(from, to).unwrap_or_else(|| line(from, to))).collect();
            let lengths: Vec<f64> = steps(outline).map(|(from, to)| length(sub(to, from))).collect();
            for (i, corner) in outline.iter_mut().enumerate() {
                let before = (i + count - 1) % count;
                // Corners that would pass each other stay where they are.
                let reach = 0.4 * lengths[before].min(lengths[i]);
                let exact = crossing(curves[before], curves[i], *corner);
                *corner = exact.filter(|exact| length(sub(*exact, *corner)) < reach).unwrap_or(*corner);
            }
            all_curves.push(curves);
            true
        });
        self.curves = Some(all_curves);
        self
    }

    /// Grows or shrinks the shape. Arcs get another radius, and round corners become arcs.
    pub(crate) fn offset_exact(&self, amount: f64, join: Join) -> Self {
        if amount == 0.0 {
            return self.clone();
        }
        let mut sources = Vec::new();
        let mut outlines = Vec::new();
        for (outline, curves) in self.outlines.iter().zip(self.curves.iter().flatten()) {
            let sides: Vec<Side> =
                steps(outline).zip(curves).map(|((from, to), &curve)| Side { from, to, curve }).collect();
            let mut path = Path::default();
            let before = sides.iter().cycle().skip(sides.len().saturating_sub(1));
            for (before, after) in before.zip(&sides) {
                add_corner(&mut path, before, after, amount, join);
            }
            sources.extend(path.sides());
            outlines.push(path.0.into_iter().map(|(corner, _)| corner).collect());
        }
        // Parts that overlap or turned inside out are removed as the clipper does it for its own offsets.
        let mut shape = Shape::from_positive(&outlines).traced(&sources);
        shape.color = self.color;
        shape
    }

    /// Puts points that rounding moved off the Y axis back on it, so that they meet when the shape
    /// turns around it.
    pub(crate) fn snap_to_axis(&mut self) {
        self.outlines.iter_mut().flatten().filter(|[x, _]| x.abs() < TINY).for_each(|point| point[0] = 0.0);
    }

    /// Whether a transformation leaves circles round.
    pub(crate) fn keeps_curves(&self, m: &Matrix) -> bool {
        let (x, y) = ([m[0][0], m[1][0]], [m[0][1], m[1][1]]);
        let even = (length(x) - length(y)).abs() <= TINY * length(x) && dot(x, y).abs() <= TINY * dot(x, x);
        even || !self.has_circles()
    }

    pub(crate) fn has_circles(&self) -> bool {
        self.curves.iter().flatten().flatten().any(|curve| matches!(curve, Curve::Circle { .. }))
    }

    /// Whether all circles are around the origin.
    pub(crate) fn is_concentric(&self) -> bool {
        self.curves.iter().flatten().flatten().all(|curve| match curve {
            Curve::Line { .. } => true,
            Curve::Circle { center, .. } => length(*center) < TINY,
        })
    }
}

impl Curve {
    /// The image of the curve. Circles have to stay round.
    pub(crate) fn transformed(self, m: &Matrix) -> Self {
        let turned = |[x, y]: Point2| [m[0][0] * x + m[0][1] * y, m[1][0] * x + m[1][1] * y];
        let moved = |point| {
            let [x, y] = turned(point);
            [x + m[0][3], y + m[1][3]]
        };
        match self {
            Curve::Line { point, direction } => Curve::Line { point: moved(point), direction: unit(turned(direction)) },
            Curve::Circle { center, radius } => {
                Curve::Circle { center: moved(center), radius: radius * length(turned([1.0, 0.0])) }
            }
        }
    }
}

/// Draws what lies between two sides that move outwards, up to the beginning of the second one.
fn add_corner(path: &mut Path, before: &Side, after: &Side, amount: f64, join: Join) {
    let corner = after.from;
    let (first, second) = (before.normal(corner), after.normal(corner));
    let (start, end) = (before.offset_point(corner, amount), after.offset_point(corner, amount));
    let (sin, cos) = (cross(first, second), dot(first, second));
    let smooth = sin.abs() < NEAR && cos > 0.0;
    // A straight side goes on up to the point where the next one takes over.
    let straight = |side: &Side| side.offset(amount).filter(|curve| matches!(curve, Curve::Line { .. }));
    path.add(start, straight(before));
    if !smooth && sin * amount <= 0.0 {
        // The sides overlap. This detour leaves an area of the other orientation, which is removed.
        path.add(start, None);
        path.add(corner, None);
    } else if !smooth {
        match join {
            Join::Round { segments, flat } => {
                let arc = (!flat).then_some(Curve::Circle { center: corner, radius: amount.abs() });
                let angle = atan2_degrees(sin, cos);
                let step = 360.0 / segments as f64;
                let count = (angle.abs() / step - TINY).ceil().max(1.0);
                let step = if flat { step.copysign(angle) } else { angle / count };
                for i in 0..count as usize {
                    let (sin, cos) = (sin_degrees(step * i as f64), cos_degrees(step * i as f64));
                    let direction = [first[0] * cos - first[1] * sin, first[0] * sin + first[1] * cos];
                    path.add(along(corner, direction, amount), arc);
                }
                path.add(along(corner, second, amount), None);
            }
            Join::Sharp if 1.0 + cos > 2.0 / (MITER_LIMIT * MITER_LIMIT) => {
                let middle = [first[0] + second[0], first[1] + second[1]];
                path.add(along(corner, middle, amount / (1.0 + cos)), straight(after));
            }
            // Cut at the distance `amount` from the corner.
            Join::Sharp | Join::Chamfer => {
                let half = ((1.0 + cos) / 2.0).max(0.0).sqrt();
                let extra = amount.abs() * ((1.0 - half) / (1.0 + half)).sqrt();
                path.add(along(along(corner, first, amount), [-first[1], first[0]], extra), None);
                path.add(along(along(corner, second, amount), [second[1], -second[0]], extra), straight(after));
            }
        }
    }
    path.add(end, after.offset(amount));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::BooleanOp;
    use std::f64::consts::PI;

    /// The area inside the curves, not inside the polygon.
    fn area(shape: &Shape) -> f64 {
        let arcs = shape.sides().into_iter().map(|side| match side.curve {
            Curve::Line { .. } => 0.0,
            Curve::Circle { center, radius } => {
                let (a, b) = (sub(side.from, center), sub(side.to, center));
                let angle = cross(a, b).atan2(dot(a, b));
                radius * radius * (angle - angle.sin()) / 2.0
            }
        });
        shape.area() + arcs.sum::<f64>()
    }

    fn kinds(shape: &Shape) -> (usize, usize) {
        let mut lines: Vec<Curve> = Vec::new();
        let mut circles: Vec<Curve> = Vec::new();
        for curve in shape.curves.iter().flatten().flatten() {
            let list = if matches!(curve, Curve::Line { .. }) { &mut lines } else { &mut circles };
            if !list.contains(curve) {
                list.push(*curve);
            }
        }
        (lines.len(), circles.len())
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9 * b.abs().max(1.0), "{a} != {b}");
    }

    fn rectangle(x: f64, y: f64, w: f64, h: f64) -> Shape {
        polygon(&[[x, y], [x + w, y], [x + w, y + h], [x, y + h]])
    }

    fn polygon(points: &[Point2]) -> Shape {
        Shape { outlines: vec![points.to_vec()], ..Shape::default() }.with_lines()
    }

    fn circle(x: f64, y: f64, radius: f64) -> Shape {
        let mut circle = Shape::circle(radius, 32).with_circle(radius);
        let mut matrix = scad_eval::IDENTITY;
        (matrix[0][3], matrix[1][3]) = (x, y);
        circle.transform(&matrix);
        circle
    }

    const ROUND: Join = Join::Round { segments: 32, flat: false };

    #[test]
    fn an_offset_there_and_back_leaves_sharp_corners() {
        let l = polygon(&[[0.0, 0.0], [30.0, 0.0], [30.0, 8.0], [8.0, 8.0], [8.0, 25.0], [0.0, 25.0]]);
        for angle in [0.0f64, 33.0] {
            let mut l = l.clone();
            let mut matrix = scad_eval::IDENTITY;
            let (sin, cos) = angle.to_radians().sin_cos();
            (matrix[0][0], matrix[0][1], matrix[1][0], matrix[1][1]) = (cos, -sin, sin, cos);
            l.transform(&matrix);
            let there = l.offset_exact(3.0, ROUND);
            assert_eq!(kinds(&there), (6, 5));
            let back = there.offset_exact(-3.0, ROUND);
            assert_eq!(kinds(&back), (6, 1));
            close(area(&back), 376.0 + 9.0 - 9.0 * PI / 4.0);
            for corner in &l.outlines[0] {
                let nearest = back.outlines[0].iter().map(|p| length(sub(*p, *corner))).fold(f64::MAX, f64::min);
                assert!(nearest < 1e-12 || nearest > 1.0, "{nearest}");
            }
        }
    }

    #[test]
    fn arcs_change_their_radius() {
        let ring = Shape::boolean(BooleanOp::Difference, &circle(1.0, 2.0, 6.0), &[&circle(1.0, 2.0, 3.0)]);
        close(area(&ring), 27.0 * PI);
        close(area(&ring.offset_exact(1.0, ROUND)), 45.0 * PI);
        close(area(&ring.offset_exact(-1.0, Join::Sharp)), 9.0 * PI);
        close(area(&ring.offset_exact(4.0, ROUND)), 100.0 * PI);
        assert!(ring.offset_exact(-2.0, ROUND).is_empty());
    }

    #[test]
    fn corners_between_arcs_and_lines() {
        // Half a disc, and a disc with a flat side.
        let half = Shape::boolean(BooleanOp::Intersection, &circle(0.0, 0.0, 5.0), &[&rectangle(0.0, -9.0, 9.0, 18.0)]);
        close(area(&half), 12.5 * PI);
        close(area(&half.offset_exact(1.0, ROUND)), 12.5 * PI + 10.0 + 5.0 * PI + PI);
        let cut = Shape::boolean(BooleanOp::Difference, &circle(0.0, 0.0, 5.0), &[&rectangle(3.3, -9.0, 9.0, 18.0)]);
        let angle = (0.66f64).acos();
        close(area(&cut), 25.0 * PI - 25.0 * (angle - angle.sin() * 0.66));
        let stadium = Shape::boolean(
            BooleanOp::Union,
            &rectangle(0.0, -5.0, 20.0, 10.0),
            &[&circle(0.0, 0.0, 5.0), &circle(20.0, 0.0, 5.0)],
        );
        close(area(&stadium), 200.0 + 25.0 * PI);
        close(area(&stadium.offset_exact(2.0, Join::Sharp)), 280.0 + 49.0 * PI);
        assert_eq!(kinds(&stadium.offset_exact(-2.0, ROUND)), (2, 2));
        assert!(stadium.offset_exact(-6.0, ROUND).is_empty());
    }

    #[test]
    fn polygons_grow_like_those_of_the_clipper() {
        let star: Vec<Point2> = (0..10)
            .map(|i| {
                let radius = if i % 2 == 0 { 10.0 } else { 4.0 };
                [radius * cos_degrees(36.0 * f64::from(i)), radius * sin_degrees(36.0 * f64::from(i))]
            })
            .collect();
        let star = polygon(&star);
        for amount in [1.5, -0.7, -3.0] {
            let pairs = [
                (star.offset_exact(amount, Join::Round { segments: 10, flat: true }), star.offset_round(amount, 10)),
                (star.offset_exact(amount, Join::Sharp), star.offset_delta(amount, false)),
                (star.offset_exact(amount, Join::Chamfer), star.offset_delta(amount, true)),
            ];
            for (own, clipper) in pairs {
                assert!((own.area() - clipper.area()).abs() < 1e-4, "{amount}: {} {}", own.area(), clipper.area());
            }
        }
    }
}
