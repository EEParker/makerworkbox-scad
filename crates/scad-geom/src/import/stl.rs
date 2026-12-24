use super::numbers;
use crate::mesh::Mesh;

const HEADER: usize = 84;
const FACET: usize = 50;

pub(super) fn read(data: &[u8]) -> Result<Mesh, String> {
    // Binary files may also start with "solid", so the size decides.
    let count = data.get(80..HEADER).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    if let Some(count) = count
        && count.checked_mul(FACET).and_then(|size| size.checked_add(HEADER)).is_some_and(|size| size <= data.len())
        && !(data.starts_with(b"solid") && data.is_ascii())
    {
        return Ok(read_binary(&data[HEADER..HEADER + count * FACET]));
    }
    read_ascii(&String::from_utf8_lossy(data))
}

fn read_binary(facets: &[u8]) -> Mesh {
    let mut vertices = Vec::with_capacity(facets.len() / FACET * 3);
    for facet in facets.as_chunks::<FACET>().0 {
        let mut values =
            facet[12..48].as_chunks::<4>().0.iter().map(|b| f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]])));
        vertices.extend((0..3).map(|_| std::array::from_fn(|_| values.next().unwrap_or_default())));
    }
    soup(vertices)
}

fn read_ascii(text: &str) -> Result<Mesh, String> {
    let mut vertices = Vec::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        if fields.next().is_some_and(|word| word.eq_ignore_ascii_case("vertex")) {
            let values = numbers(fields);
            let [x, y, z] = values[..] else { return Err(format!("'{}' is not a vertex", line.trim())) };
            vertices.push([x, y, z]);
        }
    }
    if vertices.is_empty() { Err("it contains no triangles".into()) } else { Ok(soup(vertices)) }
}

/// Every three vertices form a triangle.
fn soup(vertices: Vec<[f64; 3]>) -> Mesh {
    let triangles = (0..vertices.len() as u32 / 3).map(|i| [i * 3, i * 3 + 1, i * 3 + 2]).collect();
    Mesh::new(vertices, triangles)
}
