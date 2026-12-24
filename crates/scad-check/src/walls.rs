//! Walls that are too thin to print.
//!
//! The thickness at a point is the way through the solid along the normal, if the surface on the
//! other side is nearly parallel. That leaves out everything that ends in an edge or a point: the
//! inside of a chamfer or the tip of a cone is thin too, but it is not a wall.

use crate::surface::{NONE, Surface, touching};
use crate::{Finding, Kind, Settings, Severity, each, mm, spread};
use scad_geom::{Bounds, Point3, dot};

/// Cosine of the largest angle between the two sides of a wall, about 11°.
const PARALLEL: f64 = 0.98;
/// Cosine of an angle that comes from rounding and coarse curves only, about 2.5°. Sides that meet
/// in a corner at more than this form a tip.
const NOT_A_TIP: f64 = 0.999;
/// Curves made of straight pieces are a little thinner than their radius says.
const TOLERANCE: f64 = 0.98;
/// Smallest area of a wall, both sides together, in squares as wide as the thinnest wall.
const SMALLEST: f64 = 9.0;
/// Limits the work for large models.
const MAX_POINTS: f64 = 200_000.0;

/// The thin places of one triangle.
struct Thin {
    triangle: u32,
    thickness: f64,
    at: Point3,
    area: f64,
    /// Triangles on the other side.
    behind: Vec<u32>,
    bounds: Bounds,
}

/// The thickness that is needed. Lying flat, layers count and not lines, and those are half as high.
fn needed(normal: Point3, settings: &Settings) -> f64 {
    if normal[2].abs() > 0.7072 { settings.wall() / 2.0 } else { settings.wall() }
}

pub fn thin_walls(surface: &Surface, settings: &Settings) -> Vec<Finding> {
    let spacing = (2.0 * settings.wall()).max((surface.areas.iter().sum::<f64>() / MAX_POINTS).sqrt());
    let all: Vec<u32> = (0..surface.areas.len() as u32).collect();
    let thin: Vec<Thin> = each(&all, surface.cancelled, |&triangle| look_through(surface, triangle, spacing, settings));

    let triangles: Vec<u32> = thin.iter().map(|thin| thin.triangle).collect();
    let mut position_of = vec![NONE; all.len()];
    triangles.iter().enumerate().for_each(|(position, &t)| position_of[t as usize] = position as u32);
    let pairs = thin.iter().enumerate().flat_map(|(position, thin)| {
        let behind = thin.behind.iter().map(|t| position_of[*t as usize]).filter(|other| *other != NONE);
        behind.map(move |other| (position as u32, other))
    });
    let mesh = surface.mesh;
    let regions = touching(&triangles, |t| mesh.triangles[t as usize], mesh.vertices.len(), pairs);
    regions.iter().filter_map(|region| describe(surface, region.iter().map(|&i| &thin[i]), settings)).collect()
}

fn look_through(surface: &Surface, triangle: u32, spacing: f64, settings: &Settings) -> Option<Thin> {
    let normal = surface.normals[triangle as usize];
    let area = surface.areas[triangle as usize];
    if area == 0.0 {
        return None;
    }
    let limit = needed(normal, settings) * TOLERANCE;
    let inwards = normal.map(|x| -x);
    let corners = surface.corners(triangle);
    let count = (area / (spacing * spacing)).ceil() as usize;
    let mut result: Option<Thin> = None;
    let mut found = 0;
    for at in spread(corners, count) {
        let Some((thickness, behind)) = thickness(surface, triangle, at, inwards, limit) else { continue };
        found += 1;
        let thin = result.get_or_insert_with(|| Thin {
            triangle,
            thickness,
            at,
            area: 0.0,
            behind: Vec::new(),
            bounds: Bounds { min: at, max: at },
        });
        if thickness < thin.thickness {
            (thin.thickness, thin.at) = (thickness, at);
        }
        if !thin.behind.contains(&behind) {
            thin.behind.push(behind);
        }
        thin.bounds = Bounds::of([thin.bounds.min, thin.bounds.max, at])?;
    }
    // The thin place reaches about half way to the next point that was looked at.
    let whole = Bounds::of(corners)?;
    let around = if found as usize == count { f64::INFINITY } else { spacing / 2.0 };
    if let Some(Thin { bounds, area: thin_area, .. }) = &mut result {
        *thin_area = area * f64::from(found) / count as f64;
        for axis in 0..3 {
            bounds.min[axis] = (bounds.min[axis] - around).max(whole.min[axis]);
            bounds.max[axis] = (bounds.max[axis] + around).min(whole.max[axis]);
        }
    }
    result
}

/// The way through the solid if it is shorter than `limit`, and the triangle where it ends.
fn thickness(surface: &Surface, triangle: u32, at: Point3, inwards: Point3, limit: f64) -> Option<(f64, u32)> {
    let mut hits = surface.bvh.hits(at, inwards, limit);
    // Shells that touch have two surfaces in the same place.
    hits.retain(|hit| hit.triangle != triangle && hit.distance > 1e-6);
    hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    let mut depth = 1;
    let end = hits.iter().find(|hit| {
        depth += if hit.leaves { -1 } else { 1 };
        depth == 0
    })?;
    let parallel = dot(surface.normals[end.triangle as usize], inwards);
    let share_corner = || {
        let other = surface.mesh.triangles[end.triangle as usize];
        surface.mesh.triangles[triangle as usize].iter().any(|vertex| other.contains(vertex))
    };
    if parallel < PARALLEL || (parallel < NOT_A_TIP && share_corner()) {
        return None;
    }
    (!surface.is_covered(at, triangle)).then_some((end.distance, end.triangle))
}

fn describe<'a>(
    surface: &Surface,
    region: impl Iterator<Item = &'a Thin> + Clone,
    settings: &Settings,
) -> Option<Finding> {
    // A wall that may be left out is worse than a floor of too few layers.
    let rank = |thin: &Thin| {
        let needed = needed(surface.normals[thin.triangle as usize], settings);
        let may_be_left_out = needed == settings.wall() && thin.thickness < settings.nozzle * TOLERANCE;
        (!may_be_left_out, thin.thickness / needed)
    };
    let worst = region.clone().min_by(|a, b| {
        let (a, b) = (rank(a), rank(b));
        a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
    })?;
    let bounds = Bounds::of(region.clone().flat_map(|thin| [thin.bounds.min, thin.bounds.max]))?;
    // Smaller ones are dots and the ends of letters, which nobody would call a wall.
    if region.clone().map(|thin| thin.area).sum::<f64>() < SMALLEST * settings.wall().powi(2) {
        return None;
    }
    let facing = surface.normals[worst.triangle as usize];
    let needed = needed(facing, settings);
    let is_flat = needed < settings.wall();
    let thickness = mm(worst.thickness);
    let (severity, message) = if is_flat {
        let message =
            format!("Only {thickness} mm thick, which is one or two layers. Make it at least {} mm thick.", mm(needed));
        (Severity::Warning, message)
    } else if worst.thickness < settings.nozzle * TOLERANCE {
        let nozzle = mm(settings.nozzle);
        let message = format!(
            "Wall of {thickness} mm, thinner than the {nozzle} mm nozzle. It may be left out. Make it at least {} mm thick.",
            mm(needed)
        );
        (Severity::Error, message)
    } else {
        (Severity::Warning, format!("Wall of {thickness} mm, which is weak. Make it at least {} mm thick.", mm(needed)))
    };
    Some(Finding {
        kind: Kind::ThinWall,
        severity,
        message,
        position: worst.at,
        min: bounds.min,
        max: bounds.max,
        facing,
        value: worst.thickness,
        triangles: region.map(|thin| thin.triangle).collect(),
    })
}
