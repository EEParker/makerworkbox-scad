//! Convex hulls with exact orientation tests, so that coplanar and collinear input is safe.

use crate::mesh::{Mesh, Point3, cross, dot, sub};
use crate::shape::{Point2, Shape};
use robust::{Coord, Coord3D, orient2d, orient3d};
use rustc_hash::FxHashMap;

pub(crate) fn hull_2d(points: impl IntoIterator<Item = Point2>) -> Shape {
    let mut points: Vec<Point2> = points.into_iter().collect();
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup();
    if points.len() < 3 {
        return Shape::default();
    }
    let coord = |p: Point2| Coord { x: p[0], y: p[1] };
    let half = |points: &mut dyn Iterator<Item = Point2>| {
        let mut chain: Vec<Point2> = Vec::new();
        for point in points {
            while let [.., a, b] = chain[..]
                && orient2d(coord(a), coord(b), coord(point)) <= 0.0
            {
                chain.pop();
            }
            chain.push(point);
        }
        chain.pop();
        chain
    };
    let mut outline = half(&mut points.iter().copied());
    outline.extend(half(&mut points.iter().rev().copied()));
    if outline.len() < 3 { Shape::default() } else { Shape { outlines: vec![outline], ..Shape::default() } }
}

struct Face {
    corners: [u32; 3],
    /// Points in front of this face that are not yet part of the hull.
    outside: Vec<u32>,
    normal: Point3,
    alive: bool,
}

/// Positive when `point` lies strictly in front of the face, on the side its normal points to.
fn in_front(points: &[Point3], [a, b, c]: [u32; 3], point: Point3) -> bool {
    let coord = |p: Point3| Coord3D { x: p[0], y: p[1], z: p[2] };
    let at = |i: u32| coord(points[i as usize]);
    orient3d(at(a), at(b), at(c), coord(point)) < 0.0
}

/// Quickhull. Returns an empty mesh when all points lie in one plane.
pub(crate) fn hull_3d(mut points: Vec<Point3>) -> Mesh {
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).then(a[2].total_cmp(&b[2])));
    points.dedup();
    let Some(start) = initial_tetrahedron(&points) else { return Mesh::default() };

    let mut faces: Vec<Face> = Vec::new();
    // Directed edge to the face that contains it.
    let mut edges: FxHashMap<(u32, u32), usize> = FxHashMap::default();
    let add = |faces: &mut Vec<Face>, edges: &mut FxHashMap<(u32, u32), usize>, corners: [u32; 3]| {
        let [a, b, c] = corners;
        let [pa, pb, pc] = corners.map(|i| points[i as usize]);
        edges.extend([((a, b), faces.len()), ((b, c), faces.len()), ((c, a), faces.len())]);
        faces.push(Face { corners, outside: Vec::new(), normal: cross(sub(pb, pa), sub(pc, pa)), alive: true });
        faces.len() - 1
    };
    let [a, b, c, d] = start;
    for corners in [[a, b, c], [a, d, b], [b, d, c], [c, d, a]] {
        add(&mut faces, &mut edges, corners);
    }
    for index in (0..points.len() as u32).filter(|i| !start.contains(i)) {
        if let Some(face) = faces.iter_mut().find(|face| in_front(&points, face.corners, points[index as usize])) {
            face.outside.push(index);
        }
    }

    let mut pending: Vec<usize> = (0..faces.len()).collect();
    while let Some(index) = pending.pop() {
        if !faces[index].alive || faces[index].outside.is_empty() {
            continue;
        }
        let face = &faces[index];
        let height = |i: &u32| dot(face.normal, points[*i as usize]);
        let Some(&apex) = face.outside.iter().max_by(|a, b| height(a).total_cmp(&height(b))) else { continue };

        // Collect every face the apex can see; their outer edges form the horizon.
        let mut visible = vec![index];
        faces[index].alive = false;
        let mut horizon = Vec::new();
        let mut next = 0;
        while let Some(&current) = visible.get(next) {
            next += 1;
            let [a, b, c] = faces[current].corners;
            for (from, to) in [(a, b), (b, c), (c, a)] {
                let neighbour = edges[&(to, from)];
                if !faces[neighbour].alive {
                    continue;
                }
                if in_front(&points, faces[neighbour].corners, points[apex as usize]) {
                    faces[neighbour].alive = false;
                    visible.push(neighbour);
                } else {
                    horizon.push((from, to));
                }
            }
        }
        let orphans: Vec<u32> = visible.iter().flat_map(|&f| std::mem::take(&mut faces[f].outside)).collect();
        // A face found visible after its neighbour was visited still has its edge listed.
        horizon.retain(|&(from, to)| faces[edges[&(to, from)]].alive);
        let created: Vec<usize> =
            horizon.iter().map(|&(from, to)| add(&mut faces, &mut edges, [from, to, apex])).collect();
        for point in orphans.into_iter().filter(|&point| point != apex) {
            let position = points[point as usize];
            if let Some(&face) = created.iter().find(|&&f| in_front(&points, faces[f].corners, position)) {
                faces[face].outside.push(point);
            }
        }
        pending.extend(created);
    }

    let mut mesh = Mesh::new(points, faces.iter().filter(|face| face.alive).map(|face| face.corners).collect());
    drop_unused_vertices(&mut mesh);
    mesh
}

/// Four points that do not lie in one plane, ordered so that `d` is behind triangle `abc`.
fn initial_tetrahedron(points: &[Point3]) -> Option<[u32; 4]> {
    let farthest = |measure: &dyn Fn(Point3) -> f64| {
        (0..points.len()).max_by(|&i, &j| measure(points[i]).total_cmp(&measure(points[j])))
    };
    let origin = *points.first()?;
    let squared = |v: Point3| dot(v, v);
    let b = farthest(&|p| squared(sub(p, origin)))?;
    let axis = sub(points[b], origin);
    let c = farthest(&|p| squared(cross(axis, sub(p, origin))))?;
    let normal = cross(axis, sub(points[c], origin));
    if squared(normal) == 0.0 {
        return None;
    }
    let d = farthest(&|p| dot(normal, sub(p, origin)).abs())?;
    let [b, c, d] = [b, c, d].map(|i| i as u32);
    let far = points[d as usize];
    if in_front(points, [0, b, c], far) {
        Some([0, c, b, d])
    } else if in_front(points, [0, c, b], far) {
        Some([0, b, c, d])
    } else {
        None
    }
}

fn drop_unused_vertices(mesh: &mut Mesh) {
    let mut remap = vec![u32::MAX; mesh.vertices.len()];
    let mut vertices = Vec::new();
    for index in mesh.triangles.iter_mut().flatten() {
        let slot = &mut remap[*index as usize];
        if *slot == u32::MAX {
            *slot = vertices.len() as u32;
            vertices.push(mesh.vertices[*index as usize]);
        }
        *index = *slot;
    }
    mesh.vertices = vertices;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(n: i32) -> Vec<Point3> {
        let range = || (0..=n).map(f64::from);
        range().flat_map(|x| range().flat_map(move |y| range().map(move |z| [x, y, z]))).collect()
    }

    #[test]
    fn coplanar_grid_points() {
        let hull = hull_3d(grid(6));
        assert!(hull.is_closed());
        assert_eq!(hull.volume(), 216.0);
    }

    #[test]
    fn sphere_like_points_and_duplicates() {
        let mut points = Vec::new();
        for i in 0..40 {
            for j in 0..20 {
                let (theta, phi) = (f64::from(i) * 0.157, f64::from(j) * 0.165);
                points.push([phi.sin() * theta.cos(), phi.sin() * theta.sin(), phi.cos()]);
            }
        }
        points.extend(points.clone());
        let hull = hull_3d(points);
        assert!(hull.is_closed());
        assert!((4.0..4.19).contains(&hull.volume()), "{}", hull.volume());
    }

    #[test]
    fn flat_input_has_no_hull() {
        assert!(hull_3d(grid(3).into_iter().filter(|p| p[2] == 0.0).collect()).is_empty());
        assert!(hull_3d(vec![[0.0; 3]; 5]).is_empty());
        assert!(hull_2d([[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]]).is_empty());
    }

    #[test]
    fn flat_hull_drops_inner_points() {
        let hull = hull_2d(grid(4).into_iter().map(|p| [p[0], p[1]]));
        assert_eq!((hull.outlines[0].len(), hull.area()), (4, 16.0));
    }
}
