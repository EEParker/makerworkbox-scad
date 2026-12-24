//! What `makerworkbox-scad check` prints and its exit codes.

use std::process::Command;

fn check(source: &str, options: &[&str]) -> (Option<i32>, String, String) {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("model.scad");
    std::fs::write(&file, source).unwrap();
    let output =
        Command::new(env!("CARGO_BIN_EXE_makerworkbox-scad")).arg("check").arg(file).args(options).output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (output.status.code(), text(output.stdout), text(output.stderr))
}

#[test]
fn the_exit_code_tells_errors_from_models_that_cannot_be_made() {
    let (code, text, _) = check("cube(10);", &[]);
    assert_eq!((code, text.as_str()), (Some(0), "Nothing found that makes the model hard to print.\n"));
    let (code, text, _) = check("cube([20, 0.6, 10]);", &[]);
    assert!(code == Some(0) && text.starts_with("Warning: Wall of 0.6 mm"), "{text}");
    assert!(text.contains("Size 20 x 0.6 x 10 mm."), "{text}");
    let (code, text, _) = check("cube([20, w, 10]);", &["-Dw=0.3"]);
    assert!(code == Some(1) && text.starts_with("Error: Wall of 0.3 mm"), "{text}");
    for (source, options, problem) in [
        ("assert(false);", &[][..], "The model cannot be made."),
        ("cube(;", &[], "The model cannot be made."),
        ("", &[], "The model is empty."),
        ("square(1);", &[], "The model is 2D."),
        ("cube(1);", &["--bed", "1,2"], "'--bed' needs three sizes"),
        ("cube(1);", &["--nozzle=0"], "The nozzle must be larger than 0 mm."),
        ("cube(1);", &["--colour"], "unrecognised option '--colour'"),
    ] {
        let (code, text, problems) = check(source, options);
        assert_eq!((code, text.as_str()), (Some(2), ""), "{source} {options:?}");
        assert!(problems.contains(problem), "{problems}");
    }
}

#[test]
fn options_change_the_limits_and_the_form() {
    let source = "cube([20, 1, 10]);";
    assert!(check(source, &[]).1.starts_with("Nothing"));
    assert!(check(source, &["--nozzle", "0.6"]).1.contains("Make it at least 1.2 mm thick."));
    assert!(check(source, &["--nozzle=0.6", "--wall=1"]).1.starts_with("Nothing"));
    assert_eq!(check(source, &["--bed", "10,10,10"]).0, Some(1));
    let slope = "rotate([90, 0, 0]) linear_extrude(8) polygon([[0, 0], [5, 0], [15, 15], [0, 15]]);";
    assert!(check(slope, &["--angle", "20"]).1.contains("Overhang of 34°"));
    let (code, text, _) = check("cube([20, 0.3, 10]);", &["--format", "json"]);
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let finding = &json["findings"][0];
    assert_eq!((code, json["omitted"].as_u64()), (Some(1), Some(0)));
    assert_eq!((&finding["kind"], &finding["severity"]), (&"thinWall".into(), &"error".into()));
    assert_eq!(finding["max"], serde_json::json!([20.0, 0.3, 10.0]));
    assert!((finding["value"].as_f64().unwrap() - 0.3).abs() < 1e-9);
}
