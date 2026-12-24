//! Finds what makes a model hard to print by melting plastic in layers.
//!
//! All lengths are in millimetres. The bed is at the lowest point of the model.

mod bvh;
mod overhangs;
mod surface;
mod walls;

use scad_geom::{Bounds, Mesh, Point3};
use serde::{Deserialize, Serialize};
use surface::{BED, NONE, Surface, touching};

/// The printer, and what it can do.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Width of the nozzle, and so of a printed line.
    pub nozzle: f64,
    /// Thinnest wall that is strong enough. Two lines unless given.
    pub wall: Option<f64>,
    /// Steepest overhang that prints without support, in degrees from vertical.
    pub angle: f64,
    pub bed: [f64; 3],
}

impl Default for Settings {
    fn default() -> Self {
        Self { nozzle: 0.4, wall: None, angle: 45.0, bed: [220.0, 220.0, 250.0] }
    }
}

impl Settings {
    fn wall(&self) -> f64 {
        self.wall.unwrap_or(2.0 * self.nozzle)
    }

    /// Says what is wrong with values that nothing can be checked against.
    pub fn validate(&self) -> Result<(), String> {
        let lengths = [("nozzle", self.nozzle), ("wall", self.wall())];
        let bed = self.bed.map(|size| ("bed", size));
        for (name, value) in lengths.into_iter().chain(bed) {
            if !(value > 0.0 && value.is_finite()) {
                return Err(format!("The {name} must be larger than 0 mm."));
            }
        }
        if !(0.0..90.0).contains(&self.angle) {
            return Err("The angle must be from 0° up to, but not including, 90°.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    /// The print fails, or lacks something.
    Error,
    /// The print needs a support, or has a weak place.
    Warning,
    Note,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Open,
    Bed,
    Floating,
    ThinWall,
    Overhang,
    Bridge,
    Parts,
}

/// One thing to look at.
#[derive(Clone, Debug, Serialize)]
pub struct Finding {
    pub kind: Kind,
    pub severity: Severity,
    /// What is wrong and what to do about it.
    pub message: String,
    /// The worst place.
    pub position: Point3,
    pub min: Point3,
    pub max: Point3,
    /// The way the surface looks at `position`.
    pub facing: Point3,
    /// Thickness of a wall, length of a bridge, height above the bed, size of a hole or of the
    /// model, in millimetres. Angle of an overhang in degrees from vertical. Number of parts.
    pub value: f64,
    /// Indices of the triangles in the mesh.
    #[serde(skip)]
    pub triangles: Vec<u32>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Report {
    /// The worst first.
    pub findings: Vec<Finding>,
    /// Findings that were left out because there are too many of their kind.
    pub omitted: usize,
}

impl Report {
    pub fn has_errors(&self) -> bool {
        self.findings.iter().any(|finding| finding.severity == Severity::Error)
    }
}

/// Nobody reads more of one kind.
const MAX_OF_A_KIND: usize = 100;

/// The report, or nothing when `cancelled` says so in the meantime.
pub fn check(mesh: &Mesh, settings: &Settings, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Report> {
    let Some(bounds) = mesh.bounds() else { return Some(Report::default()) };
    let bed = bounds.min[2];
    let surface = Surface::new(mesh, bed, settings.nozzle, cancelled);
    let mut findings = open_edges(&surface);
    findings.extend(too_large(mesh, bounds, settings));
    findings.extend(parts(&surface));
    findings.extend(walls::thin_walls(&surface, settings));
    findings.extend(overhangs::overhangs(&surface, settings, bed));

    if cancelled() {
        return None;
    }
    let extent = |finding: &Finding| (0..3).map(|axis| finding.max[axis] - finding.min[axis]).sum::<f64>();
    findings
        .sort_by(|a, b| (a.severity, a.kind).cmp(&(b.severity, b.kind)).then_with(|| extent(b).total_cmp(&extent(a))));
    let found = findings.len();
    let mut counts = [0; Kind::Parts as usize + 1];
    findings.retain(|finding| {
        counts[finding.kind as usize] += 1;
        counts[finding.kind as usize] <= MAX_OF_A_KIND
    });
    Some(Report { omitted: found - findings.len(), findings })
}

/// Holes in the surface, and edges where the faces on both sides disagree about the inside.
fn open_edges(surface: &Surface) -> Vec<Finding> {
    let mesh = surface.mesh;
    let sides = |t: usize| [0, 1, 2].map(|side| (t, side));
    let edges: Vec<(usize, usize)> = (0..mesh.triangles.len())
        .flat_map(sides)
        .filter(|(triangle, side)| surface.neighbours[*triangle][*side] == NONE)
        .collect();
    let ends = |edge: u32| {
        let (triangle, side) = edges[edge as usize];
        let vertices = mesh.triangles[triangle];
        [vertices[side], vertices[(side + 1) % 3]]
    };
    let all: Vec<u32> = (0..edges.len() as u32).collect();
    let holes = touching(&all, ends, mesh.vertices.len(), std::iter::empty());
    let describe = |hole: Vec<usize>| {
        let points = hole.iter().flat_map(|&edge| ends(edge as u32)).map(|vertex| mesh.vertices[vertex as usize]);
        let bounds = Bounds::of(points)?;
        let mut triangles: Vec<u32> = hole.iter().map(|&edge| edges[edge].0 as u32).collect();
        triangles.dedup();
        let value = bounds.size().into_iter().fold(0.0, f64::max);
        let message = format!(
            "The surface is not closed here, over {} mm. Add the missing faces, or turn those that point inwards.",
            mm(value)
        );
        Some(Finding {
            kind: Kind::Open,
            severity: Severity::Error,
            message,
            position: center(&bounds),
            min: bounds.min,
            max: bounds.max,
            facing: surface.normals[triangles[0] as usize],
            value,
            triangles,
        })
    };
    holes.into_iter().filter_map(describe).collect()
}

fn too_large(mesh: &Mesh, bounds: Bounds, settings: &Settings) -> Option<Finding> {
    let size = bounds.size();
    let [width, depth, height] = settings.bed;
    let fits = |[x, y]: [f64; 2]| x <= width + BED && y <= depth + BED;
    let is_low = size[2] <= height + BED;
    if is_low && fits([size[0], size[1]]) {
        return None;
    }
    // A long part may fit across the corners.
    let turned = |degrees: &i32| {
        let (sin, cos) = f64::from(*degrees).to_radians().sin_cos();
        let extent = |x: f64, y: f64| {
            let along = mesh.vertices.iter().map(|point| x * point[0] + y * point[1]);
            let (low, high) = along.fold((f64::MAX, f64::MIN), |(low, high), at| (low.min(at), high.max(at)));
            high - low
        };
        fits([extent(cos, -sin), extent(sin, cos)])
    };
    let could_fit = is_low && size[0].max(size[1]) <= width.hypot(depth) + BED;
    let angle = if could_fit { [90].into_iter().chain((5..180).step_by(5)).find(turned) } else { None };
    let [x, y, z] = size.map(mm);
    let (severity, message) = match angle {
        Some(90) => return None,
        Some(angle) => (Severity::Note, format!("The model fits on the bed only if you turn it by {angle}°.")),
        None => {
            let bed = settings.bed.map(mm);
            let message = format!(
                "The model is {x} x {y} x {z} mm, larger than the space of {} x {} x {} mm. Make it smaller, or cut it into parts.",
                bed[0], bed[1], bed[2]
            );
            (Severity::Error, message)
        }
    };
    Some(Finding {
        kind: Kind::Bed,
        severity,
        message,
        position: center(&bounds),
        min: bounds.min,
        max: bounds.max,
        facing: [0.0, 0.0, 1.0],
        value: size.into_iter().fold(0.0, f64::max),
        triangles: Vec::new(),
    })
}

fn parts(surface: &Surface) -> Vec<Finding> {
    let mut triangles = vec![Vec::new(); surface.parts.len()];
    for (triangle, part) in (0u32..).zip(&surface.part_of).filter(|(_, part)| **part != NONE) {
        triangles[*part as usize].push(triangle);
    }
    let floating = surface.parts.iter().zip(&triangles).filter(|(part, _)| part.floats > BED);
    let mut findings: Vec<Finding> = floating
        .map(|(part, triangles)| Finding {
            kind: Kind::Floating,
            severity: Severity::Error,
            message: format!(
                "This part floats {} mm above the bed. Move it down, or join it to the rest of the model.",
                mm(part.floats)
            ),
            position: center(&part.bounds),
            min: part.bounds.min,
            max: part.bounds.max,
            facing: [0.0, 0.0, -1.0],
            value: part.floats,
            triangles: triangles.clone(),
        })
        .collect();
    if surface.parts.len() > 1 {
        let order = |a: &usize, b: &usize| surface.parts[*a].volume.total_cmp(&surface.parts[*b].volume);
        let largest = (0..surface.parts.len()).max_by(order).unwrap_or_default();
        let smallest = &surface.parts[(0..surface.parts.len()).min_by(order).unwrap_or_default()].bounds;
        let count = surface.parts.len();
        triangles.remove(largest);
        findings.push(Finding {
            kind: Kind::Parts,
            severity: Severity::Note,
            message: format!(
                "The model has {count} separate parts. If it should be one piece, let them overlap a little."
            ),
            position: center(smallest),
            min: smallest.min,
            max: smallest.max,
            facing: [0.0, 0.0, 1.0],
            value: count as f64,
            triangles: triangles.concat(),
        });
    }
    findings
}

fn center(bounds: &Bounds) -> Point3 {
    [0, 1, 2].map(|axis| (bounds.min[axis] + bounds.max[axis]) / 2.0)
}

/// A length to read, with two decimals at most.
fn mm(length: f64) -> f64 {
    (length * 100.0).round() / 100.0
}

/// Points that are spread evenly over a triangle. The first is its centre.
fn spread([a, b, c]: [Point3; 3], count: usize) -> impl Iterator<Item = Point3> {
    (0..count).map(move |i| {
        // Steps of this sequence never fall close to each other.
        let step = |start: f64, step: f64| (start + i as f64 * step).fract();
        let (u, v) = (step(1.0 / 3.0, 0.754_877_666_246_693), step(1.0 / 3.0, 0.569_840_290_998_053));
        let (u, v) = if u + v > 1.0 { (1.0 - u, 1.0 - v) } else { (u, v) };
        [0, 1, 2].map(|axis| a[axis] + u * (b[axis] - a[axis]) + v * (c[axis] - a[axis]))
    })
}

/// The results of `action` for each item, on all processors where there are threads. Once the check
/// is cancelled, the rest is left out.
fn each<T: Sync, R: Send>(
    items: &[T],
    cancelled: &(dyn Fn() -> bool + Sync),
    action: impl Fn(&T) -> Option<R> + Sync + Send,
) -> Vec<R> {
    let action = |item| if cancelled() { None } else { action(item) };
    #[cfg(not(target_arch = "wasm32"))]
    {
        use rayon::prelude::*;
        items.par_iter().filter_map(action).collect()
    }
    #[cfg(target_arch = "wasm32")]
    items.iter().filter_map(action).collect()
}
