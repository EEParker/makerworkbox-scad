//! From a place on the model back to the calls that made it.

use super::edge_blend::ATTEMPTS;
use super::{Geometry, Renderer, Task, resize_matrix, takes_part, with_workers};
use crate::exact::Solid;
use crate::fingerprint::{Fingerprints, fingerprint};
use crate::mesh::{Bounds, Mesh, Point3, cross, determinant, dot, length_of, product, sub};
use rustc_hash::FxHashMap;
use scad_eval::{EdgeChoice, EdgeForm, IDENTITY, Matrix, Node, NodeKind};
use std::cell::OnceCell;
use std::collections::BTreeSet;

/// How far a point may be from a surface that it is on, as a share of the size of the model. Points
/// from a display have seven digits.
const CLOSE: f64 = 1e-5;
/// The same for the edges of round objects, whose meshes have corners beside the exact edge.
const COARSE: f64 = 5e-3;
/// Places on an edge at which other objects are looked for.
const SAMPLES: usize = 100;

/// An edge that somebody chose in a picture of the model.
#[derive(Clone, Debug)]
pub struct PickedEdge {
    /// A line of points along it, or one point.
    pub points: Vec<Point3>,
    pub convex: bool,
}

/// Edges that one call can round.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeGroup {
    /// The statements that have to be children of the call, in their order.
    pub statements: Vec<usize>,
    pub edges: EdgeChoice,
    /// The only statement is such a call already, and should get these edges instead of its own.
    pub replaces: bool,
}

/// A node on the way from the root of a tree to a part of it.
#[derive(Clone, Copy, Debug)]
pub struct Step<'a> {
    pub node: &'a Node,
    /// Its place among the children of the node before.
    pub index: usize,
    /// From the coordinates that the node is in to those of the root.
    pub frame: Matrix,
}

impl Renderer {
    /// The nodes that made the surface at a point, from the outermost to the innermost. `normal`
    /// points away from the solid.
    pub fn trace<'a>(
        &self,
        root: &'a Node,
        point: Point3,
        normal: Point3,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Vec<Step<'a>> {
        let task = Task { renderer: self, cancelled, exact: None };
        with_workers(|| {
            let mut chain = Vec::new();
            task.trace(root, &fingerprint(root), (point, unit(normal)), &IDENTITY, &mut chain);
            chain
        })
    }

    /// The nodes at these places among the children, each below the one before. They end where the
    /// place of a node in the result is not known, such as the outline of an extrusion. There is no
    /// answer if one of them does not exist.
    pub fn follow<'a>(
        &self,
        root: &'a Node,
        places: &[usize],
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Vec<Step<'a>>> {
        let task = Task { renderer: self, cancelled, exact: None };
        with_workers(|| {
            let whole = fingerprint(root);
            let (mut node, mut prints, mut known) = (root, &whole, Some(IDENTITY));
            let mut chain = Vec::new();
            for &index in places {
                known = known.and_then(|frame| match node.kind {
                    NodeKind::Hull | NodeKind::Fill | NodeKind::Minkowski { .. } => Some(frame),
                    _ => Some(task.matrix(node, prints)?.map_or(frame, |matrix| product(&frame, &matrix))),
                });
                (node, prints) = (node.children.get(index)?, prints.children.get(index)?);
                chain.extend(known.map(|frame| Step { node, index, frame }));
            }
            Some(chain)
        })
    }

    /// The box around a solid.
    pub fn bounds(&self, node: &Node, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Bounds> {
        let task = Task { renderer: self, cancelled, exact: None };
        match with_workers(|| task.render(node, &fingerprint(node))).geometry.as_deref()? {
            Geometry::Solid(mesh) => mesh.bounds(),
            Geometry::Flat(_) => None,
        }
    }

    /// Groups edges by the statements that they belong to. An edge that only two statements together
    /// have needs both. `may_replace` says whether the edges of a call can be replaced. The error is a
    /// message for the user.
    pub fn choose_edges(
        &self,
        statements: &[&Node],
        picks: &[PickedEdge],
        (form, size): (EdgeForm, f64),
        may_replace: &(dyn Fn(usize) -> bool + Sync),
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Vec<EdgeGroup>, String> {
        let task = Task { renderer: self, cancelled, exact: None };
        with_workers(|| task.choose_edges(statements, picks, (form, size), may_replace))
    }
}

impl Task<'_> {
    /// How a node moves its children. There is no answer for nodes that make something else of them.
    fn matrix(&self, node: &Node, prints: &Fingerprints) -> Option<Option<Matrix>> {
        match &node.kind {
            NodeKind::Group | NodeKind::Flow | NodeKind::Union | NodeKind::Difference | NodeKind::Intersection => {
                Some(None)
            }
            NodeKind::Color(_) | NodeKind::Render { .. } | NodeKind::EdgeBlend(_) => Some(None),
            NodeKind::Transform(matrix) => Some(Some(*matrix)),
            NodeKind::Resize { size, auto, .. } => {
                let children = self.combine(crate::BooleanOp::Union, node, prints, &mut Vec::new())?;
                Some(Some(resize_matrix(children.extents(), *size, *auto)))
            }
            _ => None,
        }
    }

    fn trace<'a>(
        &self,
        node: &'a Node,
        prints: &Fingerprints,
        (point, normal): (Point3, Point3),
        frame: &Matrix,
        chain: &mut Vec<Step<'a>>,
    ) {
        let Some(matrix) = self.matrix(node, prints) else { return };
        let ((point, normal), frame) = match matrix {
            None => ((point, normal), *frame),
            Some(matrix) => match before(&matrix, point, normal) {
                Some(before) => (before, product(frame, &matrix)),
                None => return,
            },
        };
        let mut best: Option<(f64, Step, &Fingerprints, Point3)> = None;
        let children = node.children.iter().zip(&prints.children).enumerate();
        let children = children.filter(|(_, (child, _))| takes_part(child));
        for (order, (index, (child, prints))) in children.enumerate() {
            let geometry = self.render(child, prints).geometry;
            let Some(Geometry::Solid(mesh)) = geometry.as_deref() else { continue };
            // What is cut off leaves its surface turned inside out.
            let is_cut = order > 0 && matches!(node.kind, NodeKind::Difference);
            let normal = if is_cut { normal.map(|x| -x) } else { normal };
            let reach = reach(mesh, point, CLOSE);
            let Some(distance) = distance_to(mesh, point, Some(normal), reach) else { continue };
            if best.is_none_or(|(least, ..)| distance < least) {
                best = Some((distance, Step { node: child, index, frame }, prints, normal));
            }
        }
        if let Some((_, step, prints, normal)) = best {
            chain.push(step);
            self.trace(step.node, prints, (point, normal), &frame, chain);
        }
    }

    fn choose_edges(
        &self,
        statements: &[&Node],
        picks: &[PickedEdge],
        (form, size): (EdgeForm, f64),
        may_replace: &(dyn Fn(usize) -> bool + Sync),
    ) -> Result<Vec<EdgeGroup>, String> {
        let meshes: Vec<_> = statements
            .iter()
            .map(|node| self.render(node, &fingerprint(node)).geometry.filter(|_| takes_part(node)))
            .collect();
        let mesh = |index: usize| match meshes[index].as_deref() {
            Some(Geometry::Solid(mesh)) => Some(mesh),
            _ => None,
        };
        // Other objects, which can be far away or much larger, must not make the search less exact.
        let reach_of = |indices: &[usize], pick: &PickedEdge, share: f64| {
            let reaches = indices.iter().filter_map(|&index| mesh(index));
            reaches.map(|mesh| reach(mesh, pick.points[0], share)).fold(0.0, f64::max)
        };
        let solids: Vec<OnceCell<Result<Solid, String>>> = statements.iter().map(|_| OnceCell::new()).collect();
        let solid = |index: usize| solids[index].get_or_init(|| self.solid_of(&[statements[index]]));

        let mut groups: Vec<(BTreeSet<usize>, Vec<&PickedEdge>)> = Vec::new();
        for pick in picks {
            let near = |index: usize, line: &[Point3]| {
                let reach = reach_of(&[index], pick, CLOSE);
                mesh(index).and_then(|mesh| contact(mesh, line, reach)).map(|length| (index, length > 4.0 * reach))
            };
            let mut touching: Vec<_> = (0..statements.len()).filter_map(|index| near(index, &pick.points)).collect();
            let own = [CLOSE, COARSE].into_iter().find_map(|share| {
                let found = touching.iter().filter_map(|&(index, _)| {
                    let reach = reach_of(&[index], pick, share);
                    let (edges, distance) =
                        solid(index).as_ref().ok()?.edges_along(&pick.points, pick.convex, reach)?;
                    Some((index, distance, edges))
                });
                found.min_by(|a, b| a.1.total_cmp(&b.1))
            });
            let mut is_whole = true;
            if let Some((index, _, edges)) = &own
                && let Ok(solid) = solid(*index)
            {
                if pick.points.len() < 2 {
                    // The point stands for the whole edge.
                    touching = (0..statements.len()).filter_map(|index| near(index, solid.points(edges[0]))).collect();
                } else {
                    let reach = reach_of(&[*index], pick, CLOSE);
                    is_whole = solid.shown_length(edges) <= length_of(&pick.points) + 4.0 * reach;
                }
            }
            if (self.cancelled)() {
                return Err("Cancelled".into());
            }
            let mut needed: BTreeSet<usize> = match &own {
                // Other objects at this edge would fill what is cut off there.
                Some((index, ..)) if is_whole => {
                    let beside = touching.iter().filter(|(_, is_along)| *is_along).map(|(index, _)| *index);
                    beside.chain([*index]).collect()
                }
                // They also hide a part of this edge.
                _ => touching.iter().map(|(index, _)| *index).collect(),
            };
            if own.is_none() && needed.len() < 2 {
                let reason = needed.first().and_then(|&index| solid(index).as_ref().err());
                return Err(reason
                    .cloned()
                    .unwrap_or_else(|| "This edge has no exact form, so it cannot change.".into()));
            }
            // Statements that are needed together for one edge get only one call.
            let mut picks = vec![pick];
            groups.retain(|(others, before)| {
                let is_apart = others.is_disjoint(&needed);
                if !is_apart {
                    needed.extend(others);
                    picks.splice(0..0, before.iter().copied());
                }
                is_apart
            });
            groups.push((needed, picks));
        }
        groups.sort_by_key(|(needed, _)| needed.first().copied());

        let group = |(needed, picks): (BTreeSet<usize>, Vec<&PickedEdge>)| {
            let statements_of: Vec<usize> = needed.into_iter().collect();
            if let [index] = statements_of[..]
                && let NodeKind::EdgeBlend(blend) = &statements[index].kind
                && blend.form == form
                && blend.size == size
                && may_replace(index)
            {
                // Edges that meet have to be rounded in one go to get a round corner.
                let children: Vec<&Node> = statements[index].children.iter().collect();
                if let Ok(solid) = self.solid_of(&children)
                    && let before = solid.choose(&blend.edges)
                    && let Some(edges) = picks
                        .iter()
                        .map(|pick| {
                            let reach = reach_of(&statements_of, pick, CLOSE);
                            solid.edges_along_blended(&pick.points, pick.convex, reach, (&before, size))
                        })
                        .collect::<Option<Vec<_>>>()
                {
                    let edges = edges.into_iter().flatten().chain(before).collect();
                    return Ok(EdgeGroup { edges: solid.describe(edges), statements: statements_of, replaces: true });
                }
            }
            let joined = OnceCell::new();
            let solid = match statements_of[..] {
                [index] => solid(index),
                _ => joined.get_or_init(|| {
                    self.solid_of(&statements_of.iter().map(|&index| statements[index]).collect::<Vec<_>>())
                }),
            };
            let solid = solid.as_ref().map_err(String::clone)?;
            let find = |pick: &&PickedEdge| {
                let edge = |share| solid.edges_along(&pick.points, pick.convex, reach_of(&statements_of, pick, share));
                [CLOSE, COARSE].into_iter().find_map(edge).map(|(edges, _)| edges)
            };
            let edges = picks.iter().map(find).collect::<Option<Vec<_>>>();
            let edges = edges.ok_or("This edge has no exact form, so it cannot change.")?.concat();
            Ok(EdgeGroup { edges: solid.describe(edges), statements: statements_of, replaces: false })
        };
        groups.into_iter().map(group).collect()
    }

    /// What some objects are together, with its edges.
    fn solid_of(&self, nodes: &[&Node]) -> Result<Solid, String> {
        let node = Node { children: nodes.iter().map(|&node| node.clone()).collect(), ..Node::default() };
        let prints = fingerprint(&node);
        let mut first = None;
        for sides in ATTEMPTS {
            match self.solid(&node, &prints, sides, &mut Vec::new()) {
                Ok(solid) => return Ok(solid),
                Err(problem) => first = first.or(problem.text()),
            }
        }
        Err(first.map_or("Fix the errors in the code first.".into(), |text| format!("The code for this edge {text}.")))
    }
}

impl Mesh {
    /// The flat face at a point: a place on it, and the direction away from the solid. All triangles of the
    /// face count, because a single narrow one has no exact direction. `normal` is a rough one.
    pub fn face_at(&self, point: Point3, normal: Point3) -> Option<(Point3, Point3)> {
        let reach = reach(self, point, CLOSE);
        let normal = unit(normal);
        let across = |corners: &[Point3; 3]| cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]));
        let is_near = |triangle: &[u32; 3]| {
            let corners = self.corners(*triangle);
            dot(unit(across(&corners)), normal) > 0.99 && distance_to_triangle(corners, point) <= reach
        };
        let size = |triangle: &[u32; 3]| {
            let across = across(&self.corners(*triangle));
            dot(across, across)
        };
        let first = *self.triangles.iter().filter(|each| is_near(each)).max_by(|a, b| size(a).total_cmp(&size(b)))?;
        let mut face = (point, unit(across(&self.corners(first))));
        // The first direction can come from a small triangle, so the far ones are found with a better one.
        for _ in 0..3 {
            let is_in = |triangle: &&[u32; 3]| {
                let corners = self.corners(**triangle);
                dot(unit(across(&corners)), face.1) >= 0.999
                    && corners.iter().all(|corner| dot(sub(*corner, face.0), face.1).abs() <= 3.0 * reach)
            };
            let (mut sum, mut weight, mut place) = ([0.0; 3], 0.0, [0.0; 3]);
            for triangle in connected(self.triangles.iter().filter(is_in).copied().collect(), first) {
                let corners = self.corners(triangle);
                let across = across(&corners);
                let area = dot(across, face.1);
                weight += area;
                for axis in 0..3 {
                    sum[axis] += across[axis];
                    place[axis] += area * corners.iter().map(|corner| corner[axis]).sum::<f64>() / 3.0;
                }
            }
            if weight <= 0.0 {
                break;
            }
            face = (place.map(|x| x / weight), unit(sum));
        }
        Some(face)
    }
}

/// The triangles that hang together with one of them by their edges.
fn connected(triangles: Vec<[u32; 3]>, first: [u32; 3]) -> Vec<[u32; 3]> {
    let sides = |[a, b, c]: [u32; 3]| [(a, b), (b, c), (c, a)];
    // Neighbours have their common edge in opposite directions.
    let mut beside: FxHashMap<(u32, u32), [u32; 3]> =
        triangles.iter().flat_map(|&triangle| sides(triangle).map(|side| (side, triangle))).collect();
    let mut found = Vec::new();
    let mut next = vec![first];
    while let Some(triangle) = next.pop() {
        if sides(triangle).iter().filter(|side| beside.remove(side).is_some()).count() == 0 {
            continue;
        }
        found.push(triangle);
        next.extend(sides(triangle).iter().filter_map(|&(from, to)| beside.get(&(to, from))));
    }
    found
}

fn reach(mesh: &Mesh, point: Point3, share: f64) -> f64 {
    let size = mesh.bounds().map_or(0.0, |bounds| bounds.size().into_iter().fold(0.0, f64::max));
    size.max(point.into_iter().map(f64::abs).fold(0.0, f64::max)) * share
}

/// Where a point of a transformed object was before, and which direction was outward there.
fn before(matrix: &Matrix, point: Point3, normal: Point3) -> Option<(Point3, Point3)> {
    let whole = determinant(matrix);
    if whole == 0.0 || !whole.is_finite() {
        return None;
    }
    let column = |axis: usize| [matrix[0][axis], matrix[1][axis], matrix[2][axis]];
    let moved = sub(point, column(3));
    // Cramer's rule.
    let point = [0, 1, 2].map(|axis| {
        let (next, last) = (column((axis + 1) % 3), column((axis + 2) % 3));
        dot(moved, cross(next, last)) / whole
    });
    Some((point, unit([0, 1, 2].map(|axis| dot(column(axis), normal)))))
}

fn unit(a: Point3) -> Point3 {
    let length = dot(a, a).sqrt();
    if length > 0.0 { a.map(|x| x / length) } else { a }
}

/// The distance from a point to a mesh, if that is not above `reach`. Triangles that face away from
/// `normal` count as farther away, by up to `reach`.
fn distance_to(mesh: &Mesh, point: Point3, normal: Option<Point3>, reach: f64) -> Option<f64> {
    let mut least = None;
    for &triangle in &mesh.triangles {
        let corners = mesh.corners(triangle);
        let is_far = |axis: usize| {
            let [a, b, c] = corners.map(|corner| corner[axis] - point[axis]);
            a.min(b).min(c) > reach || a.max(b).max(c) < -reach
        };
        if (0..3).any(is_far) {
            continue;
        }
        let distance = distance_to_triangle(corners, point);
        if distance > reach {
            continue;
        }
        let across = unit(cross(sub(corners[1], corners[0]), sub(corners[2], corners[0])));
        let turned = normal.map_or(0.0, |normal| reach * (1.0 - dot(across, normal)) / 2.0);
        least = Some(least.map_or(distance + turned, |least: f64| least.min(distance + turned)));
    }
    least
}

/// The length of the part of a line that is on a mesh, from its first to its last place there. This is
/// 0 if they only meet at one point.
fn contact(mesh: &Mesh, line: &[Point3], reach: f64) -> Option<f64> {
    let around = Bounds::of(line.iter().copied())?;
    let is_near = |triangle: &&[u32; 3]| {
        let corners = mesh.corners(**triangle);
        (0..3).all(|axis| {
            let [a, b, c] = corners.map(|corner| corner[axis]);
            a.min(b).min(c) <= around.max[axis] + reach && a.max(b).max(c) >= around.min[axis] - reach
        })
    };
    let triangles: Vec<[u32; 3]> = mesh.triangles.iter().filter(is_near).copied().collect();
    if triangles.is_empty() {
        return None;
    }
    let near = Mesh { vertices: mesh.vertices.clone(), triangles, ..Mesh::default() };
    let whole = length_of(line);
    let mut places: Vec<f64> = Vec::new();
    let mut before = 0.0;
    let mut samples = (0..=SAMPLES).map(|i| whole * i as f64 / SAMPLES as f64).peekable();
    let corners: BTreeSet<u32> = near.triangles.iter().flatten().copied().collect();
    let pieces = line.len().max(2) - 1;
    for (i, piece) in line.windows(line.len().min(2)).enumerate() {
        let (start, along) = (piece[0], sub(piece[piece.len() - 1], piece[0]));
        let length = dot(along, along).sqrt();
        while let Some(at) = samples.next_if(|at| *at <= before + length || i + 1 == pieces) {
            let share = if length > 0.0 { ((at - before) / length).min(1.0) } else { 0.0 };
            let point = [0, 1, 2].map(|axis| start[axis] + along[axis] * share);
            if distance_to(&near, point, None, reach).is_some() {
                places.push(before + share * length);
            }
        }
        // Small objects are between the samples. On short pieces there is no room for them.
        let small = if length * SAMPLES as f64 >= whole { Some(&corners) } else { None };
        for &corner in small.into_iter().flatten() {
            let from = sub(near.vertices[corner as usize], start);
            let share = (dot(from, along) / dot(along, along).max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
            let rest = [0, 1, 2].map(|axis| from[axis] - along[axis] * share);
            if dot(rest, rest) <= reach * reach {
                places.push(before + share * length);
            }
        }
        before += length;
    }
    let first = places.iter().copied().reduce(f64::min)?;
    Some(places.into_iter().fold(first, f64::max) - first)
}

fn distance_to_triangle(corners: [Point3; 3], point: Point3) -> f64 {
    let normal = unit(cross(sub(corners[1], corners[0]), sub(corners[2], corners[0])));
    let mut is_inside = normal != [0.0; 3];
    let mut least = f64::INFINITY;
    for i in 0..3 {
        let (start, along) = (corners[i], sub(corners[(i + 1) % 3], corners[i]));
        let from = sub(point, start);
        is_inside &= dot(cross(along, from), normal) >= 0.0;
        let share = (dot(from, along) / dot(along, along).max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
        let rest = [0, 1, 2].map(|axis| from[axis] - along[axis] * share);
        least = least.min(dot(rest, rest).sqrt());
    }
    if is_inside { dot(sub(point, corners[0]), normal).abs() } else { least }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_back_through_a_transformation() {
        // Twice as wide, mirrored in Y and moved.
        let matrix = [[2.0, 0.0, 0.0, 5.0], [0.0, -1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
        let (point, normal) = before(&matrix, [7.0, -1.0, 3.0], [0.0, -1.0, 0.0]).unwrap();
        assert_eq!((point, normal), ([1.0, 2.0, 3.0], [0.0, 1.0, 0.0]));
    }

    #[test]
    fn measures_to_a_triangle() {
        let corners = [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0]];
        assert_eq!(distance_to_triangle(corners, [1.0, 1.0, 2.0]), 2.0);
        assert_eq!(distance_to_triangle(corners, [2.0, -3.0, 0.0]), 3.0);
        assert_eq!(distance_to_triangle(corners, [-3.0, -4.0, 0.0]), 5.0);
    }
}
