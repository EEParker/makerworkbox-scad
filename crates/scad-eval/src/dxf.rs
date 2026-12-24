//! `dxf_dim()` and `dxf_cross()`, which read measurements from a drawing.

use crate::interpreter::{ArgValue, EvalResult, Interpreter};
use crate::value::Value;
use scad_syntax::Span;
use std::sync::Arc;

type Point = [f64; 2];

/// One entry of the ENTITIES and BLOCKS sections as its group codes and values.
struct Entity {
    kind: String,
    groups: Vec<(i32, String)>,
}

impl Entity {
    fn text(&self, code: i32) -> &str {
        self.groups.iter().find(|(c, _)| *c == code).map_or("", |(_, value)| value)
    }

    fn number(&self, code: i32) -> f64 {
        self.text(code).parse().unwrap_or(0.0)
    }

    /// The point stored in group `code` and its y coordinate in `code + 10`.
    fn point(&self, code: i32) -> Point {
        [self.number(code), self.number(code + 10)]
    }

    /// The value of a dimension, by the kind stored in its low bits.
    fn dimension(&self) -> Option<f64> {
        let between = |a: Point, b: Point| (b[0] - a[0]).hypot(b[1] - a[1]);
        let flags = self.number(70) as i32;
        let (from, to) = (self.point(13), self.point(14));
        match flags & 7 {
            0 => {
                let (sin, cos) = self.number(50).to_radians().sin_cos();
                Some(((to[0] - from[0]) * cos + (to[1] - from[1]) * sin).abs())
            }
            1 => Some(between(from, to)),
            2 => {
                let angle = |a: Point, b: Point| (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees();
                Some((angle(from, to) - angle(self.point(15), self.point(10))).abs())
            }
            3 | 4 => Some(between(self.point(10), self.point(15))),
            6 if flags & 64 != 0 => Some(from[0]),
            6 => Some(from[1]),
            _ => None,
        }
    }
}

fn entities(data: &[u8]) -> Vec<Entity> {
    let text = String::from_utf8_lossy(data);
    let mut lines = text.lines().map(str::trim);
    let mut entities: Vec<Entity> = Vec::new();
    while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
        match (code.parse(), entities.last_mut()) {
            (Ok(0), _) => entities.push(Entity { kind: value.to_owned(), groups: Vec::new() }),
            (Ok(code), Some(entity)) => entity.groups.push((code, value.to_owned())),
            _ => {}
        }
    }
    entities
}

fn load(it: &mut Interpreter, file: &Value, span: Span) -> Option<Vec<Entity>> {
    let name = file.str().unwrap_or_default();
    let found: Option<(String, Arc<[u8]>)> = it.files.resolve(it.program.folder(span), name);
    if found.is_none() {
        it.warn(format!("Can't open DXF file '{name}'."), span);
    }
    found.map(|(_, data)| entities(&data))
}

pub(crate) fn dimension(it: &mut Interpreter, _: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let [file, layer, name, _, scale] = it.bind_builtin(args, ["file", "layer", "name", "origin", "scale"], 5, span);
    let Some(entities) = load(it, &file, span) else { return Ok(Value::Undef) };
    let (layer, name) = (layer.str().unwrap_or_default(), name.str().unwrap_or_default());
    let found = entities.iter().find(|entity| {
        entity.kind == "DIMENSION"
            && (layer.is_empty() || entity.text(8) == layer)
            && (name.is_empty() || entity.text(1) == name)
    });
    match found.and_then(Entity::dimension) {
        Some(value) => Ok((value * scale.number().unwrap_or(1.0)).into()),
        None => {
            it.warn(format!("Can't find dimension '{name}' in the DXF file."), span);
            Ok(Value::Undef)
        }
    }
}

/// The point where the first two lines of a layer cross.
pub(crate) fn cross(it: &mut Interpreter, _: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let [file, layer, origin, scale] = it.bind_builtin(args, ["file", "layer", "origin", "scale"], 4, span);
    let Some(entities) = load(it, &file, span) else { return Ok(Value::Undef) };
    let layer = layer.str().unwrap_or_default();
    let mut lines = entities
        .iter()
        .filter(|entity| entity.kind == "LINE" && (layer.is_empty() || entity.text(8) == layer))
        .map(|entity| (entity.point(10), entity.point(11)));
    let crossing = lines.next().zip(lines.next()).and_then(|((a, b), (c, d))| {
        let (u, v) = ([b[0] - a[0], b[1] - a[1]], [d[0] - c[0], d[1] - c[1]]);
        let determinant = u[0] * v[1] - u[1] * v[0];
        let along = ((c[0] - a[0]) * v[1] - (c[1] - a[1]) * v[0]) / determinant;
        (determinant != 0.0).then(|| [a[0] + along * u[0], a[1] + along * u[1]])
    });
    let Some(point) = crossing else {
        it.warn(format!("Can't find a crossing of two lines in layer '{layer}' of the DXF file."), span);
        return Ok(Value::Undef);
    };
    let origin: Point = origin.vector().unwrap_or_default();
    let scale = scale.number().unwrap_or(1.0);
    Ok([(point[0] - origin[0]) * scale, (point[1] - origin[1]) * scale].into_iter().collect())
}
