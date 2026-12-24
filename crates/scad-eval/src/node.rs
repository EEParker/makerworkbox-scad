//! The tree of geometry operations that evaluation produces.

use crate::curve::Curve;
use crate::edges::EdgeBlend;
use scad_syntax::Span;
pub use scad_syntax::ast::Modifiers;
use std::sync::Arc;

/// Radii below this count as zero when choosing a number of fragments.
const TINY_RADIUS: f64 = 1.0 / 1_048_576.0;

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub kind: NodeKind,
    pub children: Vec<Node>,
    pub modifiers: Modifiers,
    /// The module call that created the node.
    pub span: Span,
}

/// Rows of a 4x4 transformation matrix.
pub type Matrix = [[f64; 4]; 4];

pub const IDENTITY: Matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

#[derive(Clone, Debug, Default, PartialEq)]
pub enum NodeKind {
    /// Implicit union: `group()` and calls of user modules.
    #[default]
    Group,
    /// Implicit union made by `if`, `for`, `let` and similar. Without children it counts as absent,
    /// while an empty `Group` empties an `intersection()` that contains it.
    Flow,
    Union,
    Difference,
    Intersection,
    Hull,
    Fill,
    Minkowski {
        convexity: f64,
    },
    Transform(Matrix),
    /// Negative components mean "no colour given".
    Color([f64; 4]),
    Render {
        convexity: f64,
    },
    Resize {
        size: [f64; 3],
        auto: [bool; 3],
        convexity: f64,
    },
    Offset(Offset),
    EdgeBlend(EdgeBlend),
    Projection {
        cut: bool,
        convexity: f64,
    },
    LinearExtrude(LinearExtrude),
    RotateExtrude(RotateExtrude),
    Cube {
        size: [f64; 3],
        center: bool,
    },
    Sphere {
        radius: f64,
        fragments: Fragments,
    },
    Cylinder {
        height: f64,
        radius1: f64,
        radius2: f64,
        center: bool,
        fragments: Fragments,
    },
    Polyhedron {
        points: Vec<[f64; 3]>,
        faces: Vec<Vec<usize>>,
        convexity: f64,
    },
    Square {
        size: [f64; 2],
        center: bool,
    },
    Circle {
        radius: f64,
        fragments: Fragments,
    },
    Polygon {
        points: Vec<[f64; 2]>,
        paths: Option<Vec<Vec<usize>>>,
        convexity: f64,
    },
    /// What `sketch()` found. Each curve of an outline starts where the one before it ends. Outer
    /// outlines run counter-clockwise, holes clockwise, and none of them touch each other.
    Sketch {
        outlines: Vec<Vec<Curve>>,
        fragments: Fragments,
    },
    Text(TextParams),
    Import(ImportParams),
    Surface {
        file: FileRef,
        center: bool,
        invert: bool,
    },
}

/// `$fn`, `$fa` and `$fs` as they were when the node was created.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fragments {
    pub count: f64,
    pub angle: f64,
    pub size: f64,
}

impl Fragments {
    /// The number of segments of a full circle with this radius.
    pub fn segments(&self, radius: f64) -> usize {
        if radius < TINY_RADIUS || !self.count.is_finite() {
            return 3;
        }
        if self.count > 0.0 {
            return (self.count.ceil() as usize).max(3);
        }
        (360.0 / self.angle).min(radius * std::f64::consts::TAU / self.size).max(5.0).ceil() as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Offset {
    Round { radius: f64, fragments: Fragments },
    Delta { delta: f64, chamfer: bool, fragments: Fragments },
}

#[derive(Clone, Debug, PartialEq)]
pub struct LinearExtrude {
    pub height: f64,
    /// Unit direction when `v` was given.
    pub direction: Option<[f64; 3]>,
    pub center: bool,
    pub twist: f64,
    pub scale: [f64; 2],
    pub slices: Option<f64>,
    pub segments: Option<f64>,
    pub convexity: Option<f64>,
    pub fragments: Fragments,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RotateExtrude {
    pub angle: f64,
    pub start: f64,
    pub convexity: f64,
    pub fragments: Fragments,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextParams {
    pub text: String,
    pub size: f64,
    pub font: String,
    pub spacing: f64,
    pub direction: String,
    pub language: String,
    pub script: String,
    pub halign: String,
    pub valign: String,
    pub fragments: Fragments,
}

/// A file named in the source, with its contents if it could be read.
#[derive(Clone, Debug, PartialEq)]
pub struct FileRef {
    pub path: String,
    pub data: Option<Arc<[u8]>>,
}

impl FileRef {
    /// Lower-case extension without the dot.
    pub fn extension(&self) -> String {
        self.path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImportParams {
    pub file: FileRef,
    pub id: Option<String>,
    pub layer: Option<String>,
    pub origin: [f64; 2],
    pub scale: f64,
    pub dpi: f64,
    pub center: bool,
    pub convexity: f64,
    pub fragments: Fragments,
}
