//! Evaluates OpenSCAD programs.
//!
//! [`Session`] loads a file with everything it includes and uses. [`evaluate`] runs the loaded
//! [`Program`] and returns a tree of geometry [`Node`]s plus the messages it produced. This crate
//! does not compute meshes.

mod builtins;
mod color;
mod csg;
mod curve;
mod dxf;
mod edges;
mod files;
mod interpreter;
mod memo;
mod message;
mod modules;
mod named;
mod node;
mod program;
mod scope;
mod sketch;
mod trig;
mod value;

pub use builtins::FUNCTION_NAMES;
pub use color::{color_names, parse_color};
pub use csg::to_csg;
pub use curve::{Curve, MAX_ARC_SEGMENTS, outline_area, outline_corners};
pub use edges::{EdgeBlend, EdgeChoice, EdgeForm, EdgeRule};
pub use files::{FileSource, MemoryFiles, join_path, normalize_path, parent_path};
pub use interpreter::{Evaluation, FontMetrics, Options, TextMeasurer, TextMetrics, View, evaluate};
pub use message::{Message, MessageKind};
pub use modules::MODULE_NAMES;
pub use node::*;
pub use program::{Program, Session, SourceFile};
pub use sketch::sketch_module_names;
pub use trig::{atan2_degrees, cos_degrees, sin_degrees};
