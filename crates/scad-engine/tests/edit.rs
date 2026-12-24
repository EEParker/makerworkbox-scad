//! Changes programs from places on their models.

use scad_engine::{EdgeForm, Engine, Geometry, Job, MemoryFiles, Options, Outcome, PickedEdge};

fn files(sources: &[(&str, &str)]) -> MemoryFiles {
    let mut files = MemoryFiles::default();
    sources.iter().for_each(|(path, source)| files.insert(path, source.as_bytes().to_vec()));
    files
}

fn run(engine: &mut Engine, files: &MemoryFiles) -> Outcome {
    let job = Job { path: "main.scad", files, overrides: &[], options: Options::default(), cancelled: &|| false };
    engine.render(&job)
}

fn edge(points: &[[f64; 3]]) -> PickedEdge {
    PickedEdge { points: points.to_vec(), convex: true }
}

fn concave(points: &[[f64; 3]]) -> PickedEdge {
    PickedEdge { points: points.to_vec(), convex: false }
}

fn blend_files(sources: &[(&str, &str)], form: EdgeForm, size: f64, picks: &[PickedEdge]) -> Result<String, String> {
    let mut engine = Engine::default();
    let outcome = run(&mut engine, &files(sources));
    let change = engine.blend_edges(&outcome, (form, size), picks, &|| false)?;
    let changed = change.apply(sources[0].1);
    let mut sources = sources.to_vec();
    sources[0].1 = &changed;
    let after = run(&mut engine, &files(&sources));
    let texts: Vec<&str> = after.messages.iter().map(|message| message.text.as_str()).collect();
    assert_eq!(texts, [""; 0], "{changed}");
    let volume = |outcome: &Outcome| match outcome.rendered.geometry.as_deref() {
        Some(Geometry::Solid(mesh)) => mesh.volume(),
        _ => panic!("no solid from {changed}"),
    };
    assert!((volume(&after) - volume(&outcome)).abs() > 1e-3, "nothing changed: {changed}");
    Ok(changed)
}

fn fillet(source: &str, size: f64, picks: &[PickedEdge]) -> String {
    blend_files(&[("main.scad", source)], EdgeForm::Fillet, size, picks).unwrap()
}

/// The middles of the upright edges of `cube([30, 20, 10])`.
fn upright() -> Vec<PickedEdge> {
    [[0.0, 0.0], [30.0, 0.0], [0.0, 20.0], [30.0, 20.0]].map(|[x, y]| edge(&[[x, y, 5.0]])).into()
}

#[test]
fn rules_come_before_points() {
    let new = |picks: &[PickedEdge]| {
        let text = fillet("cube([30, 20, 10]);", 1.0, picks);
        text.strip_suffix("\ncube([30, 20, 10]);").unwrap_or(&text).to_owned()
    };
    assert_eq!(new(&upright()), "fillet_edges(1, \"|Z\")");
    assert_eq!(new(&[edge(&[[15.0, 0.0, 10.0]])]), "fillet_edges(1, \">Z and <Y\")");
    assert_eq!(new(&[edge(&[[0.0, 0.0, 5.0]])]), "fillet_edges(1, \"<X and <Y\")");
    let top = [[15.0, 0.0], [15.0, 20.0], [0.0, 10.0], [30.0, 10.0]].map(|[x, y]| edge(&[[x, y, 10.0]]));
    assert_eq!(new(&top), "fillet_edges(1, \">Z\")");
    let bottom = [[15.0, 0.0], [15.0, 20.0], [0.0, 10.0], [30.0, 10.0]].map(|[x, y]| edge(&[[x, y, 0.0]]));
    let both: Vec<PickedEdge> = top.iter().chain(&bottom).cloned().collect();
    assert_eq!(new(&both), "fillet_edges(1, \"#Z\")");
    let all: Vec<PickedEdge> = both.into_iter().chain(upright()).collect();
    assert_eq!(new(&all), "fillet_edges(1)");
}

#[test]
fn round_edges_follow_when_sizes_change() {
    let text = fillet("w = 30;\ncube([w, 20, 10]);", 3.0, &upright());
    assert_eq!(text, "w = 30;\nfillet_edges(3, \"|Z\")\ncube([w, 20, 10]);");
    let mut engine = Engine::default();
    let outcome = run(&mut engine, &files(&[("main.scad", &text.replace("w = 30", "w = 50"))]));
    let Some(Geometry::Solid(mesh)) = outcome.rendered.geometry.as_deref() else { panic!("no solid") };
    let expected = 50.0 * 20.0 * 10.0 - (4.0 - std::f64::consts::PI) * 9.0 * 10.0;
    assert!((mesh.volume() - expected).abs() < 3.0, "{}", mesh.volume());
}

#[test]
fn one_circle_of_many_is_named_by_its_centre() {
    let plate = "difference() {\n    cube([40, 20, 5]);\n    for (x = [10, 30])\n        translate([x, 10, -1]) cylinder(h = 9, r = 4, $fn = 48);\n}";
    let rim = |x: f64| edge(&[[x + 4.0, 10.0, 5.0], [x - 4.0, 10.0, 5.0], [x, 14.0, 5.0]]);
    assert_eq!(fillet(plate, 0.5, &[rim(10.0)]), format!("fillet_edges(0.5, [10, 10, 5])\n{plate}"));
    assert_eq!(fillet(plate, 0.5, &[rim(10.0), rim(30.0)]), format!("fillet_edges(0.5, \">Z and %circle\")\n{plate}"));
}

#[test]
fn an_edge_between_two_statements_needs_both() {
    let foot = concave(&[[21.0, 15.0, 5.0], [9.0, 15.0, 5.0], [15.0, 21.0, 5.0]]);
    let (plate, boss) = ("cube([30, 30, 5]);", "translate([15, 15, 0])\n    cylinder(h = 17, r = 6, $fn = 48);");
    assert_eq!(
        fillet(&format!("{plate}\n// The boss\n{boss} // round\n"), 2.0, std::slice::from_ref(&foot)),
        "fillet_edges(2, \"concave\") {\n    cube([30, 30, 5]);\n    // The boss\n    translate([15, 15, 0])\n        cylinder(h = 17, r = 6, $fn = 48);\n} // round\n"
    );
    // The variable has to stay outside of the braces.
    assert_eq!(
        fillet(&format!("{plate}\nd = 9;\n{boss}\ntranslate([50, 0, 0]) cube(d);\n"), 2.0, &[foot]),
        "fillet_edges(2, \"concave\") {\n    cube([30, 30, 5]);\n    translate([15, 15, 0])\n        cylinder(h = 17, r = 6, $fn = 48);\n}\nd = 9;\ntranslate([50, 0, 0]) cube(d);\n"
    );
}

#[test]
fn a_line_can_be_several_edges() {
    let corner = |i: usize| {
        let angle = (i as f64 * 30.0).to_radians();
        [5.0 * angle.cos(), 5.0 * angle.sin(), 8.0]
    };
    let rim: Vec<[f64; 3]> = (0..=12).map(corner).collect();
    let text = fillet("cylinder(h = 8, r = 5, $fn = 12);", 0.5, &[edge(&rim)]);
    assert_eq!(text, "fillet_edges(0.5, \">Z\")\ncylinder(h = 8, r = 5, $fn = 12);");
    // Two boxes side by side look like one.
    let long = edge(&[[0.0, 0.0, 10.0], [20.0, 0.0, 10.0]]);
    let text = fillet("cube(10);\ntranslate([10, 0, 0]) cube(10);", 1.0, &[long]);
    assert_eq!(text, "fillet_edges(1, \">Z and <Y\") {\n    cube(10);\n    translate([10, 0, 0]) cube(10);\n}");
}

#[test]
fn each_object_gets_its_own_call() {
    let (left, right) = ("cube(10);", "translate([20, 0, 0]) cube(10);");
    let text = fillet(&format!("{left}\n{right}"), 1.0, &[edge(&[[0.0, 0.0, 5.0]]), edge(&[[20.0, 5.0, 10.0]])]);
    assert_eq!(text, format!("fillet_edges(1, \"<X and <Y\")\n{left}\nfillet_edges(1, \">Z and <X\")\n{right}"));
}

#[test]
fn calls_with_the_same_size_get_more_edges() {
    let left = edge(&[[0.0, 5.0, 10.0]]);
    let source = "fillet_edges(1, \">Z and >X\") cube(10);";
    let text = fillet(source, 1.0, std::slice::from_ref(&left));
    assert_eq!(text, "fillet_edges(1, \"|Y and >Z\") cube(10);");
    // A name would be lost, and another size needs a call of its own.
    let named = "e = \">Z and >X\";\nfillet_edges(1, e) cube(10);";
    let new = "fillet_edges(1, \"|Y and >Z\")\nfillet_edges(1, e) cube(10);";
    assert_eq!(fillet(named, 1.0, std::slice::from_ref(&left)), format!("e = \">Z and >X\";\n{new}"));
    let text = fillet(source, 2.0, &[left]);
    assert_eq!(text, "fillet_edges(2, \"|Y and >Z\")\nfillet_edges(1, \">Z and >X\") cube(10);");
}

#[test]
fn objects_from_modules_loops_and_marks_get_the_call_in_front() {
    let module = "module part() cube(10);\n";
    let pick = [edge(&[[20.0, 0.0, 5.0]])];
    let text = fillet(&format!("{module}part();\ntranslate([20, 0, 0]) part();"), 1.0, &pick);
    assert_eq!(text, format!("{module}part();\nfillet_edges(1, \"<X and <Y\")\ntranslate([20, 0, 0]) part();"));
    let text = fillet("if (true) { for (x = [0, 20]) translate([x, 0, 0]) cube(10); }", 1.0, &pick);
    assert!(text.starts_with("fillet_edges(1, [20, 0, 5])\nif (true)"), "{text}");
    assert_eq!(
        fillet("  #cube(10);", 1.0, &[edge(&[[0.0, 0.0, 5.0]])]),
        "  #fillet_edges(1, \"<X and <Y\")\n  cube(10);"
    );
    let marked = "module m() { translate([5, 0, 0]) !cube(10); }\nm();";
    let text = fillet(marked, 1.0, &[edge(&[[0.0, 0.0, 5.0]])]);
    assert_eq!(text, "module m() { translate([5, 0, 0]) !fillet_edges(1, \"<X and <Y\") cube(10); }\nm();");
}

#[test]
fn refusals_say_why() {
    let refusal =
        |sources: &[(&str, &str)], pick: PickedEdge| blend_files(sources, EdgeForm::Chamfer, 1.0, &[pick]).unwrap_err();
    let corner = || edge(&[[0.0, 0.0, 5.0]]);
    let library = [("main.scad", "include <part.scad>"), ("part.scad", "\ncube(10);")];
    assert!(refusal(&library, corner()).contains("line 2 of part.scad"), "{}", refusal(&library, corner()));
    assert!(refusal(&[("main.scad", "cube(10);")], edge(&[[5.0, 5.0, 5.0]])).contains("no exact form"));
    let outcome = refusal(
        &[("main.scad", "polyhedron([[0,0,0],[9,0,0],[0,9,0],[0,0,9]], [[0,1,2],[0,3,1],[0,2,3]]);")],
        edge(&[[0.0, 0.0, 5.0]]),
    );
    assert!(outcome.contains("gaps"), "{outcome}");
    let endless = refusal(&[("main.scad", "cube(10);")], edge(&[[0.0; 3], [0.0, 0.0, 1e160]]));
    assert!(endless.contains("no exact form"), "{endless}");
    let elsewhere = "module unused() { module chamfer_edges() {} }\ncube(10);";
    blend_files(&[("main.scad", elsewhere)], EdgeForm::Chamfer, 1.0, &[corner()]).unwrap();
    let own = [("main.scad", "use <part.scad>\ncube(10);"), ("part.scad", "\nmodule chamfer_edges(d) cube(2);")];
    assert!(refusal(&own, corner()).contains("Line 2 of part.scad has another module"), "{}", refusal(&own, corner()));
}

#[test]
fn other_objects_at_an_edge_are_rounded_too() {
    // How far away something else is makes no difference.
    let row = "cube(10);\ntranslate([10, 0, 0]) cube(10);\ntranslate([5000, 0, 0]) cube(1);";
    let long = edge(&[[20.0, 0.0, 10.0], [10.0, 0.0, 10.0], [0.0, 0.0, 10.0]]);
    let text = fillet(row, 1.0, &[long]);
    assert!(
        text.starts_with("fillet_edges(1, \">Z and <Y\") {\n    cube(10);\n    translate([10, 0, 0]) cube(10);\n}"),
        "{text}"
    );
    let small = "cube(1000);\ntranslate([1000, 0, 996]) cube(4);";
    let text = fillet(small, 1.0, &[edge(&[[0.0, 0.0, 1000.0], [1004.0, 0.0, 1000.0]])]);
    assert!(text.starts_with("fillet_edges(1, ") && text.contains("{\n    cube(1000);"), "{text}");
    // Each of these would fill what is cut off the other one.
    let corner = [edge(&[[0.0, 0.0, 0.0], [0.0, 0.0, 10.0]])];
    for second in ["translate([0, 0, 2]) cube(6);", "translate([0, 0, 2.01]) cube(0.02);", "cube(10);"] {
        let text = fillet(&format!("cube(10);\n{second}"), 1.0, &corner);
        assert_eq!(text, format!("fillet_edges(1, \"<X and <Y\") {{\n    cube(10);\n    {second}\n}}"));
    }
    // The hidden half of this edge has to stay.
    let step = "cube(10);\ntranslate([10, 0, 0]) cube(5);";
    let text = fillet(step, 1.0, &[edge(&[[10.0, 0.0, 5.0], [10.0, 0.0, 10.0]])]);
    assert!(text.starts_with("fillet_edges(1, ") && text.contains("{\n    cube(10);"), "{text}");
    let hidden = "cube(10);\ntranslate([10, 0, 0]) cube([5, 5, 0.4]);";
    let text = fillet(hidden, 1.0, &[edge(&[[10.0, 0.0, 0.4], [10.0, 0.0, 10.0]])]);
    assert!(text.starts_with("fillet_edges(1, ") && text.contains("{\n    cube(10);"), "{text}");
    // A point stands for the whole edge.
    let text = fillet("cube(10);\ncube(10);", 1.0, &[edge(&[[0.0, 0.0, 5.0]])]);
    assert_eq!(text, "fillet_edges(1, \"<X and <Y\") {\n    cube(10);\n    cube(10);\n}");
    // Others that only touch its end do not matter.
    let text =
        fillet("cube(10);\ntranslate([0, 0, 10]) cube(5);", 1.0, &[edge(&[[10.0, 0.0, 0.0], [10.0, 0.0, 10.0]])]);
    assert_eq!(text, "fillet_edges(1, \">X and <Y\")\ncube(10);\ntranslate([0, 0, 10]) cube(5);");
}

#[test]
fn an_edge_beside_rounded_ones_joins_them() {
    let side = 1.0 - 0.5_f64.sqrt();
    let near = |x: f64, y: f64, a: [f64; 2], b: [f64; 2]| [[a[0], a[1], 10.0], [x, y, 10.0], [b[0], b[1], 10.0]];
    let top = [
        near(side, side, [0.0, 1.0], [1.0, 0.0]),
        near(10.0 - side, side, [9.0, 0.0], [10.0, 1.0]),
        near(10.0 - side, 10.0 - side, [10.0, 9.0], [9.0, 10.0]),
        near(side, 10.0 - side, [1.0, 10.0], [0.0, 9.0]),
    ];
    let mut top: Vec<[f64; 3]> = top.concat();
    top.push(top[0]);
    let text = fillet("fillet_edges(1, \"|Z\") cube(10);", 1.0, &[edge(&top)]);
    assert_eq!(text, "fillet_edges(1, \"|Z or >Z\") cube(10);");
}

#[test]
fn nothing_written_by_hand_is_lost() {
    let rim: Vec<[f64; 3]> = (0..=8)
        .map(|i| (f64::from(i) * 45.0).to_radians())
        .map(|angle| [5.0 * angle.cos(), 5.0 * angle.sin(), 0.0])
        .collect();
    let text = fillet("fillet_edges(1, /* SAVE */ \">Z\") cylinder(h = 10, r = 5, $fn = 64);", 1.0, &[edge(&rim)]);
    assert_eq!(text, "fillet_edges(1, /* SAVE */ undef) cylinder(h = 10, r = 5, $fn = 64);");
    let left = [edge(&[[0.0, 0.0, 5.0]])];
    for value in ["[10-0, 10, 5]", "[10, 10, /* half */ 5]"] {
        let source = format!("fillet_edges(1, {value}) cube(10);");
        assert_eq!(fillet(&source, 1.0, &left), format!("fillet_edges(1, \"<X and <Y\")\n{source}"));
    }
}

/// The names of the calls behind a point, the outermost first.
fn names(source: &str, point: [f64; 3], normal: [f64; 3]) -> Vec<String> {
    let mut engine = Engine::default();
    let outcome = run(&mut engine, &files(&[("main.scad", source)]));
    engine.trace(&outcome, point, normal, &|| false).into_iter().map(|place| place.name).collect()
}

#[test]
fn a_point_leads_to_the_calls_that_made_it() {
    let plate = "difference() { cube([40, 20, 5]); translate([10, 10, -1]) mirror([1, 0, 0]) cylinder(h = 9, r = 4, $fn = 4); }";
    assert_eq!(names(plate, [30.0, 10.0, 5.0], [0.0, 0.0, 1.0]), ["difference", "cube"]);
    // Inside the hole, whose surface looks towards its axis.
    let side = 0.5_f64.sqrt();
    assert_eq!(names(plate, [12.0, 12.0, 2.0], [-side, -side, 0.0]), ["difference", "translate", "mirror", "cylinder"]);
    let module = "module post(h) { cube([2, 2, h]); } for (x = [0, 10]) translate([x, 0, 0]) post(5); post(3);";
    assert_eq!(names(module, [11.0, 1.0, 5.0], [0.0, 0.0, 1.0]), ["for", "translate", "post", "cube"]);
    let round = "fillet_edges(2, \"|Z\") resize([20, 0, 0]) cube(10);";
    assert_eq!(names(round, [10.0, 5.0, 10.0], [0.0, 0.0, 1.0]), ["fillet_edges", "resize", "cube"]);
    let inside = 2.0 - 2.0 * side;
    assert_eq!(names(round, [inside, inside, 5.0], [-side, -side, 0.0]), ["fillet_edges"]);
    assert_eq!(names("hull() { cube(1); translate([5, 0, 0]) cube(1); }", [3.0, 0.5, 1.0], [0.0, 0.0, 1.0]), ["hull"]);
    // Two faces at the same place that look in opposite directions.
    let step = "cube(10); translate([0, 0, 10]) sphere(1); translate([0, 0, -10]) cube(10);";
    assert_eq!(names(step, [5.0, 5.0, 10.0], [0.0, 0.0, 1.0]), ["cube"]);
    assert_eq!(
        names("cube(1); !translate([5, 0, 0]) cube(2);", [6.0, 1.0, 2.0], [0.0, 0.0, 1.0]),
        ["translate", "cube"]
    );
    assert_eq!(names("cube(1);", [9.0, 9.0, 9.0], [0.0, 0.0, 1.0]), [""; 0]);
}
