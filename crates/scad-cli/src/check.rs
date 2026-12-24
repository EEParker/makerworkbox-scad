use scad_check::{Report, Settings, Severity};
use scad_engine::DiskFiles;
use scad_service::{RunSettings, Service};
use std::process::ExitCode;

const HELP: &str = "\
Usage: makerworkbox-scad check [options] file.scad

Looks for what makes a model hard to print in 3D.

Options:
      --nozzle MM           Width of the nozzle. 0.4 unless given.
      --wall MM             Thinnest wall. Twice the nozzle unless given. Floors may have half of it.
      --angle DEGREES       Steepest overhang without support, from vertical. 45 unless given.
      --bed X,Y,Z           Space of the printer in millimetres. 220,220,250 unless given.
      --format text|json    Form of the result. Text unless given.
  -D NAME=VALUE             Set a top-level variable. Repeatable.
  -h, --help                Print this help.

The exit code is 0 without errors, 1 with errors, and 2 when the model cannot be made.
";

#[derive(Debug, Default)]
struct Arguments {
    file: Option<String>,
    overrides: Vec<(String, String)>,
    printer: Settings,
    json: bool,
}

/// `None` when help is wanted.
fn parse(args: &[String]) -> Result<Option<Arguments>, String> {
    let mut result = Arguments::default();
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        let (name, attached) = match arg.split_once('=').filter(|_| arg.starts_with("--")) {
            Some((name, value)) => (name, Some(value)),
            None if arg.starts_with("-D") && arg.len() > 2 => ("-D", Some(&arg[2..])),
            None => (arg, None),
        };
        let mut value = || attached.or_else(|| args.next()).ok_or_else(|| format!("'{name}' needs a value"));
        let number = |text: &str| text.trim().parse::<f64>().map_err(|_| format!("'{text}' is not a number"));
        match name {
            "--nozzle" => result.printer.nozzle = number(value()?)?,
            "--wall" => result.printer.wall = Some(number(value()?)?),
            "--angle" => result.printer.angle = number(value()?)?,
            "--bed" => {
                let sizes = value()?.split(',').map(number).collect::<Result<Vec<_>, _>>()?;
                result.printer.bed = sizes.try_into().map_err(|_| "'--bed' needs three sizes, such as 220,220,250")?;
            }
            "--format" => {
                result.json = match value()? {
                    "json" => true,
                    "text" => false,
                    other => return Err(format!("unknown format '{other}'")),
                }
            }
            "-D" => {
                let assignment = value()?;
                let (name, value) =
                    assignment.split_once('=').ok_or_else(|| format!("'-D {assignment}' must be NAME=VALUE"))?;
                result.overrides.push((name.trim().to_owned(), value.to_owned()));
            }
            "-h" | "--help" => return Ok(None),
            _ if name.starts_with('-') => return Err(format!("unrecognised option '{arg}'")),
            _ if result.file.is_some() => return Err("only one file can be checked at a time".into()),
            _ => result.file = Some(arg.to_owned()),
        }
    }
    Ok(Some(result))
}

fn describe(report: &Report) -> String {
    if report.findings.is_empty() {
        return "Nothing found that makes the model hard to print.\n".into();
    }
    let short = |x: f64| (x * 100.0).round() / 100.0 + 0.0;
    let name = |severity| match severity {
        Severity::Error => "Error",
        Severity::Warning => "Warning",
        Severity::Note => "Note",
    };
    let mut text = String::new();
    for finding in &report.findings {
        let [x, y, z] = finding.position.map(short);
        let [width, depth, height] = [0, 1, 2].map(|axis| short(finding.max[axis] - finding.min[axis]));
        text += &format!("{}: {}\n", name(finding.severity), finding.message);
        text += &format!("    At {x}, {y}, {z}. Size {width} x {depth} x {height} mm.\n");
    }
    if report.omitted > 0 {
        text += &format!("{} more like these.\n", report.omitted);
    }
    text
}

fn execute(arguments: &Arguments) -> Result<bool, String> {
    let file = arguments.file.as_deref().ok_or("No file given. Use --help to list the options.")?;
    arguments.printer.validate()?;
    let settings = RunSettings { overrides: arguments.overrides.clone(), ..RunSettings::default() };
    let outcome = Service::default().run(&DiskFiles::new(), file, &settings, &|| false);
    outcome.log().for_each(|line| eprintln!("{}", line.text));
    let (report, _) = scad_service::check(&outcome, &arguments.printer, &|| false).map_err(|error| {
        // Errors of the program are printed already.
        if outcome.has_errors() { "The model cannot be made.".into() } else { error }
    })?;
    if arguments.json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        print!("{}", describe(&report));
    }
    Ok(!report.has_errors())
}

pub fn run(args: &[String]) -> ExitCode {
    let result = match parse(args) {
        Ok(None) => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Ok(Some(arguments)) => execute(&arguments),
        Err(error) => Err(format!("{error}\nUse --help to list the options.")),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
