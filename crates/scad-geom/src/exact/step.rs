//! STEP files with true surfaces.

use super::rebuild::{Failure, Stopped, TOLERANCE, rebuild};
use super::surfaces::{Known, Surfaces, is_curved};
use crate::boolean::separated;
use crate::mesh::{Bounds, Mesh};
use crate::render::{FINE, Geometry, Rendered, Renderer, Sides};
use meshbrep::{Brep, StepOptions, Surface};
use rustc_hash::FxHashSet;
use scad_eval::{Message, MessageKind, Node};
use std::cmp::Ordering;
use std::f64::consts::PI;

/// The sides of a circle in each attempt. Where surfaces nearly touch, few sides can connect faces
/// that do not meet, or miss some. So each attempt is compared with the mesh of the next one.
const SEGMENTS: [usize; 3] = [32, 64, 128];
/// How often some more surfaces are given up before all of them are.
const ROUNDS: usize = 12;
/// With more triangles than this, the attempt with the most sides would take too long.
const MAX_FINE: usize = 2_000_000;
const TOO_SMALL: &str = "some faces are too small";
const STOPPED: &str = "The export was stopped.";

/// A STEP file.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub text: String,
    /// What has flat faces in the file although it is round, or may be.
    pub messages: Vec<Message>,
}

impl From<Stopped> for String {
    fn from(_: Stopped) -> Self {
        STOPPED.into()
    }
}

impl Renderer {
    /// Writes the solid that a tree draws. The error is a message for the user.
    pub fn step(&self, root: &Node, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<Step, String> {
        let (brep, messages) = self.solid(root, cancelled)?;
        let options = StepOptions { originating_system: "makerworkbox-scad".into(), ..StepOptions::default() };
        let text = meshbrep::write_step(&brep, &options);
        if cancelled() { Err(STOPPED.into()) } else { Ok(Step { text, messages }) }
    }

    fn solid(&self, root: &Node, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<(Brep, Vec<Message>), String> {
        let mut attempts = SEGMENTS.into_iter();
        let mut render =
            || attempts.next().map(|segments| self.closed(root, Sides::Exactly(segments), cancelled)).transpose();
        // What is on the screen must be in the file, even if all attempts miss it.
        let shown = self.closed(root, Sides::AtLeast(SEGMENTS[0]), cancelled)?;
        let mut finer = render()?;
        let mut last = None;
        let mut was_complete = false;
        while let Some((mesh, messages)) = finer {
            was_complete |= first_error(&messages).is_none();
            finer = render()?;
            let result = match &finer {
                Some((finer, _)) if !shows_all(&mesh, finer) => Err(Failure::new(TOO_SMALL)),
                _ if misses(&mesh, &shown.0) => Err(Failure::new(TOO_SMALL)),
                _ => rebuild(&mesh, finer.as_ref().map(|(mesh, _)| mesh), cancelled)?,
            };
            match result {
                Ok(brep) => {
                    last = Some((mesh, messages, Ok(brep)));
                    break;
                }
                Err(failure) => last = Some((mesh, messages, Err(failure))),
            }
        }
        let (mut mesh, mut messages, mut result) = last.expect("there is at least one attempt");
        was_complete |= first_error(&shown.1).is_none();
        let is_missing = misses(&mesh, &shown.0);
        if first_error(&messages).is_none() && (is_missing || result.is_err()) {
            // Many sides are slow, but they can be right where the others are not.
            if mesh.triangles.len() * (FINE / SEGMENTS[2]).pow(2) < MAX_FINE {
                let (mesh, messages) = self.closed(root, Sides::Exactly(FINE), cancelled)?;
                if !misses(&mesh, &shown.0)
                    && first_error(&messages).is_none()
                    && let Ok(brep) = rebuild(&mesh, None, cancelled)?
                {
                    return Ok((brep, messages));
                }
            }
            if is_missing {
                (mesh, messages) = shown;
                result = rebuild(&mesh, None, cancelled)?;
            }
        }
        // Something that only some attempts can make must not be missing in the file.
        if let Some(error) = first_error(&messages).filter(|_| was_complete || mesh.is_empty()) {
            return Err(format!("The model cannot be written with true surfaces: {error}."));
        }
        if mesh.is_empty() {
            return Err("The model is empty.".into());
        }
        match result {
            Ok(brep) => Ok((brep, messages)),
            Err(failure) => partly_flat(mesh, messages, failure, cancelled),
        }
    }

    /// The solid as a closed mesh with surfaces, which may be empty.
    fn closed(
        &self,
        root: &Node,
        sides: Sides,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<(Mesh, Vec<Message>), String> {
        let Rendered { geometry, messages, .. } = self.render_sides(root, sides, cancelled);
        if cancelled() {
            return Err(STOPPED.into());
        }
        let mesh = match geometry.as_deref() {
            None => Mesh::default(),
            Some(Geometry::Solid(mesh)) if mesh.is_empty() => Mesh::default(),
            Some(Geometry::Solid(mesh)) => {
                separated(mesh, 0.0).ok_or("The model is not closed, so it cannot be a solid in a STEP file.")?
            }
            Some(Geometry::Flat(_)) => return Err("The model is 2D. Use svg or dxf.".into()),
        };
        Ok((mesh, messages))
    }
}

fn first_error(messages: &[Message]) -> Option<&str> {
    messages.iter().find(|message| message.kind == MessageKind::Error).map(|message| message.text.as_str())
}

/// Whether a mesh has the same surfaces as one with more triangles. Something thin between a curved
/// surface and another one can be missing.
fn shows_all(mesh: &Mesh, finer: &Mesh) -> bool {
    !mesh.is_empty() && surface_count(mesh) == surface_count(finer) && is_same(mesh, finer)
}

/// Whether something of `other` is missing in a mesh.
fn misses(mesh: &Mesh, other: &Mesh) -> bool {
    match surface_count(mesh).cmp(&surface_count(other)) {
        Ordering::Less => true,
        Ordering::Equal => !is_same(mesh, other),
        Ordering::Greater => false,
    }
}

fn surface_count(mesh: &Mesh) -> usize {
    mesh.surfaces.as_ref().map_or(0, |surfaces| surfaces.table.len())
}

/// Whether two meshes with equally many surfaces have the same ones, by their kinds and by places that
/// overlap. The sides of circles move a face by a small part of the radius.
fn is_same(a: &Mesh, b: &Mesh) -> bool {
    let (Some(first), Some(second)) = (&a.surfaces, &b.surfaces) else { return true };
    let size = a.bounds().map_or(0.0, |bounds| bounds.size().iter().copied().fold(0.0, f64::max));
    let radius = |known: &Known| match known.surface {
        Surface::Plane { .. } => 0.0,
        Surface::Cylinder { radius, .. } | Surface::Sphere { radius, .. } => radius,
        _ => size,
    };
    // Half a side of a circle with the fewest sides, seen from the middle of the circle.
    let moved = 2.0 * (1.0 - (PI / SEGMENTS[0] as f64).cos()) * first.table.iter().map(radius).fold(0.0, f64::max);
    let is_near = |a: &Option<Bounds>, b: &Option<Bounds>| match (a, b) {
        (Some(a), Some(b)) => {
            (0..3).all(|axis| a.min[axis].max(b.min[axis]) - a.max[axis].min(b.max[axis]) <= moved + 1e-6)
        }
        _ => a.is_none() && b.is_none(),
    };
    let kinds = first.table.iter().zip(&second.table).all(|(a, b)| a.surface.kind() == b.surface.kind());
    kinds && places(a, first).iter().zip(&places(b, second)).all(|(a, b)| is_near(a, b))
}

/// The extents of each surface.
fn places(mesh: &Mesh, surfaces: &Surfaces) -> Vec<Option<Bounds>> {
    let mut places: Vec<Option<Bounds>> = vec![None; surfaces.table.len()];
    for (triangle, &index) in mesh.triangles.iter().zip(&surfaces.of) {
        for &corner in triangle {
            let point = mesh.vertices[corner as usize];
            let place = places[index as usize].get_or_insert(Bounds { min: point, max: point });
            for axis in 0..3 {
                place.min[axis] = place.min[axis].min(point[axis]);
                place.max[axis] = place.max[axis].max(point[axis]);
            }
        }
    }
    places
}

/// Gives up surfaces where there was a failure until the rest can be rebuilt.
fn partly_flat(
    mut mesh: Mesh,
    mut messages: Vec<Message>,
    mut failure: Failure,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<(Brep, Vec<Message>), String> {
    for _ in 0..ROUNDS {
        if !flatten(&mut mesh, &failure.triangles, &mut messages) {
            break;
        }
        match rebuild(&mesh, None, cancelled)? {
            Ok(brep) => return Ok((brep, messages)),
            Err(next) => failure = next,
        }
    }
    flatten_all(&mut mesh, &mut messages);
    // Gaps this thin are rounding errors that make a face touch itself.
    let mesh = separated(&mesh, 10.0 * TOLERANCE).unwrap_or(mesh);
    let failure = match rebuild(&mesh, None, cancelled)? {
        Ok(brep) => return Ok((brep, messages)),
        Err(failure) => failure,
    };
    // The first of what may be many problems says enough.
    let reason = failure.reason.split(';').next().unwrap_or_default();
    Err(format!("The model cannot be written as a solid in a STEP file: {reason}."))
}

/// Gives up the curved surfaces at some triangles, or beside them if they are flat themselves. The
/// others stay exact. Returns whether there were any.
fn flatten(mesh: &mut Mesh, triangles: &[u32], messages: &mut Vec<Message>) -> bool {
    let Some(surfaces) = &mesh.surfaces else { return false };
    let is_curved = |index: &u32| is_curved(&surfaces.table[*index as usize].surface);
    let mut given_up: FxHashSet<u32> =
        triangles.iter().map(|&triangle| surfaces.of[triangle as usize]).filter(is_curved).collect();
    if given_up.is_empty() {
        let near: FxHashSet<u32> = triangles.iter().flat_map(|&triangle| mesh.triangles[triangle as usize]).collect();
        let beside = mesh.triangles.iter().zip(&surfaces.of);
        let beside = beside.filter(|(triangle, _)| triangle.iter().any(|corner| near.contains(corner)));
        given_up.extend(beside.map(|(_, &index)| index).filter(is_curved));
    }
    give_up(mesh, &given_up, messages);
    !given_up.is_empty()
}

fn flatten_all(mesh: &mut Mesh, messages: &mut Vec<Message>) {
    let count = mesh.surfaces.as_ref().map_or(0, |surfaces| surfaces.table.len() as u32);
    give_up(mesh, &(0..count).collect(), messages);
}

fn give_up(mesh: &mut Mesh, given_up: &FxHashSet<u32>, messages: &mut Vec<Message>) {
    let table = mesh.surfaces.iter_mut().flat_map(|surfaces| &mut surfaces.table);
    for (_, known) in table.enumerate().filter(|(index, _)| given_up.contains(&(*index as u32))) {
        if is_curved(&known.surface) {
            let kind = match known.surface {
                Surface::BSpline(_) => "curved surface",
                _ => known.surface.kind(),
            };
            let text = format!("The {kind} of this object could not be made exact, so it is flat");
            let message = Message { kind: MessageKind::Warning, text, span: Some(known.span) };
            if !messages.contains(&message) {
                messages.push(message);
            }
        }
        known.surface = Surface::Faceted;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Fonts;
    use scad_eval::{MemoryFiles, Options, Session, evaluate};
    use std::collections::BTreeMap;

    fn program(source: &str) -> (Node, Vec<String>) {
        let mut files = MemoryFiles::default();
        files.insert("a.scad", source.as_bytes().to_vec());
        let program = Session::default().load("a.scad", &files, &[]);
        let result = evaluate(&program, &files, &Fonts::default(), &Options::default(), &|| false);
        (result.root, result.messages.iter().map(|message| message.text.clone()).collect())
    }

    fn kinds(brep: &Brep) -> BTreeMap<&str, usize> {
        let mut kinds = BTreeMap::new();
        brep.faces.iter().for_each(|face| *kinds.entry(face.surface.kind()).or_default() += 1);
        kinds
    }

    /// The models in `tests/step` say in comments what they should become. FreeCAD checks them too.
    #[test]
    fn models_have_the_expected_faces_and_volumes() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/step");
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let source = std::fs::read_to_string(&path).unwrap();
            let expected = |name| source.lines().find_map(|line| line.strip_prefix(&format!("// {name} = ")));
            let (brep, messages) = Renderer::default().solid(&program(&source).0, &|| false).unwrap();
            if let Some(volume) = expected("volume") {
                let volume: f64 = program(&format!("echo({volume});")).1[0].parse().unwrap();
                let found = meshbrep::measure(&brep).unwrap().volume;
                assert!((found / volume - 1.0).abs() < 1e-5, "{path:?}: {found} instead of {volume}");
            }
            if let Some(faces) = expected("faces") {
                let pairs = faces.split(", ").map(|part| part.split_once(' ').unwrap());
                let faces: BTreeMap<&str, usize> = pairs.map(|(kind, count)| (kind, count.parse().unwrap())).collect();
                assert_eq!(kinds(&brep), faces, "{path:?}");
            }
            let flat: Vec<&str> = messages.iter().filter_map(|message| message.text.split('(').next()).collect();
            assert_eq!(flat, Vec::from_iter(expected("flat")), "{path:?}");
        }
    }

    #[test]
    fn a_failure_costs_only_the_surfaces_beside_it() {
        let source =
            "difference() { cube([20, 10, 5]); for (x = [5, 15]) translate([x, 5, -1]) cylinder(h = 9, r = 3); }";
        let rendered = Renderer::default().render_exact(&program(source).0, 32, &|| false);
        let Some(Geometry::Solid(mesh)) = rendered.geometry.as_deref() else { panic!("no solid") };
        let mut mesh = mesh.clone();
        let table = &mut mesh.surfaces.as_mut().unwrap().table;
        for known in table {
            if matches!(known.surface, Surface::Cylinder { origin, .. } if origin[0] == 5.0) {
                known.surface = Surface::Sphere { center: [5.0, 5.0, 0.0], radius: 3.0 };
            }
        }
        let Ok(Err(failure)) = rebuild(&mesh, None, &|| false) else { panic!("a wrong surface was not found") };
        let (brep, messages) = partly_flat(mesh, Vec::new(), failure, &|| false).unwrap();
        assert_eq!(kinds(&brep), BTreeMap::from([("cylinder", 1), ("plane", 6 + 32)]));
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert!(messages[0].text.contains("sphere") && messages[0].span.is_some());
    }

    #[test]
    fn more_sides_find_what_few_miss() {
        // The cylinder reaches to x = 100 between two corners of its first mesh.
        let turned = "rotate(5.625) cylinder(h = 10, r = 100);";
        let rest = "translate([99.7, -1, 0]) cube([1, 2, 10]);";
        let volume = |source: &str| {
            let (brep, _) = Renderer::default().solid(&program(source).0, &|| false).unwrap();
            meshbrep::measure(&brep).unwrap().volume
        };
        let sliver = volume(&format!("intersection() {{ {turned} {rest} }}"));
        // The integral of sqrt(100² - y²) - 99.7 for y from -1 to 1, by its series.
        assert!((sliver - 10.0 * (2.0 * 0.3 - 1.0 / 300.0)).abs() < 1e-5, "{sliver}");
        let both = volume(&format!("translate([0, 0, 50]) cube(1); intersection() {{ {turned} {rest} }}"));
        assert!((both - sliver - 1.0).abs() < 1e-6, "{both}");
        let resized = volume("resize([100, 0, 0], auto = true) rotate(5.625) cylinder(h = 10, r = 50);");
        assert!((resized / (25_000.0 * std::f64::consts::PI) - 1.0).abs() < 1e-4, "{resized}");
    }

    #[test]
    fn what_is_on_the_screen_is_in_the_file() {
        let solid = |source: &str| Renderer::default().solid(&program(source).0, &|| false).unwrap();
        // Only a circle with exactly these sides reaches so far out.
        let sliver = "cube(); intersection() { rotate(2.8125) cylinder(h = 5, r = 100, $fn = 128);
            translate([99.98, -10, -1]) cube([2, 20, 7]); }";
        let (brep, messages) = solid(sliver);
        assert_eq!((brep.faces.len(), messages.len()), (6 + 4, 0));
        // Each attempt can show another one of two parts.
        let two = "$fn = 80;
            module cap(a) intersection() { rotate(a) cylinder(h = 5, r = 1000); translate([999.8, -1, 1]) cube([0.1, 2, 3]); }
            cap(4.5); translate([0, 0, 20]) cap(11.25);";
        let (brep, _) = solid(two);
        let height = |z: fn(f64, f64) -> f64, start| brep.vertices.iter().map(|vertex| vertex[2]).fold(start, z);
        assert_eq!((height(f64::min, 99.0), height(f64::max, 0.0)), (1.0, 24.0));
        // The hole is so near to the round side that both stay flat. It must not be missing without a word.
        let hole = "$fn = 128; difference() { cylinder(h = 5, r = 1000);
            translate([999.3, 0, -1]) cylinder(h = 7, d = 0.8); }";
        let (brep, messages) = solid(hole);
        assert_eq!((brep.faces.len(), messages.len()), (2 * 128 + 2, 2));
    }

    #[test]
    fn resizing_and_scaling_lose_nothing() {
        let step = |source: &str| Renderer::default().step(&program(source).0, &|| false).unwrap();
        // Only the polygon that stands for the circle stays on one side of the axis.
        let crossing = "cube(); resize([20, 0, 0], auto = true) rotate_extrude($fn = 32)
            translate([9.999, 0]) rotate(1.40625) circle(10, $fn = 32);";
        let messages = step(crossing).messages;
        assert!(messages.iter().any(|message| message.kind == MessageKind::Error), "{messages:?}");
        assert!(step("scale(1e7) sphere(5e-7, $fn = 24);").text.contains("SPHERICAL_SURFACE"));
        let row = "resize([100, 0, 0], auto = true) for (i = [0 : 299]) translate([3 * i, 0, 0]) sphere(1, $fn = 24);";
        assert!(step(row).messages.is_empty());
        let turned = step("rotate_extrude($fn = 6) translate([5, 0]) hull() circle(1);").messages;
        assert_eq!(turned.len(), 1);
        assert!(turned[0].text.contains("hull()"));
    }

    #[test]
    fn models_without_a_solid_and_stopped_exports_are_errors() {
        let step = |source: &str, stop: bool| Renderer::default().step(&program(source).0, &|| stop).unwrap_err();
        assert_eq!(step("", false), "The model is empty.");
        assert_eq!(step("cube([1, 1, 0]);", false), "The model is empty.");
        assert_eq!(step("circle(1);", false), "The model is 2D. Use svg or dxf.");
        let open = step("polyhedron([[0, 0, 0], [1, 0, 0], [0, 1, 0]], [[0, 1, 2]]);", false);
        assert!(open.contains("not closed"), "{open}");
        assert_eq!(step("cube(1);", true), STOPPED);
    }
}
