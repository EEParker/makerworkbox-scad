//! OpenSCAD's command line.

use crate::{Engine, Job, Outcome, is_step};
use scad_eval::{FileSource, MessageKind, Options, View, join_path, parent_path, to_csg};
use scad_geom::export::{Format, write_mesh, write_shape};
use scad_geom::picture::{self, Camera};
use scad_geom::{Geometry, Mesh, Scene, effective_root};
use scad_syntax::customizer::{Literal, parameters};
use scad_syntax::quote;
use serde_json::Value;

/// The OpenSCAD release whose language and messages this engine follows.
pub const COMPATIBLE_VERSION: &str = "2026.06.04";

pub const HELP: &str = "\
Usage: makerworkbox-scad [options] file.scad
       makerworkbox-scad check file.scad     Look for what makes a model hard to print. See check --help.
       makerworkbox-scad format file.scad    Format source files. See format --help.
       makerworkbox-scad mcp [folder]        Serve a project to an AI assistant.
       makerworkbox-scad lsp                 Serve an editor. See docs/editors.md.

Options:
  -o, --o FILE              Write FILE; the extension selects the format. Repeatable.
                            stl off obj amf 3mf step svg dxf png csg echo param.
                            '-' is standard output.
      --export-format NAME  Use this format whatever the extension: binstl asciistl 3mf ...
  -D, --D NAME=VALUE        Set a top-level variable. Repeatable.
  -p, --p FILE              Read customizer parameters from a JSON file.
  -P, --P NAME              Use this parameter set of the JSON file.
      --render, --preview   Set $preview. It is true by default for csg and echo output.
      --animate_time T      Set $t.
      --camera NUMBERS      View of a png: x,y,z,rx,ry,rz,distance or eye x,y,z,center x,y,z.
                            Without it the whole model is shown.
      --imgsize W,H         Size of a png in pixels.
      --projection o|p      Orthographic or perspective.
      --viewall             Move the camera back until the whole model is visible.
      --hardwarnings        Stop with an error on the first warning.
  -q, --quiet               Print only errors.
  -v, --version             Print the version.
  -h, --help                Print this help.

Other OpenSCAD options, such as --backend and --enable, are accepted and ignored.
";

/// The world the command runs in: files and output.
pub trait Host {
    fn files(&self) -> &(dyn FileSource + Sync);
    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), String>;
    /// Standard output.
    fn print(&mut self, line: &str);
    /// Standard output for data, which stays as it is.
    fn print_data(&mut self, data: &[u8]);
    /// Console messages.
    fn log(&mut self, line: &str);
}

#[derive(Debug, Default, PartialEq)]
struct Arguments {
    input: Option<String>,
    outputs: Vec<String>,
    format: Option<String>,
    overrides: Vec<(String, String)>,
    parameter_file: Option<String>,
    parameter_set: Option<String>,
    preview: Option<bool>,
    time: f64,
    camera: Option<Vec<f64>>,
    image_size: Option<Vec<f64>>,
    orthographic: bool,
    view_all: bool,
    hard_warnings: bool,
    quiet: bool,
    help: bool,
    version: bool,
}

/// Options without effect here that take a value.
const IGNORED_WITH_VALUE: &[&str] = &[
    "backend",
    "enable",
    "O",
    "d",
    "m",
    "colorscheme",
    "view",
    "csglimit",
    "summary",
    "summary-file",
    "debug",
    "trace-depth",
    "trace-usermodule-parameters",
    "check-parameters",
    "check-parameter-ranges",
    "animate",
    "animate_sharding",
    "s",
    "x",
];
const IGNORED_FLAGS: &[&str] = &["autocenter", "info", "reset-window-settings"];

fn numbers(text: &str) -> Result<Vec<f64>, String> {
    let parts = text.split(',').map(|part| part.trim().parse().ok().filter(|n: &f64| n.is_finite()));
    parts.collect::<Option<_>>().ok_or_else(|| format!("'{text}' is not a list of numbers"))
}

fn parse(args: &[String]) -> Result<Arguments, String> {
    let mut result = Arguments::default();
    let mut args = args.iter().map(String::as_str).peekable();
    while let Some(arg) = args.next() {
        let (name, attached) = if let Some(long) = arg.strip_prefix("--").filter(|long| !long.is_empty()) {
            match long.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (long, None),
            }
        } else if let Some(short) = arg.strip_prefix('-').filter(|short| !short.is_empty()) {
            let split = short.chars().next().map_or(0, char::len_utf8);
            let (name, value) = short.split_at(split);
            (name, (!value.is_empty()).then_some(value))
        } else {
            if result.input.replace(arg.to_owned()).is_some() {
                return Err("only one input file can be given".into());
            }
            continue;
        };
        let mut value = || {
            let value = attached.or_else(|| args.next());
            value.map(str::to_owned).ok_or_else(|| format!("'{arg}' needs a value"))
        };
        match name {
            "o" => result.outputs.push(value()?),
            "export-format" => result.format = Some(value()?),
            "D" => {
                let assignment = value()?;
                let (name, value) =
                    assignment.split_once('=').ok_or_else(|| format!("'-D {assignment}' must be NAME=VALUE"))?;
                result.overrides.push((name.trim().to_owned(), value.to_owned()));
            }
            "p" => result.parameter_file = Some(value()?),
            "P" => result.parameter_set = Some(value()?),
            // The value names a renderer and is always attached with '='.
            "render" => result.preview = Some(false),
            "preview" => result.preview = Some(true),
            "animate_time" => {
                let text = value()?;
                result.time = text.parse().map_err(|_| format!("'{text}' is not a number"))?;
            }
            "hardwarnings" => result.hard_warnings = true,
            "q" | "quiet" => result.quiet = true,
            "camera" => result.camera = Some(numbers(&value()?)?),
            "imgsize" => result.image_size = Some(numbers(&value()?)?),
            "projection" => result.orthographic = value()?.starts_with('o'),
            "viewall" => result.view_all = true,
            "h" | "help" => result.help = true,
            "v" | "version" => result.version = true,
            _ if IGNORED_WITH_VALUE.contains(&name) => {
                value()?;
            }
            _ if IGNORED_FLAGS.contains(&name) => {}
            _ => return Err(format!("unrecognised option '{arg}'")),
        }
    }
    Ok(result)
}

/// Runs a command line without the program name and returns the exit code.
pub fn run(engine: &mut Engine, args: &[String], host: &mut dyn Host) -> i32 {
    match execute(engine, args, host) {
        Ok(()) => 0,
        Err(message) => {
            if !message.is_empty() {
                host.log(&message);
            }
            1
        }
    }
}

fn execute(engine: &mut Engine, args: &[String], host: &mut dyn Host) -> Result<(), String> {
    let arguments = parse(args).map_err(|e| format!("{e}\nUse --help to list the options."))?;
    if arguments.version {
        host.log(&format!("OpenSCAD version {COMPATIBLE_VERSION} (makerworkbox-scad {})", env!("CARGO_PKG_VERSION")));
        return Ok(());
    }
    let Some(input) = arguments.input.as_deref().filter(|_| !arguments.help) else {
        host.print(HELP);
        return if arguments.help { Ok(()) } else { Err(String::new()) };
    };
    if arguments.outputs.is_empty() {
        return Err("No output file given. Use -o FILE.".into());
    }

    let mut overrides = parameter_set(host, input, &arguments)?;
    overrides.extend(arguments.overrides.iter().cloned());

    for output in &arguments.outputs {
        let extension = output.rsplit_once('.').map_or("", |(_, extension)| extension).to_ascii_lowercase();
        let kind = arguments.format.as_deref().unwrap_or(match extension.as_str() {
            "stl" => "asciistl",
            other => other,
        });
        let text_only = matches!(kind, "csg" | "echo" | "param" | "ast");
        let preview = arguments.preview.unwrap_or(text_only);
        let options = Options { time: arguments.time, preview, ..Options::default() };
        let job = Job { path: input, files: host.files(), overrides: &overrides, options, cancelled: &|| false };
        let mut outcome = if text_only { engine.evaluate(&job) } else { engine.render(&job) };
        // Written first, because it adds to the log.
        let step = is_step(kind).then(|| engine.step(&mut outcome, &|| false));
        let log: Vec<_> = outcome.log().collect();
        if kind != "echo" {
            for line in &log {
                if !arguments.quiet || line.kind == MessageKind::Error {
                    host.log(&line.text);
                }
            }
        }
        if arguments.hard_warnings && log.iter().any(|line| line.kind == MessageKind::Warning) {
            return Err(String::new());
        }
        let failed = outcome.aborted || outcome.has_errors();
        let data = match kind {
            // The console output is the result, including errors.
            "echo" => log.iter().map(|line| format!("{}\n", line.text)).collect::<String>().into_bytes(),
            // A failed assertion leaves what was built before it.
            _ if outcome.root.children.is_empty() && failed => return Err(String::new()),
            "png" => image(&outcome, &arguments)?,
            "csg" => to_csg(effective_root(&outcome.root)).into_bytes(),
            "param" => describe_parameters(&outcome).into_bytes(),
            _ => match step {
                Some(step) => {
                    let data = step?;
                    if let (Some(Geometry::Solid(mesh)), false) =
                        (outcome.rendered.geometry.as_deref(), arguments.quiet)
                    {
                        host.log(&describe_solid(mesh));
                    }
                    data
                }
                None => geometry(&outcome, kind, host, arguments.quiet)?,
            },
        };
        if output == "-" {
            host.print_data(&data);
        } else {
            host.write(output, &data).map_err(|e| format!("Can't write '{output}': {e}"))?;
        }
        if failed {
            return Err(String::new());
        }
    }
    Ok(())
}

/// The largest width and height of a picture, in pixels.
const MAX_IMAGE_SIZE: f64 = 8192.0;

fn image(outcome: &Outcome, arguments: &Arguments) -> Result<Vec<u8>, String> {
    let (width, height) = match arguments.image_size.as_deref() {
        None => (512, 512),
        Some([w, h]) if [w, h].iter().all(|n| (1.0..=MAX_IMAGE_SIZE).contains(*n)) => (*w as usize, *h as usize),
        Some(_) => return Err("--imgsize needs a width and a height in pixels.".into()),
    };
    let (scene, data) = Scene::new(&outcome.rendered);
    let bounds = scene.bounds(&data);
    let fit = |rotation| Camera::fit(bounds, rotation, arguments.orthographic, width as f64 / height as f64);
    let camera = match arguments.camera.as_deref() {
        None => fit(View::default().rotation),
        Some(&[x, y, z, rx, ry, rz, distance]) => {
            let view = View { rotation: [rx, ry, rz], translation: [x, y, z], distance, ..View::default() };
            Camera { view, orthographic: arguments.orthographic }
        }
        Some(&[ex, ey, ez, x, y, z]) => {
            let (dx, dy, dz) = (ex - x, ey - y, ez - z);
            let level = dx.hypot(dy);
            let rotation = [level.atan2(dz).to_degrees(), 0.0, dx.atan2(-dy).to_degrees()];
            let view = View { rotation, translation: [x, y, z], distance: level.hypot(dz), ..View::default() };
            Camera { view, orthographic: arguments.orthographic }
        }
        Some(_) => return Err("--camera needs 6 or 7 numbers.".into()),
    };
    let camera = if arguments.view_all { fit(camera.view.rotation) } else { camera };
    Ok(picture::draw(&scene, &data, &camera, (width, height)))
}

fn geometry(outcome: &Outcome, kind: &str, host: &mut dyn Host, quiet: bool) -> Result<Vec<u8>, String> {
    let format = Format::from_name(kind).ok_or_else(|| format!("Unknown export format '{kind}'."))?;
    let Some(geometry) = outcome.rendered.geometry.as_deref() else {
        return Err("Current top level object is empty.".into());
    };
    let (data, summary) = match geometry {
        Geometry::Flat(shape) => (
            write_shape(shape, format),
            format!("Top level object is a 2D object:\n   Contours: {:>10}", shape.outlines.len()),
        ),
        Geometry::Solid(mesh) => (write_mesh(mesh, format), describe_solid(mesh)),
    };
    let wanted = if format.is_flat() { "2D" } else { "3D" };
    let data = data.ok_or_else(|| format!("Current top level object is not a {wanted} object."))?;
    if !quiet {
        host.log(&summary);
    }
    Ok(data)
}

/// Programs that run OpenSCAD look for `Status: NoError` to know that a model can be printed.
fn describe_solid(mesh: &Mesh) -> String {
    let (vertices, facets) = (mesh.vertices.len(), mesh.triangles.len());
    let counts = format!("   Vertices: {vertices:>10}\n   Facets:   {facets:>10}");
    if !mesh.is_closed() {
        return format!("   Top level object is a 3D object (not closed):\n{counts}");
    }
    // Every edge of a closed mesh belongs to two of the triangles.
    let genus = 1 - (vertices as i64 - facets as i64 / 2) / 2;
    format!("   Top level object is a 3D object (manifold):\n   Status:     NoError\n   Genus:      {genus}\n{counts}")
}

/// Values of a parameter set saved by the customizer, as source text.
fn parameter_set(host: &dyn Host, input: &str, arguments: &Arguments) -> Result<Vec<(String, String)>, String> {
    let (Some(file), Some(set)) = (&arguments.parameter_file, &arguments.parameter_set) else { return Ok(Vec::new()) };
    let data = host.files().read(&join_path("", file)).ok_or_else(|| format!("Can't open '{file}'."))?;
    let json: Value = serde_json::from_slice(&data).map_err(|e| format!("Can't read '{file}': {e}"))?;
    let values = json["parameterSets"][set.as_str()]
        .as_object()
        .ok_or_else(|| format!("'{file}' has no parameter set '{set}'."))?;
    let source = host.files().read(&join_path("", input)).ok_or_else(|| format!("Can't open file '{input}'"))?;
    let source = String::from_utf8_lossy(&source);
    let known = parameters(&source, &scad_syntax::parse(&source, scad_syntax::FileId(0)));
    let value = |parameter: &scad_syntax::customizer::Parameter| {
        let text = match values.get(&parameter.name)? {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        // Everything is stored as text, so the default decides whether quotes are needed.
        let text = if matches!(parameter.default, Literal::String(_)) { quote(&text) } else { text };
        Some((parameter.name.clone(), text))
    };
    Ok(known.iter().filter_map(value).collect())
}

fn describe_parameters(outcome: &Outcome) -> String {
    let Some(file) = outcome.program.files().next() else { return "[]".into() };
    let literal = |value: &Literal| match value {
        Literal::Bool(value) => Value::from(*value),
        Literal::Number(value) => Value::from(*value),
        Literal::String(value) => Value::from(value.as_str()),
        Literal::Vector(values) => Value::from(values.clone()),
    };
    let list: Vec<Value> = parameters(&file.text, &file.parsed)
        .iter()
        .map(|p| {
            serde_json::json!({
                "name": p.name, "group": p.group, "caption": p.description, "initial": literal(&p.default),
            })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({ "title": parent_path(&file.path), "parameters": list }))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use scad_eval::MemoryFiles;

    struct Memory(MemoryFiles, Vec<String>);

    impl Host for Memory {
        fn files(&self) -> &(dyn FileSource + Sync) {
            &self.0
        }
        fn write(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
            self.0.insert(path, data.to_vec());
            Ok(())
        }
        fn print(&mut self, line: &str) {
            self.1.push(line.into());
        }
        fn print_data(&mut self, data: &[u8]) {
            self.0.insert("-", data.to_vec());
        }
        fn log(&mut self, line: &str) {
            self.1.push(line.into());
        }
    }

    fn run_command(host: &mut Memory, args: &str) -> i32 {
        let args: Vec<String> = args.split_whitespace().map(str::to_owned).collect();
        run(&mut Engine::default(), &args, host)
    }

    #[test]
    fn deep_nesting_ends_with_an_error_or_a_result() {
        let mut host = Memory(MemoryFiles::default(), Vec::new());
        let lists = format!("module m(a = 1) {{ echo(a); m({}a{}); }} m();", "[".repeat(100), "]".repeat(100));
        host.0.insert("/lists.scad", lists.into_bytes());
        assert_eq!(run_command(&mut host, "/lists.scad -o /lists.echo"), 1);
        let output = String::from_utf8(host.0.read("/lists.echo").unwrap().to_vec()).unwrap();
        assert!(output.contains("nested too deeply"));
        let tree =
            "module t(n) { if (n == 0) cube(1); if (n > 0) { translate([2, 0, 0]) t(n - 1); cube(0); } } t(2000);";
        host.0.insert("/tree.scad", tree.as_bytes().to_vec());
        assert_eq!(run_command(&mut host, "/tree.scad -o /tree.stl"), 0, "{:?}", host.1.last());
    }

    #[test]
    fn exports_a_model_with_overrides() {
        let mut host = Memory(MemoryFiles::default(), Vec::new());
        host.0.insert("/m.scad", b"size=1; name=\"a\"; echo(name); cube(size);".to_vec());
        let options = "--backend Manifold --enable=all -O export-3mf/color-mode=model";
        let code = run_command(&mut host, &format!("/m.scad {options} -D size=3 --export-format=binstl -o /m.stl"));
        assert_eq!(code, 0, "{:?}", host.1);
        assert_eq!(host.0.read("/m.stl").unwrap().len(), 84 + 12 * 50);
        assert!(host.1.last().unwrap().contains("Status:     NoError\n   Genus:      0\n   Vertices:          8"));
        host.0.insert("/open.scad", b"polyhedron([[0,0,0],[1,0,0],[0,1,0]], [[0,1,2]]);".to_vec());
        run_command(&mut host, "/open.scad -o /open.stl");
        assert!(!host.1.last().unwrap().contains("NoError"), "{:?}", host.1);
        assert_eq!(run_command(&mut host, "/m.scad -D size=3 --export-format=binstl -o -"), 0);
        assert_eq!(host.0.read("-"), host.0.read("/m.stl"));
        host.0.insert("/p.json", br#"{"parameterSets":{"b":{"name":"x\"y","size":"2"}}}"#.to_vec());
        assert_eq!(run_command(&mut host, "-p /p.json -P b -o /m.echo /m.scad"), 0);
        assert_eq!(&*host.0.read("/m.echo").unwrap(), b"ECHO: \"x\"y\"\n");
        assert_eq!(run_command(&mut host, "/m.scad -o /m.svg"), 1);
        assert_eq!(host.1.last().unwrap(), "Current top level object is not a 2D object.");
        assert_eq!(run_command(&mut host, "/m.scad --nope"), 1);
    }

    #[test]
    fn step_files_have_exact_surfaces() {
        let mut host = Memory(MemoryFiles::default(), Vec::new());
        host.0.insert("/m.scad", b"cylinder(h = 2, r = 1);\nhull() translate([5, 0, 0]) sphere(1);".to_vec());
        assert_eq!(run_command(&mut host, "/m.scad -o /m.step"), 0, "{:?}", host.1);
        let step = host.0.read("/m.step").unwrap();
        let text = String::from_utf8_lossy(&step);
        assert!(text.contains("CYLINDRICAL_SURFACE") && !text.contains("SPHERICAL_SURFACE"));
        let warnings: Vec<_> = host.1.iter().filter(|line| line.starts_with("WARNING")).collect();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("hull()") && warnings[0].contains("line 2"), "{warnings:?}");
        assert_eq!(run_command(&mut host, "/m.scad -o /m.STP"), 0);
        assert_eq!(run_command(&mut host, "/m.scad --export-format=step -o -"), 0);
        assert_eq!(host.0.read("-"), host.0.read("/m.STP"));
        assert_eq!(run_command(&mut host, "/m.scad --hardwarnings -o /hard.step"), 1);
        assert!(host.0.read("/hard.step").is_none());
        host.0.insert("/flat.scad", b"square();".to_vec());
        assert_eq!(run_command(&mut host, "/flat.scad -o /flat.step"), 1);
        assert_eq!(host.1.last().unwrap(), "The model is 2D. Use svg or dxf.");
        assert!(host.0.read("/flat.step").is_none());
    }
}
