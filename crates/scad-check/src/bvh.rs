//! Finds the triangles along a line or in a box without looking at all of them.

use scad_geom::{Bounds, Mesh, Point3, cross, dot, sub};

const LEAF_SIZE: usize = 4;

struct Node {
    bounds: Bounds,
    /// The first triangle of a leaf, or the second child. The first child follows its parent.
    next: u32,
    /// Triangles in a leaf, or 0.
    count: u32,
}

/// A tree of boxes around triangles.
pub struct Bvh {
    nodes: Vec<Node>,
    corners: Vec<[Point3; 3]>,
    /// The index in the mesh for each of `corners`.
    triangles: Vec<u32>,
}

/// Where a line meets a triangle.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub triangle: u32,
    /// Distance from the origin, in lengths of the direction.
    pub distance: f64,
    /// The line leaves the solid here.
    pub leaves: bool,
}

/// Where the line meets the triangle, and whether it goes the way of the normal.
pub fn intersect(origin: Point3, direction: Point3, [a, b, c]: [Point3; 3]) -> Option<(f64, bool)> {
    const EDGE: f64 = 1e-9;
    let (u, v) = (sub(b, a), sub(c, a));
    let p = cross(direction, v);
    let determinant = dot(u, p);
    if determinant == 0.0 {
        return None;
    }
    let from = sub(origin, a);
    let s = dot(from, p) / determinant;
    let q = cross(from, u);
    let t = dot(direction, q) / determinant;
    let inside = s >= -EDGE && t >= -EDGE && s + t <= 1.0 + EDGE;
    inside.then(|| (dot(v, q) / determinant, determinant < 0.0))
}

impl Bvh {
    pub fn new(mesh: &Mesh) -> Self {
        let mut items: Vec<(u32, Bounds)> = mesh
            .triangles
            .iter()
            .enumerate()
            .filter_map(|(index, t)| Some((index as u32, Bounds::of(mesh.corners(*t))?)))
            .collect();
        let mut nodes = Vec::with_capacity(items.len());
        if !items.is_empty() {
            build(&mut items, 0, &mut nodes);
        }
        let triangles: Vec<u32> = items.iter().map(|(index, _)| *index).collect();
        let corners = triangles.iter().map(|index| mesh.corners(mesh.triangles[*index as usize])).collect();
        Self { nodes, corners, triangles }
    }

    /// Calls `visit` with the position in `corners` of each triangle in the boxes that `enter` lets through.
    fn walk(&self, enter: impl Fn(&Bounds) -> bool, mut visit: impl FnMut(usize)) {
        let mut stack = vec![0];
        while let Some(index) = stack.pop() {
            let Some(node) = self.nodes.get(index as usize).filter(|node| enter(&node.bounds)) else { continue };
            if node.count == 0 {
                stack.extend([node.next, index + 1]);
            } else {
                (node.next..node.next + node.count).for_each(|i| visit(i as usize));
            }
        }
    }

    /// Everything that a line from `origin` meets up to the distance `far`, in no order.
    pub fn hits(&self, origin: Point3, direction: Point3, far: f64) -> Vec<Hit> {
        // Keeps lines that lie in a side of a box, where 0 times infinity would come out.
        const SLACK: f64 = 1e-9;
        let inverse = direction.map(|x| 1.0 / x);
        let crosses = |bounds: &Bounds| {
            let (mut near, mut far) = (0.0_f64, far);
            for axis in 0..3 {
                let low = (bounds.min[axis] - SLACK - origin[axis]) * inverse[axis];
                let high = (bounds.max[axis] + SLACK - origin[axis]) * inverse[axis];
                near = near.max(low.min(high));
                far = far.min(low.max(high));
            }
            near <= far
        };
        let mut hits = Vec::new();
        self.walk(crosses, |i| {
            if let Some((distance, leaves)) = intersect(origin, direction, self.corners[i])
                && (0.0..=far).contains(&distance)
            {
                hits.push(Hit { triangle: self.triangles[i], distance, leaves });
            }
        });
        hits
    }

    /// The triangles whose bounding boxes touch `bounds`.
    pub fn near(&self, bounds: &Bounds, mut visit: impl FnMut(u32)) {
        self.walk(|node| node.overlaps(bounds), |i| visit(self.triangles[i]));
    }
}

fn build(items: &mut [(u32, Bounds)], first: usize, nodes: &mut Vec<Node>) {
    let bounds = Bounds::of(items.iter().flat_map(|(_, b)| [b.min, b.max])).expect("a node has triangles");
    let index = nodes.len();
    let is_leaf = items.len() <= LEAF_SIZE;
    nodes.push(Node { bounds, next: first as u32, count: if is_leaf { items.len() as u32 } else { 0 } });
    if is_leaf {
        return;
    }
    let size = bounds.size();
    let axis = (0..3).max_by(|&a: &usize, &b| size[a].total_cmp(&size[b])).unwrap_or(0);
    let middle = items.len() / 2;
    let center = |b: &Bounds| b.min[axis] + b.max[axis];
    items.select_nth_unstable_by(middle, |(_, a), (_, b)| center(a).total_cmp(&center(b)));
    let (left, right) = items.split_at_mut(middle);
    build(left, first, nodes);
    nodes[index].next = nodes.len() as u32;
    build(right, first + middle, nodes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_along_the_sides_of_boxes_are_not_lost() {
        // Two triangles above each other, looked at through a corner.
        let level = |z: f64| [[0.0, 0.0, z], [1.0, 0.0, z], [0.0, 1.0, z]];
        let mesh = Mesh::new([level(0.0), level(3.0)].concat(), vec![[0, 1, 2], [3, 4, 5]]);
        let bvh = Bvh::new(&mesh);
        for direction in [[0.0, 0.0, -1.0], [-0.0, -0.0, -1.0]] {
            let hits = bvh.hits([0.0, 0.0, 5.0], direction, 10.0);
            assert_eq!(hits.len(), 2);
            assert!(hits.iter().all(|hit| !hit.leaves && hit.distance == [5.0, 2.0][hit.triangle as usize]));
        }
        assert_eq!(bvh.hits([0.0, 0.0, 5.0], [0.0, 0.0, -1.0], 4.0).len(), 1);
    }
}
