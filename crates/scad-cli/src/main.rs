mod check;
mod format;

use scad_engine::command::{Host, run};
use scad_engine::{DiskFiles, Engine, FileSource};
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

struct Console {
    files: DiskFiles,
}

impl Host for Console {
    fn files(&self) -> &(dyn FileSource + Sync) {
        &self.files
    }

    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
        std::fs::write(path, data).map_err(|e| e.to_string())
    }

    fn print(&mut self, line: &str) {
        // The reader may have closed the pipe, which is not an error.
        let _ = writeln!(std::io::stdout(), "{}", line.trim_end_matches('\n'));
    }

    fn print_data(&mut self, data: &[u8]) {
        let _ = std::io::stdout().write_all(data);
    }

    fn log(&mut self, line: &str) {
        let _ = writeln!(std::io::stderr(), "{line}");
    }
}

const MCP_HELP: &str = "\
Usage: makerworkbox-scad mcp [FOLDER]

Serves the OpenSCAD project in FOLDER, or in the current folder, to an AI assistant over standard
input and output. The assistant can change files only in that folder. Models can also use the
installed OpenSCAD libraries.
";

fn serve(args: &[String]) -> ExitCode {
    let folder = match args {
        [] => ".",
        [folder] if !folder.starts_with('-') => folder,
        _ => {
            print!("{MCP_HELP}");
            return ExitCode::from(u8::from(!matches!(args, [flag] if flag == "--help" || flag == "-h")));
        }
    };
    match scad_mcp::serve(Path::new(folder)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Can't serve '{folder}': {error}");
            ExitCode::FAILURE
        }
    }
}

const LSP_HELP: &str = "\
Usage: makerworkbox-scad lsp

Serves an editor over standard input and output with the Language Server Protocol.
";

fn serve_editor(args: &[String]) -> ExitCode {
    // Some editors always name the transport.
    if !args.iter().all(|arg| arg == "--stdio") {
        print!("{LSP_HELP}");
        return ExitCode::from(u8::from(!matches!(args, [flag] if flag == "--help" || flag == "-h")));
    }
    match scad_lsp::serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("mcp") => return serve(&args[1..]),
        Some("check") => return check::run(&args[1..]),
        Some("format") => return format::run(&args[1..]),
        Some("lsp") => return serve_editor(&args[1..]),
        _ => {}
    }
    let code = run(&mut Engine::default(), &args, &mut Console { files: DiskFiles::new() });
    ExitCode::from(code as u8)
}
