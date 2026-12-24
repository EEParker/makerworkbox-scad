//! Runs programs with `fillet_edges()` and `chamfer_edges()` and compares volumes with their formulas.

use scad_engine::{Engine, Format, Job, MemoryFiles, MessageKind, Options, Outcome, to_csg, write_mesh};
use scad_geom::{Geometry, Mesh};
use std::f64::consts::PI;
use std::sync::atomic::{AtomicUsize, Ordering};

const BOX: &str = "cube([30, 20, 10]);";
const PLATE: &str = "difference() { cube([30, 30, 10]); translate([15, 15, -1]) cylinder(h = 12, r = 6); }";
const BOSS: &str = "cube([30, 30, 5]); translate([15, 15, 0]) cylinder(h = 17, r = 6);";
const ELL: &str = "cube([30, 20, 6]); cube([6, 20, 25]);";

fn run_until(source: &str, cancelled: &(dyn Fn() -> bool + Sync)) -> Outcome {
    let mut files = MemoryFiles::default();
    files.insert("main.scad", source.as_bytes().to_vec());
    let job = Job { path: "main.scad", files: &files, overrides: &[], options: Options::default(), cancelled };
    Engine::default().render(&job)
}

fn run(source: &str) -> Outcome {
    run_until(source, &|| false)
}

fn solid(source: &str) -> Mesh {
    let outcome = run(source);
    assert_eq!(texts(&outcome), [""; 0], "{source}");
    match outcome.rendered.geometry.as_deref() {
        Some(Geometry::Solid(mesh)) => mesh.clone(),
        _ => panic!("no solid from {source}"),
    }
}

fn texts(outcome: &Outcome) -> Vec<&str> {
    outcome.messages.iter().map(|message| message.text.as_str()).collect()
}

/// The only message of a program that draws nothing because of an error in its first line.
fn refusal(source: &str) -> String {
    let outcome = run(source);
    assert!(outcome.rendered.geometry.is_none(), "{source}");
    let [message] = &outcome.messages[..] else { panic!("{source}: {:?}", texts(&outcome)) };
    let line = outcome.program.location(message.span.unwrap()).1;
    assert_eq!((message.kind, line), (MessageKind::Error, 1), "{source}");
    message.text.clone()
}

/// The area between a right angle and an arc that touches both sides.
fn area(r: f64) -> f64 {
    r * r * (1.0 - PI / 4.0)
}

/// How far the centre of that area is from either side.
fn center(r: f64) -> f64 {
    (r * r * r / 2.0 - PI * r * r / 4.0 * (r - 4.0 * r / (3.0 * PI))) / area(r)
}

/// A box with all edges and corners rounded.
fn rounded_box([a, b, c]: [f64; 3], r: f64) -> f64 {
    let [x, y, z] = [a, b, c].map(|size| size - 2.0 * r);
    x * y * z + 2.0 * r * (x * y + y * z + z * x) + PI * r * r * (x + y + z) + 4.0 / 3.0 * PI * r.powi(3)
}

/// Volumes of programs whose circles have 256 sides, which leaves a small error.
#[test]
fn volumes_follow_their_formulas() {
    let hole = 9000.0 - 360.0 * PI;
    let ell = 3600.0 + 6.0 * 20.0 * 19.0;
    let slot = "difference() { cube([40, 20, 12]); translate([20, -2, 6]) cube([1, 24, 10]); }";
    for (call, children, expected) in [
        ("fillet_edges(2)", BOX, rounded_box([30.0, 20.0, 10.0], 2.0)),
        ("chamfer_edges(2)", BOX, 6000.0 - 8.0 * 60.0 + 48.0),
        ("fillet_edges(4, \"|Z\")", BOX, 6000.0 - 40.0 * area(4.0)),
        ("fillet_edges(3, [15, 0, 10])", BOX, 6000.0 - 30.0 * area(3.0)),
        ("fillet_edges(3, \">Z and <Y\")", BOX, 6000.0 - 30.0 * area(3.0)),
        ("fillet_edges(2) rotate([31, 17, 53])", BOX, rounded_box([30.0, 20.0, 10.0], 2.0)),
        ("fillet_edges(2) hull()", BOX, rounded_box([30.0, 20.0, 10.0], 2.0)),
        ("fillet_edges(2, \"%circle and >Z\")", PLATE, hole - 2.0 * PI * (6.0 + center(2.0)) * area(2.0)),
        ("chamfer_edges(2, \"%circle and >Z\")", PLATE, hole - 2.0 * PI * (6.0 + 2.0 / 3.0) * 2.0),
        (
            "fillet_edges(1.5)",
            PLATE,
            rounded_box([30.0, 30.0, 10.0], 1.5) - 360.0 * PI - 4.0 * PI * (6.0 + center(1.5)) * area(1.5),
        ),
        ("fillet_edges(2, \"%circle\")", BOSS, 4500.0 + 432.0 * PI + 4.0 * PI * area(2.0) * center(2.0)),
        ("fillet_edges(5, \"concave\")", ELL, ell + 20.0 * area(5.0)),
        ("chamfer_edges(5, \"concave\")", ELL, ell + 20.0 * 12.5),
        // A tool for the edge must not reach the other side of the slot, 1 mm away.
        ("fillet_edges(3, [20, 10, 12])", slot, 9600.0 - 120.0 - 20.0 * area(3.0)),
    ] {
        let source = format!("$fn = 256; {call} {{ {children} }}");
        let mesh = solid(&source);
        assert!(mesh.is_closed() && mesh.surfaces.is_none(), "{source}");
        let volume = mesh.volume();
        assert!((volume / expected - 1.0).abs() < 5e-5, "{source}\n{volume} instead of {expected}");
    }
}

#[test]
fn step_files_have_true_surfaces() {
    let mut outcome = run(&format!("fillet_edges(2) {{ {BOX} }}"));
    let step = String::from_utf8(Engine::default().step(&mut outcome, &|| false).unwrap()).unwrap();
    let count =
        |entity: &str| step.matches(&format!("={entity}(")).count() + step.matches(&format!("= {entity}(")).count();
    assert_eq!([count("PLANE"), count("CYLINDRICAL_SURFACE"), count("SPHERICAL_SURFACE")], [6, 12, 8]);
}

/// The surfaces of this one fit only for few sides. The file must not leave the object out.
#[test]
fn step_files_are_complete_or_refused() {
    let source = "translate([50, 0, 0]) cube(1);
        chamfer_edges(2.1, [2.9924449585701636, 15.205705542610637, 10.47886959521636])
        rotate([196.534, 300.240, 84.821]) difference() {
            cube([26, 23, 10]);
            translate([17, 8, 10]) sphere(r = 5);
            translate([18, 4, 10]) sphere(r = 3);
            translate([18, 14, 6]) cube([15, 11, 14]);
        }";
    solid(source);
    let error = Engine::default().step(&mut run(source), &|| false).unwrap_err();
    assert!(error.contains("chamfer_edges() cannot use a distance of 2.1"), "{error}");
}

#[test]
fn very_small_sizes_and_many_sides_end_quickly() {
    assert!(refusal("fillet_edges(1e-7, \"|Z\") cube(10);").contains("which is too small. 0.01 fits"));
    assert!(refusal("fillet_edges(1e-323) cylinder(h = 10, r1 = 5, r2 = 0, $fn = 4);").contains("cannot use"));
    let mesh = solid("$fn = 65536; fillet_edges(1) cube(10);");
    assert!(mesh.triangles.len() < 1_000_000);
}

#[test]
fn tilted_edges_are_not_along_an_axis() {
    assert!(refusal("chamfer_edges(1, \"|Z\") rotate([0.05, 0, 0]) cube([10, 10, 1000]);").contains("finds no edge"));
}

#[test]
fn sizes_that_do_not_fit_name_the_largest_that_does() {
    for (source, expected) in [
        (format!("fillet_edges(6) {BOX}"), "cannot use a radius of 6. The largest that fits is 4.99"),
        (format!("fillet_edges(9.5, \"%circle and >Z\") {PLATE}"), "The largest that fits is 8.99"),
        (format!("fillet_edges(25, \"concave\") {{ {ELL} }}"), "The largest that fits is 18.9"),
        ("fillet_edges(1000, \"|Z\") cube([1, 1, 1000]);".into(), "The largest that fits is 0.499"),
        ("chamfer_edges(0.2, \"|Z\") cube([0.01, 1, 1]);".into(), "The largest that fits is 0.00499"),
        // The rims of the two holes must not run into each other.
        (
            "chamfer_edges(3, \"%circle and >Z\") difference() { cube([40, 30, 10]);
            for (x = [14, 26]) translate([x, 15, -1]) cylinder(h = 12, r = 4); }"
                .into(),
            "The largest that fits is 1.99",
        ),
        (format!("chamfer_edges(12) {BOX}"), "cannot use a distance of 12. The largest that fits is 4.99"),
    ] {
        let text = refusal(&source);
        assert!(text.contains(expected), "{source}: {text}");
        // What the message says is right.
        let (_, size) = text.rsplit_once(' ').unwrap();
        let (call, rest) = source.split_once('(').unwrap();
        solid(&format!("{call}({size}{}", &rest[rest.find([',', ')']).unwrap()..]));
    }
}

#[test]
fn mistakes_are_errors_and_nothing_is_drawn() {
    for (source, expected) in [
        ("fillet_edges() cube(9);", "fillet_edges() needs a radius above 0, such as r = 2, not undef"),
        ("chamfer_edges(d = -1) cube(9);", "chamfer_edges() needs a distance above 0, such as d = 2, not -1"),
        ("fillet_edges(\"2\") cube(9);", "fillet_edges() needs a radius above 0, such as r = 2, not \"2\""),
        (
            "fillet_edges(1, \"|Z an >X\") cube(9);",
            "fillet_edges() has a mistake in edges = \"|Z an >X\". Character 4: expected and, or, or the end, not \"an\"",
        ),
        (
            "fillet_edges(1, 7) cube(9);",
            "fillet_edges() needs edges as a text such as \"|Z\", or as points such as [[0, 0, 10]], not 7",
        ),
        (
            "fillet_edges(1, []) cube(9);",
            "fillet_edges() needs edges as a text such as \"|Z\", or as points such as [[0, 0, 10]], not []",
        ),
        ("fillet_edges(1, \"concave\") cube(9);", "fillet_edges() finds no edge for edges = \"concave\""),
        ("fillet_edges(1) sphere(9);", "fillet_edges() finds no edge on this object"),
        ("fillet_edges(1) square(9);", "fillet_edges() needs a 3D object, not a 2D one"),
        (
            "fillet_edges(1) polyhedron([[0, 0, 0], [1, 0, 0], [0, 1, 0]], [[0, 1, 2]]);",
            "fillet_edges() needs a closed object, and this one has gaps",
        ),
    ] {
        assert_eq!(refusal(source), expected);
    }
}

#[test]
fn edges_that_fit_at_no_size_are_an_error_without_a_number() {
    let text = refusal("fillet_edges(1) intersection() { sphere(10); cube(20); }");
    assert!(text.contains("cannot do all of these edges at once with any radius. Choose fewer"), "{text}");
}

/// Few sides of a circle miss something this thin, or a hole this close to the edge.
#[test]
fn nothing_is_lost_without_a_message() {
    let sliver =
        "intersection() { rotate(5.625) cylinder(h = 10, r = 100); translate([99.7, -1, 0]) cube([1, 2, 10]); }";
    refusal(&format!("fillet_edges(0.02, \"|Z\") {sliver}"));
    let disc = "difference() { rotate(2.8125) cylinder(h = 10, r = 1000, $fn = 128);
        translate([999.3, 0, -1]) cylinder(h = 12, r = 0.4, $fn = 32); }";
    let text = refusal(&format!("chamfer_edges(0.1, [999.3, 0, 10]) {disc}"));
    assert!(text.contains("cannot find the edges of this object"), "{text}");
}

#[test]
fn a_call_in_another_one_shows_its_messages_once() {
    let outcome = run("fillet_edges(6) { cube(10); translate([20, 0, 0]) fillet_edges(7) cube(10); }");
    let texts = texts(&outcome);
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts[0].contains("a radius of 7. The largest that fits is 4.99"), "{texts:?}");
    assert!(texts[1].contains("a radius of 6. The largest that fits is 4.99"), "{texts:?}");
}

/// Convex edges can come before concave ones, or after them.
#[test]
fn edges_are_done_in_an_order_that_works() {
    // The foot of the upper box runs around its rounded edges.
    let mesh = solid(
        "$fn = 256; fillet_edges(1, \"|Z or concave\") { cube([60, 40, 6]); translate([10, 10, 0]) cube([20, 20, 20]); }",
    );
    let upright = 4.0 * (6.0 + 14.0) * area(1.0);
    let foot = (4.0 * 18.0 + 2.0 * PI * (1.0 + center(1.0))) * area(1.0);
    let expected = 60.0 * 40.0 * 6.0 + 20.0 * 20.0 * 14.0 - upright + foot;
    assert!((mesh.volume() / expected - 1.0).abs() < 1e-5, "{} instead of {expected}", mesh.volume());
}

#[test]
fn nothing_becomes_nothing() {
    for source in ["fillet_edges(1);", "fillet_edges(1) if (false) cube(1);", "fillet_edges(1) cube(0);"] {
        let outcome = run(source);
        assert!(outcome.rendered.geometry.is_none() && outcome.messages.is_empty(), "{source}: {:?}", texts(&outcome));
    }
}

#[test]
fn own_modules_come_first() {
    let mesh = solid("module fillet_edges(r) { cube(r); } fillet_edges(3) cube(9);");
    assert!((mesh.volume() - 27.0).abs() < 1e-9);
}

#[test]
fn csg_has_the_call() {
    let csg = |edges: &str| to_csg(&run(&format!("fillet_edges(2{edges}, $fn = 40) cube(9);")).root);
    let settings = "$fn = 40, $fa = 12, $fs = 2) {\n\tcube(";
    assert!(csg("").starts_with(&format!("fillet_edges(r = 2, {settings}")), "{}", csg(""));
    assert!(csg(", \"|Z\"").starts_with(&format!("fillet_edges(r = 2, edges = \"|Z\", {settings}")));
    assert!(csg(", [1, 2, 3]").starts_with(&format!("fillet_edges(r = 2, edges = [[1, 2, 3]], {settings}")));
    let source = format!("chamfer_edges(1.5, \"not |X\") {{ {PLATE} }}");
    let again = to_csg(&run(&source).root);
    assert_eq!(solid(&source), solid(&again));
}

#[test]
fn circles_have_at_least_32_sides() {
    let points = |fn_: u32| solid(&format!("fillet_edges(2, \"|Z\", $fn = {fn_}) cube(9);")).vertices.len();
    // Each arc is a quarter of a circle, at the top and at the bottom.
    assert_eq!([0, 8, 33, 100].map(points), [32, 32, 36, 100].map(|sides| 2 * (sides + 4)));
}

#[test]
fn colours_stay() {
    let mesh = solid("fillet_edges(1) color(\"red\") cube(9);");
    assert!(
        mesh.colors.iter().all(|color| *color == mesh.colors[0]) && mesh.colors[0].components() == [255, 0, 0, 255]
    );
}

#[test]
fn a_long_search_can_be_stopped() {
    let polls = AtomicUsize::new(0);
    let outcome = run_until(&format!("fillet_edges(6) {BOX}"), &|| polls.fetch_add(1, Ordering::Relaxed) > 20);
    assert!(outcome.aborted && outcome.rendered.geometry.is_none());
    assert!(polls.load(Ordering::Relaxed) < 200);
}

/// `wasm/tests/engine.test.js` compares the same files.
#[test]
fn every_digit_is_the_same_on_all_platforms() {
    let off = write_mesh(&solid(include_str!("fillets/digits.scad")), Format::Off).unwrap();
    assert!(off == include_bytes!("fillets/digits.off"), "tests/fillets/digits.off is different");
}
