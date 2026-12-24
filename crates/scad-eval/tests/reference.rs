//! Compares console output and CSG trees with files recorded from OpenSCAD.
//!
//! Record them with `tools/reference.mjs`. See `docs/testing.md`.

use scad_eval::{FileSource, FontMetrics, Options, Session, TextMeasurer, TextMetrics, TextParams, evaluate, to_csg};
use std::path::PathBuf;
use std::sync::Arc;

struct Folder(PathBuf);

impl FileSource for Folder {
    fn read(&self, path: &str) -> Option<Arc<[u8]>> {
        std::fs::read(self.0.join(path)).ok().map(Into::into)
    }
}

struct NoFonts;

impl TextMeasurer for NoFonts {
    fn text_metrics(&self, _: &TextParams) -> TextMetrics {
        TextMetrics::default()
    }

    fn font_metrics(&self, _: &str, _: f64) -> FontMetrics {
        FontMetrics::default()
    }
}

fn compare(kind: &str, name: &str, expected: &str, actual: &str) {
    let differences: Vec<String> = expected
        .lines()
        .map(Some)
        .chain(std::iter::repeat(None))
        .zip(actual.lines().map(Some).chain(std::iter::repeat(None)))
        .take_while(|(a, b)| a.is_some() || b.is_some())
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .take(6)
        .map(|(i, (a, b))| format!("line {}\n  expected {}\n  actual   {}", i + 1, a.unwrap_or("-"), b.unwrap_or("-")))
        .collect();
    assert!(differences.is_empty(), "{name}.{kind} differs:\n{}", differences.join("\n"));
}

fn check(name: &str) {
    let folder = Folder(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/reference"));
    let program = Session::default().load(&format!("{name}.scad"), &folder, &[]);
    let options = Options { max_depth: 1000, ..Options::default() };
    let result = evaluate(&program, &folder, &NoFonts, &options, &|| false);
    let log: String = result.messages.iter().map(|m| m.render(&program) + "\n").collect();
    let read = |ext: &str| std::fs::read_to_string(folder.0.join(format!("{name}.{ext}"))).unwrap();
    // OpenSCAD follows an unknown colour with a link into its own user interface.
    let link = "For a list of valid color names";
    let expected: String = read("log").lines().filter(|l| !l.starts_with(link)).map(|l| format!("{l}\n")).collect();
    compare("log", name, &expected, &log);
    compare("csg", name, read("csg").trim_end(), to_csg(&result.root).trim_end());
}

#[test]
fn expressions() {
    check("expressions");
}

#[test]
fn scoping() {
    check("scoping");
}

#[test]
fn geometry() {
    check("geometry");
}

#[test]
fn misc() {
    check("misc");
}

#[test]
fn children() {
    check("children");
}
