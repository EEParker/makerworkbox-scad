//! Computes the geometry of a node tree.

mod edge_blend;
mod pick;

pub use pick::{EdgeGroup, PickedEdge, Step};

use crate::boolean::{NotClosed, boolean, project};
use crate::exact;
use crate::extrude::{linear_extrude, rotate_extrude};
use crate::fingerprint::{Fingerprint, Fingerprints, fingerprint};
use crate::hull::{hull_2d, hull_3d};
use crate::mesh::{Color, Mesh, TooLarge, check_size, determinant};
use crate::minkowski::minkowski;
use crate::polyhedron::polyhedron;
use crate::shape::{BooleanOp, Point2, Shape};
use crate::{Fonts, import, primitives, surface};
use rustc_hash::{FxHashMap, FxHashSet};
use scad_eval::{
    Fragments, IDENTITY, MAX_ARC_SEGMENTS, Matrix, Message, MessageKind, Node, NodeKind, Offset, RotateExtrude,
};
use scad_syntax::Span;
use std::collections::BTreeSet;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    Flat(Shape),
    Solid(Mesh),
}

impl Geometry {
    pub fn is_empty(&self) -> bool {
        match self {
            Geometry::Flat(shape) => shape.is_empty(),
            Geometry::Solid(mesh) => mesh.is_empty(),
        }
    }

    /// Unlike an empty geometry, a flattened solid still has points.
    fn has_no_points(&self) -> bool {
        match self {
            Geometry::Flat(shape) => shape.is_empty(),
            Geometry::Solid(mesh) => mesh.vertices.is_empty(),
        }
    }

    fn transform(&mut self, matrix: &Matrix) {
        match self {
            Geometry::Flat(shape) => shape.transform(matrix),
            Geometry::Solid(mesh) => mesh.transform(matrix),
        }
    }

    fn paint(&mut self, color: Color) {
        match self {
            Geometry::Flat(shape) => shape.color = color,
            Geometry::Solid(mesh) => mesh.paint(color),
        }
    }

    fn dimension(&self) -> &'static str {
        match self {
            Geometry::Flat(_) => "2D",
            Geometry::Solid(_) => "3D",
        }
    }
}

/// What a program draws.
#[derive(Default)]
pub struct Rendered {
    /// `None` when the program produces no geometry.
    pub geometry: Option<Arc<Geometry>>,
    /// Objects marked with `#`, which are also part of `geometry`.
    pub highlighted: Vec<Arc<Geometry>>,
    /// Objects marked with `%`, which are not part of `geometry`.
    pub background: Vec<Arc<Geometry>>,
    pub messages: Vec<Message>,
    /// The run was cancelled and the result is incomplete.
    pub cancelled: bool,
}

/// Runs since an unused result was last needed before it is dropped.
const CACHE_AGE: u32 = 8;

#[derive(Default)]
struct Cache {
    entries: FxHashMap<Fingerprint, (Option<Arc<Geometry>>, u32)>,
    run: u32,
    /// Results with messages from the deep parts of the tree that is computed now, by the address of the
    /// node, because messages say where something is.
    below: FxHashMap<usize, Output>,
}

/// Renders node trees, reusing the geometry of subtrees that did not change since earlier runs.
#[derive(Default)]
pub struct Renderer {
    fonts: Fonts,
    cache: Mutex<Cache>,
}

#[derive(Clone)]
struct Output {
    /// `None` means an empty result.
    geometry: Option<Arc<Geometry>>,
    messages: Vec<Message>,
}

/// The node that a `!` modifier selects, or the root itself.
pub fn effective_root(root: &Node) -> &Node {
    fn marked(node: &Node) -> Option<&Node> {
        if node.modifiers.root { Some(node) } else { node.children.iter().find_map(marked) }
    }
    marked(root).unwrap_or(root)
}

impl Renderer {
    pub fn new(fonts: Fonts) -> Self {
        Self { fonts, cache: Mutex::default() }
    }

    pub fn fonts(&self) -> &Fonts {
        &self.fonts
    }

    pub fn fonts_mut(&mut self) -> &mut Fonts {
        // Text that was drawn with a substitute may look different now.
        self.cache = Mutex::default();
        &mut self.fonts
    }

    /// The font families that were looked for in vain since the last call.
    pub fn take_missing_fonts(&mut self) -> BTreeSet<String> {
        self.fonts.take_missing()
    }

    /// Computes everything a tree draws. `cancelled` is polled between operations.
    pub fn render(&self, root: &Node, cancelled: &(dyn Fn() -> bool + Sync)) -> Rendered {
        let root = effective_root(root);
        self.with_cache(|cache| cache.run += 1);
        let mut rendered = with_workers(|| self.render_all(root, cancelled));
        rendered.cancelled = cancelled();
        self.with_cache(|cache| {
            let run = cache.run;
            cache.entries.retain(|_, (_, used)| run - *used < CACHE_AGE);
        });
        rendered
    }

    fn render_all(&self, root: &Node, cancelled: &(dyn Fn() -> bool + Sync)) -> Rendered {
        let task = Task { renderer: self, cancelled, exact: None };
        let prints = fingerprint(root);
        if cfg!(target_arch = "wasm32") {
            task.start_below(root, &prints, 0);
        }
        let output = task.render(root, &prints);
        self.with_cache(|cache| cache.below.clear());
        let mut rendered = Rendered {
            geometry: output.geometry.filter(|g| !g.is_empty()),
            messages: output.messages,
            ..Rendered::default()
        };
        for child in &root.children {
            task.overlays(child, &IDENTITY, &mut rendered);
        }
        rendered
    }

    /// Computes what a tree draws together with the exact lines, circles and surfaces that it is made
    /// of. `segments`, a multiple of 4, is how many sides stand for a full circle, whatever `$fa` and
    /// `$fs` say. With a small `$fn`, circles are polygons. Messages name what has no exact form and is flat.
    pub fn render_exact(&self, root: &Node, segments: usize, cancelled: &(dyn Fn() -> bool + Sync)) -> Rendered {
        self.render_sides(root, Sides::Exactly(segments), cancelled)
    }

    pub(crate) fn render_sides(&self, root: &Node, sides: Sides, cancelled: &(dyn Fn() -> bool + Sync)) -> Rendered {
        let root = effective_root(root);
        let task = Task { renderer: self, cancelled, exact: Some(sides) };
        let Output { geometry, mut messages } = with_workers(|| task.render(root, &fingerprint(root)));
        // A loop makes the same object many times.
        let mut seen = FxHashSet::default();
        messages.retain(|message| seen.insert((message.text.clone(), message.span)));
        Rendered {
            geometry: geometry.filter(|geometry| !geometry.is_empty()),
            messages,
            cancelled: cancelled(),
            ..Rendered::default()
        }
    }

    fn with_cache<T>(&self, action: impl FnOnce(&mut Cache) -> T) -> T {
        // A panic cannot leave the cache half updated, so a poisoned lock is still usable.
        action(&mut self.cache.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Runs an action on threads with enough stack for deeply nested trees. While a thread waits for
/// others it takes on more work, so that its stack can hold several branches of a tree. Without
/// memory for such threads, the usual ones have to do.
#[cfg(not(target_arch = "wasm32"))]
fn with_workers<T: Send>(action: impl FnOnce() -> T + Send) -> T {
    const STACK_SIZE: usize = 1 << 28;
    static WORKERS: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    let start = || {
        let pool = rayon::ThreadPoolBuilder::new().stack_size(STACK_SIZE);
        pool.thread_name(|index| format!("scad-geom-{index}")).build().ok()
    };
    match WORKERS.get_or_init(start) {
        Some(workers) => workers.install(action),
        None => action(),
    }
}

#[cfg(target_arch = "wasm32")]
fn with_workers<T>(action: impl FnOnce() -> T) -> T {
    action()
}

struct Task<'a> {
    renderer: &'a Renderer,
    cancelled: &'a (dyn Fn() -> bool + Sync),
    /// The sides of a circle when the exact surfaces are wanted.
    exact: Option<Sides>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sides {
    /// Whatever the source asks for.
    Exactly(usize),
    /// What the source asks for, but not less than this and a multiple of 4.
    AtLeast(usize),
}

/// The sides of a circle for measuring a round object. Its size is right to 0.002 %.
pub(crate) const FINE: usize = 512;
/// A model with more triangles than this is measured with fewer sides. Its round objects are small
/// compared with all of it, and gigabytes would be needed.
const MAX_MEASURED: usize = 10_000_000;

impl Sides {
    /// The sides of a circle with these settings and this radius.
    fn of(self, fragments: &Fragments, radius: f64) -> usize {
        match self {
            Self::Exactly(sides) => sides,
            Self::AtLeast(least) => fragments.segments(radius).clamp(least, MAX_ARC_SEGMENTS).next_multiple_of(4),
        }
    }
}

/// With this `$fn` or a larger one, somebody wants a smooth circle and not a polygon.
const SMOOTH: f64 = 24.0;

fn is_round(fragments: &Fragments) -> bool {
    fragments.count <= 0.0 || fragments.count >= SMOOTH
}

/// A child that takes part in an operation.
struct Operand {
    geometry: Option<Arc<Geometry>>,
    span: Span,
}

fn warning(text: impl Into<String>, span: Span) -> Message {
    Message { kind: MessageKind::Warning, text: text.into(), span: Some(span) }
}

fn error(text: impl Into<String>, span: Span) -> Message {
    Message { kind: MessageKind::Error, text: text.into(), span: Some(span) }
}

/// The name of a node that is always flat, although the exact form may be round.
fn never_exact(kind: &NodeKind) -> Option<&'static str> {
    Some(match kind {
        NodeKind::Hull => "hull()",
        NodeKind::Minkowski { .. } => "minkowski()",
        NodeKind::Fill => "fill()",
        NodeKind::Projection { .. } => "projection()",
        NodeKind::Polyhedron { .. } => "polyhedron()",
        NodeKind::Text(_) => "text()",
        NodeKind::Import(_) => "import()",
        NodeKind::Surface { .. } => "surface()",
        _ => return None,
    })
}

fn takes_part(node: &Node) -> bool {
    let absent = matches!(node.kind, NodeKind::Flow) && !node.children.iter().any(takes_part);
    !absent && !node.modifiers.disable && !node.modifiers.background
}

/// So many levels of a tree are computed in one go when the stack is small.
const LEVELS: usize = 100;

impl Task<'_> {
    /// Computes the deepest parts of a tree first. Because results are remembered, the rest of the work
    /// needs only a small stack, such as browsers have.
    fn start_below(&self, node: &Node, prints: &Fingerprints, depth: usize) {
        if node.modifiers.disable || node.modifiers.background {
            return;
        }
        for (child, prints) in node.children.iter().zip(&prints.children) {
            self.start_below(child, prints, depth + 1);
        }
        if depth > 0 && depth.is_multiple_of(LEVELS) {
            let output = self.render(node, prints);
            if !output.messages.is_empty() {
                self.renderer.with_cache(|cache| cache.below.insert(std::ptr::from_ref(node) as usize, output));
            }
        }
    }

    fn render(&self, node: &Node, prints: &Fingerprints) -> Output {
        if self.exact.is_some() {
            // Not remembered: surfaces know their place in the source, and the same object can be in several.
            let mut messages = Vec::new();
            let geometry = if (self.cancelled)() { None } else { self.compute_exact(node, prints, &mut messages) };
            return Output { geometry: geometry.filter(|geometry| !geometry.has_no_points()), messages };
        }
        let renderer = self.renderer;
        let cached = renderer.with_cache(|cache| {
            let run = cache.run;
            cache.entries.get_mut(&prints.own).map(|(geometry, used)| {
                *used = run;
                geometry.clone()
            })
        });
        if let Some(geometry) = cached {
            return Output { geometry, messages: Vec::new() };
        }
        if cfg!(target_arch = "wasm32")
            && let Some(output) =
                renderer.with_cache(|cache| cache.below.get(&(std::ptr::from_ref(node) as usize)).cloned())
        {
            return output;
        }
        let mut messages = Vec::new();
        if (self.cancelled)() {
            return Output { geometry: None, messages };
        }
        let geometry = self.compute(node, prints, &mut messages).filter(|geometry| !geometry.has_no_points());
        // Results with messages are computed again, so that the messages show up in every run.
        if messages.is_empty() && !(self.cancelled)() {
            renderer.with_cache(|cache| cache.entries.insert(prints.own, (geometry.clone(), cache.run)));
        }
        Output { geometry, messages }
    }

    fn operands(&self, node: &Node, prints: &Fingerprints, messages: &mut Vec<Message>) -> Vec<Operand> {
        let children: Vec<_> =
            node.children.iter().zip(&prints.children).filter(|(child, _)| takes_part(child)).collect();
        let render = |(child, prints): &(&Node, &Fingerprints)| (self.render(child, prints), child.span);
        #[cfg(not(target_arch = "wasm32"))]
        let outputs: Vec<_> = {
            use rayon::prelude::*;
            if children.len() > 1 {
                children.par_iter().map(render).collect()
            } else {
                children.iter().map(render).collect()
            }
        };
        #[cfg(target_arch = "wasm32")]
        let outputs: Vec<_> = children.iter().map(render).collect();
        let operand = |(output, span): (Output, Span)| {
            messages.extend(output.messages);
            Operand { geometry: output.geometry, span }
        };
        outputs.into_iter().map(operand).collect()
    }

    /// The same as `compute`, with exact curves or surfaces.
    fn compute_exact(&self, node: &Node, prints: &Fingerprints, messages: &mut Vec<Message>) -> Option<Arc<Geometry>> {
        if let Some(name) = never_exact(&node.kind) {
            self.is_flat(name, node, messages);
            return self.compute_flat(node, prints, messages);
        }
        if let NodeKind::RotateExtrude(params) = &node.kind
            && !is_round(&params.fragments)
        {
            // Says what is flat in the shape that turns.
            self.flat_union(node, prints, messages);
            return self.compute_flat(node, prints, messages);
        }
        let geometry = Arc::unwrap_or_clone(self.compute(node, prints, messages)?);
        Some(Arc::new(match (&node.kind, geometry) {
            (NodeKind::Square { .. }, Geometry::Flat(shape)) => Geometry::Flat(shape.with_lines()),
            (NodeKind::Circle { radius, fragments }, Geometry::Flat(shape)) => {
                Geometry::Flat(if is_round(fragments) { shape.with_circle(*radius) } else { shape.with_lines() })
            }
            (NodeKind::Sketch { outlines, fragments }, Geometry::Flat(shape)) => {
                let drawn = exact::sketched(outlines, |radius| self.fragments(fragments, radius));
                let drawn = if is_round(fragments) { drawn } else { drawn.with_lines() };
                Geometry::Flat(shape.traced(&drawn.sides()))
            }
            (NodeKind::Polygon { points, paths, .. }, Geometry::Flat(shape)) => {
                let drawn = Shape { outlines: polygon_outlines(points, paths.as_deref()), ..Shape::default() };
                Geometry::Flat(shape.traced(&drawn.with_lines().sides()))
            }
            (kind, Geometry::Solid(mesh)) => {
                if matches!(kind, NodeKind::RotateExtrude(_)) && mesh.has_surface(|s| *s == exact::Surface::Faceted) {
                    self.is_flat("A tube of rotate_extrude() that crosses the axis", node, messages);
                }
                let mesh = match kind {
                    NodeKind::Sphere { radius, fragments } if is_round(fragments) && !mesh.is_empty() => {
                        exact::sphere(*radius, self.segments(fragments, *radius))
                    }
                    NodeKind::Cylinder { radius1, radius2, fragments, .. } if is_round(fragments) => {
                        exact::cone_or_cylinder(mesh, *radius1, *radius2)
                    }
                    NodeKind::Cube { .. } | NodeKind::Sphere { .. } | NodeKind::Cylinder { .. } => exact::facets(mesh),
                    NodeKind::LinearExtrude(_) | NodeKind::RotateExtrude(_) => mesh,
                    _ => return Some(Arc::new(Geometry::Solid(mesh))),
                };
                Geometry::Solid(mesh.made_at(node.span))
            }
            (_, geometry) => geometry,
        }))
    }

    /// The geometry as it is displayed, for what has no exact form.
    fn compute_flat(&self, node: &Node, prints: &Fingerprints, messages: &mut Vec<Message>) -> Option<Arc<Geometry>> {
        let output = Task { exact: None, ..*self }.render(node, prints);
        messages.extend(output.messages);
        Some(Arc::new(match Arc::unwrap_or_clone(output.geometry?) {
            Geometry::Flat(shape) => Geometry::Flat(shape.with_lines()),
            Geometry::Solid(mesh) => Geometry::Solid(mesh.with_facets().made_at(node.span)),
        }))
    }

    /// Warns about a round object that is flat in the file. On the screen everything is.
    fn is_flat(&self, what: &str, node: &Node, messages: &mut Vec<Message>) {
        if let Some(Sides::Exactly(_)) = self.exact {
            messages.push(warning(format!("{what} has no exact form, so its faces are flat"), node.span));
        }
    }

    /// The settings for circles with a radius. The exact form does not take them from the source.
    fn fragments(&self, fragments: &Fragments, radius: f64) -> Fragments {
        let count = match self.exact.filter(|_| is_round(fragments)) {
            None => fragments.count,
            Some(sides) => sides.of(fragments, radius) as f64,
        };
        Fragments { count, ..*fragments }
    }

    /// Tiny circles have three sides on screen, but they can become large later.
    fn segments(&self, fragments: &Fragments, radius: f64) -> usize {
        let exact = self.exact.filter(|_| is_round(fragments));
        exact.map_or_else(|| fragments.segments(radius), |sides| sides.of(fragments, radius))
    }

    fn compute(&self, node: &Node, prints: &Fingerprints, messages: &mut Vec<Message>) -> Option<Arc<Geometry>> {
        let geometry = match &node.kind {
            NodeKind::Group | NodeKind::Flow | NodeKind::Union | NodeKind::Render { .. } => {
                return self.combine(BooleanOp::Union, node, prints, messages);
            }
            NodeKind::Difference => return self.combine(BooleanOp::Difference, node, prints, messages),
            NodeKind::Intersection => return self.combine(BooleanOp::Intersection, node, prints, messages),
            NodeKind::Transform(matrix) => {
                let mut geometry = self.combine(BooleanOp::Union, node, prints, messages)?;
                if !matrix.iter().flatten().all(|x| x.is_finite()) {
                    messages
                        .push(warning("Transformation matrix contains NaN or infinity, removing object", node.span));
                    return None;
                }
                if !keeps_form(&geometry, matrix) {
                    self.is_flat("A round object with uneven scaling", node, messages);
                    return self.compute_flat(node, prints, messages);
                }
                let geometry_mut = Arc::make_mut(&mut geometry);
                if let Geometry::Solid(mesh) = geometry_mut
                    && determinant(matrix) == 0.0
                {
                    mesh.flatten();
                }
                geometry_mut.transform(matrix);
                return Some(geometry);
            }
            NodeKind::Color(components) => {
                let mut geometry = self.combine(BooleanOp::Union, node, prints, messages)?;
                if components[0] >= 0.0 {
                    let mut components = *components;
                    if components[3] < 0.0 {
                        components[3] = 1.0;
                    }
                    Arc::make_mut(&mut geometry).paint(Color::from_components(components));
                }
                return Some(geometry);
            }
            NodeKind::Resize { size, auto, .. } => {
                let mut geometry = self.combine(BooleanOp::Union, node, prints, messages)?;
                let mut extents = geometry.extents();
                // The exact size decides, not that of a coarse mesh.
                if let Some(fine) = self.exact.and_then(|sides| finer(sides, &geometry)) {
                    let fine = Task { exact: Some(Sides::Exactly(fine)), ..*self };
                    if let Some(measured) = fine.combine(BooleanOp::Union, node, prints, messages) {
                        extents = measured.extents();
                    }
                }
                let matrix = resize_matrix(extents, *size, *auto);
                if !keeps_form(&geometry, &matrix) {
                    self.is_flat("A round object with uneven scaling", node, messages);
                    return self.compute_flat(node, prints, messages);
                }
                Arc::make_mut(&mut geometry).transform(&matrix);
                return Some(geometry);
            }
            NodeKind::Hull => self.hull(node, prints, messages)?,
            NodeKind::Minkowski { .. } => return self.minkowski(node, prints, messages),
            NodeKind::Fill => Geometry::Flat(self.flat_union(node, prints, messages)?.fill()),
            NodeKind::Offset(offset) => {
                let shape = self.flat_union(node, prints, messages)?;
                Geometry::Flat(match offset {
                    Offset::Round { radius, fragments } => {
                        let segments = self.segments(fragments, radius.abs()).min(MAX_ARC_SEGMENTS);
                        if self.exact.is_some() {
                            let join = exact::Join::Round { segments, flat: !is_round(fragments) };
                            shape.offset_exact(*radius, join)
                        } else {
                            shape.offset_round(*radius, segments)
                        }
                    }
                    Offset::Delta { delta, chamfer, .. } if self.exact.is_some() => {
                        shape.offset_exact(*delta, if *chamfer { exact::Join::Chamfer } else { exact::Join::Sharp })
                    }
                    Offset::Delta { delta, chamfer, .. } => shape.offset_delta(*delta, *chamfer),
                })
            }
            NodeKind::EdgeBlend(blend) => return self.edge_blend(blend, node, prints, messages),
            NodeKind::Projection { cut, .. } => {
                let mesh = self.solid_union(node, prints, messages)?;
                match project(&mesh, *cut) {
                    Ok(outlines) => Geometry::Flat(Shape::from_nonzero(&outlines)),
                    Err(NotClosed { .. }) => {
                        messages.push(warning("The object is not closed, so it has no projection", node.span));
                        return None;
                    }
                }
            }
            NodeKind::LinearExtrude(params) => {
                let shape = self.flat_union(node, prints, messages)?;
                if self.exact.is_some() && !exact::can_extrude(&shape, params) {
                    self.is_flat("linear_extrude() with these settings", node, messages);
                    return self.compute_flat(node, prints, messages);
                }
                self.painted(self.limited(linear_extrude(&shape, params), node, messages)?, &shape)
            }
            NodeKind::RotateExtrude(params) => {
                let mut shape = self.flat_union(node, prints, messages)?;
                if self.exact.is_some() {
                    shape.snap_to_axis();
                }
                if let Some((min, max)) = shape.bounds()
                    && min[0] < 0.0
                    && max[0] > 0.0
                {
                    let text = format!(
                        "Children of rotate_extrude() may not lie across the Y axis (Range of X coords for all children [{:.2} : {:.2}])",
                        min[0], max[0]
                    );
                    messages.push(error(text, node.span));
                    return None;
                }
                let radius = shape.bounds().map_or(0.0, |(min, max)| max[0].max(-min[0]));
                let fragments = self.fragments(&params.fragments, radius);
                let params = RotateExtrude { fragments, ..params.clone() };
                self.painted(self.limited(rotate_extrude(&shape, &params), node, messages)?, &shape)
            }
            NodeKind::Cube { size, center } => Geometry::Solid(primitives::cuboid(*size, *center)),
            NodeKind::Sphere { radius, fragments } => {
                let segments = self.segments(fragments, *radius);
                self.limited(check_size(segments as f64 * segments as f64 / 2.0), node, messages)?;
                Geometry::Solid(primitives::sphere(*radius, segments))
            }
            NodeKind::Cylinder { height, radius1, radius2, center, fragments } => {
                let segments = self.segments(fragments, radius1.max(*radius2));
                self.limited(check_size(segments as f64 * 2.0), node, messages)?;
                Geometry::Solid(primitives::cylinder(*height, *radius1, *radius2, *center, segments))
            }
            NodeKind::Polyhedron { points, faces, .. } => Geometry::Solid(polyhedron(points, faces)),
            NodeKind::Square { size, center } => Geometry::Flat(Shape::rectangle(*size, *center)),
            NodeKind::Circle { radius, fragments } => {
                let segments = self.segments(fragments, *radius);
                self.limited(check_size(segments as f64), node, messages)?;
                Geometry::Flat(Shape::circle(*radius, segments))
            }
            NodeKind::Polygon { points, paths, .. } => {
                Geometry::Flat(Shape::from_even_odd(&polygon_outlines(points, paths.as_deref())))
            }
            // Holes may stick out where a small number of segments cuts off the round side around them.
            NodeKind::Sketch { outlines, fragments } => Geometry::Flat(Shape::from_positive(
                &exact::sketched(outlines, |radius| self.fragments(fragments, radius)).outlines,
            )),
            NodeKind::Text(params) => {
                if !self.renderer.fonts.has_family(&params.font) {
                    let family = params.font.split(':').next().unwrap_or_default();
                    messages
                        .push(warning(format!("Font '{family}' is not available, using the default font"), node.span));
                }
                Geometry::Flat(self.renderer.fonts.render(params, params.fragments.segments(params.size)))
            }
            NodeKind::Import(params) => {
                let Some(data) = &params.file.data else {
                    messages.push(warning(format!("Can't open import file '{}'", params.file.path), node.span));
                    return None;
                };
                match import::import(data, params) {
                    Ok(geometry) => geometry,
                    Err(reason) => {
                        messages.push(warning(format!("Can't import '{}': {reason}", params.file.path), node.span));
                        return None;
                    }
                }
            }
            NodeKind::Surface { file, center, invert } => {
                let Some(data) = &file.data else {
                    messages.push(warning(format!("The file '{}' couldn't be opened.", file.path), node.span));
                    return None;
                };
                match surface::surface(data, *center, *invert) {
                    Ok(mesh) => Geometry::Solid(mesh),
                    Err(reason) => {
                        messages.push(warning(format!("Can't read surface '{}': {reason}", file.path), node.span));
                        return None;
                    }
                }
            }
        };
        Some(Arc::new(geometry))
    }

    /// Turns a size that is out of the question into a message.
    fn limited<T>(&self, result: Result<T, TooLarge>, node: &Node, messages: &mut Vec<Message>) -> Option<T> {
        result
            .map_err(|TooLarge(points)| {
                let text = format!("This object would have {points:.0} points, which is too many. Use a smaller $fn");
                messages.push(error(text, node.span));
            })
            .ok()
    }

    fn painted(&self, mut mesh: Mesh, source: &Shape) -> Geometry {
        mesh.paint(source.color);
        Geometry::Solid(mesh)
    }

    /// Operands with everything removed that has a different dimension than the first one.
    fn uniform_operands(&self, node: &Node, prints: &Fingerprints, messages: &mut Vec<Message>) -> Vec<Operand> {
        let mut operands = self.operands(node, prints, messages);
        let Some(first) = operands.iter().find_map(|o| o.geometry.clone()) else { return operands };
        for operand in &mut operands {
            let Some(geometry) = &operand.geometry else { continue };
            if geometry.dimension() != first.dimension() {
                messages.push(warning("Mixing 2D and 3D objects is not supported", operand.span));
                messages.push(ignored(geometry, operand.span));
                operand.geometry = None;
            }
        }
        operands
    }

    fn combine(
        &self,
        op: BooleanOp,
        node: &Node,
        prints: &Fingerprints,
        messages: &mut Vec<Message>,
    ) -> Option<Arc<Geometry>> {
        let mut operands = self.uniform_operands(node, prints, messages);
        match op {
            BooleanOp::Difference => {
                operands.first()?.geometry.as_ref()?;
            }
            BooleanOp::Intersection if operands.iter().any(|operand| operand.geometry.is_none()) => return None,
            _ => {}
        }
        operands.retain(|operand| operand.geometry.is_some());
        if operands.len() == 1 {
            return operands.pop()?.geometry;
        }
        // Flattened solids take up no space.
        let takes_space = |operand: &Operand| operand.geometry.as_deref().is_some_and(|g| !g.is_empty());
        match op {
            BooleanOp::Difference if !takes_space(operands.first()?) => return None,
            BooleanOp::Intersection if !operands.iter().all(takes_space) => return None,
            _ => operands.retain(takes_space),
        }
        if matches!(operands.first()?.geometry.as_deref()?, Geometry::Flat(_)) {
            let shapes: Vec<&Shape> = operands.iter().filter_map(flat).collect();
            let (first, rest) = shapes.split_first()?;
            return Some(Arc::new(Geometry::Flat(Shape::boolean(op, first, rest))));
        }
        let mut meshes: Vec<(&Mesh, Span)> = operands.iter().filter_map(|o| Some((solid(o)?, o.span))).collect();
        let mut open: Vec<&Mesh> = Vec::new();
        let mut result = loop {
            match boolean(op, &meshes.iter().map(|(mesh, _)| *mesh).collect::<Vec<_>>()) {
                Ok(result) => break result,
                Err(NotClosed { operand }) => {
                    let (mesh, span) = meshes.remove(operand);
                    messages
                        .push(warning("This object is not closed, so it cannot be combined with other objects", span));
                    match op {
                        BooleanOp::Union => open.push(mesh),
                        BooleanOp::Difference if operand > 0 => {}
                        BooleanOp::Difference => return Some(Arc::new(Geometry::Solid(mesh.clone()))),
                        BooleanOp::Intersection => return None,
                    }
                }
            }
        };
        open.into_iter().for_each(|mesh| result.append(mesh));
        Some(Arc::new(Geometry::Solid(result)))
    }

    /// The union of the 2D children. Anything 3D is ignored with a warning.
    fn flat_union(&self, node: &Node, prints: &Fingerprints, messages: &mut Vec<Message>) -> Option<Shape> {
        let operands = self.operands(node, prints, messages);
        for operand in &operands {
            if let Some(geometry) = operand.geometry.as_deref().filter(|g| matches!(g, Geometry::Solid(_))) {
                messages.push(ignored(geometry, operand.span));
            }
        }
        let shapes: Vec<&Shape> = operands.iter().filter_map(flat).collect();
        match shapes.split_first()? {
            (only, []) => Some((*only).clone()),
            (first, rest) => Some(Shape::boolean(BooleanOp::Union, first, rest)),
        }
    }

    /// The union of the 3D children. Anything 2D is ignored with a warning.
    fn solid_union(&self, node: &Node, prints: &Fingerprints, messages: &mut Vec<Message>) -> Option<Mesh> {
        let operands = self.operands(node, prints, messages);
        for operand in &operands {
            if let Some(geometry) = operand.geometry.as_deref().filter(|g| matches!(g, Geometry::Flat(_))) {
                messages.push(ignored(geometry, operand.span));
            }
        }
        let meshes: Vec<&Mesh> = operands.iter().filter_map(solid).filter(|mesh| !mesh.is_empty()).collect();
        if meshes.is_empty() {
            return None;
        }
        match boolean(BooleanOp::Union, &meshes) {
            Ok(mesh) => Some(mesh),
            Err(NotClosed { .. }) => {
                messages.push(warning("Some objects are not closed, so they cannot be combined", node.span));
                None
            }
        }
    }

    fn hull(&self, node: &Node, prints: &Fingerprints, messages: &mut Vec<Message>) -> Option<Geometry> {
        let operands = self.uniform_operands(node, prints, messages);
        let geometries: Vec<&Geometry> = operands.iter().filter_map(|o| o.geometry.as_deref()).collect();
        Some(match geometries.first()? {
            Geometry::Flat(_) => Geometry::Flat(hull_2d(
                operands.iter().filter_map(flat).flat_map(|s| s.outlines.iter().flatten().copied()),
            )),
            Geometry::Solid(_) => Geometry::Solid(hull_3d(
                operands.iter().filter_map(solid).flat_map(|mesh| mesh.vertices.iter().copied()).collect(),
            )),
        })
    }

    fn minkowski(&self, node: &Node, prints: &Fingerprints, messages: &mut Vec<Message>) -> Option<Arc<Geometry>> {
        let operands = self.uniform_operands(node, prints, messages);
        let mut present = operands.iter().filter_map(|o| Some((o.geometry.clone()?, o.span)));
        let (mut result, _) = present.next()?;
        // Nothing is left of a flat shape that is combined with an empty one. Solids ignore those.
        if matches!(*result, Geometry::Flat(_)) && operands.iter().any(|o| o.geometry.is_none()) {
            return None;
        }
        for (operand, span) in present {
            let sum = match (&*result, &*operand) {
                (Geometry::Flat(a), Geometry::Flat(b)) => Geometry::Flat(a.minkowski(b)),
                (Geometry::Solid(a), Geometry::Solid(b)) => {
                    let sum = self.limited(minkowski(a, b, self.cancelled), node, messages)?;
                    let Ok(mesh) = sum else {
                        messages.push(warning("This object is not closed, so it cannot be used in minkowski()", span));
                        continue;
                    };
                    Geometry::Solid(mesh)
                }
                _ => continue,
            };
            result = Arc::new(sum);
        }
        Some(result)
    }

    /// Renders objects with `#` and `%` modifiers in their final positions.
    fn overlays(&self, node: &Node, matrix: &Matrix, rendered: &mut Rendered) {
        if node.modifiers.disable {
            return;
        }
        if node.modifiers.background || node.modifiers.highlight {
            let output = self.render(node, &fingerprint(node));
            if let Some(mut geometry) = output.geometry.filter(|geometry| !geometry.is_empty()) {
                if *matrix != IDENTITY {
                    Arc::make_mut(&mut geometry).transform(matrix);
                }
                if node.modifiers.background {
                    rendered.background.push(geometry);
                    // The main result leaves these objects out, so their messages are new.
                    rendered.messages.extend(output.messages);
                } else {
                    rendered.highlighted.push(geometry);
                }
            }
            return;
        }
        let combined = match &node.kind {
            NodeKind::Transform(own) => multiply(matrix, own),
            _ => *matrix,
        };
        for child in &node.children {
            self.overlays(child, &combined, rendered);
        }
    }
}

impl Geometry {
    fn extents(&self) -> [f64; 3] {
        match self {
            Geometry::Flat(shape) => {
                shape.bounds().map(|(min, max)| [max[0] - min[0], max[1] - min[1], 0.0]).unwrap_or_default()
            }
            Geometry::Solid(mesh) => mesh.bounds().map(|bounds| bounds.size()).unwrap_or_default(),
        }
    }

    /// Whether exact curves or surfaces are known that are not flat.
    fn is_round(&self) -> bool {
        match self {
            Geometry::Flat(shape) => shape.has_circles(),
            Geometry::Solid(mesh) => mesh.has_surface(exact::is_curved),
        }
    }
}

/// The sides of a circle for measuring geometry that has `segments`, if more of them help.
fn finer(sides: Sides, geometry: &Geometry) -> Option<usize> {
    let (Sides::Exactly(segments) | Sides::AtLeast(segments)) = sides;
    let Geometry::Solid(mesh) = geometry else { return (segments < FINE && geometry.is_round()).then_some(FINE) };
    let mut fine = FINE;
    while mesh.triangles.len() * (fine / segments).pow(2) > MAX_MEASURED {
        fine /= 2;
    }
    (fine > segments && geometry.is_round()).then_some(fine)
}

fn polygon_outlines(points: &[Point2], paths: Option<&[Vec<usize>]>) -> Vec<Vec<Point2>> {
    let outline = |path: &Vec<usize>| path.iter().filter_map(|i| points.get(*i).copied()).collect();
    paths.map_or_else(|| vec![points.to_vec()], |paths| paths.iter().map(outline).collect())
}

/// Whether exact curves and surfaces, if there are any, still have a form after a transformation.
fn keeps_form(geometry: &Geometry, matrix: &Matrix) -> bool {
    match geometry {
        Geometry::Flat(shape) => shape.keeps_curves(matrix),
        Geometry::Solid(mesh) => exact::keeps_surfaces(mesh, matrix),
    }
}

fn flat(operand: &Operand) -> Option<&Shape> {
    match operand.geometry.as_deref()? {
        Geometry::Flat(shape) => Some(shape),
        Geometry::Solid(_) => None,
    }
}

fn solid(operand: &Operand) -> Option<&Mesh> {
    match operand.geometry.as_deref()? {
        Geometry::Solid(mesh) => Some(mesh),
        Geometry::Flat(_) => None,
    }
}

fn ignored(geometry: &Geometry, span: Span) -> Message {
    let (own, wanted) = match geometry {
        Geometry::Flat(_) => ("2D", "3D"),
        Geometry::Solid(_) => ("3D", "2D"),
    };
    warning(format!("Ignoring {own} child object for {wanted} operation"), span)
}

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|row| std::array::from_fn(|column| (0..4).map(|i| a[row][i] * b[i][column]).sum()))
}

fn resize_matrix(extents: [f64; 3], size: [f64; 3], auto: [bool; 3]) -> Matrix {
    // Axes set to `auto` follow the axis with the largest requested size.
    let leading = (0..3).rev().max_by(|&a, &b| size[a].total_cmp(&size[b])).unwrap_or(0);
    let ratio = |axis: usize| if extents[axis] > 0.0 { size[axis] / extents[axis] } else { 1.0 };
    let mut matrix = IDENTITY;
    for axis in 0..3 {
        matrix[axis][axis] = match (size[axis] > 0.0, auto[axis]) {
            (true, _) => ratio(axis),
            (false, true) if size[leading] > 0.0 => ratio(leading),
            _ => 1.0,
        };
    }
    matrix
}
