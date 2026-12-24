use scad_eval::{Curve, EdgeBlend, EdgeChoice, FileRef, Fragments, Node, NodeKind, Offset};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem::discriminant;

/// Identifies the geometry a subtree produces, independent of where it stands in the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Fingerprint(u64, u64);

struct Digest(DefaultHasher, DefaultHasher);

impl Digest {
    fn add(&mut self, value: impl Hash) {
        value.hash(&mut self.0);
        value.hash(&mut self.1);
    }

    fn number(&mut self, value: f64) {
        self.add(value.to_bits());
    }

    fn numbers(&mut self, values: &[f64]) {
        self.add(values.len());
        values.iter().for_each(|value| self.number(*value));
    }

    fn fragments(&mut self, fragments: &Fragments) {
        self.numbers(&[fragments.count, fragments.angle, fragments.size]);
    }

    fn curve(&mut self, curve: &Curve) {
        self.numbers(&curve.from());
        self.numbers(&curve.to());
        if let Curve::Arc { center, radius, clockwise, .. } = curve {
            self.numbers(&[center[0], center[1], *radius]);
            self.add(clockwise);
        }
    }

    fn file(&mut self, file: &FileRef) {
        self.add(&file.path);
        self.add(&file.data);
    }
}

/// Fingerprints of a node and all its descendants.
pub(crate) struct Fingerprints {
    pub own: Fingerprint,
    pub children: Vec<Fingerprints>,
}

pub(crate) fn fingerprint(node: &Node) -> Fingerprints {
    let children: Vec<_> = node.children.iter().map(fingerprint).collect();
    let mut digest = Digest(DefaultHasher::new(), DefaultHasher::new());
    digest.1.write_u8(1);
    digest.add(discriminant(&node.kind));
    describe(&node.kind, &mut digest);
    for (child, print) in node.children.iter().zip(&children) {
        digest.add((print.own, child.modifiers.disable, child.modifiers.background));
    }
    Fingerprints { own: Fingerprint(digest.0.finish(), digest.1.finish()), children }
}

/// Convexity only affects previews in OpenSCAD, so it is left out.
fn describe(kind: &NodeKind, digest: &mut Digest) {
    match kind {
        NodeKind::Group
        | NodeKind::Flow
        | NodeKind::Union
        | NodeKind::Difference
        | NodeKind::Intersection
        | NodeKind::Hull
        | NodeKind::Fill
        | NodeKind::Minkowski { .. }
        | NodeKind::Render { .. } => {}
        NodeKind::Transform(matrix) => matrix.iter().for_each(|row| digest.numbers(row)),
        NodeKind::Color(color) => digest.numbers(color),
        NodeKind::Resize { size, auto, .. } => {
            digest.numbers(size);
            digest.add(auto);
        }
        NodeKind::Offset(Offset::Round { radius, fragments }) => {
            digest.number(*radius);
            digest.fragments(fragments);
        }
        NodeKind::Offset(Offset::Delta { delta, chamfer, fragments }) => {
            digest.add((delta.to_bits(), chamfer));
            digest.fragments(fragments);
        }
        NodeKind::EdgeBlend(EdgeBlend { form, size, edges, fragments }) => {
            digest.add((form, size.to_bits(), discriminant(edges)));
            match edges {
                EdgeChoice::All => {}
                EdgeChoice::Rule { text, .. } => digest.add(text),
                EdgeChoice::Nearest(points) => points.iter().for_each(|point| digest.numbers(point)),
            }
            digest.fragments(fragments);
        }
        NodeKind::Projection { cut, .. } => digest.add(cut),
        NodeKind::LinearExtrude(extrude) => {
            digest.numbers(&[extrude.height, extrude.twist, extrude.scale[0], extrude.scale[1]]);
            digest.numbers(extrude.direction.as_ref().map_or(&[], |d| d));
            digest.add((extrude.center, extrude.slices.map(f64::to_bits), extrude.segments.map(f64::to_bits)));
            digest.fragments(&extrude.fragments);
        }
        NodeKind::RotateExtrude(extrude) => {
            digest.numbers(&[extrude.angle, extrude.start]);
            digest.fragments(&extrude.fragments);
        }
        NodeKind::Cube { size, center } => {
            digest.numbers(size);
            digest.add(center);
        }
        NodeKind::Sphere { radius, fragments } | NodeKind::Circle { radius, fragments } => {
            digest.number(*radius);
            digest.fragments(fragments);
        }
        NodeKind::Cylinder { height, radius1, radius2, center, fragments } => {
            digest.numbers(&[*height, *radius1, *radius2]);
            digest.add(center);
            digest.fragments(fragments);
        }
        NodeKind::Polyhedron { points, faces, .. } => {
            points.iter().for_each(|point| digest.numbers(point));
            digest.add(faces);
        }
        NodeKind::Square { size, center } => {
            digest.numbers(size);
            digest.add(center);
        }
        NodeKind::Polygon { points, paths, .. } => {
            points.iter().for_each(|point| digest.numbers(point));
            digest.add(paths);
        }
        NodeKind::Sketch { outlines, fragments } => {
            for outline in outlines {
                digest.add(outline.len());
                outline.iter().for_each(|curve| digest.curve(curve));
            }
            digest.fragments(fragments);
        }
        NodeKind::Text(text) => {
            digest.numbers(&[text.size, text.spacing]);
            digest.add((&text.text, &text.font, &text.direction, &text.language, &text.script));
            digest.add((&text.halign, &text.valign));
            digest.fragments(&text.fragments);
        }
        NodeKind::Import(import) => {
            digest.file(&import.file);
            digest.add((&import.id, &import.layer, import.center));
            digest.numbers(&[import.origin[0], import.origin[1], import.scale, import.dpi]);
            digest.fragments(&import.fragments);
        }
        NodeKind::Surface { file, center, invert } => {
            digest.file(file);
            digest.add((center, invert));
        }
    }
}
