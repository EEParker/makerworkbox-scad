//! Minkowski sums of solids, through hulls wherever one of the two is convex.

use crate::boolean::{NotClosed, boolean, sum_of_pairs};
use crate::extrude::unit_normal;
use crate::hull::hull_3d;
use crate::mesh::{Color, Mesh, Point3, TooLarge, cross, dot, sub};
use crate::shape::BooleanOp;
use rustc_hash::FxHashMap;

/// Largest number of points that may go into one hull, or into all hulls of a sum.
const MAX_HULL_POINTS: usize = 8_000_000;
const MAX_POINTS: usize = 500_000_000;
/// Hulls are joined when they have this many points, so that they do not fill the memory.
const MAX_WAITING: usize = 10_000_000;
/// Dents this deep come from rounding, relative to the size of the solid.
const FLAT: f64 = 1e-9;

/// A connected part of an operand.
enum Part {
    /// The corners. A flattened solid, of which only the points are left, counts as convex too.
    Convex(Vec<Point3>),
    Concave(Mesh),
}

impl Part {
    fn points(&self) -> usize {
        match self {
            Self::Convex(points) => points.len(),
            Self::Concave(mesh) => mesh.vertices.len(),
        }
    }
}

/// A sum that is cancelled is not complete.
pub(crate) fn minkowski(
    a: &Mesh,
    b: &Mesh,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<Result<Mesh, NotClosed>, TooLarge> {
    let (a, b) = (parts(a), parts(b));
    let points = |parts: &[Part]| parts.iter().map(Part::points).sum::<usize>();
    check(points(&a), points(&b), MAX_POINTS)?;
    let mut sums = Vec::new();
    let mut waiting = 0;
    for a in &a {
        for b in &b {
            if cancelled() {
                break;
            }
            let sum = match (a, b) {
                (Part::Convex(a), Part::Convex(b)) => Ok(convex_sum(a, b)?),
                (Part::Concave(solid), Part::Convex(tool)) | (Part::Convex(tool), Part::Concave(solid)) => {
                    sweep(solid, tool, cancelled)?
                }
                (Part::Concave(a), Part::Concave(b)) => sum_of_pairs(a, b),
            };
            match sum {
                Ok(sum) => {
                    waiting += sum.vertices.len();
                    sums.push(sum);
                }
                Err(error) => return Ok(Err(error)),
            }
            if waiting > MAX_WAITING {
                match join(&mut sums) {
                    Ok(sum) => sums = vec![sum],
                    Err(error) => return Ok(Err(error)),
                }
                waiting = 0;
            }
        }
    }
    Ok(join(&mut sums))
}

fn join(solids: &mut Vec<Mesh>) -> Result<Mesh, NotClosed> {
    // A flat sum keeps its points, for a hull around it.
    if solids.len() > 1 && solids.iter().any(|solid| !solid.is_empty()) {
        solids.retain(|solid| !solid.is_empty());
    }
    boolean(BooleanOp::Union, &solids.iter().collect::<Vec<_>>())
}

fn parts(mesh: &Mesh) -> Vec<Part> {
    if mesh.is_empty() {
        return vec![Part::Convex(distinct(mesh.vertices.clone()))];
    }
    if !mesh.is_closed() {
        return vec![Part::Concave(mesh.clone())];
    }
    let mut shells = mesh.components();
    // The surface around a hollow space belongs to the solid that surrounds it.
    if shells.iter().any(|shell| shell.volume() <= 0.0) {
        shells = vec![mesh.clone()];
    }
    shells.into_iter().map(classify).collect()
}

fn classify(mesh: Mesh) -> Part {
    let hull = hull_3d(mesh.vertices.clone());
    let volume = hull.volume();
    if volume > 0.0 && (volume - mesh.volume()).abs() <= 1e-10 * volume && has_no_dents(&mesh) {
        Part::Convex(hull.vertices)
    } else {
        Part::Concave(mesh)
    }
}

/// Whether the surface bends outwards or not at all at each of its edges.
fn has_no_dents(mesh: &Mesh) -> bool {
    let mut opposite: FxHashMap<(u32, u32), u32> = FxHashMap::default();
    for &[a, b, c] in &mesh.triangles {
        opposite.extend([((a, b), c), ((b, c), a), ((c, a), b)]);
    }
    let point = |i: u32| mesh.vertices[i as usize];
    let height = |[a, b, c]: [u32; 3]| {
        let (edge, normal) = (sub(point(b), point(a)), cross(sub(point(b), point(a)), sub(point(c), point(a))));
        (dot(normal, normal) / dot(edge, edge).max(f64::MIN_POSITIVE)).sqrt()
    };
    let allowed = FLAT * extent(mesh);
    mesh.triangles.iter().all(|&[a, b, c]| {
        [[a, b, c], [b, c, a], [c, a, b]].into_iter().all(|[from, to, tip]| {
            let Some(&other) = opposite.get(&(to, from)) else { return false };
            // The plane of a narrow triangle is less exact. The other one sees the same dent.
            height([from, to, tip]) < height([to, from, other])
                || dot(unit_normal([from, to, tip].map(point)), sub(point(other), point(from))) <= allowed
        })
    })
}

fn extent(mesh: &Mesh) -> f64 {
    mesh.bounds().map_or(0.0, |bounds| bounds.size().into_iter().fold(0.0, f64::max))
}

fn distinct(mut points: Vec<Point3>) -> Vec<Point3> {
    points.sort_by(|p, q| p.partial_cmp(q).unwrap_or(std::cmp::Ordering::Equal));
    points.dedup();
    points
}

fn sums(a: &[Point3], b: &[Point3]) -> Vec<Point3> {
    a.iter().flat_map(|p| b.iter().map(|q| std::array::from_fn(|i| p[i] + q[i]))).collect()
}

fn check(points: usize, others: usize, limit: usize) -> Result<(), TooLarge> {
    let count = points as f64 * others as f64;
    if count > limit as f64 { Err(TooLarge(count)) } else { Ok(()) }
}

fn convex_sum(a: &[Point3], b: &[Point3]) -> Result<Mesh, TooLarge> {
    check(a.len(), b.len(), MAX_HULL_POINTS)?;
    let points = sums(a, b);
    let sum = hull_3d(points.clone());
    // Two faces in the same plane are still flat.
    Ok(if sum.is_empty() { Mesh::new(distinct(points), Vec::new()) } else { sum })
}

/// Moves a convex tool along the surface of a solid. Together with the solid itself, placed at one
/// corner of the tool, that is the whole sum.
fn sweep(
    solid: &Mesh,
    tool: &[Point3],
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<Result<Mesh, NotClosed>, TooLarge> {
    let faces = convex_faces(solid);
    check(faces.iter().map(Vec::len).sum(), tool.len(), MAX_POINTS)?;
    let along = |face: &Vec<Point3>| if cancelled() { Mesh::default() } else { hull_3d(sums(face, tool)) };
    let mut moved = solid.clone();
    moved.vertices = sums(&solid.vertices, &tool[..1]);
    moved.paint(Color::NONE);
    let mut parts = vec![moved];
    let points = faces.iter().map(Vec::len).sum::<usize>() * tool.len();
    for faces in faces.chunks((faces.len() / (points / MAX_WAITING + 1)).max(1)) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            use rayon::prelude::*;
            parts.par_extend(faces.par_iter().map(along));
        }
        #[cfg(target_arch = "wasm32")]
        parts.extend(faces.iter().map(along));
        match join(&mut parts) {
            Ok(joined) => parts = vec![joined],
            Err(error) => return Ok(Err(error)),
        }
    }
    Ok(Ok(parts.swap_remove(0)))
}

/// The surface as convex faces, each as its corners. Fewer faces make for fewer hulls.
fn convex_faces(mesh: &Mesh) -> Vec<Vec<Point3>> {
    let allowed = FLAT * extent(mesh);
    let normals: Vec<Point3> = mesh.triangles.iter().map(|t| unit_normal(mesh.corners(*t))).collect();
    let mut loops: Vec<Vec<u32>> = mesh.triangles.iter().map(|t| t.to_vec()).collect();
    // The loop that a triangle became part of.
    let mut owner: Vec<usize> = (0..loops.len()).collect();
    let mut edges: FxHashMap<(u32, u32), usize> = FxHashMap::default();
    for (index, &[a, b, c]) in mesh.triangles.iter().enumerate() {
        edges.extend([((a, b), index), ((b, c), index), ((c, a), index)]);
    }
    for (index, &[a, b, c]) in mesh.triangles.iter().enumerate() {
        for (from, to) in [(a, b), (b, c), (c, a)] {
            let Some(&other) = edges.get(&(to, from)) else { continue };
            let normal = normals[index];
            if from > to || dot(normal, normals[other]) < 1.0 - 1e-12 {
                continue;
            }
            let (first, second) = (find(&mut owner, index), find(&mut owner, other));
            if first == second {
                continue;
            }
            let point = |i: u32| mesh.vertices[i as usize];
            let is_level = |i: &u32| dot(normal, sub(point(*i), point(from))).abs() <= allowed;
            if !loops[first].iter().chain(&loops[second]).all(is_level) {
                continue;
            }
            if let Some(merged) = merge(&loops[first], &loops[second], [from, to], normal, &mesh.vertices) {
                loops[first] = merged;
                loops[second].clear();
                owner[second] = first;
            }
        }
    }
    let corners = |face: &Vec<u32>| face.iter().map(|&i| mesh.vertices[i as usize]).collect();
    loops.iter().filter(|face| !face.is_empty()).map(corners).collect()
}

fn find(owner: &mut [usize], mut index: usize) -> usize {
    while owner[index] != index {
        owner[index] = owner[owner[index]];
        index = owner[index];
    }
    index
}

/// Joins two loops along the edge `from`-`to` of the first one, if the result is convex.
fn merge(a: &[u32], b: &[u32], [from, to]: [u32; 2], normal: Point3, points: &[Point3]) -> Option<Vec<u32>> {
    let starting_at = |face: &[u32], corner: u32| -> Option<Vec<u32>> {
        let start = face.iter().position(|i| *i == corner)?;
        Some(face[start..].iter().chain(&face[..start]).copied().collect())
    };
    // From `to` around the first loop to `from`, then on around the second.
    let mut merged = starting_at(a, to)?;
    let rest = starting_at(b, from)?;
    let rest = &rest[1..rest.len() - 1];
    if rest.iter().any(|corner| merged.contains(corner)) {
        return None;
    }
    let turns_left = |[p, q, r]: [u32; 3]| {
        let [p, q, r] = [p, q, r].map(|i| points[i as usize]);
        dot(cross(sub(q, p), sub(r, q)), normal) >= 0.0
    };
    let is_convex =
        turns_left([merged[merged.len() - 2], from, rest[0]]) && turns_left([rest[rest.len() - 1], to, merged[1]]);
    merged.extend(rest);
    is_convex.then_some(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::cuboid;
    use scad_eval::IDENTITY;

    fn block(size: Point3, at: Point3) -> Mesh {
        let mut mesh = cuboid(size, false);
        let mut matrix = IDENTITY;
        (0..3).for_each(|axis| matrix[axis][3] = at[axis]);
        mesh.transform(&matrix);
        mesh
    }

    fn volume(a: &Mesh, b: &Mesh) -> f64 {
        let sum = minkowski(a, b, &|| false).unwrap().unwrap();
        assert!(sum.is_closed());
        sum.volume()
    }

    #[test]
    fn volumes_are_exact() {
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9 * b, "{a} instead of {b}");
        let tool = block([1.0; 3], [5.0, 0.0, 0.0]);
        let corner = boolean(BooleanOp::Difference, &[&block([10.0, 10.0, 2.0], [0.0; 3]), &block([9.0; 3], [4.0; 3])]);
        near(volume(&corner.unwrap(), &tool), 11.0 * 11.0 * 3.0);
        let step =
            boolean(BooleanOp::Difference, &[&block([10.0, 10.0, 2.0], [0.0; 3]), &block([9.0; 3], [4.0, 4.0, -1.0])])
                .unwrap();
        near(volume(&step, &tool), (11.0 * 11.0 - 6.0 * 6.0) * 3.0);
        near(volume(&tool, &step), (11.0 * 11.0 - 6.0 * 6.0) * 3.0);
        // A hollow space gets smaller, two pieces both grow.
        let hollow =
            boolean(BooleanOp::Difference, &[&block([10.0; 3], [0.0; 3]), &block([6.0; 3], [2.0; 3])]).unwrap();
        near(volume(&hollow, &tool), 1331.0 - 125.0);
        let mut pieces = block([1.0; 3], [0.0; 3]);
        pieces.append(&block([1.0; 3], [9.0; 3]));
        near(volume(&pieces, &tool), 16.0);
        near(volume(&pieces, &pieces), 8.0 * 3.0);
        near(volume(&step, &step), (20.0 * 8.0 * 2.0 - 8.0 * 8.0 + 6.0 * 6.0) * 4.0);
    }

    #[test]
    fn small_dents_in_large_solids_remain() {
        let tool = block([1.0; 3], [0.0; 3]);
        let large = block([10_000.0; 3], [0.0; 3]);
        let cavity = boolean(BooleanOp::Difference, &[&large, &block([2.0; 3], [5000.0; 3])]).unwrap();
        assert_eq!(minkowski(&cavity, &tool, &|| false).unwrap().unwrap().components().len(), 2);
        let notch = boolean(BooleanOp::Difference, &[&large, &block([2.0; 3], [5000.0, 5000.0, 9998.0])]).unwrap();
        assert!(matches!(classify(notch), Part::Concave(_)));
        assert!(matches!(classify(large), Part::Convex(_)));
    }

    #[test]
    fn many_small_solids_stay_within_the_limits() {
        let mut row = Mesh::default();
        (0..10_000).for_each(|i| row.append(&block([1.0; 3], [3.0 * f64::from(i), 0.0, 0.0])));
        assert!(minkowski(&row, &row, &|| false).is_err());
    }

    #[test]
    fn faces_are_merged_while_they_stay_convex() {
        assert_eq!(convex_faces(&block([1.0, 2.0, 3.0], [0.0; 3])).len(), 6);
    }
}
