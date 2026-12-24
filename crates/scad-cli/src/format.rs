use std::io::{Read, Write};
use std::path::Path;
use std::process::ExitCode;

const HELP: &str = "\
Usage: makerworkbox-scad format [--check] FILE...

Formats OpenSCAD source files. Files with syntax errors are left alone.

  --check   Change nothing. Exit with 1 if a file would change.
  -         Read standard input and write to standard output.
";

/// The formatted text, or nothing if `data` is formatted already.
fn formatted(data: Vec<u8>) -> Result<Option<String>, String> {
    let source = String::from_utf8(data).map_err(|_| "this is not UTF-8 text")?;
    let edits = scad_format::format(&source).map_err(|problem| problem.to_string())?;
    Ok((!edits.is_empty()).then(|| scad_format::apply(&source, &edits)))
}

/// Formats one file. Returns whether it is, or would be, changed.
fn format_file(path: &str, is_check: bool) -> Result<bool, String> {
    let new = formatted(std::fs::read(path).map_err(|error| error.to_string())?)?;
    if let Some(new) = new.as_ref().filter(|_| !is_check) {
        scad_engine::replace_file(Path::new(path), new.as_bytes()).map_err(|error| error.to_string())?;
    }
    Ok(new.is_some())
}

fn format_input(is_check: bool) -> Result<bool, String> {
    let mut data = Vec::new();
    std::io::stdin().read_to_end(&mut data).map_err(|error| error.to_string())?;
    let new = formatted(data.clone())?;
    if !is_check {
        let output = new.as_ref().map_or(data.as_slice(), String::as_bytes);
        std::io::stdout().write_all(output).map_err(|error| error.to_string())?;
    }
    Ok(new.is_some())
}

pub fn run(args: &[String]) -> ExitCode {
    let is_check = args.iter().any(|arg| arg == "--check");
    let paths: Vec<&str> = args.iter().map(String::as_str).filter(|arg| *arg != "--check").collect();
    let wants_help = matches!(args, [flag] if flag == "--help" || flag == "-h");
    if paths.is_empty() || paths.iter().any(|path| path.starts_with('-') && *path != "-") {
        print!("{HELP}");
        return ExitCode::from(u8::from(!wants_help));
    }
    let mut is_failure = false;
    for path in paths {
        let (name, result) =
            if path == "-" { ("standard input", format_input(is_check)) } else { (path, format_file(path, is_check)) };
        match result {
            Ok(true) if is_check => {
                eprintln!("{name} is not formatted");
                is_failure = true;
            }
            Ok(_) => {}
            Err(message) => {
                eprintln!("Can't format {name}, {message}");
                is_failure = true;
            }
        }
    }
    ExitCode::from(u8::from(is_failure))
}
