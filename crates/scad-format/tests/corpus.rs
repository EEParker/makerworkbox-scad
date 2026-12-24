//! Formats every program of this repository, and of BOSL2 if BOSL2_DIR names its folder.

use scad_format::{apply, format};
use scad_syntax::customizer::{Parameter, parameters};
use scad_syntax::lexer::{Token, lex};
use scad_syntax::{FileId, Severity, Span, parse};
use std::path::{Path, PathBuf};

fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().unwrap().is_dir() {
            if !name.starts_with('.') && !["target", "node_modules", "dist"].contains(&name.as_str()) {
                sources(&path, found);
            }
        } else if name.to_lowercase().ends_with(".scad") {
            found.push(path);
        }
    }
}

/// The tokens and comments in order, without the white space at the ends of comments.
fn contents(source: &str) -> Vec<(u32, Option<Token>, String)> {
    let lexed = lex(source, FileId(0));
    let tokens = lexed.tokens.into_iter().map(|(token, span)| (span.start, Some(token), String::new()));
    let comments = lexed.comments.into_iter().map(|span| {
        let text = source[span.start as usize..span.end as usize].trim_end();
        (span.start, None, text.to_owned())
    });
    let mut contents: Vec<_> = tokens.chain(comments).collect();
    contents.sort_by_key(|(start, ..)| *start);
    for (index, entry) in contents.iter_mut().enumerate() {
        entry.0 = index as u32;
    }
    contents
}

/// The customizer parameters, wherever they are in the file.
fn customizer(source: &str) -> Vec<Parameter> {
    let mut found = parameters(source, &parse(source, FileId(0)));
    found.iter_mut().for_each(|parameter| parameter.value_span = Span::default());
    found
}

/// Formats all files and returns how many were formatted and how many have syntax errors.
fn check(folder: &Path) -> (usize, usize) {
    let mut paths = Vec::new();
    sources(folder, &mut paths);
    let (mut formatted, mut broken) = (0, 0);
    for path in paths {
        let Ok(source) = String::from_utf8(std::fs::read(&path).unwrap()) else { continue };
        let has_errors = parse(&source, FileId(0)).diagnostics.iter().any(|d| d.severity == Severity::Error);
        let edits = match format(&source) {
            Ok(edits) => edits,
            Err(problem) => {
                assert!(has_errors, "{}: {problem}", path.display());
                broken += 1;
                continue;
            }
        };
        let once = apply(&source, &edits);
        assert!(contents(&source) == contents(&once), "{}: the tokens changed", path.display());
        assert_eq!(customizer(&source), customizer(&once), "{}", path.display());
        let again = format(&once).unwrap_or_else(|problem| panic!("{}: {problem}", path.display()));
        assert_eq!(again.first(), None, "{}: formatting twice is different", path.display());
        formatted += 1;
    }
    (formatted, broken)
}

#[test]
fn programs_of_this_repository() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (formatted, broken) = check(&root);
    println!("{formatted} files formatted, {broken} with syntax errors");
    assert!(formatted > 100);
}

#[test]
fn programs_of_bosl2() {
    let Some(folder) = std::env::var_os("BOSL2_DIR") else {
        println!("Skipped: BOSL2_DIR does not name the folder of BOSL2.");
        return;
    };
    let (formatted, broken) = check(Path::new(&folder));
    println!("{formatted} files formatted, {broken} with syntax errors");
    assert!(formatted > 100);
}
