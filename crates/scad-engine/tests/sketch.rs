//! Runs programs with `sketch()` and compares areas with their formulas.

use scad_engine::{Engine, Job, MemoryFiles, MessageKind, Options, Outcome, Shape, to_csg};
use scad_eval::{Curve, Node, NodeKind, outline_area};
use scad_geom::Geometry;
use std::f64::consts::PI;
use std::sync::atomic::{AtomicUsize, Ordering};

fn run_until(source: &str, cancelled: &(dyn Fn() -> bool + Sync)) -> Outcome {
    let mut files = MemoryFiles::default();
    files.insert("main.scad", source.as_bytes().to_vec());
    let job = Job { path: "main.scad", files: &files, overrides: &[], options: Options::default(), cancelled };
    Engine::default().render(&job)
}

fn run(source: &str) -> Outcome {
    run_until(source, &|| false)
}

/// The kind, line and text of each message.
fn messages(outcome: &Outcome) -> Vec<(MessageKind, u32, String)> {
    let line = |message: &scad_engine::Message| message.span.map_or(0, |span| outcome.program.location(span).1);
    outcome.messages.iter().map(|message| (message.kind, line(message), message.text.clone())).collect()
}

fn outlines(node: &Node) -> Vec<&Vec<Curve>> {
    let own = match &node.kind {
        NodeKind::Sketch { outlines, .. } => outlines.iter().collect(),
        _ => Vec::new(),
    };
    own.into_iter().chain(node.children.iter().flat_map(outlines)).collect()
}

/// The exact area of a program whose sketches have no messages.
fn area(source: &str) -> f64 {
    let outcome = run(source);
    assert_eq!(messages(&outcome), [], "{source}");
    outlines(&outcome.root).into_iter().map(|outline| outline_area(outline)).sum()
}

fn close(actual: f64, expected: f64, what: &str) {
    assert!((actual - expected).abs() < 1e-9, "{what}\n{actual} instead of {expected}");
}

fn shape(outcome: &Outcome) -> &Shape {
    match outcome.rendered.geometry.as_deref() {
        Some(Geometry::Flat(shape)) => shape,
        _ => panic!("no 2D shape: {:?}", messages(outcome)),
    }
}

/// The programs in a Markdown document that contain sketches.
fn programs(document: &str) -> Vec<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs").join(document);
    let text = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let blocks = text.split("```openscad\n").skip(1).filter_map(|rest| rest.split("```").next());
    blocks.filter(|block| block.contains("sketch(")).map(str::to_owned).collect()
}

#[test]
fn programs_in_the_documents() {
    let plan = programs("plans/cad-features.md");
    assert_eq!(plan.len(), 1);
    close(area(&plan[0]), 60.0 * 20.0 - 16.0 * PI, "plan");
    let guide = programs("sketches.md");
    assert!(guide.len() >= 3);
    guide.iter().for_each(|program| assert!(area(program) > 0.0));
}

/// Two parallel lines with half circles at their ends.
const SLOT: &str = r#"
    line("low", [11, 7], [33, 6]);
    line("high", [32, 13], [12, 13]);
    arc("right", [33, 10], "low.end", "high.start");
    arc("left", [11, 9], "high.end", "low.start");
    horizontal("low");
    horizontal("high");
    tangent("low", "right");
    tangent("high", "right");
    tangent("high", "left");
    tangent("low", "left");
    radius("left", 3);
    distance("left.center", "right.center", 20);
"#;

#[test]
fn slot() {
    let source = format!("sketch() {{ {SLOT} fix(\"left.center\", [12, 10]); }}");
    close(area(&source), 20.0 * 6.0 + 9.0 * PI, "slot");
}

#[test]
fn link_with_a_nose_tangent_to_both_edges() {
    let source = format!(
        r#"sketch() {{
    point("o", [0, 0], fixed = true);
    point("a", [55, 2]);
    point("b", [58, 28]);
    point("d", [1, 18]);
    line("bottom", "o", "a");
    arc("nose", [57, 13], "a", "b");
    line("top", "b", "d");
    line("back", "d", "o");
    circle("bore", "nose.center", r = 4);
    horizontal("bottom");
    vertical("back");
    distance("o", "d", 20);
    radius("nose", 15);
    tangent("bottom", "nose");
    tangent("top", "nose");
    distance("nose.center", "back", 60);
    radius("bore", 5);
    {SLOT}
    distance("left.center", "back", 12);
    distance("left.center", "bottom", 10);
}}"#
    );
    // The upper edge touches the nose as seen from (0, 20).
    let (center, radius) = ([60.0f64, 15.0f64], 15.0f64);
    let offset = [center[0], center[1] - 20.0];
    let reach = (offset[0] * offset[0] + offset[1] * offset[1]).sqrt();
    let edge = (reach * reach - radius * radius).sqrt();
    let direction = offset[1].atan2(offset[0]) + (radius / reach).asin();
    let touch = [edge * direction.cos(), 20.0 + edge * direction.sin()];
    let sweep = (touch[1] - center[1]).atan2(touch[0] - center[0]) + PI / 2.0;
    let corners = [[0.0, 0.0], [60.0, 0.0], center, touch, [0.0, 20.0]];
    let next = corners.iter().cycle().skip(1);
    let polygon = corners.iter().zip(next).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum::<f64>() / 2.0;
    let outline = polygon + radius * radius * sweep / 2.0;
    close(outline, 1859.7233806393, "formula");
    close(area(&source), outline - 25.0 * PI - (20.0 * 6.0 + 9.0 * PI), "link");
}

/// Four sides that are drawn about 10 wide and 8 high, with the first corner on the origin.
const SIDES: &str = r#"
    point("a", [0, 0], fixed = true); point("b", [10, 1]); point("c", [9, 8]); point("d", [1, 7]);
    line("ab", "a", "b"); line("bc", "b", "c"); line("cd", "c", "d"); line("da", "d", "a");
"#;

/// A triangle with a horizontal base from the origin.
const TRIANGLE: &str = r#"
    point("a", [0, 0], fixed = true); point("b", [10, 0]); point("c", [4, 6]);
    line("ab", "a", "b"); line("bc", "b", "c"); line("ca", "c", "a");
    horizontal("ab"); distance("a", "b", 10);
"#;

#[test]
fn each_constraint() {
    let equilateral = 25.0 * 3f64.sqrt();
    let cases = [
        // Lines
        (
            SIDES,
            r#"horizontal("ab"); perpendicular("bc", "ab"); parallel("cd", "ab"); vertical("da"); distance("a", "b", 12); distance("ab", "cd", 7);"#,
            84.0,
        ),
        (
            SIDES,
            r#"horizontal("a", "b"); vertical("b", "c"); horizontal("c", "d"); vertical("d", "a"); equal("ab", "bc"); distance("b", "a", 9);"#,
            81.0,
        ),
        (SIDES, r#"fix("c", [12, 9]); vertical("bc"); vertical("da"); horizontal("ab"); horizontal("cd");"#, 108.0),
        (SIDES, r#"fix("b"); point("m", [5, 4]); fix("m"); symmetric("a", "c", "m"); symmetric("b", "d", "m");"#, 70.0),
        // Points
        (TRIANGLE, r#"point("m", [5, 1]); midpoint("m", "ab"); vertical("m", "c"); distance("m", "c", 6);"#, 30.0),
        (
            TRIANGLE,
            r#"line("axis", [5, -1], [5, 9], construction = true); fix("axis"); point("p", [8, 5]); symmetric("c", "p", "axis"); distance("c", "p", 2); distance("c", "ab", 4);"#,
            20.0,
        ),
        (
            TRIANGLE,
            r#"circle("round", "a", r = 5, construction = true); radius("round", 6); on("c", "round"); vertical("ca");"#,
            30.0,
        ),
        (
            TRIANGLE,
            r#"line("up", [3, 0], [3, 5], construction = true); fix("up"); on("c", "up"); distance("ab", "c", 7);"#,
            35.0,
        ),
        // Angles at a common point, whichever way the lines run, and between directions.
        (TRIANGLE, r#"angle("ab", "ca", 60); angle("bc", "ab", 60);"#, equilateral),
        (
            TRIANGLE,
            r#"line("up", [20, 0], [21, 5], construction = true); distance("up.start", "up.end", 5); fix("up.start"); angle("ab", "up", 60); parallel("up", "ca"); equal("ab", "ca");"#,
            equilateral,
        ),
        // Arcs and circles
        (
            TRIANGLE,
            r#"circle("one", "a", r = 4, construction = true); circle("two", "c", r = 3, construction = true); diameter("one", 10); radius("two", 3); tangent("one", "two"); vertical("ca");"#,
            40.0,
        ),
        (
            "",
            r#"circle("one", [0, 0], r = 3); circle("two", [9, 0], r = 2); fix("one.center"); fix("two.center"); equal("one", "two"); diameter("two", 4);"#,
            8.0 * PI,
        ),
        (
            "",
            r#"line("l", [0, 0], [6, 0]); arc("up", [3, 0], [6, 0], [0, 0]); coincident("l.end", "up.start"); coincident("up.end", "l.start"); fix("l"); on("up.center", "l");"#,
            4.5 * PI,
        ),
    ];
    for (drawing, constraints, expected) in cases {
        let source = format!("sketch() {{ {drawing} {constraints} }}");
        close(area(&source), expected, constraints);
    }
}

#[test]
fn outlines_inside_others_are_holes() {
    let ring = |r: f64| format!("circle(\"c{r}\", \"o\", r = {r}); radius(\"c{r}\", {r});");
    let source =
        format!("sketch() {{ point(\"o\", [1, 2], fixed = true); {} {} {} }}", ring(3.0), ring(5.0), ring(1.0));
    close(area(&source), PI * (25.0 - 9.0 + 1.0), "rings");
    let outcome = run(&source);
    let directions: Vec<bool> = outlines(&outcome.root).iter().map(|outline| outline_area(outline) > 0.0).collect();
    assert_eq!(directions, [false, true, true]);
}

#[test]
fn explains_what_is_wrong() {
    use MessageKind::{Error, Warning};
    let base = "point(\"a\", [0, 0], fixed = true); point(\"b\", [10, 0]);\n";
    let cases: &[(&str, MessageKind, u32, &str)] = &[
        // Names and values
        (r#"line("l", "a", "x");"#, Error, 3, r#"There is no "x" in this sketch"#),
        (r#"line("l", "a", "b"); horizontal("l.center");"#, Error, 3, r#"There is no "l.center" in this sketch"#),
        ("\ncircle(\"a\", [0, 0], r = 3);", Error, 4, r#"The name "a" is already used in line 2"#),
        (r#"point("a.b", [0, 0]);"#, Error, 3, r#"The name "a.b" must not contain a dot"#),
        (r#"point("p");"#, Error, 3, r#"point("p") needs coordinates such as [10, 20], not undef"#),
        (r#"line("l", "a", 3);"#, Error, 3, r#"line("l") needs the end as the name of a point or as [x, y], not 3"#),
        (
            "circle(r = 3);",
            Error,
            3,
            r#"Inside sketch(), circle() starts with a name in quotes, such as circle("a", ...)"#,
        ),
        ("fix(\"b\"); radius(\"c\", 3); %circle(\"c\", \"a\", r = 3);", Warning, 3, "% has no effect inside sketch()"),
        ("circle(\"c\", \"a\", \"c\");", Error, 3, "circle() needs a number above 0, not \"c\""),
        (
            "point(\"far\", [1000, 0]); arc(\"c\", [20, 0], [21, 0], [21, 0]); arc(\"d\", [22, 0], \"c.end\", \"c.start\");",
            Error,
            3,
            "An arc needs two different ends. Use circle() for a full circle",
        ),
        ("horizontal([0, 0]);", Error, 3, "horizontal() needs a name in quotes, not [0, 0]"),
        (r#"distance("a", "b", -3);"#, Error, 3, "distance() needs a number above 0, not -3"),
        (
            r#"line("l", "a", "b"); line("m", "b", "a"); angle("l", "m", 180);"#,
            Error,
            3,
            "angle() needs a number above 0 and below 180, not 180",
        ),
        (r#"fix("a", 3);"#, Error, 3, "fix() needs coordinates such as [10, 20], not 3"),
        // Kinds
        (
            r#"line("l", "a", "b"); tangent("l", "a");"#,
            Error,
            3,
            r#"tangent() needs a line, an arc or a circle here, but "a" is a point"#,
        ),
        (r#"line("l", "a", "b"); line("m", "l", "b");"#, Error, 3, r#"line() needs a point here, but "l" is a line"#),
        (r#"line("l", "a", "a");"#, Error, 3, r#"line() needs two different things, not "a" twice"#),
        (
            r#"line("l", "a", "b"); fix("l", [0, 0]);"#,
            Error,
            3,
            r#"Only a point can be fixed at coordinates, but "l" is a line"#,
        ),
        (r#"circle("p", "a", r = 3); point("p", [5, 5]);"#, Error, 3, r#"The name "p" is already used in line 3"#),
        (
            r#"line("l", "m.end", "a"); line("m", "b", "l.start");"#,
            Error,
            3,
            r#"The ends of "l" are not known, because lines or arcs refer to each other in a circle"#,
        ),
        (
            r#"fix("b"); arc("c", "a", "b", "b"); radius("c", 10);"#,
            Error,
            3,
            "An arc needs two different ends. Use circle() for a full circle",
        ),
        (
            r#"arc("c", [0, 0], [9, 0], [9, 0]); coincident("c.start", "c.end");"#,
            Error,
            3,
            "An arc needs two different ends. Use circle() for a full circle",
        ),
        (
            r#"intersection_for(i = [1, 2]) point(str(i), [i, 0]);"#,
            Error,
            3,
            "intersection_for() does not work inside sketch(), only points, lines, arcs, circles and constraints",
        ),
        (
            "translate([1, 0]) point(\"c\", [0, 0]);",
            Error,
            3,
            "translate() does not work inside sketch(), only points, lines, arcs, circles and constraints",
        ),
        (
            "sketch();",
            Error,
            3,
            "sketch() does not work inside sketch(), only points, lines, arcs, circles and constraints",
        ),
        // Constraints
        (
            r#"circle("c", "a", r = 3); horizontal("a", "b"); distance("a", "b", 9);"#,
            Warning,
            3,
            r#"The sketch lacks 1 dimension or constraint. Free to move: the radius of "c""#,
        ),
        (
            r#"circle("c", "a", r = 3); radius("c", 3);"#,
            Warning,
            2,
            r#"The sketch lacks 2 dimensions or constraints. Free to move: "b""#,
        ),
        (
            r#"circle("c", "a", r = 3); radius("c", 3); distance("a", "b", 9);"#,
            Warning,
            2,
            r#"The sketch lacks 1 dimension or constraint. Free to move: "b" (up and down)"#,
        ),
        (
            "circle(\"c\", \"a\", r = 3); radius(\"c\", 3); fix(\"b\");\nradius(\"c\", 4);",
            Error,
            4,
            r#"radius("c", 4) contradicts radius("c", 3) (line 3)"#,
        ),
        (
            "circle(\"c\", \"a\", r = 3); radius(\"c\", 3); fix(\"b\");\ndiameter(\"c\", 6);",
            Warning,
            4,
            r#"diameter("c", 6) repeats something that follows from radius("c", 3) (line 3)"#,
        ),
        // Outlines
        (
            r#"line("l", "a", "b"); horizontal("l"); distance("a", "b", 9);"#,
            Error,
            3,
            r#"The outline is open at "a" and "b". Join lines and arcs by a common point or by coincident()"#,
        ),
        (
            "fix(\"b\"); line(\"l\", \"a\", \"b\"); arc(\"m\", [5, 0], \"b\", \"a\"); fix(\"m.center\");\narc(\"n\", \"m.center\", \"a\", \"b\");\nline(\"o\", \"a\", [0, 5]); fix(\"o.end\");",
            Error,
            5,
            r#"4 lines or arcs meet at "a". Only two can belong to the outline, so give the others construction = true"#,
        ),
        (
            "fix(\"b\"); circle(\"c\", \"a\", r = 3); radius(\"c\", 6);\ncircle(\"d\", \"b\", r = 3); radius(\"d\", 5);",
            Error,
            4,
            r#""c" and "d" touch or cross. Outlines may only meet where their ends are joined"#,
        ),
        (r#"fix("b", [0, 0]); line("l", "a", "b");"#, Error, 3, r#""l" has no length"#),
        (r#"fix("b");"#, Warning, 2, "The sketch has no outline, so nothing is drawn"),
    ];
    for (inside, kind, line, text) in cases {
        let outcome = run(&format!("sketch() {{\n{base}{inside}\n}}"));
        let found = messages(&outcome);
        assert!(found.contains(&(*kind, *line, (*text).to_owned())), "{inside}\n{found:#?}");
        // A problem is reported only once, apart from what is free in an open sketch.
        assert_eq!(found.iter().filter(|(found, ..)| found == kind).count(), 1, "{inside}\n{found:#?}");
        assert!(*kind == Warning || outcome.rendered.geometry.is_none(), "{inside}");
    }
    let outcome = run("sketch() circle(\"c\", [0, 0], r = 3);");
    let text = "The sketch lacks 3 dimensions or constraints. Free to move: \"c.center\" and the radius of \"c\". \
                Nothing holds the sketch in place, so fix a point first";
    assert_eq!(messages(&outcome), [(Warning, 1, text.to_owned())]);
    assert_eq!(shape(&outcome).outlines.len(), 1);
}

/// The solver finds that the equation of the arc fails, but only the user's constraints can be wrong.
#[test]
fn blames_the_last_constraint() {
    let arc = "sketch() {\npoint(\"a\", [0, 0], fixed = true); point(\"b\", [5, 0]); point(\"c\", [0, 5]);\n\
               arc(\"r\", \"a\", \"b\", \"c\"); line(\"l\", \"c\", \"a\"); line(\"m\", \"a\", \"b\");\n\
               fix(\"b\");\n";
    let outcome = run(&format!("{arc}fix(\"c\", [0, 6]);\n}}"));
    let [(MessageKind::Error, 5, text)] = &messages(&outcome)[..] else { panic!("{:?}", messages(&outcome)) };
    assert!(text.starts_with("fix(\"c\", [0, 6]) contradicts") && text.contains("fix(\"b\") (line 4)"), "{text}");
    let outcome = run(&format!("{arc}fix(\"c\", [0, 5]);\n}}"));
    let [(MessageKind::Warning, 5, text)] = &messages(&outcome)[..] else { panic!("{:?}", messages(&outcome)) };
    assert!(text.starts_with("fix(\"c\", [0, 5]) repeats something that follows from"), "{text}");
}

#[test]
fn reports_impossible_sizes_and_other_sides() {
    let sizes = "distance(\"b\", \"c\", 10);\ndistance(\"c\", \"a\", 50);";
    let outcome = run(&format!("sketch() {{ {TRIANGLE}\n{sizes}\n}}"));
    let text = "No solution was found in which distance(\"c\", \"a\", 50) holds. Draw the sketch closer to its final shape, or check its sizes";
    assert_eq!(messages(&outcome), [(MessageKind::Error, 7, text.to_owned())]);
    let below = TRIANGLE.replace("[4, 6]", "[4, 0.3]");
    let outcome = run(&format!(
        "sketch() {{ {below} point(\"p\", [3, -1], fixed = true); on(\"p\", \"bc\"); distance(\"c\", \"a\", 3); }}"
    ));
    let text = "The corner of \"ab\" and \"ca\" came out on another side than drawn. Draw the sketch closer to its final shape";
    assert_eq!(messages(&outcome), [(MessageKind::Warning, 3, text.to_owned())]);
    assert!(outcome.rendered.geometry.is_some());
}

#[test]
fn loops_and_modules_work_inside() {
    let source = r#"
        module hole(i, r) { circle(str("hole", i), [10 * i, 1], r = 1); radius(str("hole", i), r); children(); }
        sketch() {
            point("o", [0, 0], fixed = true);
            if (true) let (n = 3) for (i = [1 : n]) hole(i, 2) { horizontal("o", str("hole", i, ".center")); }
            for (i = [1 : 3]) distance("o", str("hole", i, ".center"), 9 * i);
        }"#;
    close(area(source), 12.0 * PI, "holes");
}

#[test]
fn the_order_of_calls_does_not_matter() {
    let mut lines: Vec<&str> = SLOT.trim().lines().collect();
    lines.reverse();
    let source = format!("sketch() {{ fix(\"left.center\"); {} }}", lines.join("\n"));
    close(area(&source), 20.0 * 6.0 + 9.0 * PI, "slot, last line first");
}

/// Modules of the user come first, inside a sketch and outside, and other programs do not change.
#[test]
fn modules_of_the_user_come_first() {
    let source = r#"
        module line(a) { square(a); }
        module point() { square(3); }
        module circle(r) { square(r); }
        module sketch() { translate([20, 0]) children(); }
        line(1); translate([5, 0]) point(); translate([10, 0]) circle(4); sketch() circle(5);"#;
    let outcome = run(source);
    assert_eq!(messages(&outcome), []);
    assert!((shape(&outcome).area() - 51.0).abs() < 1e-5);
    let inside = r#"
        module line(x) { circle(str("c", x), [x, 0], r = 1); fix(str("c", x, ".center")); radius(str("c", x), 2); }
        sketch() { line(0); line(9); }"#;
    close(area(inside), 8.0 * PI, "own line()");
    let outcome = run("line(1);\npoint([0, 0]);\ndistance(3);\ncircle(3);");
    let unknown = |line, name| (MessageKind::Warning, line, format!("Ignoring unknown module '{name}'"));
    assert_eq!(messages(&outcome), [unknown(1, "line"), unknown(2, "point"), unknown(3, "distance")]);
    assert_eq!(shape(&outcome).points(), 10);
}

#[test]
fn arcs_are_divided_like_circles() {
    let disc = "sketch($fn = 12) { circle(\"c\", [0, 0], r = 3); fix(\"c.center\"); radius(\"c\", 3); }";
    let outcome = run(disc);
    let circle = run("circle(3, $fn = 12);");
    assert_eq!(shape(&outcome).points(), shape(&circle).points());
    assert!((shape(&outcome).area() - shape(&circle).area()).abs() < 1e-5);
    let csg = to_csg(&outcome.root);
    let again = run(&csg);
    assert!(csg.starts_with("polygon(points = [[3, 0], [2.598076211353316, 1.5], "), "{csg}");
    assert_eq!(shape(&again).area(), shape(&outcome).area());
    // By size and angle, as `circle` does. A half circle has half as many sides.
    let slot = |settings: &str| {
        let outcome = run(&format!("{settings} sketch() {{ {SLOT} fix(\"left.center\"); }}"));
        shape(&outcome).points()
    };
    assert_eq!([slot("$fa = 10; $fs = 0.1;"), slot("$fn = 100;")], [2 * (36 / 2 + 1), 2 * (100 / 2 + 1)]);
    assert_eq!(to_csg(&run("sketch() {}").root), "group();\n\n");
}

/// Corners of an outline with many parts, where everything depends on everything.
fn stairs(steps: usize, end: f64) -> String {
    let mut source = "sketch() { point(\"g0\", [0, 0], fixed = true);\n".to_owned();
    for i in 1..=steps {
        let (x, last) = (10 * i, i - 1);
        source += &format!(
            "point(\"e{i}\", [{x}, {}.3]); point(\"g{i}\", [{x}.2, {x}]);
             line(\"h{i}\", \"g{last}\", \"e{i}\"); line(\"v{i}\", \"e{i}\", \"g{i}\");
             horizontal(\"h{i}\"); vertical(\"v{i}\"); distance(\"g{last}\", \"e{i}\", 10); distance(\"e{i}\", \"g{i}\", 10);\n",
            10 * last
        );
    }
    source + &format!("line(\"back\", \"g{steps}\", \"g0\"); distance(\"g0\", \"g{steps}\", {end}); }}")
}

#[test]
fn limits() {
    let outcome = run(&stairs(80, 1.0));
    let text = "The sketch is too large, with 322 coordinates and radii to find. The limit is 300. Divide it into several sketches";
    assert_eq!(messages(&outcome), [(MessageKind::Error, 1, text.to_owned())]);
    let outcome = run("sketch() for (i = [1 : 5000]) point(str(i), [i, 0]);");
    let text = "The sketch is too large, with more than 2000 calls. Divide it into several sketches";
    assert_eq!(messages(&outcome), [(MessageKind::Error, 1, text.to_owned())]);

    // The solver asks in every step whether to go on, which counts its steps. A contradiction makes
    // it try for longest.
    let steps = AtomicUsize::new(0);
    let outcome = run_until(&stairs(20, 1.0), &|| {
        steps.fetch_add(1, Ordering::Relaxed);
        false
    });
    assert!(messages(&outcome)[0].2.contains("contradicts"));
    let steps = steps.into_inner();
    assert!((20..400).contains(&steps), "{steps}");
    let asked = AtomicUsize::new(0);
    let outcome = run_until(&stairs(20, 1.0), &|| asked.fetch_add(1, Ordering::Relaxed) >= 10);
    assert!(outcome.aborted);
    assert_eq!(messages(&outcome), [(MessageKind::Error, 0, "Cancelled".to_owned())]);
}

#[test]
fn csg_keeps_every_digit() {
    let far = "sketch($fn = 4) { circle(\"c\", [10000000.5, 0], 1); fix(\"c.center\"); radius(\"c\", 1); }";
    let csg = scad_engine::to_csg(&run(far).root);
    assert!(csg.contains("[[10000001.5, 0], [10000000.5, 1], [9999999.5, "), "{csg}");
}

/// The same sketch is solved once, however often it is drawn.
#[test]
fn repeated_sketches_are_solved_once() {
    let count = |source: &str| {
        let steps = AtomicUsize::new(0);
        let outcome = run_until(source, &|| {
            steps.fetch_add(1, Ordering::Relaxed);
            false
        });
        assert_eq!(messages(&outcome), []);
        steps.into_inner()
    };
    let part = format!("module part(size) sketch() {{ {SLOT} fix(\"left.center\", [size, 0]); }}");
    let once = count(&format!("{part} part(1);"));
    let same = count(&format!("{part} for (i = [1 : 50]) translate([0, 10 * i]) part(1);"));
    let different = count(&format!("{part} for (i = [1 : 50]) part(i);"));
    assert!(different > same + 40 * 5 && same < once + 200, "{once} {same} {different}");
}

/// `wasm/tests/engine.test.js` compares the same files. The sizes are so large that the drawing
/// shows every digit.
#[test]
fn every_digit_is_the_same_on_all_platforms() {
    let source = include_str!("sketches/digits.scad");
    let outcome = run(source);
    assert_eq!(messages(&outcome), []);
    let svg = scad_engine::write_shape(shape(&outcome), scad_engine::Format::Svg).unwrap();
    let expected = include_str!("sketches/digits.svg").replace("\r\n", "\n");
    assert_eq!(String::from_utf8(svg).unwrap(), expected);
}
