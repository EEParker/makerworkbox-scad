//! The tools for the edges of a solid.

use super::{Cut, Solid};
use crate::exact::edges::{Edge, opposite, outward, runs_on};
use crate::exact::surfaces::{is_curved, unit};
use crate::mesh::{Point3, cross, dot, sub};
use meshbrep::blend::{self, BlendEdge, BlendError, BlendFace, BlendSpec, Corner, End, Path, Profile, Source, Tool};
use meshbrep::{Curve, Face, Surface};
use scad_eval::{EdgeForm, atan2_degrees, cos_degrees, sin_degrees};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::f64::consts::TAU;

impl Solid {
    /// Describes the tools. `None` when there is something beside an edge for which there are none.
    pub(super) fn spec(&self, chosen: &[usize], cut: Cut, margin: Option<f64>) -> Option<BlendSpec> {
        let profile = match cut.form {
            EdgeForm::Fillet => Profile::Fillet,
            EdgeForm::Chamfer => Profile::Chamfer,
        };
        let (ends, corners) = self.ends(chosen, profile)?;
        let seams = self.seams();
        let seam = |place: usize| {
            let [a, b] = self.edges[chosen[place]].faces;
            seams.get(&(a.min(b), a.max(b))).into_iter().flatten()
        };
        let blend_edge = |(place, (&index, ends)): (usize, (&usize, [End; 2]))| {
            let edge = &self.edges[index];
            let [a, b] = edge.faces;
            let next = ends.iter().filter_map(|end| if let End::Chain { with } = end { Some(with.0) } else { None });
            let polygon: BTreeSet<u32> = seam(place).chain(next.flat_map(seam)).copied().collect();
            Some(BlendEdge {
                from: edge.points[0],
                to: if edge.vertices[0] == edge.vertices[1] { edge.points[0] } else { *edge.points.last()? },
                faces: [blend_face(&self.brep.faces[a])?, blend_face(&self.brep.faces[b])?],
                face_ids: [a as u32, b as u32],
                convex: edge.convex,
                path: self.path(edge, &ends, &polygon, profile),
                ends,
                margin,
            })
        };
        let edges = chosen.iter().zip(ends).enumerate().map(blend_edge).collect::<Option<_>>()?;
        Some(BlendSpec { profile, size: cut.size, edges, corners })
    }

    /// How the tools end where edges meet. `None` where they would need a corner that there is none for.
    fn ends(&self, chosen: &[usize], profile: Profile) -> Option<(Vec<[End; 2]>, Vec<Corner>)> {
        // The ends of edges at each vertex, as places in `chosen` and which end it is.
        let mut meeting: BTreeMap<u32, Vec<(usize, usize)>> = BTreeMap::new();
        for (place, edge) in chosen.iter().map(|&i| &self.edges[i]).enumerate() {
            if edge.vertices[0] != edge.vertices[1] {
                (0..2).for_each(|end| meeting.entry(edge.vertices[end]).or_default().push((place, end)));
            }
        }
        let around = self.by_vertex(0..self.edges.len());
        let onward = |(place, end): (usize, usize)| self.edges[chosen[place]].onward[end];
        let mut ends = vec![[End::Open { face: None }, End::Open { face: None }]; chosen.len()];
        let mut corners = Vec::new();
        let is_line = |place: usize| matches!(self.edges[chosen[place]].curve, Curve::Line { .. });
        for (vertex, mut left) in meeting {
            let origin = self.brep.vertices[vertex as usize];
            let pair = |left: &[(usize, usize)]| {
                let pairs = (0..left.len()).flat_map(|i| (i + 1..left.len()).map(move |j| (i, j)));
                pairs.into_iter().find(|&(i, j)| runs_on(onward(left[i]), onward(left[j])))
            };
            while let Some((i, j)) = pair(&left) {
                let (b, a) = (left.remove(j), left.remove(i));
                ends[a.0][a.1] = End::Chain { with: b };
                ends[b.0][b.1] = End::Chain { with: a };
            }
            let around = &around[&vertex];
            let faces: BTreeSet<usize> = around.iter().flat_map(|&edge| self.edges[edge].faces).collect();
            let is_flat = |face: &usize| matches!(self.brep.faces[*face].surface, Surface::Plane { .. });
            match left[..] {
                [a, b, c] if faces.len() == 3 && faces.iter().all(is_flat) && profile == Profile::Fillet => {
                    left.iter().for_each(|&(place, end)| ends[place][end] = End::Corner(corners.len()));
                    corners.push(Corner { vertex: origin, edges: [a, b, c] });
                }
                [_, _, _, ..] if profile == Profile::Fillet => return None,
                [a, b] if left.iter().all(|&(place, _)| is_line(place)) => {
                    let normal = unit(sub(onward(a), onward(b)));
                    ends[a.0][a.1] = End::Mitre { origin, normal, with: b };
                    ends[b.0][b.1] = End::Mitre { origin, normal: opposite(normal), with: a };
                }
                _ => {
                    for &(place, end) in &left {
                        let (edge, direction) = (&self.edges[chosen[place]], onward((place, end)));
                        // The edge can go on smoothly although the rest of it is not chosen.
                        let goes_on = around
                            .iter()
                            .map(|&other| &self.edges[other])
                            .any(|other| !other.smooth && !std::ptr::eq(other, edge) && edge.continues(other));
                        let walls = faces.iter().filter(|face| !edge.faces.contains(face) && is_flat(face));
                        let mut walls = walls.map(|&face| outward(&self.brep.faces[face], origin));
                        if goes_on {
                            ends[place][end] = End::Plane { origin, normal: direction };
                        } else if let Some(wall) = walls.find(|wall| dot(*wall, direction).abs() > 1e-6) {
                            let leaves = dot(wall, direction) > 0.0;
                            ends[place][end] = if leaves == edge.convex {
                                End::Open { face: Some((origin, wall)) }
                            } else {
                                End::Plane { origin, normal: if leaves { wall } else { opposite(wall) } }
                            };
                        }
                    }
                }
            }
        }
        Some((ends, corners))
    }

    /// For each two faces the vertices of the mesh between them.
    fn seams(&self) -> HashMap<(usize, usize), BTreeSet<u32>> {
        let of = &self.mesh.surfaces.as_ref().expect("a solid has surfaces").of;
        let sides = |triangle: &[u32; 3]| [0, 1, 2].map(|i| (triangle[i], triangle[(i + 1) % 3]));
        let faces: HashMap<(u32, u32), u32> =
            self.mesh.triangles.iter().zip(of).flat_map(|(t, &face)| sides(t).map(|side| (side, face))).collect();
        let mut seams: HashMap<(usize, usize), BTreeSet<u32>> = HashMap::new();
        for (&(from, to), &a) in &faces {
            if let Some(&b) = faces.get(&(to, from)).filter(|&&b| a < b) {
                seams.entry((a as usize, b as usize)).or_default().extend([from, to]);
            }
        }
        seams
    }

    /// Whether a straight or round edge gets the tool for free curves. That one follows the triangles
    /// beside the edge. The others follow at most the corners on it, which is not enough on a face that
    /// bends away. And the one for circles ends only on a plane through the axis.
    fn needs_free_tool(&self, edge: &Edge, ends: &[End; 2], profile: Profile) -> bool {
        let surfaces = edge.faces.map(|face| &self.brep.faces[face].surface);
        let is_oblique = |end: &End, center: Point3, axis: Point3, radius: f64| match *end {
            End::Plane { origin, normal } | End::Open { face: Some((origin, normal)) } => {
                dot(normal, axis).abs() > 1e-6 || dot(sub(center, origin), normal).abs() > 1e-6 * radius
            }
            _ => false,
        };
        let is_needed = match edge.curve {
            Curve::Line { .. } => profile == Profile::Fillet && surfaces.into_iter().any(is_curved),
            Curve::Circle { center, normal, radius, .. } => {
                surfaces.into_iter().any(|surface| matches!(surface, Surface::Sphere { .. } | Surface::Torus { .. }))
                    || ends.iter().any(|end| is_oblique(end, center, normal, radius))
            }
            _ => true,
        };
        is_needed && ends.iter().all(|end| matches!(end, End::Plane { .. } | End::Open { .. }))
    }

    /// Makes the tools. Fitted surfaces along round edges get their exact form.
    pub(super) fn tools(&self, chosen: &[usize], spec: &BlendSpec, segments: usize) -> Result<Vec<Tool>, BlendError> {
        let sides = |sweep: f64| ((segments as f64 * sweep / TAU - 1e-6).ceil() as u32).max(1);
        let mut tools = blend::tools(spec, &sides)?;
        for tool in &mut tools {
            for (&surface, source) in tool.blend.iter().zip(&tool.sources) {
                let Source::Edge(index) = *source else { continue };
                let edge = &spec.edges[index];
                let simple = self.simple_path(&self.edges[chosen[index]], &BTreeSet::new());
                let Some(path) = simple.filter(|_| matches!(edge.path, Path::Curve { .. })) else { continue };
                let ends = [End::Open { face: None }, End::Open { face: None }];
                let alone =
                    BlendSpec { edges: vec![BlendEdge { path, ends, ..edge.clone() }], corners: Vec::new(), ..*spec };
                let exact = blend::tools(&alone, &|_| 1).map_err(|_| BlendError::TooLarge(index))?;
                if let Some(exact) = exact.first() {
                    tool.mesh.surfaces[surface as usize] = exact.mesh.surfaces[exact.blend[0] as usize].clone();
                }
            }
        }
        Ok(tools)
    }

    fn path(&self, edge: &Edge, ends: &[End; 2], polygon: &BTreeSet<u32>, profile: Profile) -> Path {
        match self.simple_path(edge, polygon) {
            Some(path) if !self.needs_free_tool(edge, ends, profile) => path,
            _ => Path::Curve { points: edge.points.clone(), facets: edge.faces.map(|face| self.facets(face)) },
        }
    }

    fn simple_path(&self, edge: &Edge, polygon: &BTreeSet<u32>) -> Option<Path> {
        if edge.is_line() { Some(Path::Line) } else { self.arc(edge, polygon) }
    }

    /// The tool for circles, which follows the vertices that the mesh has along the edge and those
    /// that continue it.
    fn arc(&self, edge: &Edge, polygon: &BTreeSet<u32>) -> Option<Path> {
        let Curve::Circle { center, normal, radius, .. } = edge.curve else { return None };
        let sweep = edge.sweep();
        let ahead = unit(sub(edge.points[0], center));
        let left = cross(normal, ahead);
        // The angle from the start, which is negative before it, and the distance from the axis.
        let place = |&vertex: &u32| {
            let from = sub(self.mesh.vertices[vertex as usize], center);
            let (x, y) = (dot(from, ahead), dot(from, left));
            let angle = atan2_degrees(y, x).to_radians();
            let is_before = angle < ((sweep - TAU) / 2.0).min(-1e-9);
            let is_level = dot(from, normal).abs() < 1e-3 * radius;
            is_level.then_some((if is_before { angle + TAU } else { angle }, (x * x + y * y).sqrt()))
        };
        let places: Vec<(f64, f64)> = polygon.iter().filter_map(place).collect();
        // Two faces can meet in several places.
        let is_here = |&&(angle, distance): &&(f64, f64)| {
            (-1e-9..=sweep + 1e-9).contains(&angle) && (distance - radius).abs() < 1e-2 * radius
        };
        let mut sections: Vec<[f64; 2]> =
            places.iter().filter(is_here).map(|&(angle, distance)| [angle.max(0.0), distance - radius]).collect();
        // Where this edge ends between two vertices, the polygon is not on the circle.
        for end in [0.0, sweep].into_iter().filter(|_| edge.vertices[0] != edge.vertices[1]) {
            // Along the edge, and out from the circle.
            let local = |&(angle, distance): &(f64, f64)| {
                let turn = (angle - end).to_degrees();
                [distance * sin_degrees(turn), distance * cos_degrees(turn) - radius]
            };
            let near = places.iter().map(local).filter(|at| at[1].abs() < 0.5 * radius);
            let (before, after): (Vec<_>, Vec<_>) = near.partition(|at| at[0] < 0.0);
            let nearest = |side: Vec<[f64; 2]>| {
                side.into_iter().min_by(|a, b| (a[0] * a[0] + a[1] * a[1]).total_cmp(&(b[0] * b[0] + b[1] * b[1])))
            };
            if let (Some(a), Some(b)) = (nearest(before), nearest(after))
                && a[0].abs().min(b[0]) > 1e-6
            {
                sections.push([end, a[1] - a[0] * (b[1] - a[1]) / (b[0] - a[0])]);
            }
        }
        sections.sort_by(|a, b| a[0].total_cmp(&b[0]));
        Some(Path::Arc { center, axis: normal, radius, sweep, sections })
    }

    /// The triangles of a curved face.
    fn facets(&self, face: usize) -> Vec<[Point3; 3]> {
        if matches!(self.brep.faces[face].surface, Surface::Plane { .. }) {
            return Vec::new();
        }
        let triangles = self.brep.report.face_triangles[face].iter();
        triangles.map(|&triangle| self.mesh.corners(self.mesh.triangles[triangle as usize])).collect()
    }
}

fn blend_face(face: &Face) -> Option<BlendFace> {
    let convex = face.same_sense;
    Some(match face.surface {
        Surface::Plane { origin, .. } => BlendFace::Plane { origin, normal: outward(face, origin) },
        Surface::Cylinder { origin, axis, radius } => BlendFace::Cylinder { origin, axis, radius, convex },
        Surface::Cone { apex, axis, slope } => BlendFace::Cone { apex, axis, slope, convex },
        Surface::Sphere { center, radius } => BlendFace::Sphere { center, radius, convex },
        Surface::Torus { center, axis, major_radius, minor_radius } => {
            BlendFace::Torus { center, axis, major_radius, minor_radius, convex }
        }
        _ => return None,
    })
}
