use crate::shape::{BooleanOp, Cap, Join, Line, Point2, Shape};
use roxmltree::{Document, Node, ParsingOptions};
use scad_eval::{ImportParams, MAX_ARC_SEGMENTS, cos_degrees, sin_degrees};
use std::str::FromStr;
use svgtypes::{Align, AspectRatio, Length, LengthUnit, PointsParser, SimplePathSegment, SimplifyingPathParser};

const INCH: f64 = 25.4;
const SVG_DPI: f64 = 96.0;
/// Fewest line segments for a circle and for one curve.
const CIRCLE_SEGMENTS: usize = 40;
const CURVE_SEGMENTS: usize = 20;

/// Maps drawing coordinates to the coordinates of the document, as in SVG's `matrix(a b c d e f)`.
#[derive(Clone, Copy)]
struct Transform([f64; 6]);

impl Transform {
    fn apply(&self, [x, y]: Point2) -> Point2 {
        let [a, b, c, d, e, f] = self.0;
        [a * x + c * y + e, b * x + d * y + f]
    }

    fn then(&self, inner: &Transform) -> Transform {
        let [a, b, c, d, _, _] = self.0;
        let [ia, ib, ic, id, ie, jf] = inner.0;
        let [e, f] = self.apply([ie, jf]);
        Transform([a * ia + c * ib, b * ia + d * ib, a * ic + c * id, b * ic + d * id, e, f])
    }

    fn scale(&self) -> f64 {
        let [a, b, c, d, _, _] = self.0;
        (a * d - b * c).abs().sqrt()
    }
}

pub(super) fn read(data: &[u8], params: &ImportParams) -> Result<Shape, String> {
    let text = String::from_utf8_lossy(data);
    let options = ParsingOptions { allow_dtd: true, ..ParsingOptions::default() };
    let document = Document::parse_with_options(&text, options).map_err(|e| e.to_string())?;
    let root = document.root_element();
    if root.tag_name().name() != "svg" {
        return Err("it has no svg element".into());
    }
    let mut reader = Reader { params, shapes: Vec::new() };
    let wanted = params.id.is_none() && params.layer.is_none();
    for child in root.children().filter(Node::is_element) {
        reader.element(child, page_transform(root, params.dpi), wanted, false);
    }
    let shapes: Vec<&Shape> = reader.shapes.iter().collect();
    let Some((first, rest)) = shapes.split_first() else { return Ok(Shape::default()) };
    Ok(Shape::boolean(BooleanOp::Union, first, rest))
}

/// Converts document units to millimetres with the Y axis pointing up.
fn page_transform(root: Node, dpi: f64) -> Transform {
    let numbers = |text: &str| -> Vec<f64> {
        text.split([' ', ',', '\n', '\t']).filter(|t| !t.is_empty()).filter_map(|t| t.parse().ok()).collect()
    };
    let view_box = root.attribute("viewBox").map(numbers).filter(|v| v.len() == 4 && v[2] > 0.0 && v[3] > 0.0);
    // The size of the page in one direction, and by how much a percentage shrinks the origin of the view box.
    let size = |name: &str, view: Option<f64>| {
        let length = root.attribute(name).and_then(|text| Length::from_str(text).ok());
        let Some(Length { number, unit }) = length else { return (view.unwrap_or(0.0) * INCH / dpi, 1.0) };
        let millimetres = match unit {
            LengthUnit::None => number * INCH / dpi,
            LengthUnit::Px => number * INCH / SVG_DPI,
            LengthUnit::Mm => number,
            LengthUnit::Cm => number * 10.0,
            LengthUnit::In => number * INCH,
            LengthUnit::Pt => number * INCH / 72.0,
            LengthUnit::Pc => number * INCH / 6.0,
            LengthUnit::Percent => {
                return (view.unwrap_or(0.0) * number / 100.0 * INCH / dpi, number / 100.0);
            }
            LengthUnit::Em | LengthUnit::Ex => view.unwrap_or(0.0),
        };
        (millimetres, 1.0)
    };
    let (width, left_part) = size("width", view_box.as_ref().map(|view| view[2]));
    let (height, top_part) = size("height", view_box.as_ref().map(|view| view[3]));
    match view_box {
        Some(view) => {
            let (sx, sy) = (width / view[2], height / view[3]);
            let ratio = root.attribute("preserveAspectRatio").and_then(|text| AspectRatio::from_str(text).ok());
            // Centred is the default when the proportions differ from the page.
            let ratio = ratio.unwrap_or(AspectRatio { defer: false, align: Align::XMidYMid, slice: false });
            let (x, y) = match ratio.align {
                Align::None | Align::XMinYMin => (0.0, 0.0),
                Align::XMidYMin => (0.5, 0.0),
                Align::XMaxYMin => (1.0, 0.0),
                Align::XMinYMid => (0.0, 0.5),
                Align::XMidYMid => (0.5, 0.5),
                Align::XMaxYMid => (1.0, 0.5),
                Align::XMinYMax => (0.0, 1.0),
                Align::XMidYMax => (0.5, 1.0),
                Align::XMaxYMax => (1.0, 1.0),
            };
            let (sx, sy) = match (ratio.align, ratio.slice) {
                (Align::None, _) => (sx, sy),
                (_, false) => (sx.min(sy), sx.min(sy)),
                (_, true) => (sx.max(sy), sx.max(sy)),
            };
            let (left, top) = ((width - view[2] * sx) * x, (height - view[3] * sy) * y);
            Transform([sx, 0.0, 0.0, -sy, left - view[0] * left_part * sx, height - top - view[1] * top_part * sy])
        }
        // Without a view box, one unit is one millimetre.
        None => Transform([1.0, 0.0, 0.0, -1.0, 0.0, height]),
    }
}

struct Reader<'a> {
    params: &'a ImportParams,
    shapes: Vec<Shape>,
}

impl Reader<'_> {
    fn element(&mut self, node: Node, parent: Transform, wanted: bool, hidden: bool) {
        let name = node.tag_name().name();
        if matches!(name, "defs" | "symbol" | "clipPath" | "mask" | "marker" | "pattern" | "title" | "desc") {
            return;
        }
        // An element that is asked for by name shows up even if the drawing hides it.
        let chosen = !wanted && self.selected(node);
        let hidden = !chosen && (hidden || property(node, "display") == Some("none"));
        let wanted = wanted || chosen;
        let own = node.attribute("transform").and_then(|text| svgtypes::Transform::from_str(text).ok());
        let place = own.map_or(parent, |t| parent.then(&Transform([t.a, t.b, t.c, t.d, t.e, t.f])));
        if matches!(name, "g" | "svg" | "a" | "switch") {
            for child in node.children().filter(Node::is_element) {
                self.element(child, place, wanted, hidden);
            }
            return;
        }
        if name == "use" {
            let target = node.attributes().find(|a| a.name() == "href").and_then(|a| a.value().strip_prefix('#'));
            let found = target.and_then(|id| node.document().descendants().find(|n| n.attribute("id") == Some(id)));
            if let Some(found) = found.filter(|found| !found.ancestors().any(|a| a == node) && *found != node) {
                let shift = Transform([1.0, 0.0, 0.0, 1.0, length(node, "x"), length(node, "y")]);
                // References to references are not followed, which also rules out cycles.
                if found.tag_name().name() != "use" && !found.descendants().any(|n| n.tag_name().name() == "use") {
                    self.element(found, place.then(&shift), wanted, hidden);
                }
            }
            return;
        }
        if wanted && !hidden {
            let paths = self.paths(node, name);
            self.draw(node, paths, place);
        }
    }

    fn selected(&self, node: Node) -> bool {
        let in_layer = |node: Node| {
            let label = node.attributes().find(|a| a.name() == "label").map(|a| a.value());
            label.is_some() && label == self.params.layer.as_deref()
        };
        match self.params.id.as_deref() {
            Some(id) => {
                let layer_matches = self.params.layer.is_none() || node.ancestors().any(in_layer);
                node.attribute("id") == Some(id) && layer_matches
            }
            None => in_layer(node),
        }
    }

    /// Outlines of an element in its own coordinates, each with whether it is closed.
    fn paths(&self, node: Node, name: &str) -> Vec<(Vec<Point2>, bool)> {
        let value = |attribute| length(node, attribute);
        let ellipse = |cx: f64, cy: f64, rx: f64, ry: f64| -> Vec<Point2> {
            if !(rx > 0.0 && ry > 0.0) {
                return Vec::new();
            }
            let segments = (self.params.fragments.count as usize).clamp(CIRCLE_SEGMENTS, MAX_ARC_SEGMENTS);
            let angle = |i: usize| 360.0 * i as f64 / segments as f64;
            (0..segments).map(|i| [cx + rx * cos_degrees(angle(i)), cy + ry * sin_degrees(angle(i))]).collect()
        };
        match name {
            "circle" => vec![(ellipse(value("cx"), value("cy"), value("r"), value("r")), true)],
            "ellipse" => vec![(ellipse(value("cx"), value("cy"), value("rx"), value("ry")), true)],
            "rect" => {
                let (x, y, w, h) = (value("x"), value("y"), value("width"), value("height"));
                if !(w > 0.0 && h > 0.0) {
                    return Vec::new();
                }
                let radius = |name, other| {
                    node.attribute(name).or(node.attribute(other)).map_or(0.0, |_| {
                        let own = length(node, name);
                        if node.has_attribute(name) { own } else { length(node, other) }
                    })
                };
                let (rx, ry) = (radius("rx", "ry").min(w / 2.0), radius("ry", "rx").min(h / 2.0));
                if !(rx > 0.0 && ry > 0.0) {
                    return vec![(vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]], true)];
                }
                let corner = ellipse(0.0, 0.0, rx, ry);
                let quarter = corner.len().div_ceil(4);
                let centers = [[x + w - rx, y + h - ry], [x + rx, y + h - ry], [x + rx, y + ry], [x + w - rx, y + ry]];
                let points = centers.iter().enumerate().flat_map(|(q, c)| {
                    (0..=quarter).map(move |i| {
                        let angle = 90.0 * (q as f64 + i as f64 / quarter as f64);
                        [c[0] + rx * cos_degrees(angle), c[1] + ry * sin_degrees(angle)]
                    })
                });
                vec![(points.collect(), true)]
            }
            "line" => vec![(vec![[value("x1"), value("y1")], [value("x2"), value("y2")]], false)],
            "polygon" | "polyline" => {
                let points = PointsParser::from(node.attribute("points").unwrap_or_default()).map(|(x, y)| [x, y]);
                vec![(points.collect(), name == "polygon")]
            }
            "path" => self.path(node.attribute("d").unwrap_or_default()),
            _ => Vec::new(),
        }
    }

    fn path(&self, data: &str) -> Vec<(Vec<Point2>, bool)> {
        let steps = (self.params.fragments.count as usize / 4).clamp(CURVE_SEGMENTS, MAX_ARC_SEGMENTS / 4);
        let mut paths: Vec<(Vec<Point2>, bool)> = Vec::new();
        let mut start = [0.0, 0.0];
        for segment in SimplifyingPathParser::from(data) {
            // Everything before a syntax error is drawn, as the SVG specification asks for.
            let Ok(segment) = segment else { break };
            if let SimplePathSegment::MoveTo { x, y } = segment {
                start = [x, y];
                paths.push((vec![start], false));
                continue;
            }
            if paths.last().is_none_or(|(_, closed)| *closed) {
                paths.push((vec![start], false));
            }
            let Some((points, closed)) = paths.last_mut() else { continue };
            let from = points.last().copied().unwrap_or(start);
            match segment {
                SimplePathSegment::MoveTo { .. } => {}
                SimplePathSegment::LineTo { x, y } => points.push([x, y]),
                SimplePathSegment::CurveTo { x1, y1, x2, y2, x, y } => {
                    let (c0, c1, to) = ([x1, y1], [x2, y2], [x, y]);
                    points.extend((1..=steps).map(|i| {
                        let t = i as f64 / steps as f64;
                        let s = 1.0 - t;
                        [0, 1].map(|k| {
                            s * s * s * from[k] + 3.0 * s * s * t * c0[k] + 3.0 * s * t * t * c1[k] + t * t * t * to[k]
                        })
                    }));
                }
                SimplePathSegment::Quadratic { x1, y1, x, y } => {
                    let (c, to) = ([x1, y1], [x, y]);
                    points.extend((1..=steps).map(|i| {
                        let t = i as f64 / steps as f64;
                        let s = 1.0 - t;
                        [0, 1].map(|k| s * s * from[k] + 2.0 * s * t * c[k] + t * t * to[k])
                    }));
                }
                SimplePathSegment::ClosePath => *closed = true,
            }
        }
        for (points, closed) in &mut paths {
            *closed |= points.len() > 2 && points.first() == points.last();
        }
        paths
    }

    /// Like OpenSCAD, this ignores the paint: closed outlines are filled and open ones are drawn
    /// with their line width.
    fn draw(&mut self, node: Node, paths: Vec<(Vec<Point2>, bool)>, place: Transform) {
        // Lines are widened before they are placed, because the scale can differ between the
        // directions. Outlines are stored on a fine grid, so tiny drawings are enlarged for this.
        let scale = place.scale().max(f64::MIN_POSITIVE);
        let line = Line {
            width: property(node, "stroke-width")
                .and_then(|text| text.parse().ok())
                .filter(|width| *width > 0.0)
                .map_or(scale, |width: f64| width * scale),
            cap: match property(node, "stroke-linecap") {
                Some("round") => Cap::Round,
                Some("square") => Cap::Square,
                _ => Cap::Butt,
            },
            join: match property(node, "stroke-linejoin") {
                Some("round") => Join::Round,
                Some("bevel") => Join::Bevel,
                _ => Join::Miter,
            },
        };
        let mut outlines = Vec::new();
        for (points, closed) in paths.into_iter().filter(|(points, _)| points.len() > 1) {
            if closed {
                outlines.push(points.into_iter().map(|p| place.apply(p)).collect());
                continue;
            }
            let enlarged: Vec<_> = points.iter().map(|[x, y]| [x * scale, y * scale]).collect();
            let stroke = Shape::stroke(&enlarged, &line).outlines;
            let placed = |outline: Vec<Point2>| {
                outline.into_iter().map(|[x, y]| place.apply([x / scale, y / scale])).collect::<Vec<_>>()
            };
            outlines.extend(stroke.into_iter().map(placed));
        }
        self.shapes.push(Shape::from_even_odd(&outlines));
    }
}

/// A presentation attribute, which the `style` attribute overrides.
fn property<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    let declarations = node.attribute("style").unwrap_or_default().split(';');
    let styled = declarations.filter_map(|d| d.split_once(':')).find(|(key, _)| key.trim() == name);
    styled.map(|(_, value)| value.trim()).or_else(|| node.attribute(name).map(str::trim))
}

fn length(node: Node, attribute: &str) -> f64 {
    node.attribute(attribute).and_then(|text| Length::from_str(text).ok()).map_or(0.0, user_units)
}

fn user_units(length: Length) -> f64 {
    length.number
        * match length.unit {
            LengthUnit::Mm => SVG_DPI / INCH,
            LengthUnit::Cm => SVG_DPI * 10.0 / INCH,
            LengthUnit::In => SVG_DPI,
            LengthUnit::Pt => SVG_DPI / 72.0,
            LengthUnit::Pc => SVG_DPI / 6.0,
            _ => 1.0,
        }
}
