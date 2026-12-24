//! The exact faces and edges of a solid, from a mesh that knows its surfaces.

use super::surfaces::gap;
use crate::mesh::{Bounds, Mesh, dot, sub};
use meshbrep::spline::Evaluator;
use meshbrep::{Brep, Error, Options, Surface, TaggedMesh, Tolerances};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    sync::Arc,
    sync::atomic::{AtomicBool, Ordering},
    sync::mpsc::{self, RecvTimeoutError},
    time::Duration,
};

/// How far edges may be from their faces, in mm.
pub(super) const TOLERANCE: f64 = 1e-6;

/// The largest error of a fitted surface for each mm of its size.
const FIT: f64 = 3e-8;

/// A run was cancelled.
pub(crate) struct Stopped;

/// Why there is no solid with exact surfaces.
pub(super) struct Failure {
    pub reason: String,
    /// The triangles where it went wrong, if that is known.
    pub triangles: Vec<u32>,
}

impl Failure {
    pub fn new(reason: impl Into<String>) -> Self {
        Self { reason: reason.into(), triangles: Vec::new() }
    }
}

/// Finds the faces and edges of a solid and checks them, also against a finer mesh if there is one.
pub(super) fn rebuild(
    mesh: &Mesh,
    finer: Option<&Mesh>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<Result<Brep, Failure>, Stopped> {
    let surfaces = mesh.surfaces.clone().unwrap_or_default();
    let tagged = TaggedMesh {
        positions: mesh.vertices.clone(),
        triangles: mesh.triangles.clone(),
        triangle_surface: surfaces.of,
        surfaces: surfaces.table.into_iter().map(|known| known.surface).collect(),
    };
    let brep = match reconstruct(&tagged, cancelled) {
        Ok(brep) => brep,
        Err(meshbrep::Failure { error: Error::Stopped, .. }) => return Err(Stopped),
        Err(failure) => {
            return Ok(Err(Failure { reason: failure.error.to_string(), triangles: failure.triangles }));
        }
    };
    let found = meshbrep::validate(&brep, TOLERANCE + fit(&tagged.surfaces));
    if let Some(reason) = found.errors.first() {
        let faces = found.error_faces.iter().map(|&face| &brep.report.face_triangles[face as usize]);
        return Ok(Err(Failure { reason: reason.clone(), triangles: faces.flatten().copied().collect() }));
    }
    if cancelled() {
        return Err(Stopped);
    }
    Ok(match meshbrep::measure(&brep) {
        Err(error) => Err(Failure::new(error.to_string())),
        Ok(measure) if ![Some(mesh), finer].into_iter().flatten().all(|mesh| is_alike(mesh, measure.volume)) => {
            Err(Failure::new("its volume is wrong"))
        }
        Ok(_) => Ok(brep),
    })
}

/// Whether a volume is that of the mesh, apart from what lies between the triangles and the surfaces
/// that they stand for. A solid can be valid and still be the wrong one.
fn is_alike(mesh: &Mesh, volume: f64) -> bool {
    let Some(surfaces) = &mesh.surfaces else { return true };
    let spline = |surface: &Surface| match surface {
        Surface::BSpline(spline) => Evaluator::new(spline).ok(),
        _ => None,
    };
    let splines: Vec<Option<Evaluator>> = surfaces.table.iter().map(|known| spline(&known.surface)).collect();
    let between = mesh.triangles.iter().zip(&surfaces.of).map(|(triangle, &index)| {
        let corners = mesh.corners(*triangle);
        let middle = [0, 1, 2].map(|axis| (corners[0][axis] + corners[1][axis] + corners[2][axis]) / 3.0);
        let gap = match &splines[index as usize] {
            Some(spline) => {
                let [u, v] = spline.project(middle);
                let gap = sub(spline.eval(u, v), middle);
                dot(gap, gap).sqrt()
            }
            None => gap(&surfaces.table[index as usize].surface, middle),
        };
        gap * Mesh::new(corners.to_vec(), vec![[0, 1, 2]]).area()
    });
    (volume - mesh.volume()).abs() <= 2.0 * between.sum::<f64>() + 1e-6 * volume.abs()
}

/// How far the fitted surfaces of a mesh may be from those that they touch. `meshbrep` fits them to
/// a share of their size.
fn fit(surfaces: &[Surface]) -> f64 {
    let size = |surface: &Surface| match surface {
        Surface::BSpline(spline) => {
            Bounds::of(spline.control.iter().flatten().copied()).map_or(0.0, |bounds| bounds.size().iter().sum())
        }
        _ => 0.0,
    };
    surfaces.iter().map(size).fold(0.0, f64::max) * FIT
}

fn options(mesh: &TaggedMesh) -> Options {
    let mut tolerances = Tolerances::default();
    tolerances.surface_fit = tolerances.surface_fit.max(fit(&mesh.surfaces));
    Options { tolerances, ..Options::default() }
}

/// Reconstructs in another thread, so that this one can ask whether to go on.
#[cfg(not(target_arch = "wasm32"))]
fn reconstruct(mesh: &TaggedMesh, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<Brep, meshbrep::Failure> {
    let stop = Arc::new(AtomicBool::new(false));
    let seen = stop.clone();
    let options = Options { should_stop: Some(Arc::new(move || seen.load(Ordering::Relaxed))), ..options(mesh) };
    let (running, done) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        let worker = scope.spawn(move || {
            let _running = running;
            meshbrep::reconstruct_located(mesh, &options)
        });
        while let Err(RecvTimeoutError::Timeout) = done.recv_timeout(Duration::from_millis(20)) {
            if cancelled() {
                stop.store(true, Ordering::Relaxed);
            }
        }
        worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

#[cfg(target_arch = "wasm32")]
fn reconstruct(mesh: &TaggedMesh, _: &(dyn Fn() -> bool + Sync)) -> Result<Brep, meshbrep::Failure> {
    meshbrep::reconstruct_located(mesh, &options(mesh))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_solid_that_is_not_the_mesh_is_refused() {
        let mesh = crate::primitives::cuboid([1.0, 2.0, 3.0], false);
        let mesh = crate::exact::facets(mesh);
        assert!(is_alike(&mesh, 6.0) && !is_alike(&mesh, 6.001));
        let round = crate::exact::sphere(10.0, 32);
        assert!(is_alike(&round, 4188.790) && !is_alike(&round, 4300.0) && !is_alike(&round, 3950.0));
    }
}
