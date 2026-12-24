//! Draws on faces of models and checks the code and the result.

use scad_engine::{Drawing, Engine, Geometry, Job, MemoryFiles, Options, Outcome, Shape2d};

type Face = ([f64; 3], [f64; 3]);

const TOP: Face = ([1.0, 1.0, 10.0], [0.0, 0.0, 1.0]);

fn run(engine: &mut Engine, source: &str) -> Outcome {
    let mut files = MemoryFiles::default();
    files.insert("main.scad", source.as_bytes().to_vec());
    files.insert("lib.scad", b"module box() cube(10);\ncube(10);\n".to_vec());
    let job =
        Job { path: "main.scad", files: &files, overrides: &[], options: Options::default(), cancelled: &|| false };
    engine.render(&job)
}

fn volume(outcome: &Outcome) -> f64 {
    match outcome.rendered.geometry.as_deref() {
        Some(Geometry::Solid(mesh)) => mesh.volume(),
        _ => panic!("no solid"),
    }
}

fn square(from: f64, to: f64) -> Shape2d {
    Shape2d::Rectangle([from, from], [to, to])
}

fn try_draw(source: &str, face: Face, shapes: &[Shape2d], height: f64, is_cut: bool) -> Result<String, String> {
    let mut engine = Engine::default();
    let outcome = run(&mut engine, source);
    let drawing = Drawing { shapes: shapes.to_vec(), height, is_cut };
    Ok(engine.draw(&outcome, face, &drawing, &|| false)?.apply(source))
}

/// The source with the drawing, whose sketch is replaced by `...`. The volume has to change by `volume_change`.
fn draw(source: &str, face: Face, shapes: &[Shape2d], height: f64, is_cut: bool, volume_change: f64) -> String {
    let text = try_draw(source, face, shapes, height, is_cut).unwrap();
    let mut engine = Engine::default();
    let before = volume(&run(&mut engine, source));
    let after = run(&mut engine, &text);
    let messages: Vec<&str> = after.messages.iter().map(|message| message.text.as_str()).collect();
    assert_eq!(messages, [""; 0], "{text}");
    let change = volume(&after) - before;
    assert!((change - volume_change).abs() < 1e-3, "{change} instead of {volume_change}: {text}");
    // What was added is one piece with the object.
    let Some(Geometry::Solid(mesh)) = after.rendered.geometry.as_deref() else { panic!("no solid") };
    assert_eq!(pieces(&mesh.triangles, mesh.vertices.len()), 1, "{text}");
    let (start, end) = (text.find("sketch() {").unwrap() + 10, text.rfind(");\n").unwrap() + 2);
    format!("{}...{}", &text[..start], &text[end..])
}

/// How many parts of a mesh do not touch each other.
fn pieces(triangles: &[[u32; 3]], points: usize) -> usize {
    let mut group: Vec<usize> = (0..points).collect();
    fn first(group: &mut [usize], mut at: usize) -> usize {
        while group[at] != at {
            group[at] = group[group[at]];
            at = group[at];
        }
        at
    }
    for [a, b, c] in triangles {
        for other in [b, c] {
            let (a, b) = (first(&mut group, *a as usize), first(&mut group, *other as usize));
            group[a] = b;
        }
    }
    let used: std::collections::BTreeSet<u32> = triangles.iter().flatten().copied().collect();
    let roots: std::collections::BTreeSet<usize> =
        used.into_iter().map(|point| first(&mut group, point as usize)).collect();
    roots.len()
}

#[test]
fn shapes_become_sketches_with_sizes() {
    let shapes = [
        Shape2d::Rectangle([8.0, 6.0], [2.0, 2.0]),
        Shape2d::Circle { center: [5.0, 4.0], radius: 1.0 },
        Shape2d::Polygon(vec![[20.0, 0.0], [22.0, 0.0], [20.0, 2.0]]),
    ];
    let text = try_draw("cube(10);", TOP, &shapes, 3.0, false).unwrap();
    let expected = r#"cube(10);
translate([0, 0, 10]) linear_extrude(3) sketch() {
    point("a", [2, 2], fixed = true);
    point("b", [8, 2]);
    point("c", [8, 6]);
    point("d", [2, 6]);
    line("bottom", "a", "b");
    line("right", "b", "c");
    line("top", "c", "d");
    line("left", "d", "a");
    horizontal("bottom");
    vertical("right");
    horizontal("top");
    vertical("left");
    distance("a", "b", 6);
    distance("b", "c", 4);
    point("center2", [5, 4], fixed = true);
    circle("round2", "center2", 1);
    radius("round2", 1);
    point("p1_3", [20, 0], fixed = true);
    point("p2_3", [22, 0], fixed = true);
    point("p3_3", [20, 2], fixed = true);
    line("side1_3", "p1_3", "p2_3");
    line("side2_3", "p2_3", "p3_3");
    line("side3_3", "p3_3", "p1_3");
}"#;
    assert_eq!(text, expected);
    let mut engine = Engine::default();
    assert!(run(&mut engine, &text).messages.is_empty());
}

#[test]
fn every_side_of_a_box_can_be_drawn_on() {
    let boss = [square(2.0, 5.0)];
    let left = [Shape2d::Rectangle([-5.0, 2.0], [-2.0, 5.0])];
    let down = [Shape2d::Rectangle([2.0, -5.0], [5.0, -2.0])];
    let sides: [(Face, &[Shape2d], &str, &str); 6] = [
        (TOP, &boss, "translate([0, 0, 10]) ", "translate([0, 0, 8]) "),
        (
            ([1.0, 1.0, 0.0], [0.0, 0.0, -1.0]),
            &down,
            "rotate([180, 0, 0]) ",
            "translate([0, 0, 2]) rotate([180, 0, 0]) ",
        ),
        (([1.0, 0.0, 1.0], [0.0, -1.0, 0.0]), &boss, "rotate([90, 0, 0]) ", "translate([0, 2, 0]) rotate([90, 0, 0]) "),
        (
            ([1.0, 10.0, 1.0], [0.0, 1.0, 0.0]),
            &left,
            "translate([0, 10, 0]) rotate([90, 0, 180]) ",
            "translate([0, 8, 0]) rotate([90, 0, 180]) ",
        ),
        (
            ([10.0, 1.0, 1.0], [1.0, 0.0, 0.0]),
            &boss,
            "translate([10, 0, 0]) rotate([90, 0, 90]) ",
            "translate([8, 0, 0]) rotate([90, 0, 90]) ",
        ),
        (
            ([0.0, 1.0, 1.0], [-1.0, 0.0, 0.0]),
            &left,
            "rotate([90, 0, -90]) ",
            "translate([2, 0, 0]) rotate([90, 0, -90]) ",
        ),
    ];
    for (face, shapes, add, cut) in sides {
        let text = draw("cube(10);", face, shapes, 4.0, false, 36.0);
        assert_eq!(text, format!("cube(10);\n{add}linear_extrude(4) sketch() {{...\n}}"));
        let text = draw("cube(10);", face, shapes, 2.0, true, -18.0);
        assert_eq!(
            text,
            format!("difference() {{\n    cube(10);\n    {cut}linear_extrude(2.01) sketch() {{...\n    }}\n}}")
        );
    }
}

#[test]
fn slanted_faces_get_a_little_overlap() {
    let source = "rotate([33, 0, 21]) translate([0, 0, 0.1]) cube([40, 30, 1 / 3]);";
    let mut engine = Engine::default();
    let outcome = run(&mut engine, source);
    let (sin, cos) = (33f64.to_radians().sin_cos(), 21f64.to_radians().sin_cos());
    let normal = [sin.0 * cos.0, -sin.0 * cos.1, sin.1];
    // The middle of the upper face.
    let at = |[x, y, z]: [f64; 3]| {
        let [y, z] = [y * sin.1 - z * sin.0, y * sin.0 + z * sin.1];
        [x * cos.1 - y * cos.0, x * cos.0 + y * cos.1, z]
    };
    let point = at([20.0, 15.0, 0.1 + 1.0 / 3.0]);
    let plane = engine.plane(&outcome, point, normal).unwrap();
    assert_eq!(plane.rotation, [33.0, 0.0, 21.0]);
    let text = draw(source, (point, normal), &[square(5.0, 10.0)], 2.0, false, 50.0);
    assert!(text.contains(") rotate([33, 0, 21]) linear_extrude(2.01) sketch()"), "{text}");
    draw(source, (point, normal), &[square(5.0, 10.0)], 0.2, true, -5.0);
}

#[test]
fn the_code_goes_beside_what_belongs_to_the_object() {
    let boss = [square(2.0, 4.0)];
    let add = |source: &str| draw(source, TOP, &boss, 1.0, false, 4.0);
    let new = "translate([0, 0, 10]) linear_extrude(1) sketch() {...\n}";
    assert_eq!(add("cube(10); // base\nw = 3;\n"), format!("cube(10); // base\n{new}\nw = 3;\n"));
    assert_eq!(add("cube(10); /* a */ w = 3;"), format!("cube(10);\n{new} /* a */ w = 3;"));

    let cut = |source: &str, change: f64| draw(source, TOP, &boss, 1.0, true, change);
    let new = "translate([0, 0, 9]) linear_extrude(1.01) sketch() {...\n    }";
    // Another cut joins the ones that are there.
    let plate = "difference() {\n    cube(10);\n    translate([6, 6, -1]) cylinder(20, r = 1); // hole\n}\n";
    assert_eq!(cut(plate, -4.0), plate.replace("// hole\n", &format!("// hole\n    {new}\n")));
    let nested = "# translate([0, 0, 0])\n  cube(10);";
    assert_eq!(
        cut(nested, -4.0),
        format!("# difference() {{\n    translate([0, 0, 0])\n      cube(10);\n    {new}\n}}")
    );
    // Only what is marked with ! is shown.
    let marked = "cube(1);\n!cube(10);\ncube(2);";
    let expected = "cube(1);\n!union() {\n    cube(10);\n    translate([0, 0, 10]) linear_extrude(1) sketch() {...\n    }\n}\ncube(2);";
    assert_eq!(add(marked), expected);
}

#[test]
fn other_faces_at_almost_the_same_height_do_not_count() {
    let source = "cube(10);\ntranslate([9999, 0, 0]) cube([10, 10, 10.2]);";
    let mut engine = Engine::default();
    let outcome = run(&mut engine, source);
    assert_eq!(engine.plane(&outcome, TOP.0, TOP.1).unwrap().origin, [0.0, 0.0, 10.0]);
}

#[test]
fn refusals_say_why() {
    let refuse =
        |source: &str, shapes: &[Shape2d], height: f64| try_draw(source, TOP, shapes, height, true).unwrap_err();
    let boss = [square(2.0, 4.0)];
    assert_eq!(refuse("cube(10);", &boss, 0.0), "The depth has to be above 0.");
    assert_eq!(refuse("cube(10);", &boss, 1e-7), "The depth has to be above 0.");
    assert_eq!(refuse("cube(10);", &[], 1.0), "Draw something first.");
    assert_eq!(refuse("cube(10);", &[square(2.0, 2.0)], 1.0), "The sides of a rectangle have to be above 0.");
    assert_eq!(
        refuse("include <lib.scad>", &boss, 1.0),
        "This face comes from line 2 of lib.scad. Open that file to change it."
    );
    assert_eq!(
        refuse("use <lib.scad>\nmodule line() cube();\nbox();", &boss, 1.0),
        "Line 2 of main.scad has another module line(). Rename it first."
    );
}
