//! Writes a node tree in OpenSCAD's `.csg` format.

use crate::curve::{Curve, outline_corners};
use crate::edges::{EdgeBlend, EdgeChoice};
use crate::node::{Fragments, LinearExtrude, Node, NodeKind, Offset, TextParams};
use scad_syntax::quote;
use std::fmt::Write;

pub fn to_csg(root: &Node) -> String {
    let mut out = String::new();
    // A subtree marked with `!` is written on its own.
    let nodes = if root.modifiers.root { std::slice::from_ref(root) } else { &root.children };
    for node in nodes {
        write_node(&mut out, node, 0);
    }
    out.push('\n');
    out
}

fn write_node(out: &mut String, node: &Node, depth: usize) {
    let modifiers = &node.modifiers;
    for (set, symbol) in [(modifiers.highlight, '#'), (modifiers.background, '%')] {
        if set {
            out.push(symbol);
        }
    }
    out.extend(std::iter::repeat_n('\t', depth));
    out.push_str(&describe(&node.kind));
    if node.children.is_empty() {
        out.push_str(";\n");
        return;
    }
    out.push_str(" {\n");
    for child in &node.children {
        write_node(out, child, depth + 1);
    }
    out.extend(std::iter::repeat_n('\t', depth));
    out.push_str("}\n");
}

/// Like `%g`, which keeps the sign of zero.
fn num(value: f64) -> String {
    if value == 0.0 && value.is_sign_negative() {
        return "-0".into();
    }
    let text = scad_syntax::format_number(value);
    // `%g` switches to an exponent one decade earlier than `echo`, and pads it to two digits.
    let magnitude = value.abs();
    if (1e-5..1e-4).contains(&magnitude) {
        let digits = scad_syntax::format_number(value * 1e5);
        return format!("{digits}e-05");
    }
    match text.split_once('e') {
        Some((mantissa, exponent)) if exponent.len() == 2 => {
            format!("{mantissa}e{}0{}", &exponent[..1], &exponent[1..])
        }
        _ => text,
    }
}

fn nums(values: &[f64]) -> String {
    let items: Vec<String> = values.iter().map(|v| num(*v)).collect();
    format!("[{}]", items.join(", "))
}

fn list<T>(items: &[T], format: impl Fn(&T) -> String) -> String {
    format!("[{}]", items.iter().map(format).collect::<Vec<_>>().join(", "))
}

fn indices(path: &[usize]) -> String {
    list(path, usize::to_string)
}

fn fragments(f: &Fragments) -> String {
    format!("$fn = {}, $fa = {}, $fs = {}", num(f.count), num(f.angle), num(f.size))
}

fn describe(kind: &NodeKind) -> String {
    match kind {
        NodeKind::Group | NodeKind::Flow => "group()".into(),
        NodeKind::Union => "union()".into(),
        NodeKind::Difference => "difference()".into(),
        NodeKind::Intersection => "intersection()".into(),
        NodeKind::Hull => "hull()".into(),
        NodeKind::Fill => "fill()".into(),
        NodeKind::Minkowski { convexity } => format!("minkowski(convexity = {})", num(*convexity)),
        NodeKind::Transform(matrix) => format!("multmatrix({})", list(matrix, |row| nums(row))),
        NodeKind::Color(color) => format!("color({})", nums(color)),
        NodeKind::Render { convexity } => format!("render(convexity = {})", num(*convexity)),
        NodeKind::Resize { size: [x, y, z], auto, convexity } => {
            let [a, b, c] = auto.map(u8::from);
            let size = [x, y, z].map(|v| num(*v)).join(",");
            format!("resize(newsize = [{size}], auto = [{a},{b},{c}], convexity = {})", num(*convexity))
        }
        NodeKind::Offset(Offset::Round { radius, fragments: f }) => {
            format!("offset(r = {}, {})", num(*radius), fragments(f))
        }
        NodeKind::Offset(Offset::Delta { delta, chamfer, fragments: f }) => {
            format!("offset(delta = {}, chamfer = {chamfer}, {})", num(*delta), fragments(f))
        }
        NodeKind::EdgeBlend(blend) => edge_blend(blend),
        NodeKind::Projection { cut, convexity } => {
            format!("projection(cut = {cut}, convexity = {})", num(*convexity))
        }
        NodeKind::LinearExtrude(extrude) => linear_extrude(extrude),
        NodeKind::RotateExtrude(extrude) => format!(
            "rotate_extrude(angle = {}, start = {}, convexity = {}, {})",
            num(extrude.angle),
            num(extrude.start),
            num(extrude.convexity),
            fragments(&extrude.fragments)
        ),
        NodeKind::Cube { size, center } => format!("cube(size = {}, center = {center})", nums(size)),
        NodeKind::Sphere { radius, fragments: f } => format!("sphere({}, r = {})", fragments(f), num(*radius)),
        NodeKind::Cylinder { height, radius1, radius2, center, fragments: f } => format!(
            "cylinder({}, h = {}, r1 = {}, r2 = {}, center = {center})",
            fragments(f),
            num(*height),
            num(*radius1),
            num(*radius2)
        ),
        NodeKind::Polyhedron { points, faces, convexity } => format!(
            "polyhedron(points = {}, faces = {}, convexity = {})",
            list(points, |p| nums(p)),
            list(faces, |f| indices(f)),
            num(*convexity)
        ),
        NodeKind::Square { size, center } => format!("square(size = {}, center = {center})", nums(size)),
        NodeKind::Circle { radius, fragments: f } => format!("circle({}, r = {})", fragments(f), num(*radius)),
        NodeKind::Polygon { points, paths, convexity } => format!(
            "polygon(points = {}, paths = {}, convexity = {})",
            list(points, |p| nums(p)),
            paths.as_ref().map_or("undef".into(), |paths| list(paths, |p| indices(p))),
            num(*convexity)
        ),
        NodeKind::Sketch { outlines, fragments } => sketch(outlines, fragments),
        NodeKind::Text(text) => describe_text(text),
        NodeKind::Import(import) => {
            let mut out = format!("import(file = {}", quote(&import.file.path));
            for (name, value) in [("id", &import.id), ("layer", &import.layer)] {
                if let Some(value) = value {
                    let _ = write!(out, ", {name} = {}", quote(value));
                }
            }
            let _ = write!(out, ", origin = {}", nums(&import.origin));
            if import.file.extension() == "svg" {
                let _ = write!(out, ", dpi = {}", num(import.dpi));
            }
            let _ = write!(
                out,
                ", scale = {}, center = {}, convexity = {}, {})",
                num(import.scale),
                import.center,
                num(import.convexity),
                fragments(&import.fragments)
            );
            out
        }
        NodeKind::Surface { file, center, invert } => {
            format!("surface(file = {}, center = {center}, invert = {invert})", quote(&file.path))
        }
    }
}

/// OpenSCAD knows no sketches, so it gets the corners.
fn sketch(outlines: &[Vec<Curve>], fragments: &Fragments) -> String {
    if outlines.is_empty() {
        return "group()".into();
    }
    let mut points = Vec::new();
    let mut paths = Vec::new();
    for outline in outlines {
        let start = points.len();
        points.extend(outline_corners(outline, fragments));
        paths.push(indices(&(start..points.len()).collect::<Vec<_>>()));
    }
    // There is no output of OpenSCAD to match, so nothing is rounded.
    let exact = |value: f64| {
        let short = num(value);
        if short.parse() == Ok(value) { short } else { format!("{value:?}") }
    };
    let points = list(&points, |[x, y]| format!("[{}, {}]", exact(*x), exact(*y)));
    format!("polygon(points = {points}, paths = [{}], convexity = 10)", paths.join(", "))
}

fn edge_blend(EdgeBlend { form, size, edges, fragments: f }: &EdgeBlend) -> String {
    let edges = match edges {
        EdgeChoice::All => String::new(),
        EdgeChoice::Rule { text, .. } => format!(", edges = {}", quote(text)),
        EdgeChoice::Nearest(points) => format!(", edges = {}", list(points, |point| nums(point))),
    };
    format!("{}({} = {}{edges}, {})", form.module(), form.size().0, num(*size), fragments(f))
}

fn linear_extrude(extrude: &LinearExtrude) -> String {
    let mut out = format!("linear_extrude(height = {}", num(extrude.height));
    if let Some([x, y, z]) = extrude.direction {
        let _ = write!(out, ", v = [ {}, {}, {}]", num(x), num(y), num(z));
    }
    if extrude.center {
        out.push_str(", center = true");
    }
    if extrude.twist != 0.0 {
        let _ = write!(out, ", twist = {}", num(extrude.twist));
    }
    for (name, value) in [("slices", extrude.slices), ("segments", extrude.segments)] {
        if let Some(value) = value {
            let _ = write!(out, ", {name} = {}", num(value));
        }
    }
    let [x, y] = extrude.scale;
    if x != y {
        let _ = write!(out, ", scale = {}", nums(&[x, y]));
    } else if x != 1.0 {
        let _ = write!(out, ", scale = {}", num(x));
    }
    // With both numbers given, the fragments have no influence.
    if extrude.slices.is_none() || extrude.segments.is_none() {
        let _ = write!(out, ", {}", fragments(&extrude.fragments));
    }
    if let Some(convexity) = extrude.convexity {
        let _ = write!(out, ", convexity = {}", num(convexity));
    }
    out.push(')');
    out
}

fn describe_text(text: &TextParams) -> String {
    let mut out = format!(
        "text(text = {}, size = {}, spacing = {}, font = \"{}\", direction = \"{}\", language = \"{}\"",
        quote(&text.text),
        num(text.size),
        num(text.spacing),
        text.font,
        text.direction,
        text.language
    );
    if !text.script.is_empty() {
        let _ = write!(out, ", script = \"{}\"", text.script);
    }
    let _ =
        write!(out, ", halign = \"{}\", valign = \"{}\", {})", text.halign, text.valign, fragments(&text.fragments));
    out
}
