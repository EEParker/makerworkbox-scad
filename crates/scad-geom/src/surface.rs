use crate::mesh::Mesh;

/// A grid of heights. Rows run along Y, columns along X.
struct Grid {
    heights: Vec<f64>,
    columns: usize,
    rows: usize,
    lowest: f64,
}

/// Turns a height map (text matrix or PNG image) into a solid.
pub(crate) fn surface(data: &[u8], center: bool, invert: bool) -> Result<Mesh, String> {
    let grid = if data.starts_with(b"\x89PNG") { read_image(data, invert)? } else { read_text(data)? };
    if grid.columns < 2 || grid.rows < 2 {
        return Err("it needs at least two rows and two columns".into());
    }
    Ok(build(&grid, center))
}

fn read_text(data: &[u8]) -> Result<Grid, String> {
    let text = String::from_utf8_lossy(data);
    let mut lines = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
        let row: Result<Vec<f64>, _> = line.split_whitespace().map(str::parse::<f64>).collect();
        lines.push(row.map_err(|_| format!("'{line}' is not a row of numbers"))?);
    }
    let columns = lines.iter().map(Vec::len).max().unwrap_or(0);
    let rows = lines.len();
    // Values that are missing at the end of a row do not count.
    let lowest = lines.iter().flatten().copied().fold(f64::INFINITY, f64::min);
    let heights = lines.into_iter().flat_map(|mut row| {
        row.resize(columns, 0.0);
        row
    });
    Ok(Grid { heights: heights.collect(), columns, rows, lowest })
}

/// Brightness from black to white becomes a height from 0 to 100, or down to -100 when inverted.
fn read_image(data: &[u8], invert: bool) -> Result<Grid, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let size = reader.output_buffer_size().ok_or("the image is too large")?;
    let mut pixels = vec![0; size];
    let info = reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
    let samples = info.color_type.samples();
    let (columns, rows) = (info.width as usize, info.height as usize);
    let height = |pixel: &[u8]| {
        let [r, g, b] = if samples < 3 { [pixel[0]; 3] } else { [pixel[0], pixel[1], pixel[2]] };
        let brightness = (0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b)) / 255.0 * 100.0;
        if invert { -brightness } else { brightness }
    };
    // The bottom row of the image lies at y = 0.
    let lines = pixels[..info.buffer_size()].chunks_exact(info.line_size).rev();
    let heights: Vec<f64> = lines.flat_map(|line| line.chunks_exact(samples).take(columns).map(height)).collect();
    let lowest = heights.iter().copied().fold(f64::INFINITY, f64::min);
    Ok(Grid { heights, columns, rows, lowest })
}

fn build(grid: &Grid, center: bool) -> Mesh {
    let Grid { columns, rows, .. } = *grid;
    let height = |x: usize, y: usize| grid.heights[y * columns + x];
    // The base lies at zero unless something is close to it or below.
    let base = (grid.lowest - 1.0).min(0.0);
    let (dx, dy) = if center { ((columns - 1) as f64 / -2.0, (rows - 1) as f64 / -2.0) } else { (0.0, 0.0) };

    let mut vertices = Vec::with_capacity(columns * rows * 2 + columns * 2 + rows * 2);
    for y in 0..rows {
        vertices.extend((0..columns).map(|x| [x as f64 + dx, y as f64 + dy, height(x, y)]));
    }
    let top = |x: usize, y: usize| (y * columns + x) as u32;
    let mut triangles = Vec::new();
    // Each cell has its average height in the middle, so the result does not depend on a diagonal.
    for y in 0..rows - 1 {
        for x in 0..columns - 1 {
            let middle = (height(x, y) + height(x + 1, y) + height(x, y + 1) + height(x + 1, y + 1)) / 4.0;
            let center = vertices.len() as u32;
            vertices.push([x as f64 + 0.5 + dx, y as f64 + 0.5 + dy, middle]);
            let ring = [top(x, y), top(x + 1, y), top(x + 1, y + 1), top(x, y + 1)];
            triangles.extend((0..4).map(|i| [ring[i], ring[(i + 1) % 4], center]));
        }
    }
    // The border, counter-clockwise from above.
    let mut border: Vec<(usize, usize)> = (0..columns - 1).map(|x| (x, 0)).collect();
    border.extend((0..rows - 1).map(|y| (columns - 1, y)));
    border.extend((1..columns).rev().map(|x| (x, rows - 1)));
    border.extend((1..rows).rev().map(|y| (0, y)));
    let first = vertices.len() as u32;
    vertices.extend(border.iter().map(|(x, y)| [*x as f64 + dx, *y as f64 + dy, base]));
    let count = border.len() as u32;
    let below = vertices.len() as u32;
    vertices.push([(columns - 1) as f64 / 2.0 + dx, (rows - 1) as f64 / 2.0 + dy, base]);
    for (i, &(x, y)) in border.iter().enumerate() {
        let j = (i + 1) % border.len();
        let (a, b) = (first + i as u32, first + j as u32 % count);
        let (c, d) = (top(border[j].0, border[j].1), top(x, y));
        triangles.extend([[a, b, c], [a, c, d], [b, a, below]]);
    }
    Mesh::new(vertices, triangles)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_matrix() {
        let mesh = surface(b"# comment\n1 1 1\n1 5 1\n", true, false).unwrap();
        assert!(mesh.is_closed());
        let bounds = mesh.bounds().unwrap();
        assert_eq!((bounds.min, bounds.max), ([-1.0, -0.5, 0.0], [1.0, 0.5, 5.0]));
        assert!(mesh.volume() > 2.0);
        assert!(surface(b"1 x", true, false).is_err());
    }
}
