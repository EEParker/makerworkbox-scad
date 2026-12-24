//! The edges of a solid as `fillet_edges()` sees them, and the choice among them.

use super::surfaces::unit;
use crate::mesh::{Point3, cross, dot, sub};
use meshbrep::spline::Evaluator;
use meshbrep::{Brep, Curve, Face, Surface};
use scad_eval::{EdgeChoice, EdgeRule, cos_degrees, sin_degrees};

/// Lengths in mm, and sines of angles, below this are rounding errors.
const TINY: f64 = 1e-6;
/// Faces that meet at a smaller angle than this, given as its sine, continue each other.
const SMOOTH: f64 = 1e-4;
/// The parts in which a curved edge is measured.
const STEPS: usize = 48;
/// How often the place of the least distance is narrowed down to two thirds.
const REFINEMENTS: usize = 50;
/// Two edges with curves that are only fitted are the same within this, in mm.
const CLOSE: f64 = 1e-5;

pub(crate) struct Edge {
    pub curve: Curve,
    range: [f64; 2],
    /// Both are the same for a closed edge.
    pub vertices: [u32; 2],
    /// Points along the edge from its start to its end.
    pub points: Vec<Point3>,
    /// A point halfway along the edge.
    pub middle: Point3,
    /// The directions in which the edge would go on beyond its start and its end.
    pub onward: [Point3; 2],
    pub faces: [usize; 2],
    pub convex: bool,
    /// The faces continue each other, so there is nothing to round.
    pub smooth: bool,
}

/// The point at `distance` from `a` in a direction.
pub(super) fn along(a: Point3, direction: Point3, distance: f64) -> Point3 {
    [0, 1, 2].map(|axis| a[axis] + direction[axis] * distance)
}

pub(super) fn length(a: Point3) -> f64 {
    dot(a, a).sqrt()
}

pub(super) fn opposite(a: Point3) -> Point3 {
    a.map(|x| -x)
}

fn point_at(curve: &Curve, t: f64) -> Point3 {
    let around = |center: Point3, normal: Point3, x_axis: Point3, a: f64, b: f64| {
        let degrees = t.to_degrees();
        let point = along(center, x_axis, a * cos_degrees(degrees));
        along(point, cross(normal, x_axis), b * sin_degrees(degrees))
    };
    match curve {
        Curve::Line { origin, direction } => along(*origin, *direction, t),
        Curve::Circle { center, normal, x_axis, radius } => around(*center, *normal, *x_axis, *radius, *radius),
        Curve::Ellipse { center, normal, x_axis, major, minor } => around(*center, *normal, *x_axis, *major, *minor),
        Curve::BSpline(spline) => {
            // De Boor's algorithm.
            let (degree, knots) = (spline.degree as usize, &spline.knots);
            let last = spline.control.len() - 1;
            let span = (degree..last).find(|&i| t < knots[i + 1]).unwrap_or(last);
            let mut points = spline.control[span - degree..=span].to_vec();
            for level in 1..=degree {
                for i in (level..=degree).rev() {
                    let (low, high) = (knots[span - degree + i], knots[span + 1 + i - level]);
                    let step = sub(points[i], points[i - 1]);
                    points[i] = along(points[i - 1], step, (t - low) / (high - low));
                }
            }
            points[degree]
        }
    }
}

/// Tells the outside of a face.
struct Side<'a> {
    face: &'a Face,
    spline: Option<Evaluator>,
}

impl<'a> Side<'a> {
    fn new(face: &'a Face) -> Self {
        let spline = match &face.surface {
            Surface::BSpline(spline) => Evaluator::new(spline).ok(),
            _ => None,
        };
        Self { face, spline }
    }

    fn outward(&self, at: Point3) -> Point3 {
        let radial = |origin: Point3, axis: Point3| {
            let from = sub(at, origin);
            unit(along(from, axis, -dot(from, axis)))
        };
        let normal = match &self.face.surface {
            Surface::Cylinder { origin, axis, .. } => radial(*origin, *axis),
            Surface::Cone { apex, axis, slope } => unit(along(radial(*apex, *axis), *axis, -slope)),
            Surface::Sphere { center, .. } => unit(sub(at, *center)),
            Surface::Torus { center, axis, major_radius, .. } => {
                unit(sub(at, along(*center, radial(*center, *axis), *major_radius)))
            }
            _ => self.spline.as_ref().map_or(self.face.frame.z, |spline| {
                let [u, v] = spline.project(at);
                spline.normal(u, v)
            }),
        };
        if self.face.same_sense { normal } else { opposite(normal) }
    }
}

/// The normal of a face at a point of it.
pub(super) fn outward(face: &Face, at: Point3) -> Point3 {
    Side::new(face).outward(at)
}

/// All edges between two faces.
pub(super) fn edges(brep: &Brep) -> Vec<Edge> {
    let mut uses: Vec<Vec<(usize, bool)>> = vec![Vec::new(); brep.edges.len()];
    for (index, face) in brep.faces.iter().enumerate() {
        for edge in face.loops.iter().flat_map(|outline| &outline.coedges) {
            uses[edge.edge as usize].push((index, edge.forward));
        }
    }
    let sides: Vec<Side> = brep.faces.iter().map(Side::new).collect();
    let edge = |(edge, uses): (&meshbrep::Edge, &Vec<(usize, bool)>)| {
        let [(first, forward), (second, _)] = uses[..] else { return None };
        let [start, end] = edge.range;
        let at = |share: f64| point_at(&edge.curve, start + (end - start) * share);
        let direction = |share: f64| unit(sub(at((share + TINY).min(1.0)), at((share - TINY).max(0.0))));
        let middle = at(0.5);
        let [a, b] = [first, second].map(|face| sides[face].outward(middle));
        // Seen from outside, a face is on the left of its edges.
        let turn = dot(cross(a, direction(0.5)), b) * if forward { 1.0 } else { -1.0 };
        Some(Edge {
            curve: edge.curve.clone(),
            range: edge.range,
            vertices: [edge.start, edge.end],
            points: (0..=STEPS).map(|i| at(i as f64 / STEPS as f64)).collect(),
            middle,
            onward: [opposite(direction(0.0)), direction(1.0)],
            faces: [first, second],
            convex: turn < 0.0,
            smooth: turn.abs() < SMOOTH,
        })
    };
    brep.edges.iter().zip(&uses).filter(|(edge, _)| !edge.seam).filter_map(edge).collect()
}

impl Edge {
    /// The mean of its points, which is the centre of a whole circle.
    fn center(&self) -> Point3 {
        // The first point of a closed edge is also its last.
        let points = if self.vertices[0] == self.vertices[1] { &self.points[1..] } else { &self.points[..] };
        [0, 1, 2].map(|axis| points.iter().map(|point| point[axis]).sum::<f64>() / points.len() as f64)
    }

    /// The angle that an arc turns through, in radians.
    pub fn sweep(&self) -> f64 {
        self.range[1] - self.range[0]
    }

    pub fn is_line(&self) -> bool {
        matches!(self.curve, Curve::Line { .. })
    }

    pub fn distance(&self, to: Point3) -> f64 {
        if self.is_line() {
            let (whole, from) = (sub(self.points[STEPS], self.points[0]), sub(to, self.points[0]));
            let share = (dot(from, whole) / dot(whole, whole)).clamp(0.0, 1.0);
            return length(along(from, whole, -share));
        }
        let [start, end] = self.range;
        let distance = |i: f64| length(sub(point_at(&self.curve, start + (end - start) * i / STEPS as f64), to));
        let distances: Vec<f64> = self.points.iter().map(|point| length(sub(*point, to))).collect();
        // Around each point that is nearer than those beside it there is a minimum.
        let mut least = f64::INFINITY;
        for i in 0..=STEPS {
            let (before, after) = (i.saturating_sub(1), (i + 1).min(STEPS));
            if distances[i] <= distances[before] && distances[i] <= distances[after] {
                let (mut low, mut high) = (before as f64, after as f64);
                for _ in 0..REFINEMENTS {
                    let third = (high - low) / 3.0;
                    if distance(low + third) < distance(high - third) { high -= third } else { low += third }
                }
                least = least.min(distance((low + high) / 2.0));
            }
        }
        least
    }

    /// Whether `part` is what is left of this edge.
    pub fn contains(&self, part: &Edge) -> bool {
        self.curve.kind() == part.curve.kind() && self.distance(part.middle) < CLOSE
    }

    /// Whether this edge and another one run smoothly into each other at a common end.
    pub fn continues(&self, other: &Edge) -> bool {
        let ends = [(0, 0), (0, 1), (1, 0), (1, 1)];
        ends.into_iter().any(|(a, b)| self.vertices[a] == other.vertices[b] && runs_on(self.onward[a], other.onward[b]))
    }
}

/// Whether two edges at a common point, given by their directions beyond it, continue each other.
pub(super) fn runs_on(a: Point3, b: Point3) -> bool {
    dot(a, b) < -1.0 + TINY
}

/// Which edges a call means. Edges between faces that continue each other are never chosen.
pub(super) fn choose(choice: &EdgeChoice, edges: &[Edge]) -> Vec<bool> {
    let mut chosen = match choice {
        EdgeChoice::All => vec![true; edges.len()],
        EdgeChoice::Rule { rule, .. } => follow(rule, edges),
        EdgeChoice::Nearest(points) => {
            let mut chosen = vec![false; edges.len()];
            for point in points {
                let distances: Vec<f64> =
                    edges.iter().map(|edge| if edge.smooth { f64::INFINITY } else { edge.distance(*point) }).collect();
                let least = distances.iter().copied().fold(f64::INFINITY, f64::min);
                chosen
                    .iter_mut()
                    .zip(distances)
                    .for_each(|(chosen, distance)| *chosen |= least.is_finite() && distance <= least + TINY);
            }
            chosen
        }
    };
    chosen.iter_mut().zip(edges).for_each(|(chosen, edge)| *chosen &= !edge.smooth);
    chosen
}

fn follow(rule: &EdgeRule, edges: &[Edge]) -> Vec<bool> {
    let each = |fits: &dyn Fn(&Edge) -> bool| edges.iter().map(fits).collect();
    // The sine of the angle between an edge and the plane across an axis, and between the edge and the axis.
    let slope = |edge: &Edge, axis: usize| {
        let along = edge.onward[1];
        edge.is_line().then(|| [along[axis].abs(), along[(axis + 1) % 3].hypot(along[(axis + 2) % 3])])
    };
    let farthest = |axis: usize, sign: f64| {
        let position = |edge: &Edge| edge.center()[axis] * sign;
        let sharp = edges.iter().filter(|edge| !edge.smooth);
        let most = sharp.map(position).fold(f64::NEG_INFINITY, f64::max);
        each(&|edge| position(edge) >= most - TINY)
    };
    let both = |a: &EdgeRule, b: &EdgeRule, join: fn(bool, bool) -> bool| {
        follow(a, edges).into_iter().zip(follow(b, edges)).map(|(a, b)| join(a, b)).collect()
    };
    match rule {
        EdgeRule::Along(axis) => each(&|edge| slope(edge, *axis).is_some_and(|[_, off]| off < SMOOTH)),
        EdgeRule::Across(axis) => each(&|edge| slope(edge, *axis).is_some_and(|[along, _]| along < SMOOTH)),
        EdgeRule::Highest(axis) => farthest(*axis, 1.0),
        EdgeRule::Lowest(axis) => farthest(*axis, -1.0),
        EdgeRule::Line => each(&Edge::is_line),
        EdgeRule::Circle => each(&|edge| matches!(edge.curve, Curve::Circle { .. })),
        EdgeRule::Convex => each(&|edge| edge.convex),
        EdgeRule::Concave => each(&|edge| !edge.convex),
        EdgeRule::Not(rule) => follow(rule, edges).into_iter().map(|fits| !fits).collect(),
        EdgeRule::And(a, b) => both(a, b, |a, b| a && b),
        EdgeRule::Or(a, b) => both(a, b, |a, b| a || b),
    }
}

#[cfg(test)]
mod tests {
    use super::super::Solid;
    use crate::{Fonts, Geometry, Renderer};
    use scad_eval::{MemoryFiles, Node, NodeKind, Options, Session, evaluate};

    fn root(source: &str) -> Node {
        let mut files = MemoryFiles::default();
        files.insert("a.scad", source.as_bytes().to_vec());
        let program = Session::default().load("a.scad", &files, &[]);
        evaluate(&program, &files, &Fonts::default(), &Options::default(), &|| false).root
    }

    /// How many edges each selector finds.
    fn counts(source: &str, selectors: &[&str]) -> Vec<usize> {
        let rendered = Renderer::default().render_exact(&root(source), 32, &|| false);
        let Some(Geometry::Solid(mesh)) = rendered.geometry.as_deref() else { panic!("no solid") };
        let Ok(Ok(solid)) = Solid::new(mesh.clone(), &|| false) else { panic!("no edges") };
        let count = |selector: &&str| {
            let call = root(&format!("fillet_edges(1, {selector}) cube(1);"));
            let NodeKind::EdgeBlend(blend) = &call.children[0].kind else { panic!("{selector}") };
            solid.choose(&blend.edges).len()
        };
        selectors.iter().map(count).collect()
    }

    #[test]
    fn selectors_find_the_edges_of_a_box() {
        let selectors =
            ["undef", "\"|Z\"", "\"#Z\"", "\">Z\"", "\"<X\"", "\"|Z and >X\"", "\"|Z or >Z\"", "\"not |Y\""];
        assert_eq!(counts("cube([30, 20, 10]);", &selectors), [12, 4, 8, 4, 4, 2, 8, 8]);
        let points = ["[15, 0, 0]", "[[15, 0, 0], [15, -1, 0], [30, 0, 5]]", "[15, 0, 5]"];
        // The last point is as far from the edge above as from the one below.
        assert_eq!(counts("cube([30, 20, 10]);", &points), [1, 2, 2]);
        // Too far away to tell which is nearest.
        assert_eq!(counts("cube([30, 20, 10]);", &["[1e200, 0, 0]"]), [0]);
    }

    #[test]
    fn selectors_tell_kinds_of_edges_apart() {
        let selectors = ["\"%circle\"", "\"%line\"", "\"%circle and >Z\"", "\"concave\"", "\"convex and %circle\""];
        let plate = "difference() { cube([30, 30, 10]); translate([15, 15, -1]) cylinder(h = 12, r = 6); }";
        assert_eq!(counts(plate, &selectors), [2, 12, 1, 0, 2]);
        let boss = "cube([30, 30, 5]); translate([15, 15, 0]) cylinder(h = 17, r = 6);";
        assert_eq!(counts(boss, &selectors), [2, 12, 1, 1, 1]);
    }

    #[test]
    fn edges_that_continue_a_chosen_one_belong_to_it() {
        // Four lines and four arcs around the top.
        let plate = "linear_extrude(8) offset(5) square([30, 20]);";
        assert_eq!(counts(plate, &["[15, -5, 8]", "\"|X and >Z\"", "undef"]), [8, 8, 16]);
    }
}
