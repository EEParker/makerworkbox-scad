//! What is known about a mesh before the checks: neighbours, normals, and the parts it consists of.

use crate::bvh::{Bvh, Hit, intersect};
use scad_geom::{Bounds, Mesh, Point3, cross, dot, sub};

pub const NONE: u32 = u32::MAX;

/// Surfaces closer than this touch.
const CONTACT: f64 = 0.01;

/// What starts lower than this above the bed is still part of the first layer.
pub const BED: f64 = 0.05;

pub const DOWN: Point3 = [0.0, 0.0, -1.0];

const UP: Point3 = [0.0, 0.0, 1.0];

/// Sets that grow together.
pub struct Groups(Vec<u32>);

impl Groups {
    pub fn new(count: usize) -> Self {
        Self((0..count as u32).collect())
    }

    pub fn of(&mut self, item: u32) -> u32 {
        let mut item = item as usize;
        while self.0[item] as usize != item {
            self.0[item] = self.0[self.0[item] as usize];
            item = self.0[item] as usize;
        }
        item as u32
    }

    pub fn join(&mut self, a: u32, b: u32) {
        let (a, b) = (self.of(a), self.of(b));
        self.0[a.max(b) as usize] = a.min(b);
    }
}

/// Splits `items` into lists that touch, given the vertices of each and further pairs of positions in `items`.
pub fn touching<const N: usize>(
    items: &[u32],
    vertices: impl Fn(u32) -> [u32; N],
    vertex_count: usize,
    pairs: impl Iterator<Item = (u32, u32)>,
) -> Vec<Vec<usize>> {
    let mut groups = Groups::new(items.len());
    let mut first_at = vec![NONE; vertex_count];
    for (position, item) in items.iter().enumerate() {
        for vertex in vertices(*item) {
            match first_at[vertex as usize] {
                NONE => first_at[vertex as usize] = position as u32,
                other => groups.join(other, position as u32),
            }
        }
    }
    pairs.for_each(|(a, b)| groups.join(a, b));
    let mut list_of = vec![NONE; items.len()];
    let mut lists: Vec<Vec<usize>> = Vec::new();
    for position in 0..items.len() {
        let slot = &mut list_of[groups.of(position as u32) as usize];
        if *slot == NONE {
            *slot = lists.len() as u32;
            lists.push(Vec::new());
        }
        lists[*slot as usize].push(position);
    }
    lists
}

/// Pieces of the model that are joined, or touch.
pub struct Part {
    pub bounds: Bounds,
    pub volume: f64,
    /// How far it is above what carries it. 0 on the bed or on another part.
    pub floats: f64,
}

/// Triangles that hang together.
struct Shell {
    triangles: Vec<usize>,
    bounds: Bounds,
    volume: f64,
}

impl Shell {
    /// The surface around a cavity faces inwards.
    fn is_solid(&self) -> bool {
        self.volume >= 0.0
    }
}

pub struct Surface<'a> {
    pub mesh: &'a Mesh,
    pub bvh: Bvh,
    /// Unit normals, zero for triangles without area.
    pub normals: Vec<Point3>,
    pub areas: Vec<f64>,
    /// The triangle behind each edge, or `NONE`.
    pub neighbours: Vec<[u32; 3]>,
    pub parts: Vec<Part>,
    /// The part of each triangle, or `NONE` for the walls of a cavity.
    pub part_of: Vec<u32>,
    /// Some shells are inside others, so that not every triangle is a surface of the model.
    pub overlapping: bool,
    pub cancelled: &'a (dyn Fn() -> bool + Sync),
}

impl<'a> Surface<'a> {
    /// `gap` is the largest one that a printed line still closes.
    pub fn new(mesh: &'a Mesh, bed: f64, gap: f64, cancelled: &'a (dyn Fn() -> bool + Sync)) -> Self {
        let doubled = |t: &[u32; 3]| {
            let [a, b, c] = mesh.corners(*t);
            cross(sub(b, a), sub(c, a))
        };
        let (normals, areas) = mesh
            .triangles
            .iter()
            .map(|t| {
                let normal = doubled(t);
                let length = dot(normal, normal).sqrt();
                (if length > 0.0 { normal.map(|x| x / length) } else { normal }, length / 2.0)
            })
            .unzip();
        let mut surface = Self {
            mesh,
            bvh: Bvh::new(mesh),
            normals,
            areas,
            neighbours: neighbours(mesh),
            parts: Vec::new(),
            part_of: Vec::new(),
            overlapping: false,
            cancelled,
        };
        surface.find_parts(bed, gap);
        surface
    }

    pub fn corners(&self, triangle: u32) -> [Point3; 3] {
        self.mesh.corners(self.mesh.triangles[triangle as usize])
    }

    pub fn bounds(&self, triangles: impl IntoIterator<Item = u32>) -> Option<Bounds> {
        Bounds::of(triangles.into_iter().flat_map(|t| self.corners(t)))
    }

    /// How many shells contain a point, apart from the triangles that `skip` names.
    fn depth(&self, point: Point3, direction: Point3, skip: impl Fn(u32) -> bool) -> i32 {
        let hits = self.bvh.hits(point, direction, f64::INFINITY);
        hits.iter().filter(|hit| !skip(hit.triangle)).map(|hit| if hit.leaves { 1 } else { -1 }).sum()
    }

    /// Whether a point of a triangle is inside another shell, and so not on the surface of the model.
    pub fn is_covered(&self, point: Point3, triangle: u32) -> bool {
        let normal = self.normals[triangle as usize];
        self.overlapping && self.depth(point, askew(normal), |t| t == triangle) > 0
    }

    fn find_parts(&mut self, bed: f64, gap: f64) {
        let mesh = self.mesh;
        let all: Vec<u32> = (0..mesh.triangles.len() as u32).collect();
        let shells = touching(&all, |t| mesh.triangles[t as usize], mesh.vertices.len(), std::iter::empty());
        let mut shell_of = vec![0; all.len()];
        for (shell, triangles) in (0..).zip(&shells) {
            triangles.iter().for_each(|&t| shell_of[t] = shell);
        }
        let shells: Vec<Shell> = shells
            .into_iter()
            .map(|triangles| {
                let bounds = self.bounds(triangles.iter().map(|&t| t as u32)).expect("a shell has triangles");
                Shell { volume: self.volume(&triangles), bounds, triangles }
            })
            .collect();
        let mut groups = self.joined(&shells, &shell_of);

        let mut part_of_shell = vec![NONE; shells.len()];
        for (index, shell) in shells.iter().enumerate().filter(|(_, shell)| shell.is_solid()) {
            let group = groups.of(index as u32) as usize;
            if part_of_shell[group] == NONE {
                part_of_shell[group] = self.parts.len() as u32;
                self.parts.push(Part { bounds: shell.bounds, volume: 0.0, floats: 0.0 });
            } else {
                self.overlapping = true;
            }
            part_of_shell[index] = part_of_shell[group];
            let part = &mut self.parts[part_of_shell[group] as usize];
            part.volume += shell.volume;
            let corners = [part.bounds.min, part.bounds.max, shell.bounds.min, shell.bounds.max];
            part.bounds = Bounds::of(corners).expect("four points");
        }
        self.part_of = shell_of.iter().map(|shell| part_of_shell[*shell as usize]).collect();

        let mut rests = vec![false; self.parts.len()];
        for (triangle, &part) in mesh.triangles.iter().zip(&self.part_of) {
            let Some(Part { bounds, .. }) = self.parts.get(part as usize) else { continue };
            let lowest = bounds.min[2];
            if !rests[part as usize] {
                let mut feet = mesh.corners(*triangle).into_iter().filter(|point| point[2] <= lowest + CONTACT);
                rests[part as usize] = feet.any(|foot| self.rests(foot, part, bed, gap));
            }
        }
        for (part, rests) in self.parts.iter_mut().zip(rests) {
            part.floats = if rests { 0.0 } else { part.bounds.min[2] - bed };
        }
    }

    /// Puts shells together that touch, or of which one is inside the other.
    fn joined(&self, shells: &[Shell], shell_of: &[u32]) -> Groups {
        let mut groups = Groups::new(shells.len());
        let mut solids: Vec<u32> = (0..shells.len() as u32).filter(|i| shells[*i as usize].is_solid()).collect();
        // Only shells that overlap along one axis are compared. The best one is where they are
        // short compared with the distance between them.
        let crowding = |axis: usize| {
            let along = |i: &u32| (shells[*i as usize].bounds.min[axis], shells[*i as usize].bounds.max[axis]);
            let (low, high) = solids.iter().map(along).fold((f64::MAX, f64::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
            solids.iter().map(along).map(|(low, high)| high - low).sum::<f64>() / (high - low).max(f64::MIN_POSITIVE)
        };
        let axis = (0..3).min_by(|a, b| crowding(*a).total_cmp(&crowding(*b))).unwrap_or_default();
        let start = |shell: u32| shells[shell as usize].bounds.min[axis];
        solids.sort_by(|a, b| start(*a).total_cmp(&start(*b)));
        for (i, &a) in solids.iter().enumerate() {
            if (self.cancelled)() {
                break;
            }
            let area = grow(&shells[a as usize].bounds, CONTACT);
            let later = solids[i + 1..].iter().take_while(|b| start(**b) <= area.max[axis]);
            for &b in later.filter(|b| area.overlaps(&shells[**b as usize].bounds)) {
                if groups.of(a) != groups.of(b) && self.connected(a, b, shells, shell_of) {
                    groups.join(a, b);
                }
            }
        }
        groups
    }

    fn connected(&self, a: u32, b: u32, shells: &[Shell], shell_of: &[u32]) -> bool {
        let (small, large) =
            if shells[a as usize].triangles.len() <= shells[b as usize].triangles.len() { (a, b) } else { (b, a) };
        let around = grow(&shells[large as usize].bounds, CONTACT);
        let touches = |t: usize| {
            let corners = self.corners(t as u32);
            let area = Bounds::of(corners).map(|bounds| grow(&bounds, CONTACT)).filter(|area| area.overlaps(&around));
            let mut found = false;
            if let Some(area) = area {
                self.bvh.near(&area, |other| {
                    found = found || (shell_of[other as usize] == large && meet(corners, self.corners(other)));
                });
            }
            found
        };
        // Without contact a shell is all inside the other or all outside. The walls of cavities count
        // too, so that a ball in a hollow box is outside.
        let is_inside = |inner: u32, outer: u32| {
            let point = self.corners(shells[inner as usize].triangles[0] as u32)[0];
            self.depth(point, askew(UP), |t| shell_of[t as usize] != outer) > 0
                && self.depth(point, askew(UP), |t| shell_of[t as usize] == inner) > 0
        };
        shells[small as usize].triangles.iter().any(|&t| touches(t))
            || is_inside(small, large)
            || is_inside(large, small)
    }

    fn volume(&self, triangles: &[usize]) -> f64 {
        let Some(origin) = triangles.first().map(|&t| self.corners(t as u32)[0]) else { return 0.0 };
        let signed = triangles.iter().map(|&t| {
            let [a, b, c] = self.corners(t as u32).map(|p| sub(p, origin));
            dot(a, cross(b, c))
        });
        signed.sum::<f64>() / 6.0
    }

    /// Whether the bed or another part is close below a point of this one.
    fn rests(&self, foot: Point3, part: u32, bed: f64, gap: f64) -> bool {
        let below = |hit: &Hit| self.part_of[hit.triangle as usize] != part;
        foot[2] <= bed + BED || self.bvh.hits(foot, DOWN, gap).iter().any(below)
    }
}

/// Turns a direction a little, so that a line does not run along the edges of a model.
fn askew([x, y, z]: Point3) -> Point3 {
    [x + 0.013_091, y + 0.007_177, z + 0.003_719]
}

fn grow(bounds: &Bounds, by: f64) -> Bounds {
    Bounds { min: bounds.min.map(|x| x - by), max: bounds.max.map(|x| x + by) }
}

/// Whether an edge of one triangle reaches the other.
fn meet(a: [Point3; 3], b: [Point3; 3]) -> bool {
    let reaches = |[p, q, r]: [Point3; 3], other| {
        [(p, q), (q, r), (r, p)].into_iter().any(|(from, to)| {
            let edge = sub(to, from);
            let slack = CONTACT / dot(edge, edge).sqrt();
            intersect(from, edge, other).is_some_and(|(at, _)| (-slack..=1.0 + slack).contains(&at))
        })
    };
    reaches(a, b) || reaches(b, a)
}

/// For each edge, the triangle that has the same edge in the other direction.
fn neighbours(mesh: &Mesh) -> Vec<[u32; 3]> {
    let mut sides: Vec<(u32, u32, u32, u8)> = Vec::with_capacity(mesh.triangles.len() * 3);
    for (index, &[a, b, c]) in mesh.triangles.iter().enumerate() {
        for (side, (from, to)) in [(a, b), (b, c), (c, a)].into_iter().enumerate() {
            // The last bit is the direction, the others are the side.
            sides.push((from.min(to), from.max(to), index as u32, (side as u8) << 1 | u8::from(from < to)));
        }
    }
    sides.sort_unstable();
    let mut neighbours = vec![[NONE; 3]; mesh.triangles.len()];
    for edge in sides.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        let one_way = edge.iter().filter(|side| side.3 & 1 == 0);
        for (a, b) in one_way.zip(edge.iter().filter(|side| side.3 & 1 == 1)) {
            neighbours[a.2 as usize][(a.3 >> 1) as usize] = b.2;
            neighbours[b.2 as usize][(b.3 >> 1) as usize] = a.2;
        }
    }
    neighbours
}
