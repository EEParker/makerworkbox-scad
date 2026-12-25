//! One entry point for every front end.
//!
//! A [`Request`] is JSON, a [`Reply`] is JSON plus bytes: meshes for the viewport or an exported
//! file. The desktop app sends requests as commands, the browser through WebAssembly, and the MCP
//! server calls [`Service`] directly. Positions in text count UTF-16 units, as JavaScript does.

mod positions;

use positions::Positions;
use scad_check::{Report, Settings};
use scad_engine::syntax::customizer::{Literal, Parameter, Widget, parameters};
use scad_engine::syntax::{FileId, Severity, parse};
use scad_engine::{
    Call, Change, Drawing, EdgeForm, Engine, FileSource, Format, Geometry, Handle, Job, Mesh, Message, MessageKind,
    Options, Outcome, PickedEdge, Place, Scene, Selection, Shape2d, View, effective_root, is_step, parent_path, to_csg,
    write_mesh, write_shape,
};
use scad_language::Language;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RunSettings {
    /// Values for top-level variables, as source text.
    pub overrides: Vec<(String, String)>,
    /// `$preview`
    pub preview: bool,
    /// `$t`
    pub time: f64,
    pub view: Option<ViewSettings>,
    pub hidden: Vec<Vec<usize>>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewSettings {
    pub rotation: [f64; 3],
    pub target: [f64; 3],
    pub distance: f64,
    pub angle: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Request {
    /// Runs a file and returns what to draw.
    Render {
        path: String,
        #[serde(flatten)]
        settings: RunSettings,
    },
    /// Runs a file and returns it in a file format.
    Export {
        path: String,
        format: String,
        #[serde(flatten)]
        settings: RunSettings,
    },
    /// Runs a file and looks for what makes it hard to print.
    Check {
        path: String,
        printer: Settings,
        #[serde(flatten)]
        settings: RunSettings,
    },
    /// The calls that made the surface at a point of the model, from the outermost to the innermost.
    Trace {
        path: String,
        point: [f64; 3],
        /// Points away from the solid.
        normal: [f64; 3],
        #[serde(flatten)]
        settings: RunSettings,
    },
    /// The change of the source that rounds or slants edges, and what to draw with it.
    BlendEdges {
        path: String,
        form: Form,
        size: f64,
        edges: Vec<Picked>,
        #[serde(flatten)]
        settings: RunSettings,
    },
    /// The calls that made a part of the model, and which of their numbers can change. The part is given by
    /// a point of its surface, or by the `nodes` of an earlier answer.
    Select {
        path: String,
        surface: Option<Surface>,
        #[serde(default)]
        nodes: Vec<usize>,
        #[serde(flatten)]
        settings: RunSettings,
    },
    /// The change of the source that gives a part other numbers, and what to draw with it.
    Adjust {
        path: String,
        nodes: Vec<usize>,
        /// Which of the calls, by the `depth` in the answer to `Select`.
        depth: usize,
        /// The names of handles and their new numbers.
        values: Vec<(String, f64)>,
        #[serde(flatten)]
        settings: RunSettings,
    },
    /// The place of the flat face at a point, as the numbers of `translate()` and `rotate()`.
    Plane {
        path: String,
        surface: Surface,
        #[serde(flatten)]
        settings: RunSettings,
    },
    /// The change of the source that adds a sketch on a face to its object or cuts it out, and what to
    /// draw with it.
    Draw {
        path: String,
        surface: Surface,
        shapes: Vec<Shape>,
        height: f64,
        cut: bool,
        #[serde(flatten)]
        settings: RunSettings,
    },
    /// Syntax problems, customizer parameters, outline and folding, without running the file.
    Analyze {
        path: String,
    },
    Complete {
        path: String,
        offset: usize,
        #[serde(default)]
        explicit: bool,
    },
    Hover {
        path: String,
        offset: usize,
    },
    Signature {
        path: String,
        offset: usize,
    },
    /// The changes that format a file.
    Format {
        path: String,
    },
    /// Everything that means the same as a name, in `project` and the files that these need.
    References {
        path: String,
        offset: usize,
        /// Paths of the source files that belong together.
        project: Vec<String>,
    },
    /// The changes that give a name another one. Only files in `project` can change.
    Rename {
        path: String,
        offset: usize,
        project: Vec<String>,
        name: String,
    },
    /// Documentation of the built-in names.
    Reference,
    /// Names of the available fonts.
    Fonts,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Form {
    Fillet,
    Chamfer,
}

/// A point on the model.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Surface {
    pub point: [f64; 3],
    /// Points away from the solid.
    pub normal: [f64; 3],
}

/// Something that was drawn, in the coordinates of a plane.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Shape {
    Rectangle { from: [f64; 2], to: [f64; 2] },
    Circle { center: [f64; 2], radius: f64 },
    Polygon { points: Vec<[f64; 2]> },
}

/// An edge that was chosen in the model.
#[derive(Clone, Debug, Deserialize)]
pub struct Picked {
    /// A line of points along the edge, or one point.
    pub points: Vec<[f64; 3]>,
    pub convex: bool,
}

/// The answer to a [`Request`].
#[derive(Debug, Default)]
pub struct Reply {
    pub json: Value,
    pub data: Vec<u8>,
}

impl Reply {
    fn json(value: impl Serialize) -> Self {
        Self { json: serde_json::to_value(value).unwrap_or_default(), data: Vec::new() }
    }
}

/// So many calls are in an outline. A loop can make more than anyone can look through.
const MOST_CALLS: usize = 3000;

/// An engine and the editor's knowledge of the source files.
#[derive(Default)]
pub struct Service {
    pub engine: Engine,
    language: Language,
}

impl Service {
    /// Answers a request. The error is a message for the user.
    pub fn handle(
        &mut self,
        files: &(dyn FileSource + Sync),
        request: &Request,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Reply, String> {
        Ok(match request {
            Request::Render { path, settings } => {
                let outcome = self.run(files, path, settings, cancelled);
                let (scene, data) = Scene::new(&outcome.rendered);
                let mut json = report(&outcome);
                json["scene"] = serde_json::to_value(scene).unwrap_or_default();
                let (calls, is_complete) = outcome.outline(MOST_CALLS);
                let mut calls = calls.iter().map(call_json).collect();
                if let Some(main) = outcome.program.files().next() {
                    Positions::new(&main.text).to_utf16(&mut calls);
                }
                json["outline"] = json!({ "calls": calls, "complete": is_complete });
                Reply { json, data }
            }
            Request::Export { path, format, settings } => {
                let mut outcome = self.run(files, path, settings, cancelled);
                let messages = outcome.messages.len();
                let data = self.export(&mut outcome, format, cancelled)?;
                let mut json = report(&outcome);
                // How many messages say that something round is flat in the file.
                json["flat"] = (outcome.messages.len() - messages).into();
                Reply { json, data }
            }
            Request::Check { path, printer, settings } => {
                let outcome = self.run(files, path, settings, cancelled);
                let (found, mesh) = check(&outcome, printer, cancelled)?;
                let (marks, data) = marks(&found, mesh);
                let mut json = report(&outcome);
                json["check"] = serde_json::to_value(&found).unwrap_or_default();
                json["marks"] = marks;
                Reply { json, data }
            }
            Request::Trace { path, point, normal, settings } => {
                let outcome = self.run(files, path, settings, cancelled);
                let mut places = Vec::new();
                for place in self.engine.trace(&outcome, *point, *normal, cancelled) {
                    places.push(place_json(files, &place)?);
                }
                Reply::json(places)
            }
            Request::BlendEdges { path, form, size, edges, settings } => {
                self.blend_edges(files, path, (*form, *size), edges, settings, cancelled)?
            }
            Request::Select { path, surface, nodes, settings } => {
                let outcome = self.run(files, path, settings, cancelled);
                let selection = match surface {
                    Some(Surface { point, normal }) => self.engine.select(&outcome, *point, *normal, cancelled),
                    None => self.engine.select_again(&outcome, nodes, cancelled),
                };
                Reply::json(selection_json(files, &selection)?)
            }
            Request::Adjust { path, nodes, depth, values, settings } => {
                let before = self.run(files, path, settings, cancelled);
                let selection = self.engine.select_again(&before, nodes, cancelled);
                let (change, nodes) = self.engine.adjust(&before, &selection, *depth, values)?;
                let moved = nodes.len() - selection.nodes.len();
                // A translation inserted around a part adds a level to each hidden descendant.
                let mut next = settings.clone();
                if moved > 0
                    && let Some(at) =
                        selection.parts.iter().find(|p| p.depth == *depth).and_then(|p| p.translation_depth())
                {
                    for hidden in &mut next.hidden {
                        if hidden.starts_with(&selection.nodes[..at]) {
                            hidden.insert(at, 0);
                        }
                    }
                }
                let (mut reply, (after, files)) = self.preview(files, path, &before, change, &next, cancelled)?;
                let selection = self.engine.select_again(&after, &nodes, cancelled);
                reply.json["selection"] = selection_json(&files, &selection)?;
                reply.json["depth"] = (depth + moved).into();
                reply
            }
            Request::Plane { path, surface, settings } => {
                let outcome = self.run(files, path, settings, cancelled);
                let plane = self.engine.plane(&outcome, surface.point, surface.normal);
                let plane = plane.ok_or("This face was not found in the model.")?;
                Reply::json(json!({ "origin": plane.origin, "rotation": plane.rotation }))
            }
            Request::Draw { path, surface, shapes, height, cut, settings } => {
                let before = self.run(files, path, settings, cancelled);
                let shapes = shapes.iter().map(|shape| match shape {
                    Shape::Rectangle { from, to } => Shape2d::Rectangle(*from, *to),
                    Shape::Circle { center, radius } => Shape2d::Circle { center: *center, radius: *radius },
                    Shape::Polygon { points } => Shape2d::Polygon(points.clone()),
                });
                let drawing = Drawing { shapes: shapes.collect(), height: *height, is_cut: *cut };
                let change = self.engine.draw(&before, (surface.point, surface.normal), &drawing, cancelled)?;
                let (reply, (after, _)) = self.preview(files, path, &before, change, settings, cancelled)?;
                let volume = |outcome: &Outcome| match outcome.rendered.geometry.as_deref() {
                    Some(Geometry::Solid(mesh)) => mesh.volume(),
                    _ => 0.0,
                };
                if *cut && volume(&before) - volume(&after) <= volume(&before) * 1e-12 {
                    return Err("The cut changes nothing, because another object fills it. \
                        Put both objects into one union() first."
                        .into());
                }
                reply
            }
            Request::Analyze { path } => {
                let text = read(files, path)?;
                let positions = Positions::new(&text);
                let parsed = parse(&text, FileId(0));
                let mut json = json!({
                    "diagnostics": parsed.diagnostics.iter().map(|d| json!({
                        "severity": if d.severity == Severity::Error { "error" } else { "warning" },
                        "message": d.message,
                        "from": d.span.start,
                        "to": d.span.end,
                    })).collect::<Vec<_>>(),
                    "parameters": parameters(&text, &parsed).iter().map(describe).collect::<Vec<_>>(),
                    "outline": scad_language::outline(&parsed),
                    "folds": scad_language::folds(&text),
                });
                positions.to_utf16(&mut json);
                Reply { json, data: Vec::new() }
            }
            Request::Complete { path, offset, explicit } => self.ask(files, path, *offset, |language, offset| {
                serde_json::to_value(language.complete(files, path, offset, *explicit))
            })?,
            Request::Hover { path, offset } => {
                let mut reply = self.ask(files, path, *offset, |language, offset| {
                    serde_json::to_value(language.hover(files, path, offset))
                })?;
                // The definition may be in another file, whose own text decides the position.
                if let Some(definition) = reply.json.get_mut("definition").filter(|definition| definition.is_object()) {
                    let text = read(files, definition["path"].as_str().unwrap_or_default())?;
                    let offset = definition["offset"].as_u64().unwrap_or_default();
                    definition["offset"] = Positions::new(&text).utf16(offset as usize).into();
                }
                reply
            }
            Request::Signature { path, offset } => self.ask(files, path, *offset, |language, offset| {
                serde_json::to_value(language.signature(files, path, offset))
            })?,
            Request::Format { path } => {
                let text = read(files, path)?;
                let edits = scad_format::format(&text).map_err(|problem| format!("Can't format {path}, {problem}"))?;
                let edits = edits.iter().map(|edit| json!({ "from": edit.from, "to": edit.to, "text": edit.text }));
                let mut json = json!({ "edits": edits.collect::<Vec<_>>() });
                Positions::new(&text).to_utf16(&mut json);
                Reply { json, data: Vec::new() }
            }
            Request::References { path, offset, project } => {
                let offset = Positions::new(&read(files, path)?).byte(*offset);
                let found = self.language.references(files, path, offset, project)?;
                let places = found.places.iter().map(|place| {
                    json!({
                        "path": place.path,
                        "line": place.line,
                        "column": place.column,
                        "text": place.text,
                        "at": place.text[..place.at].encode_utf16().count(),
                        "definition": place.is_definition,
                    })
                });
                Reply::json(json!({ "name": found.name, "places": places.collect::<Vec<_>>() }))
            }
            Request::Rename { path, offset, project, name } => {
                let offset = Positions::new(&read(files, path)?).byte(*offset);
                let found = self.language.rename(files, path, offset, project, name)?;
                let mut changes = Vec::new();
                for places in found.places.chunk_by(|a, b| a.path == b.path) {
                    let path = &places[0].path;
                    let edits = places.iter().map(|place| json!({ "from": place.from, "to": place.to, "text": name }));
                    let mut edits = edits.collect();
                    Positions::new(&read(files, path)?).to_utf16(&mut edits);
                    changes.push(json!({ "path": path, "edits": edits }));
                }
                Reply::json(changes)
            }
            Request::Reference => Reply::json(&*scad_language::REFERENCE),
            Request::Fonts => Reply::json(self.engine.fonts().names()),
        })
    }

    fn blend_edges(
        &mut self,
        files: &(dyn FileSource + Sync),
        path: &str,
        (form, size): (Form, f64),
        edges: &[Picked],
        settings: &RunSettings,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Reply, String> {
        if edges.is_empty() || edges.iter().any(|edge| edge.points.is_empty()) {
            return Err("Select an edge first.".into());
        }
        let form = match form {
            Form::Fillet => EdgeForm::Fillet,
            Form::Chamfer => EdgeForm::Chamfer,
        };
        if !(size > 0.0 && size.is_finite()) {
            return Err(format!("The {} has to be above 0.", form.size().1));
        }
        let before = self.run(files, path, settings, cancelled);
        let picks: Vec<PickedEdge> =
            edges.iter().map(|edge| PickedEdge { points: edge.points.clone(), convex: edge.convex }).collect();
        let change = self.engine.blend_edges(&before, (form, size), &picks, cancelled)?;
        Ok(self.preview(files, path, &before, change, settings, cancelled)?.0)
    }

    /// The model after a change, with the run and the files behind it. Problems that are new are an error.
    fn preview<'a>(
        &mut self,
        files: &'a (dyn FileSource + Sync),
        path: &str,
        before: &Outcome,
        change: Change,
        settings: &RunSettings,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<(Reply, (Outcome, Changed<'a>)), String> {
        let text = read(files, &change.path)?;
        let changed = Changed { files, path: change.path.clone(), text: change.apply(&text).into_bytes().into() };
        let after = self.run(&changed, path, settings, cancelled);
        // Another object can have the same problem already.
        let count = |outcome: &Outcome, message: &Message| {
            outcome.messages.iter().filter(|other| other.kind == message.kind && other.text == message.text).count()
        };
        let is_new =
            |message: &&Message| message.kind == MessageKind::Error && count(&after, message) > count(before, message);
        if let Some(message) = after.messages.iter().find(is_new) {
            return Err(message.text.clone());
        }
        let edits = change.edits.iter().map(|edit| json!({ "from": edit.from, "to": edit.to, "text": edit.text }));
        let mut edits = edits.collect();
        Positions::new(&text).to_utf16(&mut edits);
        let (scene, data) = Scene::new(&after.rendered);
        let mut json = report(&after);
        json["scene"] = serde_json::to_value(scene).unwrap_or_default();
        json["change"] = json!({ "path": change.path, "edits": edits, "calls": change.calls });
        Ok((Reply { json, data }, (after, changed)))
    }

    /// Runs a file and computes its geometry.
    pub fn run(
        &mut self,
        files: &(dyn FileSource + Sync),
        path: &str,
        settings: &RunSettings,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Outcome {
        let mut options = Options { preview: settings.preview, time: settings.time, ..Options::default() };
        if let Some(view) = settings.view {
            options.view = View {
                rotation: view.rotation,
                translation: view.target,
                distance: view.distance,
                field_of_view: view.angle,
            };
        }
        self.engine
            .render_visible(&Job { path, files, overrides: &settings.overrides, options, cancelled }, &settings.hidden)
    }

    /// Writes the result in a file format, chosen by its usual extension. STEP files can add
    /// messages to the outcome.
    pub fn export(
        &self,
        outcome: &mut Outcome,
        format: &str,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Vec<u8>, String> {
        if format == "csg" {
            return Ok(to_csg(effective_root(&outcome.root)).into_bytes());
        }
        without_errors(outcome)?;
        if is_step(format) {
            return self.engine.step(outcome, cancelled);
        }
        let format = Format::from_name(format).ok_or_else(|| format!("Unknown file format '{format}'."))?;
        let data = match outcome.rendered.geometry.as_deref() {
            None => return Err("The model is empty.".into()),
            Some(Geometry::Flat(shape)) => write_shape(shape, format),
            Some(Geometry::Solid(mesh)) => write_mesh(mesh, format),
        };
        data.ok_or_else(|| {
            let (model, formats) =
                if format.is_flat() { ("3D", "stl, 3mf, step, obj, off or amf") } else { ("2D", "svg or dxf") };
            format!("The model is {model}. Use {formats}.")
        })
    }

    fn ask(
        &mut self,
        files: &dyn FileSource,
        path: &str,
        offset: usize,
        question: impl FnOnce(&mut Language, usize) -> serde_json::Result<Value>,
    ) -> Result<Reply, String> {
        let text = read(files, path)?;
        let positions = Positions::new(&text);
        let mut json = question(&mut self.language, text.floor_char_boundary(positions.byte(offset)))
            .map_err(|e| e.to_string())?;
        positions.to_utf16(&mut json);
        Ok(Reply { json, data: Vec::new() })
    }
}

/// Files of which one has another text.
struct Changed<'a> {
    files: &'a (dyn FileSource + Sync),
    path: String,
    text: Arc<[u8]>,
}

impl FileSource for Changed<'_> {
    fn read(&self, path: &str) -> Option<Arc<[u8]>> {
        if path == self.path { Some(self.text.clone()) } else { self.files.read(path) }
    }

    fn library_paths(&self) -> Vec<String> {
        self.files.library_paths()
    }
}

fn read(files: &dyn FileSource, path: &str) -> Result<String, String> {
    let data = files.read(path).ok_or_else(|| format!("Can't open file '{path}'"))?;
    Ok(String::from_utf8_lossy(&data).into_owned())
}

/// A call in the source, with positions as JavaScript counts them.
fn place_json(files: &dyn FileSource, place: &Place) -> Result<Value, String> {
    let mut json =
        json!({ "path": place.path, "from": place.from, "to": place.to, "line": place.line, "name": place.name });
    Positions::new(&read(files, &place.path)?).to_utf16(&mut json);
    Ok(json)
}

fn call_json(call: &Call) -> Value {
    let Call { nodes, place, arguments, children } = call;
    json!({
        "nodes": nodes,
        "from": place.from,
        "to": place.to,
        "line": place.line,
        "name": place.name,
        "arguments": arguments,
        "children": children.iter().map(call_json).collect::<Vec<_>>(),
    })
}

fn selection_json(files: &dyn FileSource, selection: &Selection) -> Result<Value, String> {
    let handles = |handles: &[Handle]| -> Vec<Value> {
        let handle = |handle: &Handle| json!({ "name": handle.name, "value": handle.value, "at": handle.at, "along": handle.along });
        handles.iter().map(handle).collect()
    };
    let mut parts = Vec::new();
    for part in &selection.parts {
        parts.push(json!({
            "place": place_json(files, &part.place)?,
            "depth": part.depth,
            "corners": part.corners,
            "moves": handles(&part.moves),
            "transform": part.transform,
            "automatic": part.automatic,
            "sizes": handles(&part.sizes),
            "computed": part.computed,
        }));
    }
    Ok(json!({ "nodes": selection.nodes, "parts": parts }))
}

/// The console output and a summary of the geometry.
pub fn report(outcome: &Outcome) -> Value {
    let log: Vec<Value> = outcome
        .log()
        .map(|line| {
            let kind = match line.kind {
                MessageKind::Echo => "echo",
                MessageKind::Warning => "warning",
                MessageKind::Deprecated => "deprecated",
                MessageKind::Error => "error",
                MessageKind::Trace => "trace",
            };
            let (path, number) = line.location.unzip();
            json!({ "kind": kind, "text": line.text, "path": path, "line": number })
        })
        .collect();
    let files: Vec<&str> = outcome.program.files().map(|file| file.path.as_str()).collect();
    json!({
        "log": log,
        "ok": !outcome.aborted && !outcome.has_errors(),
        "summary": outcome.rendered.geometry.as_deref().map(summary),
        "files": files,
    })
}

/// Size and amounts of a finished model.
pub fn summary(geometry: &Geometry) -> Value {
    match geometry {
        Geometry::Solid(mesh) => {
            let bounds = mesh.bounds();
            json!({
                "dimensions": 3,
                "min": bounds.map(|b| b.min),
                "max": bounds.map(|b| b.max),
                "volume": mesh.volume(),
                "area": mesh.area(),
                "triangles": mesh.triangles.len(),
                "vertices": mesh.vertices.len(),
                "closed": mesh.is_closed(),
            })
        }
        Geometry::Flat(shape) => {
            let bounds = shape.bounds();
            json!({
                "dimensions": 2,
                "min": bounds.map(|(min, _)| min),
                "max": bounds.map(|(_, max)| max),
                "area": shape.area(),
                "outlines": shape.outlines.len(),
            })
        }
    }
}

fn without_errors(outcome: &Outcome) -> Result<(), String> {
    let errors: Vec<String> =
        outcome.log().filter(|line| line.kind == MessageKind::Error).map(|line| line.text).collect();
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\n")) }
}

/// What makes the result hard to print, and the mesh that this is about.
pub fn check<'a>(
    outcome: &'a Outcome,
    printer: &Settings,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<(Report, &'a Mesh), String> {
    const STOPPED: &str = "The run was stopped.";
    printer.validate()?;
    without_errors(outcome)?;
    match outcome.rendered.geometry.as_deref() {
        _ if outcome.aborted => Err(STOPPED.into()),
        None => Err("The model is empty.".into()),
        Some(Geometry::Flat(_)) => Err("The model is 2D. Only 3D models can be checked.".into()),
        Some(Geometry::Solid(mesh)) if mesh.is_empty() => Err("The model is empty.".into()),
        Some(Geometry::Solid(mesh)) => Ok((scad_check::check(mesh, printer, cancelled).ok_or(STOPPED)?, mesh)),
    }
}

/// For each finding the place of its triangles in the data, where each has nine `f32` coordinates.
fn marks(report: &Report, mesh: &Mesh) -> (Value, Vec<u8>) {
    let mut data = Vec::new();
    let mut mark = |triangles: &[u32]| {
        let start = data.len();
        let corners = triangles.iter().flat_map(|&t| mesh.corners(mesh.triangles[t as usize]));
        data.extend(corners.flatten().flat_map(|x| (x as f32).to_le_bytes()));
        json!([start, triangles.len() * 9])
    };
    let marks = report.findings.iter().map(|finding| mark(&finding.triangles)).collect();
    (marks, data)
}

fn literal(value: &Literal) -> Value {
    match value {
        Literal::Bool(value) => (*value).into(),
        Literal::Number(value) => (*value).into(),
        Literal::String(value) => value.as_str().into(),
        Literal::Vector(values) => values.clone().into(),
    }
}

fn describe(parameter: &Parameter) -> Value {
    let widget = match &parameter.widget {
        Widget::Plain => json!({ "type": "plain" }),
        Widget::Range { min, max, step } => json!({ "type": "range", "min": min, "max": max, "step": step }),
        Widget::Options(options) => {
            let options = options.iter().map(|(value, label)| json!({ "value": literal(value), "label": label }));
            json!({ "type": "options", "options": options.collect::<Vec<_>>() })
        }
        Widget::MaxLength(length) => json!({ "type": "text", "maxLength": length }),
        Widget::Step(step) => json!({ "type": "step", "step": step }),
    };
    json!({
        "name": parameter.name,
        "value": literal(&parameter.default),
        "description": parameter.description,
        "group": parameter.group,
        "widget": widget,
        "from": parameter.value_span.start,
        "to": parameter.value_span.end,
    })
}

/// Splits a path into its folder and file name.
pub fn split_path(path: &str) -> (&str, &str) {
    let folder = parent_path(path);
    (folder, path[folder.len()..].trim_start_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use scad_engine::MemoryFiles;

    fn ask(source: &str, request: Value) -> Reply {
        let mut files = MemoryFiles::default();
        files.insert("main.scad", source.as_bytes().to_vec());
        let request: Request = serde_json::from_value(request).unwrap();
        Service::default().handle(&files, &request, &|| false).unwrap()
    }

    #[test]
    fn renders_a_scene_with_overrides() {
        let request = json!({ "op": "render", "path": "main.scad", "overrides": [["w", "4"]] });
        let reply = ask("w = 2; color(\"red\") cube(w); #sphere(1); %cube(9); echo(w);", request);
        assert_eq!(reply.json["log"][0]["text"], "ECHO: 4");
        assert_eq!(reply.json["summary"]["max"], json!([4.0, 4.0, 4.0]));
        let parts = reply.json["scene"]["parts"].as_array().unwrap();
        let roles: Vec<&str> = parts.iter().map(|part| part["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["model", "model", "highlight", "background"]);
        let end = |part: &Value, key: &str| part[key][0].as_u64().unwrap() + part[key][1].as_u64().unwrap() * 4;
        assert_eq!(end(&parts[3], "edges"), reply.data.len() as u64);
    }

    #[test]
    fn edges_of_the_model_become_code() {
        let pick = |z: f64| json!([{ "points": [[0, 0, z]], "convex": true }]);
        let request = |size: f64, z: f64| json!({ "op": "blendEdges", "path": "main.scad", "form": "fillet", "size": size, "edges": pick(z) });
        // Positions count like JavaScript does, where the first letter has two units.
        let reply = ask("/*\u{1d4b3}*/ cube(10);", request(1.0, 5.0));
        let change = &reply.json["change"];
        assert_eq!(change["calls"], json!(["fillet_edges(1, \"<X and <Y\")"]));
        assert_eq!((&change["edits"][0]["from"], &change["edits"][0]["to"]), (&json!(7), &json!(7)));
        assert!(!reply.data.is_empty() && reply.json["ok"] == true);

        let mut files = MemoryFiles::default();
        files.insert("main.scad", b"cube(10);".to_vec());
        let refuse = |request: Value| {
            let request: Request = serde_json::from_value(request).unwrap();
            Service::default().handle(&files, &request, &|| false).unwrap_err()
        };
        assert!(refuse(request(50.0, 5.0)).contains("The largest that fits is 9.99"), "{}", refuse(request(50.0, 5.0)));
        assert_eq!(refuse(request(0.0, 5.0)), "The radius has to be above 0.");
        // The same problem elsewhere does not excuse a new one.
        files.insert("main.scad", b"cube(10); fillet_edges(50, \"|Z\") translate([20, 0, 0]) cube(10);".to_vec());
        let request: Request = serde_json::from_value(request(50.0, 5.0)).unwrap();
        let refusal = Service::default().handle(&files, &request, &|| false).err().unwrap();
        assert!(refusal.contains("The largest that fits"), "{refusal}");
    }

    #[test]
    fn a_face_leads_to_its_code() {
        let request = json!({ "op": "trace", "path": "main.scad", "point": [5, 1, 1], "normal": [0, 0, 1] });
        let reply = ask("/*\u{1d4b3}*/\ntranslate([4, 0, 0])\n  cube([2, 2, 1]);", request);
        let place = |from: usize, to: usize, line: usize, name: &str| json!({ "path": "main.scad", "from": from, "to": to, "line": line, "name": name });
        assert_eq!(reply.json, json!([place(7, 46, 2, "translate"), place(30, 46, 3, "cube")]));
    }

    #[test]
    fn a_part_can_move_and_grow() {
        let source = "/*\u{1d4b3}*/ cube(10);";
        let request =
            json!({ "op": "select", "path": "main.scad", "surface": { "point": [5, 1, 10], "normal": [0, 0, 1] } });
        let selection = ask(source, request).json;
        assert_eq!(selection["nodes"], json!([0]));
        let part = &selection["parts"][0];
        assert_eq!(
            (&part["place"]["from"], &part["place"]["name"], &part["depth"]),
            (&json!(7), &json!("cube"), &json!(1))
        );
        assert_eq!(
            part["moves"][1],
            json!({ "name": "Y", "value": 0.0, "at": [0.0, 0.0, 0.0], "along": [0.0, 1.0, 0.0] })
        );
        assert_eq!(part["corners"][7], json!([10.0, 10.0, 10.0]));

        let values = json!([["Y", 4], ["Height", 12]]);
        let request = json!({ "op": "adjust", "path": "main.scad", "nodes": [0], "depth": 1, "values": values });
        let reply = ask(source, request);
        assert_eq!(reply.json["change"]["calls"], json!(["translate([0, 4, 0])", "cube([10, 10, 12])"]));
        assert_eq!(reply.json["change"]["edits"][0], json!({ "from": 7, "to": 7, "text": "translate([0, 4, 0]) " }));
        assert_eq!(reply.json["summary"]["max"], json!([10.0, 14.0, 12.0]));
        assert!(!reply.data.is_empty());
        // The same part is still selected, inside of the new call.
        assert_eq!((&reply.json["depth"], &reply.json["selection"]["nodes"]), (&json!(2), &json!([0, 0])));
        let part = &reply.json["selection"]["parts"][1];
        assert_eq!((&part["place"]["name"], &part["moves"][1]["value"]), (&json!("cube"), &json!(4.0)));
        assert_eq!(part["place"]["from"], 28);
    }

    #[test]
    fn moving_a_parent_keeps_hidden_children_out_of_the_preview() {
        let source = "union(){ cube(10); translate([20,0,0]) cube(5); }";
        let reply = ask(
            source,
            json!({"op":"adjust","path":"main.scad","hidden":[[0,0]],"nodes":[0],"depth":1,"values":[["X",3]]}),
        );
        assert_eq!(reply.json["summary"]["min"], json!([23., 0., 0.]));
        assert_eq!(reply.json["summary"]["max"], json!([28., 5., 5.]));
    }

    #[test]
    fn hidden_operations_preserve_outline_paths() {
        let source = "intersection(){ cube(10); translate([20,0,0]) cube(5); }";
        let run = |hidden: Value| ask(source, json!({"op":"render","path":"main.scad","hidden":hidden}));
        assert!(run(json!([])).data.is_empty());
        let visible = run(json!([[0, 1]]));
        assert!(!visible.data.is_empty());
        let row = &visible.json["outline"]["calls"][0]["children"][1];
        assert_eq!(row["name"], "translate");
        assert_eq!(row["nodes"], json!([1]));
        assert!(run(json!([[0]])).data.is_empty());
        let marked = ask("!cube(10);", json!({"op":"render","path":"main.scad","hidden":[[]]}));
        assert!(marked.data.is_empty());
        assert_eq!(marked.json["outline"]["calls"][0]["name"], "cube");
    }

    #[test]
    fn a_run_has_an_outline_of_its_calls() {
        let source = "// \u{1d4b3}\nmodule pair() {\n  for (x = [0, 9]) translate([x, 0, 0]) children();\n}\ndifference() {\n  pair() cube([4,\n    5, 6]);\n  hull() { sphere(1); }\n}";
        let reply = ask(source, json!({ "op": "render", "path": "main.scad" }));
        fn write(calls: &Value, source: &str, way: &[u64], depth: usize, lines: &mut Vec<String>) {
            for call in calls.as_array().unwrap() {
                let (from, to) = (call["from"].as_u64().unwrap() as usize, call["to"].as_u64().unwrap() as usize);
                let units: Vec<u16> = source.encode_utf16().collect();
                let text = String::from_utf16(&units[from..to]).unwrap();
                let name = call["name"].as_str().unwrap();
                assert!(text.starts_with(name), "{text}");
                let own = call["nodes"].as_array().unwrap().iter().map(|index| index.as_u64().unwrap());
                let way: Vec<u64> = way.iter().copied().chain(own).collect();
                lines.push(format!("{}{name}({}) {way:?}", "  ".repeat(depth), call["arguments"].as_str().unwrap()));
                write(&call["children"], source, &way, depth + 1, lines);
            }
        }
        let mut lines = Vec::new();
        write(&reply.json["outline"]["calls"], source, &[], 0, &mut lines);
        assert_eq!(reply.json["outline"]["complete"], true);
        let shown: Vec<&str> = lines.iter().map(|line| line.rsplit_once(" [").unwrap().0).collect();
        let object = ["      translate([x, 0, 0])", "        children()", "          cube([4, 5, 6])"];
        let before = ["difference()", "  pair()", "    for(x = [0, 9])"];
        assert_eq!(shown, [&before[..], &object, &object, &["  hull()", "    sphere(1)"]].concat());
        // The mark that more was left out needs a call that was.
        let loop_of = |rounds: usize| {
            let source = format!("for (i = [1:{rounds}]) cube(i);");
            ask(&source, json!({ "op": "render", "path": "main.scad" })).json["outline"]["complete"].clone()
        };
        assert_eq!((loop_of(MOST_CALLS - 1), loop_of(MOST_CALLS)), (json!(true), json!(false)));
        // The way to a call selects it, also inside of hull().
        let way: Vec<u64> = serde_json::from_str(lines.last().unwrap().split_once(") ").unwrap().1).unwrap();
        let selection = ask(source, json!({ "op": "select", "path": "main.scad", "nodes": way })).json;
        let last = selection["parts"].as_array().unwrap().last().unwrap();
        assert_eq!((&last["place"]["name"], &last["sizes"][0]["name"]), (&json!("sphere"), &json!("Radius")));
    }

    #[test]
    fn a_drawing_on_a_face_becomes_a_sketch() {
        let surface = json!({ "point": [5, 1, 10], "normal": [0, 0, 1] });
        let plane = ask("cube(10);", json!({ "op": "plane", "path": "main.scad", "surface": surface })).json;
        assert_eq!(plane, json!({ "origin": [0.0, 0.0, 10.0], "rotation": [0.0, 0.0, 0.0] }));
        let shapes = json!([{ "kind": "rectangle", "from": [2, 2], "to": [8, 6] }, { "kind": "circle", "center": [5, 4], "radius": 1 }]);
        let request = json!({ "op": "draw", "path": "main.scad", "surface": surface, "shapes": shapes, "height": 3, "cut": false });
        let reply = ask("$fn = 4;\ncube(10);", request);
        assert_eq!(reply.json["change"]["calls"], json!(["translate([0, 0, 10]) linear_extrude(3) sketch()"]));
        assert_eq!((&reply.json["summary"]["volume"], &reply.json["log"]), (&json!(1066.0), &json!([])));
        assert!(!reply.data.is_empty());
    }

    #[test]
    fn a_cut_that_another_object_fills_is_refused() {
        let surface = json!({ "point": [5, 1, 10], "normal": [0, 0, 1] });
        let shapes = json!([{ "kind": "rectangle", "from": [2, 2], "to": [5, 5] }]);
        let request = json!({ "op": "draw", "path": "main.scad", "surface": surface, "shapes": shapes, "height": 2, "cut": true });
        let ask = |source: &str| {
            let mut files = MemoryFiles::default();
            files.insert("main.scad", source.as_bytes().to_vec());
            let request = serde_json::from_value(request.clone()).unwrap();
            Service::default().handle(&files, &request, &|| false).map(|reply| reply.json["summary"]["volume"].clone())
        };
        assert!(
            ask("cube(10);\ntranslate([0, 0, 5]) cube([10, 10, 5]);")
                .unwrap_err()
                .starts_with("The cut changes nothing")
        );
        assert_eq!(
            ask("union() {\n    cube(10);\n    translate([0, 0, 5]) cube([10, 10, 5]);\n}").unwrap(),
            json!(982.0)
        );
    }

    #[test]
    fn csg_files_have_only_the_root_that_a_modifier_selects() {
        let reply = ask("cube(); !sphere(2);", json!({ "op": "export", "path": "main.scad", "format": "csg" }));
        let text = String::from_utf8(reply.data).unwrap();
        assert!(text.contains("sphere") && !text.contains("cube"), "{text}");
    }

    #[test]
    fn step_files_say_what_is_flat_and_can_be_stopped() {
        let export = |format: &str| json!({ "op": "export", "path": "main.scad", "format": format });
        let reply = ask("sphere(2); hull() translate([9, 0, 0]) cube();", export("step"));
        assert!(String::from_utf8(reply.data).unwrap().contains("SPHERICAL_SURFACE"));
        assert_eq!(reply.json["flat"], 1);
        assert!(reply.json["log"][0]["text"].as_str().unwrap().contains("hull()"), "{}", reply.json);
        assert_eq!(ask("cube();", export("3mf")).json["flat"], 0);

        let mut files = MemoryFiles::default();
        files.insert("main.scad", b"circle();".to_vec());
        let request: Request = serde_json::from_value(export("step")).unwrap();
        let error = |stop: bool, files: &MemoryFiles| Service::default().handle(files, &request, &|| stop).err();
        assert_eq!(error(false, &files).unwrap(), "The model is 2D. Use svg or dxf.");
        // Only the polygon that stands for the circle stays on one side of the axis.
        files.insert("main.scad", b"cube(); rotate_extrude() translate([0.9, 0]) circle(1);".to_vec());
        assert!(error(false, &files).unwrap().contains("rotate_extrude"));
        files.insert("main.scad", b"cube();".to_vec());
        assert_eq!(error(false, &files), None);
        assert!(error(true, &files).is_some());
    }

    #[test]
    fn a_cancelled_run_is_not_ok_and_files_are_those_of_this_run() {
        let mut files = MemoryFiles::default();
        files.insert("lib.scad", b"cube();".to_vec());
        files.insert("main.scad", b"include <lib.scad>".to_vec());
        let request: Request = serde_json::from_value(json!({ "op": "render", "path": "main.scad" })).unwrap();
        let mut service = Service::default();
        assert_eq!(service.handle(&files, &request, &|| true).unwrap().json["ok"], false);
        let reply = service.handle(&files, &request, &|| false).unwrap();
        assert_eq!(reply.json["files"], json!(["main.scad", "lib.scad"]));
        files.insert("main.scad", b"cube();".to_vec());
        assert_eq!(service.handle(&files, &request, &|| false).unwrap().json["files"], json!(["main.scad"]));
    }

    #[test]
    fn far_too_detailed_objects_are_an_error() {
        let circle = "circle(1, $fn = 1e12)";
        for source in [
            "sphere(1, $fn = 4294967296);",
            "cylinder(h = 1, r = 1, $fn = 1e300);",
            "rotate_extrude($fn = 1e9) translate([2, 0]) square();",
            "linear_extrude(1, slices = 1e9) square();",
            &format!("{circle};"),
            "minkowski() { scale([1, 1, 0]) cylinder(r = 1, $fn = 10000); sphere(1, $fn = 200); }",
        ] {
            let reply = ask(source, json!({ "op": "render", "path": "main.scad" }));
            assert!(reply.json["log"][0]["text"].as_str().unwrap().contains("too many"), "{source}: {}", reply.json);
        }
    }

    #[test]
    fn sums_of_several_flattened_solids_keep_their_size() {
        // OpenSCAD 2026.06.04 leaves out the flattened solids here.
        let source = "minkowski() { scale([1, 1, 0]) cube(2); scale([1, 1, 0]) cube(3); cube(1); }";
        let reply = ask(source, json!({ "op": "render", "path": "main.scad" }));
        assert_eq!(reply.json["summary"]["volume"], 36.0, "{}", reply.json);
    }

    #[test]
    fn offsets_inside_a_character_and_past_the_end_are_safe() {
        for op in ["complete", "hover", "signature"] {
            for offset in [1, 2, 99] {
                ask("\u{1d49c}=1;", json!({ "op": op, "path": "main.scad", "offset": offset }));
            }
        }
        for offset in [1, 2] {
            ask("\u{1d49c}=1;", json!({ "op": "references", "path": "main.scad", "offset": offset, "project": [] }));
        }
    }

    #[test]
    fn plain_blocks_do_not_hide_definitions() {
        let source = "{ module part() cube(); }\npar";
        let outline = ask(source, json!({ "op": "analyze", "path": "main.scad" }));
        assert_eq!(outline.json["outline"][0]["name"], "part");
        let reply = ask(source, json!({ "op": "complete", "path": "main.scad", "offset": source.len() }));
        assert!(reply.json.to_string().contains("\"part\""), "{}", reply.json);
    }

    #[test]
    fn positions_count_utf16_units() {
        let source = "// 😀 größe\nwidth = 5; // [1:10]\ncube(wid);";
        let reply = ask(source, json!({ "op": "analyze", "path": "main.scad" }));
        let parameter = &reply.json["parameters"][0];
        let units: Vec<u16> = source.encode_utf16().collect();
        let range = parameter["from"].as_u64().unwrap() as usize..parameter["to"].as_u64().unwrap() as usize;
        assert_eq!(String::from_utf16(&units[range]).unwrap(), "5");
        let offset = units.len() - 2;
        let reply = ask(source, json!({ "op": "complete", "path": "main.scad", "offset": offset }));
        assert_eq!(
            (reply.json["to"].as_u64(), &reply.json["items"][0]["label"]),
            (Some(offset as u64), &json!("width"))
        );
    }

    #[test]
    fn formats_finds_and_renames_with_utf16_positions() {
        let source = "/* 😀 */a=\"😀\";echo(a);";
        let units: Vec<u16> = source.encode_utf16().collect();
        let apply = |edits: &Value| {
            let mut result = units.clone();
            for edit in edits.as_array().unwrap().iter().rev() {
                let range = edit["from"].as_u64().unwrap() as usize..edit["to"].as_u64().unwrap() as usize;
                result.splice(range, edit["text"].as_str().unwrap().encode_utf16());
            }
            String::from_utf16(&result).unwrap()
        };
        let reply = ask(source, json!({ "op": "format", "path": "main.scad" }));
        assert_eq!(apply(&reply.json["edits"]), "/* 😀 */ a = \"😀\";\necho(a);\n");
        let request =
            |op: &str| json!({ "op": op, "path": "main.scad", "offset": 8, "project": ["main.scad"], "name": "face" });
        let places = ask(source, request("references")).json["places"].take();
        assert_eq!((&places[0]["column"], &places[1]["column"]), (&json!(8), &json!(20)));
        assert_eq!((&places[0]["definition"], &places[1]["definition"]), (&json!(true), &json!(false)));
        let changes = ask(source, request("rename")).json;
        assert_eq!(apply(&changes[0]["edits"]), "/* 😀 */face=\"😀\";echo(face);");
    }

    #[test]
    fn files_with_syntax_errors_are_not_formatted() {
        let mut files = MemoryFiles::default();
        files.insert("main.scad", b"cube();\ncube(;".to_vec());
        let request = Request::Format { path: "main.scad".into() };
        let error = Service::default().handle(&files, &request, &|| false).unwrap_err();
        assert!(error.starts_with("Can't format main.scad, line 2: Syntax error"), "{error}");
    }

    #[test]
    fn checks_have_marks_and_name_what_cannot_be_checked() {
        let request = json!({ "op": "check", "path": "main.scad", "printer": { "bed": [5, 5, 5] } });
        let reply = ask("cube([20, 0.3, 10]);", request.clone());
        let findings = &reply.json["check"]["findings"];
        assert_eq!((&findings[0]["kind"], &findings[1]["kind"]), (&json!("bed"), &json!("thinWall")));
        assert_eq!(reply.json["marks"], json!([[0, 0], [0, 4 * 9]]));
        assert_eq!(reply.data.len(), 4 * 9 * 4);
        let mut files = MemoryFiles::default();
        for (source, problem) in
            [("square(1);", "The model is 2D."), ("", "The model is empty."), ("cube(1); assert(false);", "ERROR")]
        {
            files.insert("main.scad", source.as_bytes().to_vec());
            let request: Request = serde_json::from_value(request.clone()).unwrap();
            let error = Service::default().handle(&files, &request, &|| false).unwrap_err();
            assert!(error.starts_with(problem), "{error}");
        }
    }

    #[test]
    fn exports_and_explains_wrong_formats() {
        let request = |format: &str| json!({ "op": "export", "path": "main.scad", "format": format });
        assert_eq!(ask("cube(1);", request("binstl")).data.len(), 84 + 50 * 12);
        let mut files = MemoryFiles::default();
        files.insert("main.scad", b"square(1);".to_vec());
        let request: Request = serde_json::from_value(request("stl")).unwrap();
        let error = Service::default().handle(&files, &request, &|| false).unwrap_err();
        assert_eq!(error, "The model is 2D. Use svg or dxf.");
    }
}
