//! An MCP server for one project folder.
//!
//! It works on the files themselves. A window that shows the same project notices the changes, so
//! people see what the assistant does without a second connection.

use base64::Engine as _;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::{ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use scad_engine::picture::{self, Camera};
use scad_engine::{Outcome, Scene, View};
use scad_language::{REFERENCE, reference};
use scad_project::{Project, version};
use scad_service::{Request, RunSettings, Service, check, report};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const DEFAULT_SECONDS: u64 = 60;
const MAX_SECONDS: u64 = 600;
const MAX_LOG_LINES: usize = 200;
const MAX_PICTURE_SIZE: usize = 2048;

#[derive(Deserialize, JsonSchema)]
struct FileArguments {
    /// Path of a file, relative to the project.
    path: String,
}

#[derive(Deserialize, JsonSchema)]
struct Replacement {
    /// Exact text to replace. It must occur once.
    old_text: String,
    new_text: String,
}

#[derive(Deserialize, JsonSchema)]
struct EditArguments {
    /// Path of a file, relative to the project.
    path: String,
    /// The version from `read_source` or the last edit. Leave it out only for a new file.
    version: Option<String>,
    /// Replacements, applied in order.
    #[serde(default)]
    replacements: Vec<Replacement>,
    /// The whole new text, instead of replacements.
    text: Option<String>,
}

#[derive(Default, Deserialize, JsonSchema)]
struct RunArguments {
    /// Path of the .scad file to run, relative to the project.
    path: String,
    /// Values for top-level variables of the file, such as {"width": 20, "label": "A"}.
    #[serde(default)]
    parameters: Map<String, Value>,
    /// Value of $preview.
    #[serde(default)]
    preview: bool,
    /// Stop after this many seconds. 60 unless given, at most 600.
    seconds: Option<u64>,
}

#[derive(Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Direction {
    #[default]
    Diagonal,
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
}

impl Direction {
    fn rotation(self) -> [f64; 3] {
        match self {
            Self::Diagonal => View::default().rotation,
            Self::Front => [90.0, 0.0, 0.0],
            Self::Back => [90.0, 0.0, 180.0],
            Self::Left => [90.0, 0.0, 270.0],
            Self::Right => [90.0, 0.0, 90.0],
            Self::Top => [0.0, 0.0, 0.0],
            Self::Bottom => [180.0, 0.0, 0.0],
        }
    }
}

#[derive(Deserialize, JsonSchema)]
struct PictureArguments {
    #[serde(flatten)]
    run: RunArguments,
    /// Side to look at.
    #[serde(default)]
    view: Direction,
    /// Rotation of the camera in degrees around X, Y and Z, like $vpr. Replaces `view`.
    rotation: Option<[f64; 3]>,
    /// Point to look at, together with `distance`. The whole model is shown without them.
    target: Option<[f64; 3]>,
    distance: Option<f64>,
    /// Without perspective, so that lengths can be compared.
    #[serde(default)]
    orthographic: bool,
    /// Width in pixels, 800 unless given.
    width: Option<usize>,
    /// Height in pixels, 600 unless given.
    height: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct ExportArguments {
    #[serde(flatten)]
    run: RunArguments,
    /// File to write, relative to the project. The extension selects the format: stl, 3mf, step,
    /// obj, off or amf for 3D models, svg or dxf for 2D models, and csg. STEP has true cylinders,
    /// cones, spheres and tori, except where $fn is below 24. An existing file is replaced.
    output: String,
}

#[derive(Deserialize, JsonSchema)]
struct CheckArguments {
    #[serde(flatten)]
    run: RunArguments,
    /// Width of the nozzle in mm, 0.4 unless given.
    nozzle: Option<f64>,
    /// Thinnest wall in mm, twice the nozzle unless given.
    wall: Option<f64>,
    /// Steepest overhang without support, in degrees from vertical. 45 unless given.
    angle: Option<f64>,
    /// Width, depth and height of the printer in mm, 220 x 220 x 250 unless given.
    bed: Option<[f64; 3]>,
}

#[derive(Deserialize, JsonSchema)]
struct DocumentationArguments {
    /// A built-in name such as `rotate_extrude`. Without it, all names are listed.
    name: Option<String>,
}

type Answer = Result<Vec<ContentBlock>, String>;

/// Tools for one project folder. Clones share the engine and its cache.
#[derive(Clone)]
pub struct Server {
    project: Arc<Project>,
    service: Arc<Mutex<Service>>,
    /// Held while a file is compared and written, so that simultaneous edits cannot undo each other.
    editing: Arc<Mutex<()>>,
}

fn text(value: &Value) -> ContentBlock {
    ContentBlock::text(serde_json::to_string_pretty(value).unwrap_or_default())
}

/// Writes a JSON value as OpenSCAD source.
fn literal(value: &Value) -> Result<String, String> {
    Ok(match value {
        Value::Null => "undef".into(),
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => value.to_string(),
        Value::String(value) => scad_engine::syntax::quote(value),
        Value::Array(items) => format!("[{}]", items.iter().map(literal).collect::<Result<Vec<_>, _>>()?.join(", ")),
        Value::Object(_) => return Err("Parameters can be numbers, text, booleans and lists of these.".into()),
    })
}

impl Server {
    pub fn new(project: &Path) -> std::io::Result<Self> {
        Ok(Self { project: Arc::new(Project::new(project)?), service: Arc::default(), editing: Arc::default() })
    }

    /// Runs a tool away from the thread that answers messages.
    async fn answer(&self, action: impl FnOnce(&Self) -> Answer + Send + 'static) -> CallToolResult {
        let server = self.clone();
        match tokio::task::spawn_blocking(move || action(&server)).await {
            Ok(Ok(content)) => CallToolResult::success(content),
            Ok(Err(message)) => CallToolResult::error(vec![ContentBlock::text(message)]),
            Err(_) => CallToolResult::error(vec![ContentBlock::text("The engine crashed while running this.")]),
        }
    }

    /// Runs a file and does something with the result, which has to end in time as well.
    fn run<T>(
        &self,
        arguments: &RunArguments,
        then: impl FnOnce(&Service, &mut Outcome, &(dyn Fn() -> bool + Sync)) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut overrides = Vec::new();
        for (name, value) in &arguments.parameters {
            overrides.push((name.clone(), literal(value)?));
        }
        let settings = RunSettings { overrides, preview: arguments.preview, ..RunSettings::default() };
        let seconds = arguments.seconds.unwrap_or(DEFAULT_SECONDS).min(MAX_SECONDS);
        let deadline = Instant::now() + Duration::from_secs(seconds);
        let expired = || Instant::now() >= deadline;
        let files = self.project.files()?;
        let path = self.project.program(&arguments.path)?;
        // A crash leaves nothing behind that the next run depends on.
        let mut service = self.service.lock().unwrap_or_else(PoisonError::into_inner);
        let mut outcome = service.run(&files, &path, &settings, &expired);
        let stopped = || format!("Stopped after {seconds} seconds. Lower $fn, simplify the model, or raise `seconds`.");
        if outcome.rendered.cancelled || (outcome.aborted && expired()) {
            return Err(stopped());
        }
        then(&service, &mut outcome, &expired).map_err(|error| if expired() { stopped() } else { error })
    }

    /// The report without what an assistant does not need.
    fn describe(&self, outcome: &Outcome) -> Value {
        let mut result = report(outcome);
        let root = self.project.engine_path("");
        if let Some(log) = result["log"].as_array_mut() {
            let left_out = log.len().saturating_sub(MAX_LOG_LINES);
            log.truncate(MAX_LOG_LINES);
            for line in log.iter_mut() {
                *line = line["text"].take();
            }
            if left_out > 0 {
                log.push(format!("{left_out} more lines").into());
            }
        }
        if let Some(files) = result["files"].as_array_mut() {
            for file in files {
                let path = file.as_str().unwrap_or_default();
                *file = path.strip_prefix(&root).unwrap_or(path).trim_start_matches('/').into();
            }
        }
        result
    }

    fn analyze(&self, path: &str) -> Result<Value, String> {
        let request = Request::Analyze { path: self.project.program(path)? };
        let mut service = self.service.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(service.handle(&self.project.files()?, &request, &|| false)?.json)
    }

    /// Syntax problems with line numbers.
    fn problems(&self, path: &str, source: &str) -> Result<Value, String> {
        let units: Vec<u16> = source.encode_utf16().collect();
        let line = |offset: u64| 1 + units.iter().take(offset as usize).filter(|unit| **unit == 10).count();
        let analysis = self.analyze(path)?;
        let problems = analysis["diagnostics"].as_array().into_iter().flatten().map(|problem| {
            let line = line(problem["from"].as_u64().unwrap_or_default());
            json!({ "line": line, "severity": problem["severity"], "message": problem["message"] })
        });
        Ok(problems.collect())
    }

    fn edit(&self, arguments: &EditArguments) -> Answer {
        let EditArguments { path, version: expected, replacements, text: whole } = arguments;
        let editing = self.editing.lock().unwrap_or_else(PoisonError::into_inner);
        let current = self.project.read_if_present(path)?;
        match (&current, expected) {
            (Some(_), None) => return Err(format!("'{path}' exists. Read it and pass its version.")),
            (Some(current), Some(expected)) if version(current) != *expected => {
                return Err(format!("'{path}' has changed since it was read. Read it again."));
            }
            _ => {}
        }
        let new = match (whole, current) {
            (Some(whole), _) if replacements.is_empty() => whole.clone(),
            (Some(_), _) => return Err("Pass either `text` or `replacements`.".into()),
            (None, None) => return Err(format!("'{path}' does not exist. Pass `text` to create it.")),
            (None, Some(mut current)) => {
                for (index, Replacement { old_text, new_text }) in replacements.iter().enumerate() {
                    let count = if old_text.is_empty() { 0 } else { current.matches(old_text.as_str()).count() };
                    if count != 1 {
                        return Err(format!(
                            "`old_text` of replacement {} occurs {count} times. Nothing was changed.",
                            index + 1
                        ));
                    }
                    current = current.replacen(old_text.as_str(), new_text, 1);
                }
                current
            }
        };
        self.project.write(path, &new)?;
        drop(editing);
        let problems = if path.to_lowercase().ends_with(".scad") { self.problems(path, &new)? } else { json!([]) };
        Ok(vec![text(&json!({ "version": version(&new), "problems": problems }))])
    }

    fn format(&self, path: &str) -> Answer {
        let _editing = self.editing.lock().unwrap_or_else(PoisonError::into_inner);
        let source = self.project.read(path)?;
        let edits = scad_format::format(&source).map_err(|problem| format!("Can't format '{path}', {problem}"))?;
        let new = scad_format::apply(&source, &edits);
        if new != source {
            self.project.write(path, &new)?;
        }
        Ok(vec![text(&json!({ "version": version(&new), "changed": new != source }))])
    }

    fn picture(&self, arguments: &PictureArguments) -> Answer {
        let size = |value: Option<usize>, default| value.unwrap_or(default).clamp(16, MAX_PICTURE_SIZE);
        let (width, height) = (size(arguments.width, 800), size(arguments.height, 600));
        let rotation = arguments.rotation.unwrap_or(arguments.view.rotation());
        self.run(&arguments.run, |_, outcome, _| {
            let (scene, data) = Scene::new(&outcome.rendered);
            let aspect = width as f64 / height as f64;
            let mut camera = Camera::fit(scene.bounds(&data), rotation, arguments.orthographic, aspect);
            if let Some(target) = arguments.target {
                camera.view.translation = target;
            }
            if let Some(distance) = arguments.distance.filter(|distance| *distance > 0.0) {
                camera.view.distance = distance;
            }
            let picture = picture::draw(&scene, &data, &camera, (width, height));
            let picture = base64::engine::general_purpose::STANDARD.encode(picture);
            Ok(vec![ContentBlock::image(picture, "image/png"), text(&self.describe(outcome))])
        })
    }

    fn find_faults(&self, arguments: &CheckArguments) -> Answer {
        let usual = scad_check::Settings::default();
        let printer = scad_check::Settings {
            nozzle: arguments.nozzle.unwrap_or(usual.nozzle),
            wall: arguments.wall,
            angle: arguments.angle.unwrap_or(usual.angle),
            bed: arguments.bed.unwrap_or(usual.bed),
        };
        self.run(&arguments.run, |_, outcome, cancelled| {
            let (found, _) = check(outcome, &printer, cancelled)?;
            Ok(vec![text(&json!({ "check": found, "result": self.describe(outcome) }))])
        })
    }

    fn export(&self, arguments: &ExportArguments) -> Answer {
        let output = &arguments.output;
        let format = output.rsplit_once('.').map(|(_, extension)| extension.to_lowercase()).unwrap_or_default();
        // The file on disk is for printing, so the compact form of STL is right.
        let kind = if format == "stl" { "binstl" } else { &format };
        let (data, report) = self.run(&arguments.run, |service, outcome, cancelled| {
            let known = outcome.messages.len();
            let data = service.export(outcome, kind, cancelled)?;
            // First, because the end of a long log is left out.
            outcome.messages.rotate_left(known);
            Ok((data, self.describe(outcome)))
        })?;
        self.project.export(output, &format, &data)?;
        Ok(vec![text(&json!({ "file": output, "bytes": data.len(), "result": report }))])
    }
}

#[tool_router]
impl Server {
    /// Lists the source files and the files that models can import.
    #[tool(annotations(read_only_hint = true))]
    async fn list_files(&self) -> CallToolResult {
        self.answer(|server| {
            let root = server.project.root().to_string_lossy().into_owned();
            Ok(vec![text(&json!({ "project": root, "files": server.project.list() }))])
        })
        .await
    }

    /// Reads a source file and its version, which `edit_source` needs.
    #[tool(annotations(read_only_hint = true))]
    async fn read_source(&self, Parameters(arguments): Parameters<FileArguments>) -> CallToolResult {
        self.answer(move |server| {
            let source = server.project.read(&arguments.path)?;
            Ok(vec![ContentBlock::text(format!("version: {}", version(&source))), ContentBlock::text(source)])
        })
        .await
    }

    /// Creates or changes a source file. Returns the new version and any syntax problems.
    #[tool(annotations(destructive_hint = true, open_world_hint = false))]
    async fn edit_source(&self, Parameters(arguments): Parameters<EditArguments>) -> CallToolResult {
        self.answer(move |server| server.edit(&arguments)).await
    }

    /// Formats a source file without changing its meaning. Returns the new version.
    #[tool(annotations(destructive_hint = false, open_world_hint = false))]
    async fn format_source(&self, Parameters(arguments): Parameters<FileArguments>) -> CallToolResult {
        self.answer(move |server| server.format(&arguments.path)).await
    }

    /// Runs a file. Returns the console output and the size, volume, area and extents in mm.
    #[tool(annotations(read_only_hint = true))]
    async fn evaluate(&self, Parameters(arguments): Parameters<RunArguments>) -> CallToolResult {
        self.answer(move |server| server.run(&arguments, |_, outcome, _| Ok(vec![text(&server.describe(outcome))])))
            .await
    }

    /// Runs a file and shows a picture of the result. Axes are drawn from the origin: X red,
    /// Y green, Z blue.
    #[tool(annotations(read_only_hint = true))]
    async fn screenshot(&self, Parameters(arguments): Parameters<PictureArguments>) -> CallToolResult {
        self.answer(move |server| server.picture(&arguments)).await
    }

    /// Lists the customizer parameters of a file with their values, ranges and choices.
    #[tool(annotations(read_only_hint = true))]
    async fn parameters(&self, Parameters(arguments): Parameters<FileArguments>) -> CallToolResult {
        self.answer(move |server| {
            let mut parameters = server.analyze(&arguments.path)?["parameters"].take();
            for parameter in parameters.as_array_mut().into_iter().flatten() {
                parameter.as_object_mut().into_iter().for_each(|p| p.retain(|key, _| key != "from" && key != "to"));
            }
            Ok(vec![text(&parameters)])
        })
        .await
    }

    /// Runs a file and writes the model to a file in the project.
    #[tool(annotations(destructive_hint = true, open_world_hint = false))]
    async fn export_model(&self, Parameters(arguments): Parameters<ExportArguments>) -> CallToolResult {
        self.answer(move |server| server.export(&arguments)).await
    }

    /// Runs a file and lists what makes the model hard to print in 3D: open surfaces, thin walls,
    /// overhangs, long bridges, floating parts, and a size larger than the bed. Each finding has a
    /// severity, the worst position, the extents, the measured value, and says what to do.
    #[tool(annotations(read_only_hint = true))]
    async fn check(&self, Parameters(arguments): Parameters<CheckArguments>) -> CallToolResult {
        self.answer(move |server| server.find_faults(&arguments)).await
    }

    /// Explains the built-in modules, functions and variables of OpenSCAD.
    #[tool(annotations(read_only_hint = true))]
    async fn documentation(&self, Parameters(arguments): Parameters<DocumentationArguments>) -> CallToolResult {
        self.answer(move |_| {
            let Some(name) = arguments.name else {
                let lines = REFERENCE.iter().map(|entry| format!("{} — {}", entry.signature, entry.description));
                return Ok(vec![ContentBlock::text(lines.collect::<Vec<_>>().join("\n"))]);
            };
            match reference::find(&name) {
                [] => Err(format!("OpenSCAD has nothing called '{name}'.")),
                entries => Ok(vec![text(&json!(entries))]),
            }
        })
        .await
    }
}

#[tool_handler(
    name = "makerworkbox-scad",
    instructions = "Works on OpenSCAD models in one project folder. Units are millimetres and degrees. \
        Change files with edit_source, then check the result with evaluate (sizes and volume) and \
        screenshot. Before a part is printed, look for problems with check. Use parameters to try \
        values without changing the file."
)]
impl ServerHandler for Server {}

/// Serves a project over standard input and output until the client disconnects.
pub fn serve(project: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::new(project)?;
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let result = runtime.block_on(async {
        server.serve(rmcp::transport::stdio()).await?.waiting().await?;
        Ok(())
    });
    // Standard input may still block a thread.
    runtime.shutdown_background();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmcp::model::CallToolRequestParams;

    #[tokio::test]
    async fn an_assistant_can_build_a_part() {
        let folder = tempfile::tempdir().unwrap();
        let (server_side, client_side) = tokio::io::duplex(1 << 20);
        let server = Server::new(folder.path()).unwrap();
        tokio::spawn(async move { server.serve(server_side).await.unwrap().waiting().await });
        let client = ().serve(client_side).await.unwrap();
        let call = async |name: &'static str, arguments: Value| {
            let request = CallToolRequestParams::new(name).with_arguments(arguments.as_object().unwrap().clone());
            serde_json::to_value(client.call_tool(request).await.unwrap()).unwrap()
        };
        let json = |result: &Value, index: usize| -> Value {
            serde_json::from_str(result["content"][index]["text"].as_str().unwrap()).unwrap()
        };

        let source = "size = 10; // [1:50]\ncube(size)\n";
        let created = json(&call("edit_source", json!({ "path": "a.scad", "text": source })).await, 0);
        assert_eq!(created["problems"][0]["severity"], "error");
        let edit = |version: &Value| {
            json!({ "path": "a.scad", "version": version,
                "replacements": [{ "old_text": "cube(size)", "new_text": "cube(size);" }] })
        };
        assert_eq!(call("edit_source", edit(&"0".into())).await["isError"], true);
        assert_eq!(json(&call("edit_source", edit(&created["version"])).await, 0)["problems"], json!([]));

        assert_eq!(json(&call("format_source", json!({ "path": "a.scad" })).await, 0)["changed"], false);
        call("edit_source", json!({ "path": "b.scad", "text": "cube( 1 );" })).await;
        assert_eq!(json(&call("format_source", json!({ "path": "b.scad" })).await, 0)["changed"], true);
        assert_eq!(std::fs::read_to_string(folder.path().join("b.scad")).unwrap(), "cube(1);\n");

        let run = json!({ "path": "a.scad", "parameters": { "size": 20 } });
        assert_eq!(json(&call("evaluate", run.clone()).await, 0)["summary"]["volume"], 8000.0);
        let picture = call("screenshot", run.clone()).await;
        assert_eq!(picture["content"][0]["mimeType"], "image/png");
        assert_eq!(json(&call("parameters", json!({ "path": "a.scad" })).await, 0)[0]["widget"]["max"], 50.0);
        assert_eq!(json(&call("check", run).await, 0)["check"]["findings"], json!([]));
        let small = json!({ "path": "a.scad", "bed": [5, 5, 5] });
        let finding = json(&call("check", small).await, 0)["check"]["findings"][0].take();
        assert_eq!((&finding["kind"], &finding["severity"]), (&json!("bed"), &json!("error")));
        assert_eq!(call("check", json!({ "path": "a.scad", "nozzle": 0 })).await["isError"], true);
        call("export_model", json!({ "path": "a.scad", "output": "a.stl" })).await;
        assert_eq!(std::fs::metadata(folder.path().join("a.stl")).unwrap().len(), 84 + 12 * 50);
        let step = call("export_model", json!({ "path": "a.scad", "output": "a.step" })).await;
        assert!(json(&step, 0)["bytes"].as_u64().unwrap() > 1000, "{step}");
        assert!(std::fs::read_to_string(folder.path().join("a.step")).unwrap().starts_with("ISO-10303-21;"));
        assert_eq!(call("evaluate", json!({ "path": "../../x.scad" })).await["isError"], true);
        client.cancel().await.unwrap();
    }
}
