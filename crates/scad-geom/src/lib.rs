//! Turns the geometry trees produced by `scad-eval` into meshes and 2D outlines.

mod boolean;
pub mod exact;
pub mod export;
mod extrude;
mod fingerprint;
mod hull;
mod import;
mod mesh;
mod minkowski;
pub mod picture;
mod polyhedron;
mod primitives;
mod render;
mod scene;
mod shape;
mod surface;
mod text;
mod triangulate;

pub use mesh::{Bounds, Color, Mesh, Point3, cross, dot, sub, transform_point};
pub use render::{EdgeGroup, Geometry, PickedEdge, Rendered, Renderer, Step, effective_root};
pub use scene::{Part, Role, Scene};
pub use shape::{BooleanOp, Point2, Shape};
pub use text::Fonts;
