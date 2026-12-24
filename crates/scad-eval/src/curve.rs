//! Exact outlines of lines and arcs, as `sketch()` produces them.

use crate::node::Fragments;
use crate::trig::{atan2_degrees, cos_degrees, sin_degrees};

/// The most segments of a circle that is a detail of something, such as a rounded corner.
pub const MAX_ARC_SEGMENTS: usize = 65_536;

type Point = [f64; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    Line {
        from: Point,
        to: Point,
    },
    /// Equal ends mean a full circle.
    Arc {
        from: Point,
        to: Point,
        center: Point,
        radius: f64,
        clockwise: bool,
    },
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

/// The point at `distance` from `start` in the unit direction `along`.
fn walk(start: Point, along: Point, distance: f64) -> Point {
    [start[0] + along[0] * distance, start[1] + along[1] * distance]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub(crate) fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

pub(crate) fn distance(a: Point, b: Point) -> f64 {
    let d = sub(a, b);
    dot(d, d).sqrt()
}

impl Curve {
    pub fn from(&self) -> Point {
        match *self {
            Self::Line { from, .. } | Self::Arc { from, .. } => from,
        }
    }

    pub fn to(&self) -> Point {
        match *self {
            Self::Line { to, .. } | Self::Arc { to, .. } => to,
        }
    }

    #[must_use]
    pub fn reversed(self) -> Self {
        match self {
            Self::Line { from, to } => Self::Line { from: to, to: from },
            Self::Arc { from, to, center, radius, clockwise } => {
                Self::Arc { from: to, to: from, center, radius, clockwise: !clockwise }
            }
        }
    }

    /// The degrees from the start of an arc to the direction of `point`, seen from its centre.
    /// More than 0 and up to 360. Nothing for a line.
    fn turn(&self, point: Point) -> f64 {
        let Self::Arc { from, center, clockwise, .. } = *self else { return 0.0 };
        let direction = |p: Point| atan2_degrees(p[1] - center[1], p[0] - center[0]);
        let turn = direction(point) - direction(from);
        let turn = if clockwise { -turn } else { turn };
        if turn > 0.0 { turn } else { turn + 360.0 }
    }

    /// The degrees that an arc covers.
    pub fn sweep(&self) -> f64 {
        self.turn(self.to())
    }

    /// The point at a share of the way from the start to the end.
    fn at(&self, share: f64) -> Point {
        match *self {
            Self::Line { from, to } => [0, 1].map(|axis| from[axis] + (to[axis] - from[axis]) * share),
            Self::Arc { from, center, radius, clockwise, .. } => {
                let start = atan2_degrees(from[1] - center[1], from[0] - center[0]);
                let turn = self.sweep() * share;
                let angle = if clockwise { start - turn } else { start + turn };
                walk(center, [cos_degrees(angle), sin_degrees(angle)], radius)
            }
        }
    }

    /// Whether a point is on the curve, or no farther away than `tolerance`.
    fn passes(&self, point: Point, tolerance: f64) -> bool {
        if distance(point, self.from()).min(distance(point, self.to())) <= tolerance {
            return true;
        }
        match *self {
            Self::Line { from, to } => {
                let (along, offset, length) = (sub(to, from), sub(point, from), distance(from, to));
                let position = dot(offset, along);
                (0.0..=length * length).contains(&position) && cross(along, offset).abs() <= tolerance * length
            }
            Self::Arc { center, radius, .. } => {
                (distance(point, center) - radius).abs() <= tolerance && self.turn(point) <= self.sweep()
            }
        }
    }

    /// The points where two curves meet, including their ends. Each comes with the distance within
    /// which the curves are closer to each other than `tolerance`.
    fn meetings(&self, other: &Self, tolerance: f64) -> Vec<(Point, f64)> {
        // Where a circle touches something, the gap grows with the square of the distance.
        let touching = |radius: f64| (2.0 * radius * tolerance).sqrt() + tolerance;
        // Curves that hardly cross meet at a pair of points, which can be far from each other. An
        // arc can end between them, so that the closest point is not on it.
        let pair = |foot: Point, across: Point, half: f64, reach: f64| {
            [half, -half].map(|half| (walk(foot, across, half), reach))
        };
        // Curves that lie on each other share an end or a middle of one of them.
        let marks =
            || [self, other].into_iter().flat_map(|curve| [0.0, 0.5, 1.0].map(|share| (curve.at(share), tolerance)));
        let candidates = match (*self, *other) {
            (Self::Line { from, to }, Self::Line { from: from2, to: to2 }) => {
                let (along, along2) = (sub(to, from), sub(to2, from2));
                let turn = cross(along, along2);
                if turn.abs() <= 1e-9 * distance(from, to) * distance(from2, to2) {
                    marks().collect()
                } else {
                    vec![(self.at(cross(sub(from2, from), along2) / turn), tolerance)]
                }
            }
            (Self::Line { from, to }, Self::Arc { center, radius, .. }) => {
                let length = distance(from, to);
                let along = sub(to, from).map(|x| x / length);
                let foot = walk(from, along, dot(sub(center, from), along));
                let gap = distance(center, foot);
                let half = (radius * radius - gap * gap).max(0.0).sqrt();
                if gap > radius - tolerance {
                    let mut points = pair(foot, along, half, touching(radius)).to_vec();
                    points.push((foot, touching(radius)));
                    points
                } else {
                    pair(foot, along, half, tolerance).to_vec()
                }
            }
            (Self::Arc { .. }, Self::Line { .. }) => return other.meetings(self, tolerance),
            (Self::Arc { center, radius, .. }, Self::Arc { center: center2, radius: radius2, .. }) => {
                let gap = distance(center, center2);
                if gap <= tolerance {
                    marks().collect()
                } else {
                    let along = sub(center2, center).map(|x| x / gap);
                    let position = (gap * gap + radius * radius - radius2 * radius2) / (2.0 * gap);
                    let foot = walk(center, along, position.clamp(-radius, radius));
                    let half = (radius * radius - position * position).max(0.0).sqrt();
                    let across = [-along[1], along[0]];
                    let difference = (radius - radius2).abs();
                    let is_inside = gap < difference + tolerance;
                    if is_inside || gap > radius + radius2 - tolerance {
                        // One inside the other stays close for longer.
                        let reach =
                            touching(if is_inside { radius * radius2 / difference } else { radius.max(radius2) });
                        let closest = walk(center, along, radius.copysign(position));
                        let mut points = pair(foot, across, half, reach).to_vec();
                        points.push((closest, reach));
                        points
                    } else {
                        pair(foot, across, half, tolerance).to_vec()
                    }
                }
            }
        };
        let meets = |point: Point| self.passes(point, tolerance) && other.passes(point, tolerance);
        candidates.into_iter().filter(|(point, _)| meets(*point)).collect()
    }

    /// Whether two curves touch or cross anywhere but at the given points, where they are joined.
    pub(crate) fn collides(&self, other: &Self, joints: &[Point], tolerance: f64) -> bool {
        self.meetings(other, tolerance)
            .into_iter()
            .any(|(point, reach)| joints.iter().all(|joint| distance(point, *joint) > reach))
    }

    /// Adds the corners of the line that draws this curve, without its end.
    fn draw(&self, fragments: &Fragments, corners: &mut Vec<Point>) {
        corners.push(self.from());
        if let Self::Arc { radius, .. } = *self {
            let circle = fragments.segments(radius).min(MAX_ARC_SEGMENTS) as f64;
            // A rounding error must not add a segment. An arc that is one straight line would be lost.
            let segments = (circle * self.sweep() / 360.0 - 1e-6).ceil().max(2.0) as usize;
            corners.extend((1..segments).map(|i| self.at(i as f64 / segments as f64)));
        }
    }
}

/// The area inside a closed outline, negative if it runs clockwise.
pub fn outline_area(outline: &[Curve]) -> f64 {
    // Far from the origin, the products of the coordinates would be too large to be exact.
    let Some(origin) = outline.first().map(Curve::from) else { return 0.0 };
    let area = |curve: &Curve| {
        let triangle = cross(sub(curve.from(), origin), sub(curve.to(), origin)) / 2.0;
        let Curve::Arc { radius, clockwise, .. } = *curve else { return triangle };
        let sweep = curve.sweep();
        let segment = radius * radius * (sweep.to_radians() - sin_degrees(sweep)) / 2.0;
        if clockwise { triangle - segment } else { triangle + segment }
    };
    outline.iter().map(area).sum()
}

/// The corners of a closed outline, with arcs divided as `circle()` divides them.
pub fn outline_corners(outline: &[Curve], fragments: &Fragments) -> Vec<Point> {
    let mut corners = Vec::new();
    outline.iter().for_each(|curve| curve.draw(fragments, &mut corners));
    corners
}

/// Whether a point is inside a closed outline that does not pass through it.
fn contains(outline: &[Curve], point: Point) -> bool {
    outline.iter().fold(false, |inside, curve| {
        let (from, to) = (curve.from(), curve.to());
        let along = sub(to, from);
        // A point on the straight line between the ends counts as a little to the right of it and
        // above, for the line and the arc alike.
        let side = [cross(along, sub(point, from)), -along[1], along[0]].into_iter().find(|side| *side != 0.0);
        let is_left = side.is_some_and(|side| side > 0.0);
        let crosses = (from[1] > point[1]) != (to[1] > point[1]) && is_left == (to[1] > from[1]);
        let is_in_segment = match *curve {
            Curve::Line { .. } => false,
            Curve::Arc { center, radius, clockwise, .. } => {
                distance(point, center) < radius && (from == to || is_left == clockwise)
            }
        };
        inside ^ crosses ^ is_in_segment
    })
}

/// Turns outlines that do not touch each other so that outer ones run counter-clockwise and holes
/// clockwise.
pub(crate) fn orient(outlines: &mut [Vec<Curve>]) {
    let is_hole = |outline: &Vec<Curve>| {
        outlines.iter().filter(|other| *other != outline && contains(other, outline[0].from())).count() % 2 == 1
    };
    let holes: Vec<bool> = outlines.iter().map(is_hole).collect();
    for (outline, is_hole) in outlines.iter_mut().zip(holes) {
        if (outline_area(outline) < 0.0) != is_hole {
            outline.reverse();
            outline.iter_mut().for_each(|curve| *curve = curve.reversed());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(from: Point, to: Point) -> Curve {
        Curve::Line { from, to }
    }

    /// Counter-clockwise from one angle to the other.
    fn arc(center: Point, radius: f64, from: f64, to: f64) -> Curve {
        let at = |angle: f64| walk(center, [cos_degrees(angle), sin_degrees(angle)], radius);
        Curve::Arc { from: at(from), to: at(to), center, radius, clockwise: false }
    }

    fn collides(a: Curve, b: Curve, joints: &[Point]) -> bool {
        assert_eq!(a.collides(&b, joints, 1e-6), b.collides(&a, joints, 1e-6), "{a:?} {b:?}");
        a.collides(&b, joints, 1e-6)
    }

    #[test]
    fn circles_that_hardly_cross_collide() {
        let (big, small) = (arc([0.0; 2], 100.0, 0.0, 360.0), |x: f64| arc([x, 0.0], 99.0, 0.0, 360.0));
        assert!(collides(big, small(1.000_000_1), &[]));
        assert!(collides(big, small(0.999_999_9), &[]));
        assert!(!collides(big, small(0.999), &[]));
        assert!(!collides(big, small(1.000_000_1), &[[100.0, 0.0]]));
        // Crosses at 0.012 to each side of the closest point, where the arc is missing.
        let dip = 0.012_f64.powi(2) / 2.0 / 100.0;
        let part = arc([0.0; 2], 100.0, 90.005, 120.0);
        assert!(collides(part, line([-50.0, 100.0 - dip], [50.0, 100.0 - dip]), &[]));
    }

    #[test]
    fn lines_collide() {
        let base = line([0.0, 0.0], [10.0, 0.0]);
        assert!(collides(base, line([5.0, -1.0], [6.0, 1.0]), &[]));
        assert!(collides(base, line([5.0, 0.0], [5.0, 1.0]), &[]));
        assert!(!collides(base, line([5.0, 0.1], [5.0, 1.0]), &[]));
        assert!(!collides(base, line([10.0, 0.0], [10.0, 5.0]), &[[10.0, 0.0]]));
        assert!(!collides(base, line([10.0, 0.0], [20.0, 0.0]), &[[10.0, 0.0]]));
        // Back over the same line, and the same line twice.
        assert!(collides(base, line([10.0, 0.0], [5.0, 0.0]), &[[10.0, 0.0]]));
        assert!(collides(base, base, &[[0.0, 0.0], [10.0, 0.0]]));
        assert!(!collides(base, line([0.0, 1.0], [10.0, 1.0]), &[]));
    }

    #[test]
    fn arcs_collide() {
        let half = arc([0.0, 0.0], 5.0, -90.0, 90.0);
        assert!(collides(half, line([0.0, 0.0], [9.0, 1.0]), &[]));
        assert!(!collides(half, line([0.0, 0.0], [-9.0, 1.0]), &[]));
        // Tangent at the end that they share, and somewhere else.
        assert!(!collides(half, line([0.0, 5.0], [-9.0, 5.0]), &[[0.0, 5.0]]));
        assert!(collides(half, line([5.0, -3.0], [5.0, 3.0]), &[]));
        assert!(!collides(half, line([0.0, 5.0], [0.0, -5.0]), &[[0.0, 5.0], [0.0, -5.0]]));
        assert!(collides(half, arc([8.0, 0.0], 5.0, 90.0, 270.0), &[]));
        assert!(collides(half, arc([10.0, 0.0], 5.0, 90.0, 270.0), &[]));
        assert!(!collides(half, arc([10.1, 0.0], 5.0, 90.0, 270.0), &[]));
        // Both halves of a circle, and one half twice.
        assert!(!collides(half, arc([0.0, 0.0], 5.0, 90.0, 270.0), &[[0.0, 5.0], [0.0, -5.0]]));
        assert!(collides(half, half, &[[0.0, 5.0], [0.0, -5.0]]));
        assert!(!collides(half, arc([0.0, 0.0], 4.0, -90.0, 90.0), &[]));
    }

    #[test]
    fn finds_what_is_inside() {
        // A half disc on the right, and what is left of the disc on the left.
        let ends = ([0.0, -5.0], [0.0, 5.0]);
        let right = [arc([0.0, 0.0], 5.0, -90.0, 90.0), line(ends.1, ends.0)];
        let left = [arc([0.0, 0.0], 5.0, 90.0, 270.0), line(ends.0, ends.1)];
        for (x, y) in [(4.9, 0.0), (0.1, 0.0), (3.0, 3.0), (3.0, -3.9), (3.0, 4.1), (5.1, 0.0), (4.0, 5.0), (4.0, -5.0)]
        {
            let expected = x * x + y * y < 25.0;
            assert_eq!([contains(&right, [x, y]), contains(&left, [-x, y])], [expected; 2], "{x} {y}");
            assert_eq!([contains(&left, [x, y]), contains(&right, [-x, y])], [false; 2], "{x} {y}");
        }
        // The line from the end of the arc to its start passes through these points.
        let most = [arc([0.0, 0.0], 5.0, 90.0, 0.0), line([5.0, 0.0], [5.0, 5.0]), line([5.0, 5.0], [0.0, 5.0])];
        assert!(contains(&most, [2.5, 2.5]) && contains(&most, [4.0, 1.0]) && contains(&most, [-3.0, 0.0]));
        assert!(!contains(&most, [-4.0, 4.0]) && !contains(&most, [6.0, 0.0]));
    }

    #[test]
    fn area_is_exact_far_from_the_origin() {
        let [a, b, c] = [[1e9, 1e9], [1e9, 1e9 + 1.0], [1e9 + 1.0, 1e9]];
        assert_eq!(outline_area(&[line(a, b), line(b, c), line(c, a)]), -0.5);
    }

    #[test]
    fn turns_holes_the_other_way() {
        let circle = |radius| vec![arc([0.0, 0.0], radius, 0.0, 0.0)];
        let mut outlines = vec![circle(2.0), circle(1.0), circle(4.0), circle(3.0)];
        orient(&mut outlines);
        let area: f64 = outlines.iter().map(|outline| outline_area(outline)).sum();
        assert!((area - std::f64::consts::PI * (16.0 - 9.0 + 4.0 - 1.0)).abs() < 1e-12, "{area}");
    }

    #[test]
    fn divides_arcs_like_circles() {
        let fragments = Fragments { count: 8.0, angle: 12.0, size: 2.0 };
        let corners = outline_corners(&[arc([1.0, 0.0], 1.0, 0.0, 0.0)], &fragments);
        assert_eq!((corners.len(), corners[2], corners[4]), (8, [1.0, 1.0], [0.0, 0.0]));
        assert_eq!(outline_corners(&[arc([0.0, 0.0], 1.0, 0.0, 180.0)], &fragments).len(), 4);
        assert_eq!(outline_corners(&[arc([0.0, 0.0], 1.0, 0.0, 10.0)], &fragments).len(), 2);
    }
}
