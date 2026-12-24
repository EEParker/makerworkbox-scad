//! Surfaces that have nothing below them to be printed on.

use crate::surface::{BED, DOWN, NONE, Surface, touching};
use crate::{Finding, Kind, Settings, Severity, each, mm, spread};
use scad_geom::{Point3, dot, sub};

type Point2 = [f64; 2];

/// A point of an overhang.
struct Place {
    length: f64,
    at: Point3,
    triangle: u32,
}

/// Longest bridge that prints well with good cooling, in millimetres.
const LONG_BRIDGE: f64 = 25.0;
/// Shortest bridge worth a remark, in widths of the nozzle.
const SHORT_BRIDGE: f64 = 10.0;
/// Shortest overhang worth a remark, in widths of the nozzle.
const SHORT_OVERHANG: f64 = 2.0;
/// Longest overhang that usually holds without support, in widths of the nozzle.
const SMALL_OVERHANG: f64 = 4.0;
/// Slopes that are steeper than the limit by up to this many degrees come out rough, but they hold.
const SLIGHT: f64 = 10.0;
/// Limits the work for one overhang: points looked at times edges around it.
const MAX_WORK: usize = 2_000_000;

/// An edge of an overhang.
struct Edge {
    from: Point3,
    to: Point3,
    /// The surface goes down from here, or it is on the bed.
    holds: bool,
}

pub fn overhangs(surface: &Surface, settings: &Settings, bed: f64) -> Vec<Finding> {
    // Allows for rounding, because slopes of exactly the limit are common.
    let steepest = -(settings.angle + 0.1).to_radians().sin();
    let level = |triangle: u32| {
        let part = surface.parts.get(surface.part_of[triangle as usize] as usize);
        // What floats is reported as such. Its underside would be one more finding about the same.
        BED + bed + part.map_or(0.0, |part| part.floats)
    };
    let lies = |triangle: u32| surface.corners(triangle).iter().all(|point| point[2] <= level(triangle));
    let hangs = |triangle: u32| surface.normals[triangle as usize][2] < steepest && !lies(triangle);
    let triangles: Vec<u32> = (0..surface.normals.len() as u32).filter(|t| hangs(*t)).collect();
    let mesh = surface.mesh;
    let regions = touching(&triangles, |t| mesh.triangles[t as usize], mesh.vertices.len(), std::iter::empty());
    let describe = |region: &Vec<usize>| {
        let region: Vec<u32> = region.iter().map(|&position| triangles[position]).collect();
        let mut edges = Vec::new();
        for &triangle in &region {
            let corners = surface.corners(triangle);
            let low = level(triangle);
            for (side, neighbour) in surface.neighbours[triangle as usize].into_iter().enumerate() {
                let (from, to) = (corners[side], corners[(side + 1) % 3]);
                let is_low = from[2] <= low && to[2] <= low;
                if is_low || neighbour == NONE || !hangs(neighbour) {
                    let middle = [0, 1, 2].map(|axis| (from[axis] + to[axis]) / 2.0);
                    let holds =
                        is_low || goes_down(surface, neighbour, from, to) || surface.is_covered(middle, triangle);
                    edges.push(Edge { from, to, holds });
                } else if from[2] <= low {
                    edges.push(Edge { from, to: from, holds: true });
                }
            }
        }
        describe(surface, region, &edges, settings)
    };
    each(&regions, surface.cancelled, describe)
}

/// Whether a triangle leads down from its edge between `from` and `to`.
fn goes_down(surface: &Surface, triangle: u32, from: Point3, to: Point3) -> bool {
    if triangle == NONE {
        return false;
    }
    let edge = sub(to, from);
    let across = |corner: &Point3| {
        let way = sub(*corner, from);
        let along = dot(way, edge) / dot(edge, edge);
        [0, 1, 2].map(|axis| way[axis] - along * edge[axis])
    };
    let ways = surface.corners(triangle).map(|corner| across(&corner));
    let away = ways.into_iter().max_by(|a, b| dot(*a, *a).total_cmp(&dot(*b, *b))).unwrap_or_default();
    away[2] < -1e-6 * dot(away, away).sqrt()
}

fn describe(surface: &Surface, triangles: Vec<u32>, edges: &[Edge], settings: &Settings) -> Option<Finding> {
    let bounds = surface.bounds(triangles.iter().copied())?;
    let shadow = |t: u32| surface.areas[t as usize] * -surface.normals[t as usize][2];
    let count = (MAX_WORK / edges.len().max(1)).clamp(16, 256);
    let spacing = triangles.iter().map(|&t| shadow(t)).sum::<f64>() / count as f64;

    // Inside an overhang nothing rises faster than this, seen from above.
    let slope = 1.0 / settings.angle.to_radians().tan();
    // Points that nothing on the other side helps with their distance from a support, and bridges with their length.
    let (mut free, mut bridges): (Vec<Place>, Vec<Place>) = Default::default();
    // Starts half way, so that small overhangs get a point too.
    let mut due = spacing / 2.0;
    for &triangle in &triangles {
        due += shadow(triangle);
        let points = (due / spacing) as usize;
        if points == 0 {
            continue;
        }
        due -= points as f64 * spacing;
        for at in spread(surface.corners(triangle), points) {
            // Close to what is below, the plastic lands on it.
            let mut below = surface.bvh.hits(at, DOWN, settings.nozzle).into_iter();
            if below.any(|hit| hit.triangle != triangle) || surface.is_covered(at, triangle) {
                continue;
            }
            let (reach, towards) = nearest(edges, at, slope);
            match shortest_bridge(edges, at, towards, slope) {
                Some(length) => bridges.push(Place { length, at, triangle }),
                None => free.push(Place { length: reach, at, triangle }),
            }
        }
    }
    // What is next to a bridge is held by it.
    for place in &mut free {
        let from_bridge = |bridge: &Place| (place.at[0] - bridge.at[0]).hypot(place.at[1] - bridge.at[1]);
        place.length = bridges.iter().map(from_bridge).fold(place.length, f64::min);
    }
    let worst = |places: Vec<Place>| {
        let nothing = Place { length: 0.0, at: bounds.min, triangle: triangles[0] };
        places.into_iter().max_by(|a, b| a.length.total_cmp(&b.length)).unwrap_or(nothing)
    };
    let (free, bridge) = (worst(free), worst(bridges));

    let steepest = triangles.iter().map(|&t| -surface.normals[t as usize][2]).fold(0.0, f64::max);
    let angle = steepest.min(1.0).asin().to_degrees();
    let size = bounds.size();
    let overhang = format!("Overhang of {}°", angle.round());
    let reach = (free.length * 10.0).round() / 10.0;
    let span = (bridge.length * 10.0).round() / 10.0;
    let advice = format!("Add a support, or a slope of at most {}°.", mm(settings.angle));
    let is_slight = angle <= settings.angle + SLIGHT;
    let (kind, severity, Place { length, at, triangle }, message) = if free.length == f64::INFINITY {
        if size[0].max(size[1]) < 2.0 * settings.nozzle {
            return None;
        }
        (Kind::Overhang, Severity::Warning, free, "This starts in the air. Add a support below it.".into())
    } else if free.length > SMALL_OVERHANG * settings.nozzle && !is_slight {
        (Kind::Overhang, Severity::Warning, free, format!("{overhang} that reaches {reach} mm out. {advice}"))
    } else if bridge.length > LONG_BRIDGE {
        let message = format!("Bridge of {span} mm, which may sag. Add a support in the middle.");
        (Kind::Bridge, Severity::Warning, bridge, message)
    } else if free.length > SHORT_OVERHANG * settings.nozzle {
        let message =
            format!("{overhang}, {reach} mm out. It usually prints, but is rough below. Turn the part to avoid it.");
        (Kind::Overhang, Severity::Note, free, message)
    } else if bridge.length > SHORT_BRIDGE * settings.nozzle {
        let message = format!("Bridge of {span} mm. It usually prints without support. Cool it well.");
        (Kind::Bridge, Severity::Note, bridge, message)
    } else {
        return None;
    };
    let facing = surface.normals[triangle as usize];
    let value = if kind == Kind::Bridge { length } else { angle };
    Some(Finding { kind, severity, message, position: at, min: bounds.min, max: bounds.max, facing, value, triangles })
}

/// Distance to the nearest support seen from above, and the direction of it.
fn nearest(edges: &[Edge], at: Point3, slope: f64) -> (f64, Point2) {
    let mut best = (f64::INFINITY, [1.0, 0.0]);
    for Edge { from, to, .. } in edges.iter().filter(|edge| edge.holds) {
        let (edge, way) = ([to[0] - from[0], to[1] - from[1]], [at[0] - from[0], at[1] - from[1]]);
        let squared = edge[0] * edge[0] + edge[1] * edge[1];
        let along = if squared > 0.0 { ((way[0] * edge[0] + way[1] * edge[1]) / squared).clamp(0.0, 1.0) } else { 0.0 };
        let towards = [along * edge[0] - way[0], along * edge[1] - way[1]];
        // The way along the surface, which may be a spiral, is at least this long.
        let height = at[2] - from[2] - along * (to[2] - from[2]);
        let distance = towards[0].hypot(towards[1]).max((height - BED) / slope);
        // Something above does not hold what is below it.
        if height >= -BED && distance < best.0 {
            best = (distance, towards);
        }
    }
    best
}

/// The shortest straight line over a point that has a support at both ends, seen from above.
fn shortest_bridge(edges: &[Edge], at: Point3, towards: Point2, slope: f64) -> Option<f64> {
    const DIRECTIONS: usize = 12;
    let fixed = (0..DIRECTIONS).map(|i| (i as f64 * std::f64::consts::PI / DIRECTIONS as f64).sin_cos());
    let direct = towards[1].atan2(towards[0]).sin_cos();
    let mut best: Option<f64> = None;
    for (y, x) in fixed.chain([direct]) {
        // The nearest edge on each side, and whether it holds.
        let mut ends = [(f64::INFINITY, false); 2];
        for Edge { from, to, holds } in edges {
            let (p, q) = ([from[0] - at[0], from[1] - at[1]], [to[0] - at[0], to[1] - at[1]]);
            let (left, right) = (x * p[1] - y * p[0], x * q[1] - y * q[0]);
            if (left > 0.0) == (right > 0.0) {
                continue;
            }
            let share = left / (left - right);
            let distance = [0, 1].map(|axis| p[axis] + share * (q[axis] - p[axis]));
            let distance = distance[0] * x + distance[1] * y;
            let height = at[2] - from[2] - share * (to[2] - from[2]);
            let end = &mut ends[usize::from(distance < 0.0)];
            // Leaves out the other turns of a spiral.
            if distance.abs() < end.0 && height.abs() <= distance.abs() * slope + BED {
                *end = (distance.abs(), *holds && height >= -BED);
            }
        }
        if ends.iter().all(|(_, holds)| *holds) {
            let length = ends[0].0 + ends[1].0;
            best = Some(best.map_or(length, |best| best.min(length)));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bridge_needs_a_support_on_both_sides() {
        let edge = |from, to, holds| Edge { from, to, holds };
        let (a, b, c, d) = ([0.0, 0.0, 5.0], [10.0, 0.0, 5.0], [10.0, 4.0, 5.0], [0.0, 4.0, 5.0]);
        let ceiling = |right| [edge(a, b, false), edge(b, c, right), edge(c, d, false), edge(d, a, true)];
        let at = [3.0, 1.0, 5.0];
        let (reach, towards) = nearest(&ceiling(true), at, 1.0);
        assert_eq!((reach, towards), (3.0, [-3.0, 0.0]));
        assert!((shortest_bridge(&ceiling(true), at, towards, 1.0).unwrap() - 10.0).abs() < 1e-9);
        assert_eq!(shortest_bridge(&ceiling(false), at, towards, 1.0), None);
    }
}
