//! Models whose curved surfaces are known exactly.
//!
//! [`crate::Renderer::render_exact`] evaluates a tree with [`crate::Mesh::surfaces`] and
//! [`crate::Shape::curves`] filled in. They pass through all operations, so that the result can be
//! rebuilt from true planes, cylinders, cones, spheres and tori instead of triangles. What has no
//! exact form comes from the usual renderer and stays flat.

mod blend;
mod curves;
mod edges;
mod rebuild;
mod step;
mod surfaces;

pub(crate) use blend::{Cut, Misfit, Progress, Solid};
pub use curves::Curve;
pub(crate) use curves::{Join, as_sides, sketched};
pub use meshbrep::Surface;
pub(crate) use rebuild::Stopped;
pub use step::Step;
pub use surfaces::{Known, Surfaces};
pub(crate) use surfaces::{
    can_extrude, cone_or_cylinder, facets, is_curved, keeps_surfaces, linear_walls, round_walls, sphere,
};
