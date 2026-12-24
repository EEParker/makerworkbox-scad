//! OpenSCAD-compatible modelling engine.
//!
//! [`Engine`] turns a source file into geometry. [`command`] offers the same through OpenSCAD's
//! command-line arguments, for the desktop command line and for programs that embed the WASM build.

pub mod command;
#[cfg(not(target_arch = "wasm32"))]
mod disk;
mod drawing;
mod edit;
mod engine;
#[cfg(not(target_arch = "wasm32"))]
mod installed_fonts;
mod outline;
mod parts;

#[cfg(not(target_arch = "wasm32"))]
pub use disk::{DiskFiles, replace_file};
pub use drawing::{Drawing, Plane, Shape2d};
pub use edit::{Change, Place, TextEdit};
pub use engine::{Engine, Job, LogLine, Outcome, is_step};
pub use outline::Call;
pub use parts::{Handle, Part, Selection};
pub use scad_eval::{
    EdgeForm, FUNCTION_NAMES, FileSource, MODULE_NAMES, MemoryFiles, Message, MessageKind, Node, Options, Program,
    View, join_path, normalize_path, parent_path, to_csg,
};
pub use scad_geom::export::{Format, write_mesh, write_shape};
pub use scad_geom::{
    Bounds, Color, Fonts, Geometry, Mesh, PickedEdge, Rendered, Scene, Shape, effective_root, picture,
};
pub use scad_syntax as syntax;
