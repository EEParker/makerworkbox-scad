//! Readers for the file formats that `import()` accepts.

mod dxf;
mod mesh;
mod package;
mod stl;
mod svg;

use crate::mesh::Mesh;
use crate::render::Geometry;
use scad_eval::{IDENTITY, ImportParams};

/// Reads a file. The extension decides the format.
pub(crate) fn import(data: &[u8], params: &ImportParams) -> Result<Geometry, String> {
    let mut geometry = match params.file.extension().as_str() {
        "stl" => Geometry::Solid(stl::read(data)?),
        "off" => Geometry::Solid(mesh::read_off(data)?),
        "obj" => Geometry::Solid(mesh::read_obj(data)?),
        "amf" => Geometry::Solid(package::read_amf(data)?),
        "3mf" => Geometry::Solid(package::read_3mf(data)?),
        "svg" => Geometry::Flat(svg::read(data, params)?),
        "dxf" => Geometry::Flat(dxf::read(data, params)?),
        other => return Err(format!("'{other}' files are not supported")),
    };
    match &mut geometry {
        Geometry::Solid(mesh) => finish(mesh, params.center),
        Geometry::Flat(shape) => {
            if let Some((min, max)) = shape.bounds().filter(|_| params.center) {
                let mut matrix = IDENTITY;
                (0..2).for_each(|axis| matrix[axis][3] = -(min[axis] + max[axis]) / 2.0);
                shape.transform(&matrix);
            }
        }
    }
    Ok(geometry)
}

fn finish(mesh: &mut Mesh, center: bool) {
    mesh.weld();
    if mesh.volume() < 0.0 {
        mesh.flip();
    }
    if let Some(bounds) = mesh.bounds().filter(|_| center) {
        let mut matrix = IDENTITY;
        (0..3).for_each(|axis| matrix[axis][3] = -(bounds.min[axis] + bounds.max[axis]) / 2.0);
        mesh.transform(&matrix);
    }
}

/// Parses the leading floating point numbers of a line.
fn numbers<'a>(fields: impl IntoIterator<Item = &'a str>) -> Vec<f64> {
    fields.into_iter().map_while(|field| field.parse().ok()).collect()
}
