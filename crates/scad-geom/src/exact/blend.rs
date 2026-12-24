//! Rounds and slants the edges of a solid.
//!
//! `meshbrep` makes a tool for each edge from the exact faces beside it, and Manifold cuts it off or
//! adds it. A tool that is too large for its surroundings leaves a wrong shape. So a result counts
//! only if it can be rebuilt, still has every old face once, shows every new one, and if each new face
//! touches only what is beside its edge or at the ends of it.

mod select;
mod tools;

use super::edges::{Edge, choose, edges};
use super::rebuild::{Failure, Stopped, rebuild};
use super::surfaces::{Known, Surfaces};
use crate::boolean::boolean_with_all_surfaces;
use crate::mesh::{Color, Mesh, Point3};
use crate::shape::BooleanOp;
use meshbrep::blend::{BlendError, BlendSpec, Source, Tool};
use meshbrep::{Brep, TaggedMesh};
use scad_eval::{EdgeChoice, EdgeForm};
use scad_syntax::Span;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

/// How far a tool may reach past the faces beside its edge, as shares of the size. Where it would
/// touch something else there, the next one is tried.
const MARGINS: [Option<f64>; 4] = [None, Some(0.25), Some(0.0625), Some(0.015625)];

/// What becomes of the edges.
#[derive(Clone, Copy)]
pub(crate) struct Cut {
    pub form: EdgeForm,
    pub size: f64,
    /// The sides that stand for a full circle.
    pub segments: usize,
    /// The call that the new faces belong to.
    pub span: Span,
}

/// What a call has done so far.
pub(crate) struct Progress<'a> {
    pub cancelled: &'a (dyn Fn() -> bool + Sync),
    /// The triangles of all tools and results.
    pub work: Cell<usize>,
}

/// The size does not fit.
#[derive(Debug, Default)]
pub(crate) struct Misfit {
    /// A point on an edge where it does not, if that is known.
    pub near: Option<Point3>,
    cause: Cause,
}

#[derive(Debug, Default, PartialEq)]
enum Cause {
    /// Something that shorter tools do not change.
    #[default]
    Size,
    /// A tool touches something that it should not.
    Reach,
    /// The result has no exact form, for this reason.
    Form(String),
}

type Attempt<T> = Result<Result<T, Misfit>, Stopped>;

/// A solid and its exact form. The surfaces of its mesh start with those of the faces, in the same
/// order.
pub(crate) struct Solid {
    pub mesh: Mesh,
    brep: Brep,
    edges: Vec<Edge>,
    /// Which faces are fillets or chamfers from here.
    is_new: Vec<bool>,
}

impl Solid {
    /// Finds the edges of a closed mesh. If that fails there is a reason.
    pub fn new(mesh: Mesh, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<Result<Self, String>, Stopped> {
        Ok(match rebuild(&mesh, None, cancelled)? {
            Ok(brep) => Ok(Self::from_faces(mesh, brep)),
            Err(failure) => Err(failure.reason),
        })
    }

    fn from_faces(mut mesh: Mesh, brep: Brep) -> Self {
        let known = mesh.surfaces.take().unwrap_or_default();
        let mut of = vec![u32::MAX; mesh.triangles.len()];
        let mut table = Vec::with_capacity(brep.faces.len());
        for (face, triangles) in brep.faces.iter().zip(&brep.report.face_triangles) {
            triangles.iter().for_each(|&triangle| of[triangle as usize] = table.len() as u32);
            let known = triangles.first().and_then(|&first| known.table.get(known.of[first as usize] as usize));
            table
                .push(Known { surface: face.surface.clone(), span: known.map_or(Span::default(), |known| known.span) });
        }
        // Some triangles are in no face. They fill gaps that there are only between flat triangles.
        let mut fillers: BTreeMap<u32, u32> = BTreeMap::new();
        for (triangle, of) in of.iter_mut().enumerate().filter(|(_, of)| **of == u32::MAX) {
            *of = *fillers.entry(known.of[triangle]).or_insert_with_key(|&old| {
                table.push(known.table[old as usize].clone());
                table.len() as u32 - 1
            });
        }
        mesh.surfaces = Some(Surfaces { table, of });
        Self { mesh, edges: edges(&brep), is_new: vec![false; brep.faces.len()], brep }
    }

    /// The edges that a call means, with those that continue them.
    pub fn choose(&self, choice: &EdgeChoice) -> Vec<usize> {
        let chosen = choose(choice, &self.edges);
        self.with_continuations((0..chosen.len()).filter(|&i| chosen[i]).collect())
    }

    /// Places in a list of edges, by the vertices where these end.
    fn by_vertex(&self, edges: impl IntoIterator<Item = usize>) -> BTreeMap<u32, Vec<usize>> {
        let mut places: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for edge in edges {
            let [start, end] = self.edges[edge].vertices;
            places.entry(start).or_default().push(edge);
            if start != end {
                places.entry(end).or_default().push(edge);
            }
        }
        places
    }

    fn with_continuations(&self, mut chosen: Vec<usize>) -> Vec<usize> {
        let mut found: BTreeSet<usize> = chosen.iter().copied().collect();
        let around = self.by_vertex((0..self.edges.len()).filter(|&edge| !self.edges[edge].smooth));
        while let Some(index) = chosen.pop() {
            let edge = &self.edges[index];
            for &other in edge.vertices.iter().filter_map(|vertex| around.get(vertex)).flatten() {
                let next = &self.edges[other];
                if other != index && next.convex == edge.convex && edge.continues(next) && found.insert(other) {
                    chosen.push(other);
                }
            }
        }
        found.into_iter().collect()
    }

    /// Rounds or slants edges.
    pub fn blend(&self, chosen: &[usize], cut: Cut, progress: &Progress) -> Attempt<Mesh> {
        let mut result: Option<Self> = None;
        for edges in self.passes(chosen) {
            let next = match &result {
                None => self.pass(&edges, cut, progress)?,
                Some(solid) => match self.remains(&edges, solid) {
                    Ok(edges) => solid.pass(&edges, cut, progress)?,
                    Err(misfit) => return Ok(Err(misfit)),
                },
            };
            match next {
                Ok(solid) => result = Some(solid),
                Err(misfit) => return Ok(Err(misfit)),
            }
        }
        Ok(Ok(result.map_or_else(|| self.mesh.clone(), |solid| solid.mesh)))
    }

    /// Divides edges into those that are done at the same time, which are all convex or all concave.
    ///
    /// Where one edge of a kind meets several of the other, it comes first. Then the outline that
    /// those are part of runs around its new face, whether that is in an inner corner of the outline
    /// or at the foot of an upright edge.
    fn passes(&self, chosen: &[usize]) -> Vec<Vec<usize>> {
        let meeting = self.by_vertex(chosen.iter().copied());
        // Edges of a kind that meet stay together.
        let mut group: BTreeMap<usize, usize> = BTreeMap::new();
        for &first in chosen {
            let mut left = vec![first];
            while let Some(edge) = left.pop() {
                if group.contains_key(&edge) {
                    continue;
                }
                group.insert(edge, first);
                let others = self.edges[edge].vertices.iter().flat_map(|vertex| &meeting[vertex]);
                left.extend(others.filter(|&&other| self.edges[other].convex == self.edges[edge].convex));
            }
        }
        // Pairs of groups, of which the first comes before the second.
        let mut order: BTreeSet<(usize, usize)> = BTreeSet::new();
        for edges in meeting.values() {
            let (convex, concave): (Vec<usize>, Vec<usize>) = edges.iter().partition(|&&edge| self.edges[edge].convex);
            if let (Some(convex_group), Some(concave_group)) = (convex.first(), concave.first()) {
                let pair = (group[concave_group], group[convex_group]);
                order.insert(if convex.len() == 1 && concave.len() > 1 { (pair.1, pair.0) } else { pair });
            }
        }
        let mut left: BTreeSet<usize> = group.values().copied().collect();
        let mut passes = Vec::new();
        while !left.is_empty() {
            let waits = |after: &usize| order.iter().any(|(first, second)| second == after && left.contains(first));
            let mut ready: Vec<usize> = left.iter().copied().filter(|group| !waits(group)).collect();
            if ready.is_empty() {
                // They wait for each other. The checks tell if it works like this.
                ready = left.iter().copied().collect();
            }
            let convex = ready.iter().all(|&group| self.edges[group].convex);
            ready.retain(|&group| self.edges[group].convex == convex);
            left.retain(|group| !ready.contains(group));
            passes.push(chosen.iter().copied().filter(|edge| ready.contains(&group[edge])).collect());
        }
        passes
    }

    /// Finds edges of this solid in one that was made from it.
    fn remains(&self, wanted: &[usize], result: &Self) -> Result<Vec<usize>, Misfit> {
        let mut found = Vec::new();
        for edge in wanted.iter().map(|&edge| &self.edges[edge]) {
            let is_part = |part: &Edge| part.convex == edge.convex && !part.smooth && edge.contains(part);
            let parts = (0..result.edges.len()).filter(|&part| is_part(&result.edges[part]));
            let before = found.len();
            found.extend(parts);
            if found.len() == before {
                return Err(Misfit { near: Some(edge.middle), cause: Cause::Size });
            }
        }
        // Where a new face interrupts an outline, its own edge fills the gap.
        let ends: BTreeSet<u32> = found.iter().flat_map(|&edge| result.edges[edge].vertices).collect();
        let kind = found.first().map(|&edge| result.edges[edge].convex);
        let fills = |edge: &Edge| {
            Some(edge.convex) == kind
                && !edge.smooth
                && edge.faces.iter().filter(|&&face| result.is_new[face]).count() == 1
                && edge.vertices.iter().all(|vertex| ends.contains(vertex))
        };
        found.extend((0..result.edges.len()).filter(|&edge| fills(&result.edges[edge])));
        Ok(result.with_continuations(found))
    }

    /// Does this to edges that are all convex or all concave.
    fn pass(&self, chosen: &[usize], cut: Cut, progress: &Progress) -> Attempt<Self> {
        let mut misfit = Misfit::default();
        for margin in MARGINS {
            let Some(spec) = self.spec(chosen, cut, margin.map(|share| share * cut.size)) else { break };
            let tools = match self.tools(chosen, &spec, cut.segments) {
                Ok(tools) => tools,
                Err(error) => {
                    if let BlendError::TooLarge(edge) | BlendError::TooShort(edge) = error {
                        misfit.near = Some(self.edges[chosen[edge]].middle);
                    }
                    // In a small hole, a tool can reach across the axis.
                    continue;
                }
            };
            if (progress.cancelled)() {
                return Err(Stopped);
            }
            match self.apply(chosen, &spec, &tools, cut.span, progress)? {
                Err(next) if next.cause == Cause::Reach || next.cause != misfit.cause => misfit = next,
                result => return Ok(result),
            }
        }
        Ok(Err(misfit))
    }

    /// Cuts with the tools, or adds them, and checks what comes out.
    fn apply(
        &self,
        chosen: &[usize],
        spec: &BlendSpec,
        tools: &[Tool],
        span: Span,
        progress: &Progress,
    ) -> Attempt<Self> {
        // For each new surface its edges. The surfaces of the tools follow those of this solid.
        let mut made: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        let mut meshes = vec![self.mesh.clone()];
        let mut first = self.mesh.surfaces.as_ref().map_or(0, |surfaces| surfaces.table.len()) as u32;
        for tool in tools {
            let edges = |source: &Source| match source {
                Source::Edge(edge) => vec![chosen[*edge]],
                Source::Corner(corner) => spec.corners[*corner].edges.map(|(edge, _)| chosen[edge]).to_vec(),
            };
            let color = tool.sources.first().map(|source| self.color(edges(source)[0])).unwrap_or_default();
            made.extend(tool.blend.iter().map(|surface| first + surface).zip(tool.sources.iter().map(edges)));
            first += tool.mesh.surfaces.len() as u32;
            meshes.push(tool_mesh(&tool.mesh, color, span));
        }
        let op = if self.edges[chosen[0]].convex { BooleanOp::Difference } else { BooleanOp::Union };
        let Ok(mesh) = boolean_with_all_surfaces(op, &Vec::from_iter(&meshes)) else {
            return Ok(Err(self.misfit(None, Cause::Reach)));
        };
        let triangles = meshes[1..].iter().chain([&mesh]).map(|mesh| mesh.triangles.len());
        progress.work.update(|work| work + triangles.sum::<usize>());
        let of = |triangle: &u32| mesh.surfaces.as_ref().map_or(0, |surfaces| surfaces.of[*triangle as usize]);
        let brep = match rebuild(&mesh, None, progress.cancelled)? {
            Ok(brep) => brep,
            Err(Failure { triangles, reason }) => {
                let edges = triangles.iter().find_map(|triangle| made.get(&of(triangle)));
                return Ok(Err(self.misfit(edges, Cause::Form(reason))));
            }
        };
        let shown: Vec<BTreeSet<u32>> =
            brep.report.face_triangles.iter().map(|triangles| triangles.iter().map(of).collect()).collect();
        let mut solid = Self::from_faces(mesh, brep);
        let is_new = |surface: &u32| self.is_new.get(*surface as usize).copied().unwrap_or(made.contains_key(surface));
        solid.is_new = shown.iter().map(|surfaces| surfaces.iter().any(is_new)).collect();
        Ok(self.compare(&shown, &solid.edges, &made).map(|()| solid))
    }

    fn misfit(&self, edges: Option<&Vec<usize>>, cause: Cause) -> Misfit {
        Misfit { near: edges.map(|edges| self.edges[edges[0]].middle), cause }
    }

    /// The colour beside an edge.
    fn color(&self, edge: usize) -> Color {
        let triangles = &self.brep.report.face_triangles[self.edges[edge].faces[0]];
        triangles.first().map_or(Color::NONE, |&triangle| self.mesh.colors[triangle as usize])
    }

    /// Compares the faces of a result, given by the surfaces that are in each, with those of this
    /// solid. `made` has the edges of each new surface.
    fn compare(&self, shown: &[BTreeSet<u32>], edges: &[Edge], made: &BTreeMap<u32, Vec<usize>>) -> Result<(), Misfit> {
        let is_old = |surface: &&u32| (**surface as usize) < self.brep.faces.len();
        let mut times: BTreeMap<u32, usize> =
            (0..self.brep.faces.len() as u32).chain(made.keys().copied()).map(|surface| (surface, 0)).collect();
        for surfaces in shown {
            let new = surfaces.iter().find_map(|surface| made.get(surface));
            match (surfaces.iter().filter(is_old).count(), new) {
                (1, None) | (0, Some(_)) => {}
                _ => return Err(self.misfit(new, Cause::Reach)),
            }
            for surface in surfaces {
                times.entry(*surface).and_modify(|times| *times += 1);
            }
        }
        if let Some((surface, _)) = times.iter().find(|(_, times)| **times != 1) {
            return Err(self.misfit(made.get(surface), Cause::Size));
        }
        for [a, b] in edges.iter().flat_map(|edge| [edge.faces, [edge.faces[1], edge.faces[0]]]) {
            let sources = |face: usize| shown[face].iter().filter_map(|surface| made.get(surface)).flatten();
            let Some(&first) = sources(a).next() else { continue };
            let may_touch = match shown[b].iter().find(is_old) {
                Some(&face) => sources(a).any(|&edge| self.is_beside(face as usize, edge)),
                None => sources(a).any(|&edge| sources(b).any(|&other| self.meet(edge, other))),
            };
            if !may_touch {
                return Err(self.misfit(Some(&vec![first]), Cause::Size));
            }
        }
        Ok(())
    }

    /// Whether a face has a corner in common with an edge, or the edge itself.
    fn is_beside(&self, face: usize, edge: usize) -> bool {
        (0..self.edges.len()).any(|other| self.edges[other].faces.contains(&face) && self.meet(edge, other))
    }

    /// Whether two edges have a corner in common, or are the same.
    fn meet(&self, a: usize, b: usize) -> bool {
        self.edges[a].vertices.iter().any(|vertex| self.edges[b].vertices.contains(vertex))
    }
}

fn tool_mesh(tool: &TaggedMesh, color: Color, span: Span) -> Mesh {
    let mut mesh = Mesh::new(tool.positions.clone(), tool.triangles.clone());
    mesh.surfaces = Some(Surfaces::new(tool.surfaces.clone(), tool.triangle_surface.clone()));
    mesh.paint(color);
    mesh.made_at(span)
}
