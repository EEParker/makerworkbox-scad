use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const UGLY: &str = "cube( 1 );\r\nsphere(2) ;\r\n";
const NEAT: &str = "cube(1);\r\nsphere(2);\r\n";

fn format(folder: &Path, args: &[&str], input: &str) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_makerworkbox-scad"));
    command.arg("format").args(args).current_dir(folder);
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn rewrites_files_or_only_checks_them() {
    let folder = tempfile::tempdir().unwrap();
    let read = |name: &str| std::fs::read_to_string(folder.path().join(name)).unwrap();
    std::fs::write(folder.path().join("a.scad"), UGLY).unwrap();
    std::fs::write(folder.path().join("b.scad"), NEAT).unwrap();

    let check = format(folder.path(), &["--check", "a.scad", "b.scad"], "");
    assert_eq!(check.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&check.stderr), "a.scad is not formatted\n");
    assert_eq!(read("a.scad"), UGLY);

    assert!(format(folder.path(), &["a.scad", "b.scad"], "").status.success());
    assert_eq!((read("a.scad"), read("b.scad")), (NEAT.into(), NEAT.into()));
    assert!(format(folder.path(), &["--check", "a.scad", "b.scad"], "").status.success());
}

#[test]
fn reads_standard_input() {
    let folder = tempfile::tempdir().unwrap();
    let output = format(folder.path(), &["-"], UGLY);
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), NEAT);
    let check = format(folder.path(), &["--check", "-"], UGLY);
    assert_eq!((check.status.code(), check.stdout.len()), (Some(1), 0));
}

#[test]
fn leaves_files_with_errors_alone() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("bad.scad"), "cube( 1 );\ncube( 1;\n").unwrap();
    std::fs::write(folder.path().join("good.scad"), UGLY).unwrap();
    let output = format(folder.path(), &["bad.scad", "missing.scad", "good.scad"], "");
    assert_eq!(output.status.code(), Some(1));
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.starts_with("Can't format bad.scad, line 2: Syntax error"), "{errors}");
    assert!(errors.contains("Can't format missing.scad"), "{errors}");
    assert_eq!(std::fs::read_to_string(folder.path().join("bad.scad")).unwrap(), "cube( 1 );\ncube( 1;\n");
    assert_eq!(std::fs::read_to_string(folder.path().join("good.scad")).unwrap(), NEAT);
}
