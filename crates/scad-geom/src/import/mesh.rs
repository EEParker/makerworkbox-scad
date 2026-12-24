use super::numbers;
use crate::mesh::{Color, Mesh};
use crate::polyhedron::triangulate_face;

/// Collects polygons into a mesh, painting each with its colour.
#[derive(Default)]
struct Builder {
    mesh: Mesh,
}

impl Builder {
    fn face(&mut self, corners: &[u32], color: Color) -> Result<(), String> {
        if corners.iter().any(|&i| i as usize >= self.mesh.vertices.len()) {
            return Err("a face refers to a missing vertex".into());
        }
        triangulate_face(&self.mesh.vertices, corners, &mut self.mesh.triangles);
        self.mesh.colors.resize(self.mesh.triangles.len(), color);
        Ok(())
    }
}

pub(super) fn read_off(data: &[u8]) -> Result<Mesh, String> {
    let text = String::from_utf8_lossy(data);
    let lines = text.lines().map(|line| line.split('#').next().unwrap_or_default().trim());
    let mut lines = lines.filter(|line| !line.is_empty()).peekable();
    let header = lines.next().ok_or("it is empty")?;
    let rest = header.find("OFF").map(|at| header[at + 3..].trim()).ok_or("the OFF header is missing")?;
    let counts = numbers(if rest.is_empty() { lines.next().unwrap_or_default() } else { rest }.split_whitespace());
    let [vertices, faces, ..] = counts[..] else { return Err("the element counts are missing".into()) };

    let mut builder = Builder::default();
    for _ in 0..vertices as usize {
        let values = numbers(lines.next().ok_or("it ends early")?.split_whitespace());
        let [x, y, z, ..] = values[..] else { return Err("a vertex needs three coordinates".into()) };
        builder.mesh.vertices.push([x, y, z]);
    }
    for _ in 0..faces as usize {
        let line = lines.next().ok_or("it ends early")?;
        let values = numbers(line.split_whitespace());
        let (&count, values) = values.split_first().ok_or("a face is empty")?;
        let corners = values.get(..count as usize).ok_or("a face has too few vertices")?;
        let corners: Vec<u32> = corners.iter().map(|i| *i as u32).collect();
        let whole = !line.contains('.');
        let color = match values[count as usize..] {
            [r, g, b, ref alpha @ ..] => {
                let limit = if whole { 255.0 } else { 1.0 };
                let alpha = alpha.first().copied().unwrap_or(limit);
                Color::from_components([r, g, b, alpha].map(|c| c / limit))
            }
            _ => Color::NONE,
        };
        builder.face(&corners, color)?;
    }
    Ok(builder.mesh)
}

pub(super) fn read_obj(data: &[u8]) -> Result<Mesh, String> {
    let mut builder = Builder::default();
    for line in String::from_utf8_lossy(data).lines() {
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("v") => {
                let values = numbers(fields);
                let [x, y, z, ..] = values[..] else { return Err("a vertex needs three coordinates".into()) };
                builder.mesh.vertices.push([x, y, z]);
            }
            Some("f") => {
                let count = builder.mesh.vertices.len() as i64;
                // "vertex/texture/normal", counted from 1, or backwards from the end if negative.
                let index = |field: &str| {
                    let index: i64 = field.split('/').next()?.parse().ok()?;
                    u32::try_from(if index < 0 { count + index } else { index - 1 }).ok()
                };
                let corners: Option<Vec<u32>> = fields.map(index).collect();
                builder.face(&corners.ok_or_else(|| format!("'{line}' is not a face"))?, Color::NONE)?;
            }
            _ => {}
        }
    }
    if builder.mesh.is_empty() { Err("it contains no faces".into()) } else { Ok(builder.mesh) }
}
