use crate::shape::{Point2, Shape, signed_area};
use rustc_hash::FxHashMap;
use spade::{ConstrainedDelaunayTriangulation, Point2 as SpadePoint, Triangulation as _};

/// A triangulated 2D region.
///
/// `boundary` holds the directed edges with the region on their left. Building walls from these
/// edges instead of the original outlines guarantees that walls and caps share vertices.
#[derive(Debug, Default)]
pub(crate) struct Triangulation {
    pub points: Vec<Point2>,
    pub triangles: Vec<[u32; 3]>,
    pub boundary: Vec<[u32; 2]>,
    /// Whether each point lies on the outline of a hole.
    pub on_hole: Vec<bool>,
}

pub(crate) fn triangulate(shape: &Shape) -> Triangulation {
    let mut cdt = ConstrainedDelaunayTriangulation::<SpadePoint<f64>>::new();
    let mut on_hole = Vec::new();
    for outline in &shape.outlines {
        let handles: Vec<_> =
            outline.iter().filter_map(|[x, y]| cdt.insert(SpadePoint::new(x + 0.0, y + 0.0)).ok()).collect();
        if signed_area(outline) < 0.0 {
            on_hole.resize(cdt.num_vertices(), false);
            handles.iter().for_each(|handle| on_hole[handle.index()] = true);
        }
        let next = handles.iter().cycle().skip(1);
        for (&from, &to) in handles.iter().zip(next) {
            if from != to {
                // Outlines come from the clipper and do not cross. Should rounding make two of
                // them cross anyway, the edge is split instead of panicking.
                cdt.add_constraint_and_split(from, to, |vertex| vertex);
            }
        }
    }

    on_hole.resize(cdt.num_vertices(), false);
    let points: Vec<Point2> = cdt.vertices().map(|v| [v.position().x, v.position().y]).collect();
    let inside = classify(&cdt);
    let mut triangles = Vec::new();
    for face in cdt.inner_faces().filter(|face| inside[face.fix().index()]) {
        triangles.push(face.vertices().map(|v| v.fix().index() as u32));
    }
    let mut boundary = Vec::new();
    let mut edges: FxHashMap<[u32; 2], ()> = FxHashMap::default();
    for &[a, b, c] in &triangles {
        edges.extend([([a, b], ()), ([b, c], ()), ([c, a], ())]);
    }
    for &[a, b, c] in &triangles {
        boundary.extend([[a, b], [b, c], [c, a]].into_iter().filter(|[from, to]| !edges.contains_key(&[*to, *from])));
    }
    Triangulation { points, triangles, boundary, on_hole }
}

/// Triangulates a simple counter-clockwise polygon, using its corner numbers. `None` when the
/// polygon touches or crosses itself.
pub(crate) fn triangulate_polygon(outline: &[Point2]) -> Option<Vec<[u32; 3]>> {
    let mut cdt = ConstrainedDelaunayTriangulation::<SpadePoint<f64>>::new();
    for [x, y] in outline {
        cdt.insert(SpadePoint::new(x + 0.0, y + 0.0)).ok()?;
    }
    if cdt.num_vertices() != outline.len() {
        return None;
    }
    let handles: Vec<_> = cdt.fixed_vertices().collect();
    for (&from, &to) in handles.iter().zip(handles.iter().cycle().skip(1)) {
        if !cdt.can_add_constraint(from, to) {
            return None;
        }
        cdt.add_constraint(from, to);
    }
    let inside = classify(&cdt);
    let faces = cdt.inner_faces().filter(|face| inside[face.fix().index()]);
    let triangles: Vec<_> = faces.map(|face| face.vertices().map(|v| v.fix().index() as u32)).collect();
    // Fewer triangles mean that an edge passes through a corner.
    (triangles.len() == outline.len() - 2).then_some(triangles)
}

/// Marks the faces inside the shape by flooding from the outside: crossing a constraint edge
/// toggles between inside and outside.
fn classify(cdt: &ConstrainedDelaunayTriangulation<SpadePoint<f64>>) -> Vec<bool> {
    let mut inside = vec![false; cdt.num_all_faces()];
    let mut visited = vec![false; cdt.num_all_faces()];
    visited[cdt.outer_face().fix().index()] = true;
    let mut stack: Vec<_> = Vec::new();
    for edge in cdt.convex_hull() {
        // The hull edge borders the outer face on one side and an inner face on the other.
        for side in [edge, edge.rev()] {
            if let Some(face) = side.face().as_inner()
                && !visited[face.fix().index()]
            {
                visited[face.fix().index()] = true;
                inside[face.fix().index()] = edge.is_constraint_edge();
                stack.push(face.fix());
            }
        }
    }
    while let Some(fixed) = stack.pop() {
        let face = cdt.face(fixed);
        for edge in face.adjacent_edges() {
            if let Some(next) = edge.rev().face().as_inner()
                && !visited[next.fix().index()]
            {
                visited[next.fix().index()] = true;
                inside[next.fix().index()] = inside[fixed.index()] != edge.is_constraint_edge();
                stack.push(next.fix());
            }
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_with_island_and_collinear_points() {
        let shape = Shape::from_even_odd(&[
            vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
            vec![[1.0, 1.0], [9.0, 1.0], [9.0, 9.0], [1.0, 9.0]],
            vec![[4.0, 4.0], [6.0, 4.0], [6.0, 6.0], [4.0, 6.0]],
        ]);
        let result = triangulate(&shape);
        let area: f64 =
            result.triangles.iter().map(|t| crate::shape::signed_area(&t.map(|i| result.points[i as usize]))).sum();
        assert_eq!(area, 100.0 - 64.0 + 4.0);
        assert_eq!(result.boundary.len(), 12);
    }
}
