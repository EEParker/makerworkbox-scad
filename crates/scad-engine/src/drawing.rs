//! Writes what is drawn on a face of the model as a sketch.

use crate::edit::{Change, INDENTATION, TextEdit, bytes, find, indentation, instance, line_starts, refuse_other};
use crate::parts::tidy;
use crate::{Engine, Outcome};
use scad_eval::{NodeKind, cos_degrees, sin_degrees};
use scad_geom::{Geometry, Point2, Point3, dot, effective_root};
use scad_syntax::ast::Stmt;

/// How far a drawing goes beyond its face where that must not leave a gap or a thin skin.
const OVERLAP: f64 = 0.01;

/// The place of a flat face, as the numbers of `translate()` and `rotate()`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    /// The point of the plane that is nearest to the origin.
    pub origin: Point3,
    pub rotation: Point3,
    /// Whether these numbers are exact.
    is_exact: bool,
}

/// An outline in the coordinates of a [`Plane`].
#[derive(Clone, Debug)]
pub enum Shape2d {
    /// Two opposite corners.
    Rectangle(Point2, Point2),
    Circle {
        center: Point2,
        radius: f64,
    },
    Polygon(Vec<Point2>),
}

#[derive(Clone, Debug)]
pub struct Drawing {
    /// Shapes inside others are holes.
    pub shapes: Vec<Shape2d>,
    pub height: f64,
    /// Whether it is cut out of the object instead of added to it.
    pub is_cut: bool,
}

impl Plane {
    fn new((place, normal): (Point3, Point3)) -> Self {
        let [x, y, z] = normal;
        let slope = x.hypot(y);
        let turn = if slope > 1e-9 { x.atan2(-y).to_degrees() } else { 0.0 };
        let rotation = [tidy(slope.atan2(z).to_degrees()), 0.0, tidy(turn)];
        let normal = up(rotation);
        let offset = dot(place, normal);
        let origin = normal.map(|x| tidy(x * offset));
        let is_exact = rotation.iter().all(|angle| angle % 90.0 == 0.0) && (dot(origin, normal) - offset).abs() < 1e-9;
        Self { origin, rotation, is_exact }
    }
}

/// Where `rotate()` with these angles turns the Z axis.
fn up([tilt, _, turn]: Point3) -> Point3 {
    let slope = sin_degrees(tilt);
    [slope * sin_degrees(turn), -slope * cos_degrees(turn), cos_degrees(tilt)]
}

impl Engine {
    /// The plane of the flat face at a point of the result.
    pub fn plane(&self, outcome: &Outcome, point: Point3, normal: Point3) -> Option<Plane> {
        match outcome.rendered.geometry.as_deref()? {
            Geometry::Solid(mesh) => mesh.face_at(point, normal).map(Plane::new),
            Geometry::Flat(_) => None,
        }
    }

    /// The change that adds a drawing on the face at a point to its object, or cuts it out. The error is a
    /// message for the user.
    pub fn draw(
        &self,
        outcome: &Outcome,
        (point, normal): (Point3, Point3),
        drawing: &Drawing,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Change, String> {
        const LOST: &str = "The code of this face was not found.";
        let Drawing { shapes, height, is_cut } = drawing;
        let height = tidy(*height);
        if !(height > 0.0 && height.is_finite()) {
            return Err(format!("The {} has to be above 0.", if *is_cut { "depth" } else { "height" }));
        }
        let plane = self.plane(outcome, point, normal).ok_or(LOST)?;
        let root = effective_root(&outcome.root);
        let is_marked = !std::ptr::eq(root, &outcome.root);
        let chain = self.renderer.trace(root, point, normal, cancelled);
        let node = if is_marked { root } else { chain.first().ok_or(LOST)?.node };
        let main = outcome.program.files().next().ok_or(LOST)?;
        let (path, line) = outcome.program.location(node.span);
        if path != main.path {
            return Err(format!("This face comes from line {line} of {path}. Open that file to change it."));
        }

        let start = if *is_cut { -height } else { 0.0 };
        let below = if !is_cut && !plane.is_exact { OVERLAP } else { 0.0 };
        let above = if *is_cut { OVERLAP } else { 0.0 };
        let normal = up(plane.rotation);
        let origin = [0, 1, 2].map(|axis| tidy(plane.origin[axis] + normal[axis] * (start - below)));
        let mut call = String::new();
        let mut names = vec!["linear_extrude", "sketch"];
        for (name, values) in [("translate", origin), ("rotate", plane.rotation)] {
            if values != [0.0; 3] {
                let [x, y, z] = values;
                call += &format!("{name}([{x}, {y}, {z}]) ");
                names.push(name);
            }
        }
        call += &format!("linear_extrude({}) sketch()", tidy(height + below + above));

        let (stmts, index) = find(&main.parsed.stmts, node.span).ok_or(LOST)?;
        let around = if *is_cut { "difference" } else { "union" };
        let mut body = Vec::new();
        for (index, shape) in shapes.iter().enumerate() {
            let name = |name: &str| if index == 0 { name.to_owned() } else { format!("{name}{}", index + 1) };
            code(shape, &name, &mut body)?;
        }
        if body.is_empty() {
            return Err("Draw something first.".into());
        }
        let used = ["point", "line", "circle", "horizontal", "vertical", "distance", "radius"];
        names.extend(used.into_iter().filter(|name| body.iter().any(|line| line.starts_with(&format!("{name}(")))));

        let text: &str = &main.text;
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let stmt = &stmts[index];
        let indent = indentation(text, bytes(stmt.span).start).unwrap_or_default();
        let write = |indent: &str| {
            let lines = body.iter().map(|line| format!("{newline}{indent}{INDENTATION}{line}")).collect::<String>();
            format!("{newline}{indent}{call} {{{lines}{newline}{indent}}}")
        };
        let insert = |at: usize, text: String| TextEdit { from: at, to: at, text };

        let own = instance(stmt).ok_or(LOST)?;
        let block = matches!(node.kind, NodeKind::Difference).then(|| own.children.last()).flatten();
        let block = block.filter(|last| *is_cut && last.span.end < stmt.span.end);
        let edits = if let Some(last) = block {
            let first = bytes(own.children[0].span).start;
            let inner = indentation(text, first).map_or(format!("{indent}{INDENTATION}"), str::to_owned);
            vec![insert(end_of(text, last), write(&inner))]
        } else if *is_cut || is_marked {
            names.push(around);
            let inner = format!("{indent}{INDENTATION}");
            // Marks such as # stay in front, so that they apply to the result.
            let part = bytes(own.name_span).start..bytes(stmt.span).end;
            let mut edits = vec![insert(part.start, format!("{around}() {{{newline}{inner}"))];
            edits.extend(line_starts(text, part.clone()).into_iter().map(|at| insert(at, INDENTATION.into())));
            edits.push(insert(part.end, format!("{}{newline}{indent}}}", write(&inner))));
            edits
        } else {
            vec![insert(end_of(text, stmt), write(indent))]
        };
        for name in names {
            refuse_other(outcome, name, node.span)?;
        }
        Ok(Change { path: main.path.clone(), edits, calls: vec![call] })
    }
}

/// Where a line after a statement can start: behind a comment that belongs to it.
fn end_of(text: &str, stmt: &Stmt) -> usize {
    let end = bytes(stmt.span).end;
    let line = text[end..].split(['\r', '\n']).next().unwrap_or_default();
    let rest = line.trim_start();
    let is_free = rest.is_empty()
        || rest.starts_with("//")
        || rest
            .strip_prefix("/*")
            .and_then(|rest| rest.split_once("*/"))
            .is_some_and(|(_, rest)| rest.trim().is_empty());
    if is_free { end + line.trim_end().len() } else { end }
}

/// The calls in a sketch that draw a shape and give it its sizes. `name` makes names that are used once.
fn code(shape: &Shape2d, name: &dyn Fn(&str) -> String, lines: &mut Vec<String>) -> Result<(), String> {
    let mut point = |own: &str, [x, y]: Point2, is_fixed: bool| {
        let fixed = if is_fixed { ", fixed = true" } else { "" };
        lines.push(format!("point(\"{}\", [{}, {}]{fixed});", name(own), tidy(x), tidy(y)));
    };
    let line =
        |own: &str, from: &str, to: &str| format!("line(\"{}\", \"{}\", \"{}\");", name(own), name(from), name(to));
    let is_finite = |points: &[Point2]| points.iter().flatten().all(|x| x.is_finite());
    match shape {
        Shape2d::Rectangle(from, to) => {
            let [low, high] =
                [f64::min, f64::max].map(|pick: fn(f64, f64) -> f64| [0, 1].map(|i| pick(from[i], to[i])));
            let [width, height] = [0, 1].map(|axis| tidy(high[axis] - low[axis]));
            if !is_finite(&[*from, *to]) || width <= 0.0 || height <= 0.0 {
                return Err("The sides of a rectangle have to be above 0.".into());
            }
            point("a", low, true);
            point("b", [high[0], low[1]], false);
            point("c", high, false);
            point("d", [low[0], high[1]], false);
            for (own, from, to) in [("bottom", "a", "b"), ("right", "b", "c"), ("top", "c", "d"), ("left", "d", "a")] {
                lines.push(line(own, from, to));
            }
            for (rule, own) in
                [("horizontal", "bottom"), ("vertical", "right"), ("horizontal", "top"), ("vertical", "left")]
            {
                lines.push(format!("{rule}(\"{}\");", name(own)));
            }
            lines.push(format!("distance(\"{}\", \"{}\", {width});", name("a"), name("b")));
            lines.push(format!("distance(\"{}\", \"{}\", {height});", name("b"), name("c")));
        }
        Shape2d::Circle { center, radius } => {
            let radius = tidy(*radius);
            if !is_finite(&[*center]) || !(radius > 0.0 && radius.is_finite()) {
                return Err("The radius of a circle has to be above 0.".into());
            }
            point("center", *center, true);
            lines.push(format!("circle(\"{}\", \"{}\", {radius});", name("round"), name("center")));
            lines.push(format!("radius(\"{}\", {radius});", name("round")));
        }
        Shape2d::Polygon(points) => {
            if points.len() < 3 || !is_finite(points) {
                return Err("An outline needs three points or more.".into());
            }
            let own = |i: usize| format!("p{}_", i % points.len() + 1);
            let trim = |name: String| name.trim_end_matches('_').to_owned();
            for (i, [x, y]) in points.iter().enumerate() {
                lines.push(format!("point(\"{}\", [{}, {}], fixed = true);", trim(name(&own(i))), tidy(*x), tidy(*y)));
            }
            for i in 0..points.len() {
                let [from, to] = [i, i + 1].map(|i| trim(name(&own(i))));
                lines.push(format!("line(\"{}\", \"{from}\", \"{to}\");", trim(name(&format!("side{}_", i + 1)))));
            }
        }
    }
    Ok(())
}
