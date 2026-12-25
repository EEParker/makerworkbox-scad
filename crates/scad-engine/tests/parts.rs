//! Moves and sizes parts of programs from places on their models.

use scad_engine::{Engine, Job, MemoryFiles, Options, Outcome, Part, Selection};

const UP: [f64; 3] = [0.0, 0.0, 1.0];

struct Model {
    engine: Engine,
    outcome: Outcome,
}

fn model(sources: &[(&str, &str)]) -> Model {
    let mut files = MemoryFiles::default();
    sources.iter().for_each(|(path, source)| files.insert(path, source.as_bytes().to_vec()));
    let mut engine = Engine::default();
    let job =
        Job { path: "main.scad", files: &files, overrides: &[], options: Options::default(), cancelled: &|| false };
    let outcome = engine.render(&job);
    assert!(outcome.messages.is_empty(), "{:?}", outcome.messages);
    Model { engine, outcome }
}

impl Model {
    fn select(&self, point: [f64; 3], normal: [f64; 3]) -> Selection {
        self.engine.select(&self.outcome, point, normal, &|| false)
    }
}

fn part<'a>(selection: &'a Selection, name: &str) -> &'a Part {
    let found = selection.parts.iter().rev().find(|part| part.place.name == name);
    found.unwrap_or_else(|| panic!("no {name} in {:?}", names(selection)))
}

fn names(selection: &Selection) -> Vec<&str> {
    selection.parts.iter().map(|part| part.place.name.as_str()).collect()
}

fn values(part: &Part) -> Vec<(&str, f64)> {
    part.moves.iter().chain(&part.sizes).map(|handle| (handle.name, handle.value)).collect()
}

/// Changes one number of the part `name` below `point` and checks that its handle is where it should be then.
fn change(source: &str, (point, normal): ([f64; 3], [f64; 3]), name: &str, handle: &str, value: f64) -> String {
    let before = model(&[("main.scad", source)]);
    let selection = before.select(point, normal);
    let own = part(&selection, name);
    let find = |part: &Part| part.moves.iter().chain(&part.sizes).find(|own| own.name == handle).cloned();
    let old = find(own).unwrap_or_else(|| panic!("no {handle} in {:?}", values(own)));
    let (change, nodes) =
        before.engine.adjust(&before.outcome, &selection, own.depth, &[(handle.to_owned(), value)]).unwrap();
    let text = change.apply(source);

    let after = model(&[("main.scad", &text)]);
    let again = after.engine.select_again(&after.outcome, &nodes, &|| false);
    let own = part(&again, name);
    let new = find(own).unwrap();
    assert_eq!(new.value, value, "{text}");
    for axis in 0..3 {
        let expected = old.at[axis] + old.along[axis] * (value - old.value);
        assert!((new.at[axis] - expected).abs() < 1e-9, "{text}: {:?} is not at {expected} on {axis}", new.at);
    }
    text
}

#[test]
fn sizes_of_cubes_are_written_where_they_are() {
    let top = ([1.0, 1.0, 3.0], UP);
    assert_eq!(change("cube([10, 20, 3]);", top, "cube", "Depth", 25.0), "cube([10, 25, 3]);");
    assert_eq!(change("cube([10, 20, /* t */ 3]);", top, "cube", "Height", 4.5), "cube([10, 20, /* t */ 4.5]);");
    assert_eq!(change("cube(3);", top, "cube", "Width", 5.0), "cube([5, 3, 3]);");
    assert_eq!(change("cube(size = 3);", top, "cube", "Width", 5.0), "cube(size = [5, 3, 3]);");
    let unit = ([0.4, 0.4, 0.5], UP);
    assert_eq!(change("cube(center = true);", unit, "cube", "Height", 5.0), "cube([1, 1, 5], center = true);");
    assert_eq!(change("cube();", ([0.5, 0.5, 1.0], UP), "cube", "Height", 5.0), "cube([1, 1, 5]);");
    assert_eq!(change("cube(10, true);", ([0.0, 0.0, 5.0], UP), "cube", "Height", 12.0), "cube([10, 10, 12], true);");
}

#[test]
fn sizes_of_round_objects_are_written_where_they_are() {
    let top = ([0.5, 0.5, 9.0], UP);
    assert_eq!(change("cylinder(9, r = 4);", top, "cylinder", "Radius", 5.0), "cylinder(9, r = 5);");
    assert_eq!(change("cylinder(h = 9, d = 8);", top, "cylinder", "Diameter", 5.0), "cylinder(h = 9, d = 5);");
    assert_eq!(change("cylinder(h = 9, d = 8);", top, "cylinder", "Height", 12.0), "cylinder(h = 12, d = 8);");
    let cone = "cylinder(9, 4, 2, $fn = 30);";
    assert_eq!(change(cone, top, "cylinder", "Top radius", 0.0), "cylinder(9, 4, 0, $fn = 30);");
    assert_eq!(change(cone, top, "cylinder", "Bottom radius", 6.0), "cylinder(9, 6, 2, $fn = 30);");
    // A radius of 1 is what is left out.
    let half = "cylinder(h = 9, d1 = 6);";
    assert_eq!(change(half, top, "cylinder", "Top radius", 3.0), "cylinder(r2 = 3, h = 9, d1 = 6);");
    // The top of a sphere with four sides is flat.
    let flat = ([0.5, 0.5, 81f64.sqrt() / 2f64.sqrt()], UP);
    assert_eq!(change("sphere(9, $fn = 4);", flat, "sphere", "Radius", 7.0), "sphere(7, $fn = 4);");
    assert_eq!(change("sphere(d = 18, $fn = 4);", flat, "sphere", "Diameter", 7.0), "sphere(d = 7, $fn = 4);");
    let extrusion = "linear_extrude(9, center = false) square(4);";
    assert_eq!(change(extrusion, top, "linear_extrude", "Height", 7.0), extrusion.replace('9', "7"));

    let empty = model(&[("main.scad", "cylinder();")]);
    let selection = empty.select([0.0, 0.0, 1.0], UP);
    let new = [("Radius".to_owned(), 3.0), ("Height".to_owned(), 5.0)];
    let (change, _) = empty.engine.adjust(&empty.outcome, &selection, 1, &new).unwrap();
    assert_eq!(change.apply("cylinder();"), "cylinder(h = 5, r = 3);");
    assert_eq!(change.calls, ["cylinder(h = 5, r = 3)"]);
}

#[test]
fn a_move_changes_the_translation_around_the_object() {
    let at = |x: f64, y: f64, z: f64| ([x, y, z], UP);
    let moved =
        |source: &str, name: &str, axis: &str, value: f64| change(source, at(11.0, 1.0, 3.0), name, axis, value);
    assert_eq!(moved("translate([10, 0, 0]) cube(3);", "cube", "X", -2.5), "translate([-2.5, 0, 0]) cube(3);");
    assert_eq!(moved("translate([10, 0]) cube(3);", "cube", "Z", 4.0), "translate([10, 0, 4]) cube(3);");
    assert_eq!(
        moved("color(\"red\") translate(v = [10, 0, 0]) mirror([0, 0, 0]) cube(3);", "cube", "Y", 4.0),
        "color(\"red\") translate(v = [10, 4, 0]) mirror([0, 0, 0]) cube(3);"
    );
    // Without one, a new one comes before everything that only turns or colours the object.
    assert_eq!(change("cube(3);", at(1.0, 1.0, 3.0), "cube", "X", 5.0), "translate([5, 0, 0]) cube(3);");
    assert_eq!(
        change("# rotate([0, 0, 90])\n    cube(3);", at(-1.0, 1.0, 3.0), "cube", "X", 5.0),
        "# translate([5, 0, 0]) rotate([0, 0, 90])\n    cube(3);"
    );
    assert_eq!(change("!cube(3);", at(1.0, 1.0, 3.0), "cube", "Y", 5.0), "!translate([0, 5, 0]) cube(3);");
    // One of two objects moves alone.
    let two = "translate([10, 0, 0]) { cube(3); sphere(1); }";
    assert_eq!(moved(two, "cube", "Y", 1.0), "translate([10, 0, 0]) { translate([0, 1, 0]) cube(3); sphere(1); }");
    assert_eq!(moved(two, "translate", "Y", 1.0), "translate([10, 1, 0]) { cube(3); sphere(1); }");
}

#[test]
fn formulas_stay() {
    let loops = "for (i = [0:2]) translate([i * 10, 0, 0]) cube([3, 2 + 1, 3]);";
    let at = ([11.0, 1.0, 3.0], UP);
    let plain = change(loops, at, "cube", "Y", 4.0);
    assert_eq!(plain, loops.replace("10, 0,", "10, 4,"));
    let source = change(loops, at, "cube", "X", 5.0);
    assert_eq!(source, loops.replace("translate([i", "translate([5, 0, 0]) translate([i"));
    let model = model(&[("main.scad", loops)]);
    let selection = model.select(at.0, at.1);
    let cube = part(&selection, "cube");
    assert_eq!(values(cube)[3..], [("Width", 3.0), ("Height", 3.0)]);
    assert_eq!(cube.computed, [("Depth", "2 + 1".to_owned())]);
    let refused = model.engine.adjust(&model.outcome, &selection, cube.depth, &[("Depth".into(), 5.0)]);
    assert_eq!(refused.unwrap_err(), "Depth can't be changed here.");
}

#[test]
fn numbers_that_are_not_what_they_seem_stay() {
    let top = ([1.0, 1.0, 3.0], UP);
    // The second item of the list is not Y.
    let each = "translate([each [0, 0], 0]) cube(3);";
    assert_eq!(change(each, top, "cube", "Y", 6.0), format!("translate([0, 6, 0]) {each}"));
    let source = "translate([- /* datum */ 2, 0]) cube((/* unit */ 3));";
    let model_of = |source: &str| model(&[("main.scad", source)]);
    let model = model_of(source);
    let selection = model.select([0.0, 1.0, 3.0], UP);
    let cube = part(&selection, "cube");
    assert_eq!((cube.sizes.len(), cube.computed[0].0), (0, "Size"));
    assert_eq!(change(source, ([0.0, 1.0, 3.0], UP), "cube", "X", 6.0), format!("translate([6, 0, 0]) {source}"));
    let list = model_of("cube([each [3, 4], 5, each []]);");
    assert!(part(&list.select([1.0, 1.0, 5.0], UP), "cube").sizes.is_empty());
    // The size comes from around it.
    let resized = model_of("resize([10, 0, 0]) cube(3);");
    let selection = resized.select(top.0, top.1);
    assert_eq!(part(&selection, "cube").computed, [("Size", "resize()".to_owned())]);
    // A formula for one end of a cone does not stop anything else.
    let cone = "a = 2;\ncylinder(3, r1 = a, r2 = 0);";
    let side = ([1.0, 0.0, 1.5], [0.8, 0.0, 0.6]);
    assert_eq!(change(cone, side, "cylinder", "X", 6.0), cone.replace("cylinder", "translate([6, 0, 0]) cylinder"));
    // But one end has to stay wider than a point.
    let point = "a = 0;\ncylinder(10, r1 = a, r2 = 4);";
    let side = ([2.0, 0.0, 5.0], [0.9, 0.0, -0.4]);
    let Model { engine, outcome } = model_of(point);
    let selection = engine.select(&outcome, side.0, side.1, &|| false);
    let values = [("Top radius".to_owned(), 0.0)];
    let depth = part(&selection, "cylinder").depth;
    assert_eq!(engine.adjust(&outcome, &selection, depth, &values).unwrap_err(), "Top radius has to be above 0.");
}

#[test]
fn a_part_of_a_module_or_a_cut_can_change() {
    let plate = "module plate(w) {\n    difference() {\n        cube([w, 30, 5]);\n        translate([15, 15, -1])\n            cylinder(h = 7, r = 4, $fn = 48);\n    }\n}\nplate(40);\n";
    // Inside of the hole, the surface faces its axis.
    let wall = ([19.0, 15.0, 2.0], [-1.0, 0.0, 0.0]);
    assert_eq!(change(plate, wall, "cylinder", "Radius", 6.0), plate.replace("r = 4", "r = 6"));
    assert_eq!(change(plate, wall, "cylinder", "X", 20.0), plate.replace("[15, 15", "[20, 15"));
    assert_eq!(change(plate, wall, "plate", "Z", 3.0), plate.replace("\nplate(", "\ntranslate([0, 0, 3]) plate("));
    let model = model(&[("main.scad", plate)]);
    let selection = model.select([1.0, 1.0, 5.0], UP);
    assert_eq!(names(&selection), ["plate", "difference", "cube"]);
    assert_eq!(part(&selection, "cube").computed, [("Width", "w".to_owned())]);
}

#[test]
fn handles_follow_scaled_and_turned_objects() {
    let source = "translate([5, 0, 0]) rotate([90, 0, 0]) scale([1, 1, 2]) cylinder(h = 4, r = 3, center = true);";
    // The upper end looks along -Y.
    let end = ([5.0, -4.0, 0.0], [0.0, -1.0, 0.0]);
    let text = change(source, end, "cylinder", "Height", 6.0);
    assert_eq!(text, source.replace("h = 4", "h = 6"));
    let model = model(&[("main.scad", source)]);
    let selection = model.select(end.0, end.1);
    let height = part(&selection, "cylinder").sizes[0].clone();
    // Both ends move by half, and the scale doubles that.
    let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);
    assert!(near(height.at, end.0) && near(height.along, [0.0, -1.0, 0.0]), "{height:?}");
}

#[test]
fn what_cannot_change_says_why() {
    let at = ([1.0, 1.0, 3.0], UP);
    let library = model(&[("main.scad", "include <lib.scad>\nbox();"), ("lib.scad", "module box() cube(3);")]);
    let selection = library.select(at.0, at.1);
    let cube = part(&selection, "cube");
    assert!(cube.place.path == "lib.scad" && cube.moves.is_empty() && cube.sizes.is_empty());
    assert_eq!(part(&selection, "box").moves.len(), 3);

    let refuse = |source: &str, name: &str, value: f64| {
        let model = model(&[("main.scad", source)]);
        let selection = model.select(at.0, at.1);
        model.engine.adjust(&model.outcome, &selection, 1, &[(name.to_owned(), value)]).unwrap_err()
    };
    assert_eq!(refuse("cube(3);", "Height", 0.0), "Height has to be above 0.");
    assert_eq!(refuse("cube(3);", "Height", f64::NAN), "Height has to be above 0.");
    assert_eq!(refuse("cube(3);", "X", f64::INFINITY), "The position has to be a number.");
    let own = "module translate(v) children();\ncube(3);";
    assert_eq!(refuse(own, "X", 2.0), "Line 1 of main.scad has another module translate(). Rename it first.");
    let model = model(&[("main.scad", "cube(3);\ntranslate([5, 0, 0]) linear_extrude(2) square(4);")]);
    let again = |nodes: &[usize]| model.engine.select_again(&model.outcome, nodes, &|| false);
    assert!(again(&[0, 4]).parts.is_empty());
    // The outline of an extrusion has no place in the view, but the calls around it have.
    assert_eq!(names(&again(&[1, 0, 0])).last(), Some(&"linear_extrude"));
    assert!(again(&[1, 0, 0, 7]).parts.is_empty());
}

#[test]
fn transform_calls_edit_their_own_arguments() {
    let source = "translate([8,0,0]) rotate([0, 0, 30]) scale([2,3,4]) cube(2);";
    let m = model(&[("main.scad", source)]);
    let s = m.engine.select_again(&m.outcome, &[0, 0, 0], &|| false);
    let rotation = part(&s, "rotate");
    assert!(rotation.moves.is_empty());
    assert_eq!(values(rotation), [("X", 0.0), ("Y", 0.0), ("Z", 30.0)]);
    assert_eq!(rotation.sizes[2].at, [8.0, 0.0, 0.0]);
    let edit = |name, axis: &str, value| {
        m.engine.adjust(&m.outcome, &s, part(&s, name).depth, &[(axis.into(), value)]).unwrap().0.apply(source)
    };
    assert_eq!(edit("rotate", "Z", -45.0), source.replace("30", "-45"));
    assert_eq!(edit("scale", "Y", 1.5), source.replace("2,3", "2,1.5"));
    assert_eq!(change("scale(2) cube(2);", ([1., 1., 4.], UP), "scale", "Factor", 3.), "scale(3) cube(2);");
}

#[test]
fn rotation_axes_follow_the_parent_and_preserve_formulas() {
    let source = "x=15; rotate([x,0,90]) cube(2);";
    let m = model(&[("main.scad", source)]);
    let s = m.engine.select_again(&m.outcome, &[0], &|| false);
    let r = part(&s, "rotate");
    assert_eq!(values(r), [("Y", 0.), ("Z", 90.)]);
    assert_eq!(r.computed, [("X", "x".into())]);
    assert!((r.sizes[0].along[0] + 1.).abs() < 1e-9);
    let source = "rotate([0,0,90]) rotate(a=20,v=[1,0,0]) cube(2);";
    let m = model(&[("main.scad", source)]);
    let s = m.engine.select_again(&m.outcome, &[0, 0], &|| false);
    let r = part(&s, "rotate");
    assert_eq!(r.sizes[0].along, [0., 1., 0.]);
    assert_eq!(
        m.engine.adjust(&m.outcome, &s, r.depth, &[("Angle".into(), -10.)]).unwrap().0.apply(source),
        source.replace("20", "-10")
    );
    let m = model(&[("main.scad", "v=[1,0,0]; rotate(20,v) cube(2);")]);
    let s = m.engine.select_again(&m.outcome, &[0], &|| false);
    assert_eq!(part(&s, "rotate").computed, [("Axis", "v".into())]);
    assert_eq!(
        change("scale([-2,1,1]) cube(4,true);", ([1., 1., 2.], UP), "scale", "X", -3.),
        "scale([-3,1,1]) cube(4,true);"
    );
}

#[test]
fn resize_edits_dimensions_without_adding_a_translation() {
    let source = "w=40; resize(newsize=[w,30,0],auto=true) cube([20,10,6],true);";
    let m = model(&[("main.scad", source)]);
    let s = m.engine.select_again(&m.outcome, &[0], &|| false);
    let r = part(&s, "resize");
    assert!(r.moves.is_empty());
    assert_eq!(r.automatic, ["Height"]);
    let offset = model(&[("main.scad", "resize([20,20,20]) translate([-30,0,0]) cube(20);")]);
    let selected = offset.engine.select_again(&offset.outcome, &[0], &|| false);
    let width = &part(&selected, "resize").sizes[0];
    assert_eq!(width.at[0], -30.);
    assert_eq!(width.along[0], -1.5);
    assert_eq!(values(r), [("Depth", 30.), ("Height", 12.)]);
    assert_eq!(r.computed, [("Width", "w".into())]);
    assert_eq!(
        m.engine.adjust(&m.outcome, &s, r.depth, &[("Depth".into(), 25.)]).unwrap().0.apply(source),
        source.replace("30", "25")
    );
    assert!(m.engine.adjust(&m.outcome, &s, r.depth, &[("Depth".into(), -1.)]).is_err());
    assert_eq!(change(source, ([1., 1., 6.], UP), "resize", "Height", 8.), source.replace("30,0", "30,8"));
}
