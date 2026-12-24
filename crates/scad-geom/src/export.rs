//! Writers for the file formats that models can be exported to.

use crate::extrude::unit_normal;
use crate::mesh::{Color, Mesh};
use crate::shape::Shape;
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};

/// Colour of objects without `color()`, as `#RRGGBB`.
const DEFAULT_COLOR: &str = "#F9D72C";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    StlBinary,
    StlAscii,
    Off,
    Obj,
    Amf,
    ThreeMf,
    Svg,
    Dxf,
}

impl Format {
    /// The format for a file extension or an OpenSCAD `--export-format` value.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "stl" | "binstl" => Self::StlBinary,
            "asciistl" => Self::StlAscii,
            "off" => Self::Off,
            "obj" => Self::Obj,
            "amf" => Self::Amf,
            "3mf" => Self::ThreeMf,
            "svg" => Self::Svg,
            "dxf" => Self::Dxf,
            _ => return None,
        })
    }

    pub fn is_flat(self) -> bool {
        matches!(self, Self::Svg | Self::Dxf)
    }
}

pub fn write_mesh(mesh: &Mesh, format: Format) -> Option<Vec<u8>> {
    Some(match format {
        Format::StlBinary => stl_binary(mesh),
        Format::StlAscii => stl_ascii(mesh).into_bytes(),
        Format::Off => off(mesh).into_bytes(),
        Format::Obj => obj(mesh).into_bytes(),
        Format::Amf => amf(mesh).into_bytes(),
        Format::ThreeMf => three_mf(mesh),
        Format::Svg | Format::Dxf => return None,
    })
}

pub fn write_shape(shape: &Shape, format: Format) -> Option<Vec<u8>> {
    match format {
        Format::Svg => Some(svg(shape).into_bytes()),
        Format::Dxf => Some(dxf(shape).into_bytes()),
        _ => None,
    }
}

/// Writes to a string cannot fail, so this macro drops the result.
macro_rules! line {
    ($out:expr, $($arg:tt)*) => { let _ = writeln!($out, $($arg)*); };
}

/// The mesh in the precision of STL files, without the triangles that collapse in it.
fn single_precision(mesh: &Mesh) -> Mesh {
    let mut mesh = mesh.clone();
    for value in mesh.vertices.iter_mut().flatten() {
        *value = f64::from(*value as f32);
    }
    mesh.weld();
    mesh
}

fn stl_binary(mesh: &Mesh) -> Vec<u8> {
    let mesh = single_precision(mesh);
    let mut out = Vec::with_capacity(84 + mesh.triangles.len() * 50);
    let mut header = [0u8; 80];
    header[..14].copy_from_slice(b"OpenSCAD Model");
    out.extend(header);
    out.extend((mesh.triangles.len() as u32).to_le_bytes());
    for triangle in &mesh.triangles {
        let corners = mesh.corners(*triangle);
        for value in std::iter::once(unit_normal(corners)).chain(corners).flatten() {
            out.extend((value as f32).to_le_bytes());
        }
        out.extend([0, 0]);
    }
    out
}

fn stl_ascii(mesh: &Mesh) -> String {
    let mesh = single_precision(mesh);
    let mut out = String::from("solid OpenSCAD_Model\n");
    let vector = |v: [f64; 3]| v.map(|x| (x as f32 + 0.0).to_string()).join(" ");
    for triangle in &mesh.triangles {
        let corners = mesh.corners(*triangle);
        line!(out, "  facet normal {}\n    outer loop", vector(unit_normal(corners)));
        for corner in corners {
            line!(out, "      vertex {}", vector(corner));
        }
        out.push_str("    endloop\n  endfacet\n");
    }
    out.push_str("endsolid OpenSCAD_Model\n");
    out
}

fn off(mesh: &Mesh) -> String {
    let mut out = format!("OFF {} {} 0\n", mesh.vertices.len(), mesh.triangles.len());
    for [x, y, z] in &mesh.vertices {
        line!(out, "{x} {y} {z}");
    }
    for ([a, b, c], color) in mesh.triangles.iter().zip(&mesh.colors) {
        if *color == Color::NONE {
            line!(out, "3 {a} {b} {c}");
        } else {
            let [r, g, b_, alpha] = color.components();
            let alpha = if alpha == 255 { String::new() } else { format!(" {alpha}") };
            line!(out, "3 {a} {b} {c} {r} {g} {b_}{alpha}");
        }
    }
    out
}

fn obj(mesh: &Mesh) -> String {
    let mut out = String::from("# OpenSCAD obj exporter\n");
    for [x, y, z] in &mesh.vertices {
        line!(out, "v {x} {y} {z}");
    }
    for [a, b, c] in &mesh.triangles {
        line!(out, "f {} {} {}", a + 1, b + 1, c + 1);
    }
    out
}

fn amf(mesh: &Mesh) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<amf unit=\"millimeter\">\n");
    out.push_str(" <object id=\"0\">\n  <mesh>\n   <vertices>\n");
    for [x, y, z] in &mesh.vertices {
        line!(out, "    <vertex><coordinates><x>{x}</x><y>{y}</y><z>{z}</z></coordinates></vertex>");
    }
    out.push_str("   </vertices>\n   <volume>\n");
    for [a, b, c] in &mesh.triangles {
        line!(out, "    <triangle><v1>{a}</v1><v2>{b}</v2><v3>{c}</v3></triangle>");
    }
    out.push_str("   </volume>\n  </mesh>\n </object>\n</amf>\n");
    out
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
	<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
	<Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
</Types>
"#;

const RELATIONSHIPS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
	<Relationship Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/3dmodel.model" Id="rel0"/>
</Relationships>
"#;

fn three_mf(mesh: &Mesh) -> Vec<u8> {
    let model = three_mf_model(mesh);
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, content) in
        [("[Content_Types].xml", CONTENT_TYPES), ("_rels/.rels", RELATIONSHIPS), ("3D/3dmodel.model", &model)]
    {
        archive.start_file(name, options).expect("writing to memory cannot fail");
        archive.write_all(content.as_bytes()).expect("writing to memory cannot fail");
    }
    archive.finish().expect("writing to memory cannot fail").into_inner()
}

fn three_mf_model(mesh: &Mesh) -> String {
    let mut palette = vec![Color::NONE];
    for color in &mesh.colors {
        if !palette.contains(color) {
            palette.push(*color);
        }
    }
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n",
    );
    out.push_str("\t<metadata name=\"Application\">makerworkbox-scad</metadata>\n\t<resources>\n");
    out.push_str("\t\t<basematerials id=\"1\">\n");
    line!(out, "\t\t\t<base name=\"Default\" displaycolor=\"{DEFAULT_COLOR}FF\"/>");
    for (index, color) in palette.iter().enumerate().skip(1) {
        line!(out, "\t\t\t<base name=\"Color {index}\" displaycolor=\"#{:08X}\"/>", color.0);
    }
    out.push_str("\t\t</basematerials>\n");
    out.push_str("\t\t<object id=\"2\" name=\"OpenSCAD Model\" type=\"model\" pid=\"1\" pindex=\"0\">\n");
    out.push_str("\t\t\t<mesh>\n\t\t\t\t<vertices>\n");
    for [x, y, z] in &mesh.vertices {
        line!(out, "\t\t\t\t\t<vertex x=\"{x}\" y=\"{y}\" z=\"{z}\"/>");
    }
    out.push_str("\t\t\t\t</vertices>\n\t\t\t\t<triangles>\n");
    for ([a, b, c], color) in mesh.triangles.iter().zip(&mesh.colors) {
        match palette.iter().position(|entry| entry == color) {
            Some(index) if index > 0 => {
                line!(out, "\t\t\t\t\t<triangle v1=\"{a}\" v2=\"{b}\" v3=\"{c}\" pid=\"1\" p1=\"{index}\"/>");
            }
            _ => {
                line!(out, "\t\t\t\t\t<triangle v1=\"{a}\" v2=\"{b}\" v3=\"{c}\"/>");
            }
        }
    }
    out.push_str("\t\t\t\t</triangles>\n\t\t\t</mesh>\n\t\t</object>\n\t</resources>\n");
    out.push_str("\t<build>\n\t\t<item objectid=\"2\"/>\n\t</build>\n</model>\n");
    out
}

fn svg(shape: &Shape) -> String {
    let (min, max) = shape.bounds().unwrap_or_default();
    // Whole millimetres with a margin, so that the stroke stays inside the page.
    let (left, right) = (min[0].floor() - 1.0, max[0].ceil() + 1.0);
    let (top, bottom) = ((-max[1]).floor() - 1.0, (-min[1]).ceil() + 1.0);
    let (width, height) = (right - left, bottom - top);
    let mut out = String::from("<?xml version=\"1.0\" standalone=\"no\"?>\n");
    line!(
        out,
        "<svg width=\"{width}mm\" height=\"{height}mm\" viewBox=\"{left} {top} {width} {height}\" \
         xmlns=\"http://www.w3.org/2000/svg\" version=\"1.1\">"
    );
    out.push_str("<title>OpenSCAD Model</title>\n<path d=\"\n");
    for outline in &shape.outlines {
        for (index, [x, y]) in outline.iter().enumerate() {
            let _ = write!(out, "{} {x},{}", if index == 0 { "M" } else { " L" }, 0.0 - y);
        }
        out.push_str(" z\n");
    }
    let fill = match shape.color.components() {
        [_, _, _, 0] => "lightgray".to_owned(),
        [r, g, b, _] => format!("#{r:02x}{g:02x}{b:02x}"),
    };
    line!(out, "\" stroke=\"black\" fill=\"{fill}\" stroke-width=\"0.5\"/>\n</svg>");
    out
}

fn dxf(shape: &Shape) -> String {
    let (min, max) = shape.bounds().unwrap_or_default();
    let mut out = String::from("999\nDXF from OpenSCAD\n  0\nSECTION\n  2\nHEADER\n  9\n$ACADVER\n  1\nAC1006\n");
    line!(out, "  9\n$EXTMIN\n 10\n{}\n 20\n{}", min[0], min[1]);
    line!(out, "  9\n$EXTMAX\n 10\n{}\n 20\n{}\n  0\nENDSEC", max[0], max[1]);
    out.push_str("  0\nSECTION\n  2\nENTITIES\n");
    for outline in &shape.outlines {
        line!(out, "  0\nLWPOLYLINE\n100\nAcDbEntity\n  8\n0\n100\nAcDbPolyline\n 90\n{}\n 70\n1", outline.len());
        for [x, y] in outline {
            line!(out, " 10\n{x}\n 20\n{y}");
        }
    }
    out.push_str("  0\nENDSEC\n  0\nEOF\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::import;
    use crate::primitives::cuboid;
    use crate::render::Geometry;
    use scad_eval::{FileRef, Fragments, ImportParams};

    #[test]
    fn stl_has_no_triangles_that_collapse_in_its_precision() {
        // A cube with two corners that single precision can't tell apart.
        let mut mesh = cuboid([10.0; 3], false);
        let [a, b, c] = mesh.triangles[0];
        let near = mesh.vertices[a as usize].map(|x| if x == 10.0 { x - 1e-9 } else { x });
        let middle = mesh.vertices.len() as u32;
        mesh.vertices.push(if near == mesh.vertices[a as usize] { [1e-60; 3] } else { near });
        mesh.triangles.splice(0..1, [[a, b, middle], [b, c, middle], [c, a, middle]]);
        mesh.colors.extend([Color::NONE; 2]);
        assert!(mesh.is_closed());
        for format in [Format::StlBinary, Format::StlAscii] {
            let Geometry::Solid(read) = read_back(write_mesh(&mesh, format).unwrap(), "stl") else { panic!() };
            assert!(read.is_closed());
            assert_eq!(read.triangles.len(), 12, "{format:?}");
        }
        let binary = write_mesh(&mesh, Format::StlBinary).unwrap();
        assert_eq!((binary[80], binary.len()), (12, 84 + 12 * 50));
    }

    fn read_back(data: Vec<u8>, extension: &str) -> Geometry {
        let params = ImportParams {
            file: FileRef { path: format!("model.{extension}"), data: None },
            id: None,
            layer: None,
            origin: [0.0; 2],
            scale: 1.0,
            dpi: 72.0,
            center: false,
            convexity: 1.0,
            fragments: Fragments { count: 0.0, angle: 12.0, size: 2.0 },
        };
        import(&data, &params).unwrap()
    }

    #[test]
    fn meshes_survive_a_round_trip() {
        let mut cube = cuboid([1.5, 2.0, 3.0], true);
        cube.paint(Color(0x1020_30ff));
        for (format, extension) in [
            (Format::StlBinary, "stl"),
            (Format::StlAscii, "stl"),
            (Format::Off, "off"),
            (Format::Obj, "obj"),
            (Format::Amf, "amf"),
            (Format::ThreeMf, "3mf"),
        ] {
            let Geometry::Solid(mesh) = read_back(write_mesh(&cube, format).unwrap(), extension) else {
                panic!("{format:?}")
            };
            assert!(mesh.is_closed(), "{format:?}");
            assert!((mesh.volume() - 9.0).abs() < 1e-6, "{format:?}");
            assert_eq!(mesh.vertices.len(), 8, "{format:?}");
            if matches!(format, Format::Off | Format::ThreeMf) {
                assert_eq!(mesh.colors, cube.colors, "{format:?}");
            }
        }
    }

    #[test]
    fn shapes_survive_a_round_trip() {
        let ring = Shape::from_even_odd(&[
            vec![[-5.0, 1.0], [5.0, 1.0], [5.0, 9.0], [-5.0, 9.0]],
            vec![[-1.0, 2.0], [1.0, 2.0], [1.0, 4.0], [-1.0, 4.0]],
        ]);
        let Geometry::Flat(drawing) = read_back(write_shape(&ring, Format::Dxf).unwrap(), "dxf") else { panic!() };
        assert!((drawing.area() - 76.0).abs() < 1e-6);
        assert_eq!(drawing.bounds(), ring.bounds());
    }
}
