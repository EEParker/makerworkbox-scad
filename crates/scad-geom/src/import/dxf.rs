use crate::shape::{Point2, Shape};
use rustc_hash::FxHashMap;
use scad_eval::{ImportParams, MAX_ARC_SEGMENTS, cos_degrees, sin_degrees};

const MAX_NESTING: usize = 16;
/// Blocks that contain several copies of each other could otherwise describe more than fits anywhere.
const MAX_ENTITIES: usize = 1_000_000;

/// One entity with its group codes.
struct Entity<'a> {
    kind: &'a str,
    codes: Vec<(i32, &'a str)>,
}

impl Entity<'_> {
    fn text(&self, code: i32) -> Option<&str> {
        self.codes.iter().find(|(c, _)| *c == code).map(|(_, value)| *value)
    }

    fn number(&self, code: i32) -> f64 {
        self.text(code).and_then(|value| value.parse().ok()).unwrap_or_default()
    }

    fn number_or(&self, code: i32, default: f64) -> f64 {
        self.text(code).and_then(|value| value.parse().ok()).unwrap_or(default)
    }
}

/// Maps points of a block to the drawing.
#[derive(Clone, Copy)]
struct Placement([[f64; 3]; 2]);

impl Placement {
    fn apply(&self, [x, y]: Point2) -> Point2 {
        self.0.map(|[a, b, c]| a * x + b * y + c)
    }

    fn then(&self, inner: Placement) -> Placement {
        let origin = self.apply([inner.0[0][2], inner.0[1][2]]);
        Placement(std::array::from_fn(|row| {
            let [a, b, _] = self.0[row];
            let column = |i: usize| a * inner.0[0][i] + b * inner.0[1][i];
            [column(0), column(1), origin[row]]
        }))
    }
}

pub(super) fn read(data: &[u8], params: &ImportParams) -> Result<Shape, String> {
    let text = String::from_utf8_lossy(data);
    let mut pairs = Vec::new();
    let mut lines = text.lines();
    while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
        let code = code.trim().parse::<i32>().map_err(|_| format!("'{}' is not a group code", code.trim()))?;
        pairs.push((code, value.trim()));
    }

    let (mut blocks, mut drawing): (FxHashMap<&str, Vec<Entity>>, Vec<Entity>) = Default::default();
    let (mut section, mut block) = ("", None);
    let mut start = 0;
    while start < pairs.len() {
        let end = pairs[start + 1..].iter().position(|(code, _)| *code == 0).map_or(pairs.len(), |n| start + 1 + n);
        let entity = Entity { kind: pairs[start].1, codes: pairs[start + 1..end].to_vec() };
        start = end;
        let name = |code| entity.codes.iter().find(|(c, _)| *c == code).map(|(_, value)| *value);
        match entity.kind {
            "SECTION" => section = name(2).unwrap_or_default(),
            "ENDSEC" => section = "",
            "BLOCK" => block = name(2),
            "ENDBLK" => block = None,
            _ if section == "ENTITIES" => drawing.push(entity),
            _ if section == "BLOCKS" => blocks.entry(block.unwrap_or_default()).or_default().push(entity),
            _ => {}
        }
    }

    let [ox, oy] = params.origin;
    let scale = params.scale;
    let mut reader = Reader { blocks: &blocks, params, open: Vec::new(), closed: Vec::new(), seen: 0 };
    reader.entities(&drawing, Placement([[scale, 0.0, -ox * scale], [0.0, scale, -oy * scale]]), 0, true);
    if reader.seen > MAX_ENTITIES {
        return Err("its blocks contain too many entities".into());
    }
    let mut outlines = reader.closed;
    outlines.extend(join(reader.open));
    Ok(Shape::from_even_odd(&outlines))
}

/// The angle at which a counter-clockwise arc ends, at most one turn after its start.
fn arc_end(from: f64, to: f64) -> f64 {
    if to > from && to - from <= 360.0 {
        return to;
    }
    let sweep = (to - from).rem_euclid(360.0);
    from + if sweep > 0.0 { sweep } else { 360.0 }
}

struct Reader<'a> {
    blocks: &'a FxHashMap<&'a str, Vec<Entity<'a>>>,
    params: &'a ImportParams,
    open: Vec<Vec<Point2>>,
    closed: Vec<Vec<Point2>>,
    seen: usize,
}

impl Reader<'_> {
    fn entities(&mut self, entities: &[Entity], place: Placement, depth: usize, filter: bool) {
        let mut vertices: Option<(Vec<(Point2, f64)>, bool)> = None;
        for entity in entities {
            self.seen += 1;
            if self.seen > MAX_ENTITIES {
                return;
            }
            let layer = entity.text(8).unwrap_or("0");
            if filter && self.params.layer.as_deref().is_some_and(|wanted| !wanted.is_empty() && wanted != layer) {
                continue;
            }
            let center = [entity.number(10), entity.number(20)];
            match entity.kind {
                "LINE" => self.add(vec![center, [entity.number(11), entity.number(21)]], false, place),
                "CIRCLE" => self.add(self.arc(center, entity.number(40), 0.0, 360.0), true, place),
                "ARC" => {
                    let from = entity.number(50);
                    let to = arc_end(from, entity.number(51));
                    self.add(self.arc(center, entity.number(40), from, to), false, place);
                }
                "ELLIPSE" => {
                    let major = [entity.number(11), entity.number(21)];
                    let from = entity.number(41).to_degrees();
                    let to = arc_end(from, entity.number(42).to_degrees());
                    let ratio = entity.number_or(40, 1.0);
                    let full = to - from >= 360.0 - 1e-6;
                    let unit = self.arc([0.0; 2], major[0].hypot(major[1]), from, if full { from + 360.0 } else { to });
                    let length = major[0].hypot(major[1]).max(f64::MIN_POSITIVE);
                    let (ux, uy) = (major[0] / length, major[1] / length);
                    let turn = |[x, y]: Point2| {
                        let y = y * ratio;
                        [center[0] + x * ux - y * uy, center[1] + x * uy + y * ux]
                    };
                    self.add(unit.into_iter().map(turn).collect(), full, place);
                }
                "LWPOLYLINE" => {
                    let mut points: Vec<(Point2, f64)> = Vec::new();
                    for (code, value) in &entity.codes {
                        let value = value.parse().unwrap_or(0.0);
                        match code {
                            10 => points.push(([value, 0.0], 0.0)),
                            20 => points.iter_mut().last().into_iter().for_each(|p| p.0[1] = value),
                            42 => points.iter_mut().last().into_iter().for_each(|p| p.1 = value),
                            _ => {}
                        }
                    }
                    self.polyline(&points, entity.number(70) as i32 & 1 == 1, place);
                }
                "POLYLINE" => vertices = Some((Vec::new(), entity.number(70) as i32 & 1 == 1)),
                "VERTEX" => {
                    if let Some((points, _)) = &mut vertices {
                        points.push((center, entity.number(42)));
                    }
                }
                "SEQEND" => {
                    if let Some((points, closed)) = vertices.take() {
                        self.polyline(&points, closed, place);
                    }
                }
                "INSERT" if depth < MAX_NESTING => {
                    let Some(block) = entity.text(2).and_then(|name| self.blocks.get(name)) else { continue };
                    let (sx, sy) = (entity.number_or(41, 1.0), entity.number_or(42, 1.0));
                    let (sin, cos) = (sin_degrees(entity.number(50)), cos_degrees(entity.number(50)));
                    let inner = Placement([[sx * cos, -sy * sin, center[0]], [sx * sin, sy * cos, center[1]]]);
                    self.entities(block, place.then(inner), depth + 1, false);
                }
                _ => {}
            }
        }
    }

    fn add(&mut self, points: Vec<Point2>, closed: bool, place: Placement) {
        let points = points.into_iter().map(|p| place.apply(p)).collect();
        if closed { self.closed.push(points) } else { self.open.push(points) }
    }

    /// Points on a circular arc. A full circle does not repeat its first point.
    fn arc(&self, center: Point2, radius: f64, from: f64, to: f64) -> Vec<Point2> {
        let full = to - from >= 360.0;
        let segments = self.params.fragments.segments(radius * self.params.scale).min(MAX_ARC_SEGMENTS) as f64;
        let steps = (segments * (to - from) / 360.0).ceil().max(1.0) as usize;
        let count = if full { steps } else { steps + 1 };
        let point = |i: usize| {
            let angle = from + (to - from) * i as f64 / steps as f64;
            [center[0] + radius * cos_degrees(angle), center[1] + radius * sin_degrees(angle)]
        };
        (0..count).map(point).collect()
    }

    /// Joins vertices. A bulge is the tangent of a quarter of the arc's angle.
    fn polyline(&mut self, vertices: &[(Point2, f64)], closed: bool, place: Placement) {
        let mut points = Vec::new();
        for (i, &(from, bulge)) in vertices.iter().enumerate() {
            points.push(from);
            let Some(&(to, _)) = vertices.get(i + 1).or(vertices.first().filter(|_| closed)) else { continue };
            if bulge == 0.0 {
                continue;
            }
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let chord = dx.hypot(dy);
            let radius = chord * (1.0 + bulge * bulge) / (4.0 * bulge.abs());
            let height = (1.0 - bulge * bulge) / (4.0 * bulge);
            let center = [(from[0] + to[0]) / 2.0 - dy * height, (from[1] + to[1]) / 2.0 + dx * height];
            let start = (from[1] - center[1]).atan2(from[0] - center[0]).to_degrees();
            let sweep = 4.0 * bulge.abs().atan().to_degrees();
            let arc = if bulge > 0.0 {
                self.arc(center, radius, start, start + sweep)
            } else {
                let mut arc = self.arc(center, radius, start - sweep, start);
                arc.reverse();
                arc
            };
            points.extend(arc.into_iter().skip(1));
            points.pop();
        }
        self.add(points, closed, place);
    }
}

/// Connects open paths that share end points. What cannot be closed is dropped.
fn join(mut open: Vec<Vec<Point2>>) -> Vec<Vec<Point2>> {
    const TOLERANCE: f64 = 1e-3;
    let near = |a: Point2, b: Point2| (a[0] - b[0]).hypot(a[1] - b[1]) <= TOLERANCE;
    let mut closed = Vec::new();
    while let Some(mut path) = open.pop() {
        while let (Some(&first), Some(&last)) = (path.first(), path.last()) {
            if path.len() > 2 && near(first, last) {
                path.pop();
                closed.push(path);
                break;
            }
            let next = open.iter().position(|other| {
                other.first().is_some_and(|p| near(*p, last)) || other.last().is_some_and(|p| near(*p, last))
            });
            let Some(next) = next else { break };
            let mut other = open.swap_remove(next);
            if !other.first().is_some_and(|p| near(*p, last)) {
                other.reverse();
            }
            path.extend(other.into_iter().skip(1));
        }
    }
    closed
}

#[cfg(test)]
mod tests {
    use super::*;
    use scad_eval::{FileRef, Fragments};

    fn read_entities(blocks: &str, entities: &str) -> Result<Shape, String> {
        let file = FileRef { path: "a.dxf".into(), data: None };
        let fragments = Fragments { count: 12.0, angle: 12.0, size: 2.0 };
        let params = ImportParams {
            file,
            id: None,
            layer: None,
            origin: [0.0; 2],
            scale: 1.0,
            dpi: 72.0,
            center: false,
            convexity: 1.0,
            fragments,
        };
        let text = format!("0 SECTION 2 BLOCKS {blocks} 0 ENDSEC 0 SECTION 2 ENTITIES {entities} 0 ENDSEC 0 EOF");
        read(text.split_whitespace().collect::<Vec<_>>().join("\n").as_bytes(), &params)
    }

    #[test]
    fn arcs_with_any_angles_end() {
        let sector = |from, to| {
            read_entities("", &format!("0 ARC 10 0 20 0 40 2 50 {from} 51 {to} 0 LINE 10 2 20 0 11 0 21 2")).unwrap()
        };
        assert_eq!(sector("0", "90"), sector("360", "450"));
        assert!(!sector("0", "90").is_empty());
        for angle in ["1e300", "-1e300", "inf", "nan"] {
            sector("0", angle);
            sector(angle, "0");
        }
    }

    #[test]
    fn blocks_that_multiply_are_refused() {
        let block =
            |i: usize| format!("0 BLOCK 2 B{i} {} 0 ENDBLK", format!("0 INSERT 2 B{} ", i + 1).repeat(8).trim());
        let blocks: Vec<String> = (0..12).map(block).collect();
        assert!(read_entities(&blocks.join(" "), "0 INSERT 2 B0").unwrap_err().contains("too many"));
    }
}
