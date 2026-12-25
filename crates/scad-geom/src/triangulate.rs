use crate::shape::{Point2, Shape, signed_area};
use robust::{Coord, orient2d};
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
    let mut sides = 0;
    let mut touching = false;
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
                let before = cdt.num_constraints();
                let edges = cdt.add_constraint_and_split(from, to, |vertex| vertex);
                touching |= edges.len() != 1 || cdt.num_constraints() != before + 1;
                sides += 1;
            }
        }
    }

    on_hole.resize(cdt.num_vertices(), false);
    let points: Vec<Point2> = cdt.vertices().map(|v| [v.position().x, v.position().y]).collect();
    // A corner on a side added before it has split that side.
    touching |= cdt.num_constraints() != sides;
    let inside = if touching { classify_touching(&cdt, &shape.outlines) } else { classify(&cdt) };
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
/// toggles between inside and outside. Every constraint edge has to belong to one side of an outline.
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

/// Marks the faces inside an odd number of outlines, where outlines may share sides. The clipper
/// returns slivers without an area that lie along another outline.
///
/// An edge that belongs to two sides is still a single constraint edge, so [`classify`] would take
/// the wrong side of it for the inside. Here one point of each region between constraint edges
/// decides for all of the region.
fn classify_touching(cdt: &ConstrainedDelaunayTriangulation<SpadePoint<f64>>, outlines: &[Vec<Point2>]) -> Vec<bool> {
    const NONE: usize = usize::MAX;
    let mut regions = vec![NONE; cdt.num_all_faces()];
    // The center of the largest face of each region, which is the farthest from rounding errors.
    let mut samples = Vec::new();
    let mut stack = Vec::new();
    for first in cdt.inner_faces() {
        if regions[first.fix().index()] != NONE {
            continue;
        }
        let region = samples.len();
        regions[first.fix().index()] = region;
        stack.push(first);
        let mut largest = (first.area(), first);
        while let Some(face) = stack.pop() {
            let area = face.area();
            if area > largest.0 {
                largest = (area, face);
            }
            for edge in face.adjacent_edges().into_iter().filter(|edge| !edge.is_constraint_edge()) {
                if let Some(next) = edge.rev().face().as_inner()
                    && regions[next.fix().index()] == NONE
                {
                    regions[next.fix().index()] = region;
                    stack.push(next);
                }
            }
        }
        let center = largest.1.center();
        samples.push(([center.x, center.y], region));
    }

    // A ray from each point to the right crosses an odd number of sides if the point is inside.
    samples.sort_unstable_by(|([_, a], _), ([_, b], _)| a.total_cmp(b));
    let mut odd = vec![false; samples.len()];
    for outline in outlines {
        for (from, to) in outline.iter().zip(outline.iter().cycle().skip(1)) {
            let (low, high) = if from[1] <= to[1] { (from, to) } else { (to, from) };
            let below = |y: f64| samples.partition_point(|([_, sample], _)| *sample < y);
            let [start, end] = [low, high].map(|&[x, y]| Coord { x, y });
            for &([x, y], region) in &samples[below(low[1])..below(high[1])] {
                odd[region] ^= orient2d(start, end, Coord { x, y }) > 0.0;
            }
        }
    }
    regions.into_iter().map(|region| region != NONE && odd[region]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(result: &Triangulation) -> f64 {
        result.triangles.iter().map(|t| crate::shape::signed_area(&t.map(|i| result.points[i as usize]))).sum()
    }

    fn square_with(outlines: &[&[Point2]]) -> Shape {
        let square: &[Point2] = &[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let outlines = std::iter::once(&square).chain(outlines).map(|outline| outline.to_vec()).collect();
        Shape { outlines, ..Shape::default() }
    }

    #[test]
    fn ring_with_island_and_collinear_points() {
        let shape = Shape::from_even_odd(&[
            vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
            vec![[1.0, 1.0], [9.0, 1.0], [9.0, 9.0], [1.0, 9.0]],
            vec![[4.0, 4.0], [6.0, 4.0], [6.0, 6.0], [4.0, 6.0]],
        ]);
        let result = triangulate(&shape);
        assert_eq!(area(&result), 100.0 - 64.0 + 4.0);
        assert_eq!(result.boundary.len(), 12);
    }

    /// The clipper returns such slivers, for example for a plate of the example `GEB.scad`.
    #[test]
    fn sliver_along_the_edge_of_a_hole() {
        let hole: &[Point2] = &[[4.0, 4.0], [4.0, 6.0], [6.0, 6.0], [6.0, 4.0]];
        // The sliver has a side of the hole in full, in part, or reaches past it.
        for sliver in [
            [[4.0, 6.0], [6.0, 6.0], [5.0, 6.0]],
            [[4.0, 6.0], [6.0, 6.0], [5.0, 6.000000059604645]],
            [[4.5, 6.0], [5.5, 6.0], [5.0, 6.0]],
            [[3.0, 6.0], [7.0, 6.0], [5.0, 6.0]],
        ] {
            for outlines in [[hole, &sliver], [&sliver, hole]] {
                let result = triangulate(&square_with(&outlines));
                assert!((area(&result) - 96.0).abs() < 1e-6, "{sliver:?}: {}", area(&result));
            }
        }
    }

    #[test]
    fn holes_that_share_a_side_or_cross() {
        let hole: &[Point2] = &[[2.0, 2.0], [2.0, 4.0], [4.0, 4.0], [4.0, 2.0]];
        let beside: &[Point2] = &[[4.0, 2.0], [4.0, 4.0], [6.0, 4.0], [6.0, 2.0]];
        assert_eq!(area(&triangulate(&square_with(&[hole, beside]))), 92.0);
        // Where two holes overlap, the shape is filled: 2 * 4 - 2 * 1.
        let across: &[Point2] = &[[3.0, 3.0], [3.0, 5.0], [5.0, 5.0], [5.0, 3.0]];
        assert_eq!(area(&triangulate(&square_with(&[hole, across]))), 94.0);
    }

    /// The last side of each outer triangle is an edge of the middle one and a new edge.
    #[test]
    fn sides_that_are_shared_in_part() {
        let outlines = vec![
            vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            vec![[0.0, 0.0], [1.0, -1.0], [2.0, 0.0]],
            vec![[1.0, 0.0], [1.0, 1.0], [-1.0, 2.0]],
            vec![[0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]],
        ];
        assert_eq!(area(&triangulate(&Shape { outlines, ..Shape::default() })), 3.5);
    }

    #[test]
    fn polygon_with_a_corner_that_is_almost_on_a_line() {
        let polygon = [[0.0, 0.0], [5.0, 0.0], [5.0, 1.0000000000000002], [1.0, 1.0], [0.0, 1.0]];
        assert_eq!(triangulate_polygon(&polygon).map(|triangles| triangles.len()), Some(3));
    }
}
