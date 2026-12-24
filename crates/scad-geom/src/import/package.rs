//! 3MF and AMF, both XML based and usually zipped.

use crate::mesh::{Color, Mesh};
use roxmltree::{Document, Node, ParsingOptions};
use rustc_hash::FxHashMap;
use scad_eval::{IDENTITY, Matrix};
use std::cell::Cell;
use std::io::{Cursor, Read};

const MAX_NESTING: usize = 32;
/// Components that refer to each other several times could otherwise describe more than fits anywhere.
const MAX_TRIANGLES: usize = 32_000_000;
const MAX_COMPONENTS: usize = 1_000_000;
/// Refuses archives that unpack to more than this.
const MAX_UNPACKED: u64 = 1 << 30;

/// Reads one file of a ZIP archive, chosen by name.
fn unzip(data: &[u8], wanted: impl Fn(&str) -> bool) -> Result<String, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(data)).map_err(|e| e.to_string())?;
    let index =
        (0..archive.len()).find(|i| archive.by_index(*i).is_ok_and(|file| file.name().is_ok_and(|name| wanted(&name))));
    let file = archive.by_index(index.ok_or("it contains no model")?).map_err(|e| e.to_string())?;
    let mut text = String::new();
    file.take(MAX_UNPACKED).read_to_string(&mut text).map_err(|e| e.to_string())?;
    Ok(text)
}

fn parse(text: &str) -> Result<Document<'_>, String> {
    let options = ParsingOptions { allow_dtd: false, ..ParsingOptions::default() };
    Document::parse_with_options(text, options).map_err(|e| e.to_string())
}

fn elements<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |child| child.is_element() && child.tag_name().name() == name)
}

fn element<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> Option<Node<'a, 'i>> {
    elements(node, name).next()
}

fn number(node: Node, attribute: &str) -> Option<f64> {
    node.attribute(attribute)?.trim().parse().ok()
}

/// Millimetres per unit.
fn unit_scale(unit: Option<&str>) -> f64 {
    match unit {
        Some("micron") => 0.001,
        Some("centimeter") => 10.0,
        Some("inch") => 25.4,
        Some("foot" | "feet") => 304.8,
        Some("meter") => 1000.0,
        _ => 1.0,
    }
}

fn hex_color(text: &str) -> Option<Color> {
    let digits = text.trim().strip_prefix('#')?;
    let value = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(Color(value << 8 | 0xff)),
        8 => Some(Color(value)),
        _ => None,
    }
}

pub(super) fn read_3mf(data: &[u8]) -> Result<Mesh, String> {
    let text = unzip(data, |name| name.to_ascii_lowercase().ends_with(".model"))?;
    let document = parse(&text)?;
    let model = document.root_element();
    let resources = element(model, "resources").ok_or("it has no resources")?;
    let mut package = Package::default();
    for group in resources.children().filter(Node::is_element) {
        let attribute = match group.tag_name().name() {
            "basematerials" => "displaycolor",
            "colorgroup" => "color",
            _ => continue,
        };
        let colors = group.children().filter(Node::is_element);
        let colors = colors.map(|c| c.attribute(attribute).and_then(hex_color).unwrap_or_default()).collect();
        package.colors.insert(group.attribute("id").unwrap_or_default(), colors);
    }
    package.objects = elements(resources, "object").filter_map(|o| Some((o.attribute("id")?, o))).collect();

    let mut mesh = Mesh::default();
    let items = element(model, "build").into_iter().flat_map(|build| elements(build, "item"));
    for item in items {
        let mut part = package.object(item.attribute("objectid").unwrap_or_default(), 0)?;
        part.transform(&transform(item));
        mesh.append(&part);
    }
    let scale = unit_scale(model.attribute("unit"));
    mesh.vertices.iter_mut().flatten().for_each(|x| *x *= scale);
    if mesh.is_empty() { Err("it contains no triangles".into()) } else { Ok(mesh) }
}

#[derive(Default)]
struct Package<'a, 'i> {
    objects: FxHashMap<&'a str, Node<'a, 'i>>,
    colors: FxHashMap<&'a str, Vec<Color>>,
    components: Cell<usize>,
}

impl Package<'_, '_> {
    fn object(&self, id: &str, depth: usize) -> Result<Mesh, String> {
        if depth > MAX_NESTING {
            return Err("its components are nested too deeply".into());
        }
        let object = *self.objects.get(id).ok_or("it refers to a missing object")?;
        let mut result = Mesh::default();
        for component in element(object, "components").into_iter().flat_map(|c| elements(c, "component")) {
            let mut part = self.object(component.attribute("objectid").unwrap_or_default(), depth + 1)?;
            part.transform(&transform(component));
            result.append(&part);
            self.components.set(self.components.get() + 1);
            if self.components.get() > MAX_COMPONENTS || result.triangles.len() > MAX_TRIANGLES {
                return Err("it is too large".into());
            }
        }
        if let Some(mesh) = element(object, "mesh") {
            result.append(&self.mesh(object, mesh)?);
        }
        Ok(result)
    }

    fn mesh(&self, object: Node, node: Node) -> Result<Mesh, String> {
        let color = |group: Option<&str>, index: Option<&str>| {
            self.colors.get(group?)?.get(index?.parse::<usize>().ok()?).copied()
        };
        let default = color(object.attribute("pid"), object.attribute("pindex")).unwrap_or_default();
        let mut mesh = Mesh::default();
        for vertex in element(node, "vertices").into_iter().flat_map(|v| elements(v, "vertex")) {
            let at = |axis| number(vertex, axis).ok_or("a vertex has no coordinates");
            mesh.vertices.push([at("x")?, at("y")?, at("z")?]);
        }
        for triangle in element(node, "triangles").into_iter().flat_map(|t| elements(t, "triangle")) {
            let corner = |name| {
                let index = triangle.attribute(name).and_then(|v| v.parse::<u32>().ok());
                index.filter(|i| (*i as usize) < mesh.vertices.len()).ok_or("a triangle refers to a missing vertex")
            };
            mesh.triangles.push([corner("v1")?, corner("v2")?, corner("v3")?]);
            let group = triangle.attribute("pid").or(object.attribute("pid"));
            mesh.colors.push(color(group, triangle.attribute("p1")).unwrap_or(default));
        }
        Ok(mesh)
    }
}

/// 3MF stores twelve numbers, column by column.
fn transform(node: Node) -> Matrix {
    let mut matrix = IDENTITY;
    if let Some(text) = node.attribute("transform") {
        for (i, value) in text.split_whitespace().take(12).enumerate() {
            matrix[i % 3][i / 3] = value.parse().unwrap_or(matrix[i % 3][i / 3]);
        }
    }
    matrix
}

pub(super) fn read_amf(data: &[u8]) -> Result<Mesh, String> {
    let text = if data.starts_with(b"PK") {
        unzip(data, |name| name.to_ascii_lowercase().ends_with(".amf"))?
    } else {
        String::from_utf8_lossy(data).into_owned()
    };
    let document = parse(&text)?;
    let root = document.root_element();
    let mut result = Mesh::default();
    for node in elements(root, "object").flat_map(|object| elements(object, "mesh")) {
        let mut mesh = Mesh::default();
        for vertex in element(node, "vertices").into_iter().flat_map(|v| elements(v, "vertex")) {
            let coordinates = element(vertex, "coordinates").ok_or("a vertex has no coordinates")?;
            let at = |axis| {
                let text = element(coordinates, axis).and_then(|n| n.text());
                text.and_then(|t| t.trim().parse::<f64>().ok()).ok_or("a vertex has no coordinates")
            };
            mesh.vertices.push([at("x")?, at("y")?, at("z")?]);
        }
        for triangle in elements(node, "volume").flat_map(|volume| elements(volume, "triangle")) {
            let corner = |name| {
                let index = element(triangle, name).and_then(|n| n.text()).and_then(|t| t.trim().parse::<u32>().ok());
                index.filter(|i| (*i as usize) < mesh.vertices.len()).ok_or("a triangle refers to a missing vertex")
            };
            mesh.triangles.push([corner("v1")?, corner("v2")?, corner("v3")?]);
        }
        mesh.colors.resize(mesh.triangles.len(), Color::NONE);
        result.append(&mesh);
    }
    let scale = unit_scale(root.attribute("unit"));
    result.vertices.iter_mut().flatten().for_each(|x| *x *= scale);
    if result.is_empty() { Err("it contains no triangles".into()) } else { Ok(result) }
}
