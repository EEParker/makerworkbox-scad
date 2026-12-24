use crate::mesh::{Mesh, Point3, cross, dot, sub};
use crate::shape::{Point2, signed_area};
use crate::triangulate::triangulate_polygon;
use rustc_hash::FxHashMap;

/// Builds a solid from faces given clockwise when seen from outside.
pub(crate) fn polyhedron(points: &[Point3], faces: &[Vec<usize>]) -> Mesh {
    let mut triangles = Vec::new();
    for face in faces {
        let mut corners: Vec<u32> = Vec::with_capacity(face.len());
        for &index in face.iter().rev().filter(|index| **index < points.len()) {
            if corners.last().is_none_or(|last| points[*last as usize] != points[index]) {
                corners.push(index as u32);
            }
        }
        while corners.len() > 1 && points[corners[0] as usize] == points[corners[corners.len() - 1] as usize] {
            corners.pop();
        }
        triangulate_face(points, &corners, &mut triangles);
    }
    let mut mesh = Mesh::new(points.to_vec(), triangles);
    mesh.weld();
    if !mesh.is_closed() {
        align_faces(&mut mesh);
    }
    if mesh.volume() < 0.0 {
        mesh.flip();
    }
    mesh
}

/// Turns faces over so that neighbours agree about the outside. A surface with holes, or with edges
/// that more than two faces share, stays as it is.
fn align_faces(mesh: &mut Mesh) {
    let edges_of = |[a, b, c]: [u32; 3]| [(a, b), (b, c), (c, a)];
    let mut neighbours: FxHashMap<(u32, u32), Vec<usize>> = FxHashMap::default();
    for (index, triangle) in mesh.triangles.iter().enumerate() {
        for (from, to) in edges_of(*triangle) {
            neighbours.entry((from.min(to), from.max(to))).or_default().push(index);
        }
    }
    if neighbours.values().any(|sharing| sharing.len() != 2) {
        return;
    }
    let mut aligned = mesh.triangles.clone();
    let mut visited = vec![false; aligned.len()];
    for seed in 0..aligned.len() {
        let mut pending = vec![seed];
        let mut part = Vec::new();
        while let Some(index) = pending.pop() {
            if std::mem::replace(&mut visited[index], true) {
                continue;
            }
            part.push(index);
            for (from, to) in edges_of(aligned[index]) {
                for &other in &neighbours[&(from.min(to), from.max(to))] {
                    if !visited[other] && edges_of(aligned[other]).contains(&(from, to)) {
                        aligned[other].swap(1, 2);
                    }
                    if !visited[other] {
                        pending.push(other);
                    }
                }
            }
        }
        // Most faces of a part are taken to be right. If it is a draw, they look outwards.
        let turned = part.iter().filter(|&&index| aligned[index] != mesh.triangles[index]).count();
        let is_inside_out = || {
            let corners = part.iter().map(|&index| mesh.corners(aligned[index]));
            corners.map(|[a, b, c]| dot(a, cross(b, c))).sum::<f64>() < 0.0
        };
        if turned * 2 > part.len() || (turned * 2 == part.len() && is_inside_out()) {
            part.iter().for_each(|&index| aligned[index].swap(1, 2));
        }
    }
    let before = std::mem::replace(&mut mesh.triangles, aligned);
    // A one-sided surface such as a Klein bottle cannot be aligned.
    if !mesh.is_closed() {
        mesh.triangles = before;
    }
}

/// Splits a face into triangles that use exactly its own edges on the outside.
pub(crate) fn triangulate_face(points: &[Point3], corners: &[u32], triangles: &mut Vec<[u32; 3]>) {
    let at = |i: u32| points[i as usize];
    match corners {
        [] | [_] | [_, _] => return,
        [a, b, c] => return triangles.push([*a, *b, *c]),
        _ => {}
    }
    // Newell's method gives a usable normal for faces that are not quite flat.
    let origin = at(corners[0]);
    let mut normal = [0.0; 3];
    for (&a, &b) in corners.iter().zip(corners.iter().cycle().skip(1)) {
        let part = cross(sub(at(a), origin), sub(at(b), origin));
        (0..3).for_each(|axis| normal[axis] += part[axis]);
    }
    let dominant = (0..3).max_by(|&a: &usize, &b| normal[a].abs().total_cmp(&normal[b].abs())).unwrap_or(2);
    let (u, v) = ((dominant + 1) % 3, (dominant + 2) % 3);
    let flatten =
        |i: u32| -> Point2 { if normal[dominant] < 0.0 { [at(i)[v], at(i)[u]] } else { [at(i)[u], at(i)[v]] } };
    let outline: Vec<Point2> = corners.iter().map(|&i| flatten(i)).collect();

    if let [a, b, c, d] = *corners {
        let turns_left = |i: usize| {
            let [p, q, r] = [outline[i], outline[(i + 1) % 4], outline[(i + 2) % 4]];
            signed_area(&[p, q, r]) > 0.0
        };
        if (0..4).all(turns_left) {
            let squared = |i: u32, j: u32| dot(sub(at(i), at(j)), sub(at(i), at(j)));
            let split = if squared(a, c) <= squared(b, d) { [[a, b, c], [a, c, d]] } else { [[a, b, d], [b, c, d]] };
            return triangles.extend(split);
        }
    }
    match triangulate_polygon(&outline) {
        Some(indices) => triangles.extend(indices.into_iter().map(|t| t.map(|i| corners[i as usize]))),
        None => triangles.extend((1..corners.len() - 1).map(|i| [corners[0], corners[i], corners[i + 1]])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concave_prism_with_either_orientation() {
        let outline = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [2.0, 1.0], [0.0, 4.0]];
        let points: Vec<Point3> = [0.0, 1.0].iter().flat_map(|z| outline.map(|[x, y]| [x, y, *z])).collect();
        let mut faces: Vec<Vec<usize>> = vec![(0..5).collect(), (5..10).rev().collect()];
        faces.extend((0..5).map(|i| vec![i, i + 5, (i + 1) % 5 + 5, (i + 1) % 5]));
        let expected = signed_area(&outline);
        for _ in 0..2 {
            let mesh = polyhedron(&points, &faces);
            assert!(mesh.is_closed());
            assert!((mesh.volume() - expected).abs() < 1e-12, "{} {expected}", mesh.volume());
            faces.iter_mut().for_each(|face| face.reverse());
        }
        faces.iter_mut().step_by(2).for_each(|face| face.reverse());
        let mesh = polyhedron(&points, &faces);
        assert!(mesh.is_closed());
        assert!((mesh.volume() - expected).abs() < 1e-12);
        faces.pop();
        assert!(!polyhedron(&points, &faces).is_closed());
    }
}
