//! Shapes with known faults, and good ones that must stay without remarks.

use scad_check::{Finding, Kind, Report, Settings, Severity};
use scad_engine::{Engine, Geometry, Job, MemoryFiles, Mesh, Options};

fn model(source: &str) -> Mesh {
    let mut files = MemoryFiles::default();
    files.insert("m.scad", source.as_bytes().to_vec());
    let options = Options { preview: false, ..Options::default() };
    let job = Job { path: "m.scad", files: &files, overrides: &[], options, cancelled: &|| false };
    let outcome = Engine::default().render(&job);
    assert!(!outcome.has_errors(), "{source}: {:?}", outcome.log().collect::<Vec<_>>());
    match outcome.rendered.geometry.as_deref() {
        Some(Geometry::Solid(mesh)) => mesh.clone(),
        _ => panic!("no solid: {source}"),
    }
}

fn check(mesh: &Mesh, settings: &Settings) -> Report {
    scad_check::check(mesh, settings, &|| false).unwrap()
}

fn report(source: &str) -> Report {
    check(&model(source), &Settings::default())
}

/// The only finding of a model.
fn single(source: &str) -> Finding {
    let mut findings = report(source).findings;
    assert_eq!(findings.len(), 1, "{source}: {findings:#?}");
    findings.remove(0)
}

fn assert_clean(source: &str) {
    let findings = report(source).findings;
    assert!(findings.is_empty(), "{source}: {findings:#?}");
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

/// A post with an arm whose underside is `angle` degrees from vertical.
fn arm(angle: f64) -> String {
    let rise = 10.0 / f64::tan(angle.to_radians());
    format!(
        "rotate([90, 0, 0]) linear_extrude(8) polygon([[0, 0], [5, 0], [5, 20], [15, {}], [15, 40], [0, 40]]);",
        20.0 + rise
    )
}

#[test]
fn thin_walls_are_found_and_thick_ones_are_not() {
    let wall = single("cube([20, 0.3, 10]);");
    assert_eq!((wall.kind, wall.severity), (Kind::ThinWall, Severity::Error));
    assert!(near(wall.value, 0.3), "{wall:?}");
    assert_eq!((wall.min, wall.max), ([0.0; 3], [20.0, 0.3, 10.0]));
    assert_eq!(wall.triangles.len(), 4);
    let wall = single("cube([20, 0.6, 10]);");
    assert_eq!((wall.kind, wall.severity), (Kind::ThinWall, Severity::Warning));
    for thickness in ["0.8", "1.2"] {
        assert_clean(&format!("cube([20, {thickness}, 10]);"));
    }
}

#[test]
fn walls_of_boxes_and_tubes_are_one_finding() {
    let thin = single("difference() { cube([30, 20, 10]); translate([0.5, 0.5, 1]) cube([29, 19, 10]); }");
    assert!(thin.kind == Kind::ThinWall && near(thin.value, 0.5), "{thin:?}");
    let tube =
        "difference() { cylinder(h = 10, r = 8, $fn = 90); translate([0, 0, -1]) cylinder(h = 12, r = R, $fn = 50); }";
    assert_eq!(single(&tube.replace('R', "7.5")).kind, Kind::ThinWall);
    assert_clean(&tube.replace('R', "7"));
    let pocket = "difference() { cube([60, 60, 5]); translate([5, 5, 0.3]) cube([20, 20, 5]); }";
    let floor = single(pocket);
    assert!(floor.kind == Kind::ThinWall && near(floor.value, 0.3), "{floor:?}");
    assert_eq!(floor.severity, Severity::Warning);
    assert!(floor.position[0] >= 5.0 && floor.position[0] <= 25.0, "{floor:?}");
    // Three layers are enough for a floor.
    assert_clean(&pocket.replace("0.3", "0.6"));
}

#[test]
fn a_thin_place_between_long_grooves_is_found() {
    let block = "difference() { cube([100, 100, 10]);
        translate([-1, 45, 5.1]) cube([102, 10, 5]); translate([45, -1, -1]) cube([10, 102, 5.8]); }";
    let floor = report(block).findings.into_iter().find(|finding| finding.kind == Kind::ThinWall).unwrap();
    assert!(near(floor.value, 0.3), "{floor:?}");
    assert!(floor.position[..2].iter().all(|x| (45.0..=55.0).contains(x)), "{floor:?}");
    assert!((0..2).all(|axis| floor.max[axis] - floor.min[axis] <= 12.0), "{floor:?}");
}

#[test]
fn edges_and_tips_are_not_walls() {
    for source in [
        "cylinder(h = 20, r1 = 5, r2 = 0, $fn = 60);",
        "cylinder(h = 30, r1 = 2, r2 = 0, $fn = 30);",
        "cylinder(h = 20, r1 = 5, r2 = 0.1, $fn = 60);",
        "linear_extrude(10) polygon([[0, 0], [30, 0], [0, 10]]);",
        // Chamfers on a thin plate and on a cube.
        "hull() { cube([20, 20, 1]); translate([1, 1, 0]) cube([18, 18, 2]); }",
        "hull() { for (i = [0:2]) translate([i == 0 ? 0 : 1, i == 1 ? 0 : 1, i == 2 ? 0 : 1])
            cube([i == 0 ? 20 : 18, i == 1 ? 20 : 18, i == 2 ? 20 : 18]); }",
        // Two blocks with a narrow gap between them.
        "cube([20, 20, 5]); for (x = [0, 10.1]) translate([x, 0, 0]) cube([9.9, 20, 10]);",
    ] {
        let thin: Vec<_> = report(source).findings.into_iter().filter(|f| f.kind == Kind::ThinWall).collect();
        assert!(thin.is_empty(), "{source}: {thin:#?}");
    }
}

#[test]
fn spheres_have_no_thin_walls() {
    for detail in [30, 100, 200] {
        for radius in [2, 10, 50] {
            let findings = report(&format!("sphere({radius}, $fn = {detail});")).findings;
            assert!(findings.iter().all(|finding| finding.kind == Kind::Overhang), "{findings:#?}");
            assert_eq!(findings.len(), 1, "a sphere needs a support around its foot: {findings:#?}");
        }
    }
}

#[test]
fn overhangs_are_found_from_the_limit_on() {
    let steep = single(&arm(60.0));
    assert_eq!((steep.kind, steep.severity), (Kind::Overhang, Severity::Warning));
    assert!(near(steep.value, 60.0), "{steep:?}");
    assert!(near(steep.min[0], 5.0) && near(steep.max[0], 15.0), "{steep:?}");
    for angle in [40.0, 45.0] {
        assert_clean(&arm(angle));
    }
    assert_eq!(single(&arm(52.0)).severity, Severity::Note);
    let strict = Settings { angle: 35.0, ..Settings::default() };
    assert_eq!(check(&model(&arm(40.0)), &strict).findings.len(), 1);
}

#[test]
fn bridges_and_small_ledges_are_less_severe_than_free_overhangs() {
    let free = single("cube([5, 10, 20]); translate([0, 0, 20]) cube([20, 10, 5]);");
    assert_eq!((free.kind, free.severity, free.value), (Kind::Overhang, Severity::Warning, 90.0));
    let gate = "for (x = [0, 25]) translate([x, 0, 0]) cube([5, 10, 20]); translate([0, 0, 20]) cube([30, 10, 5]);";
    let bridge = single(gate);
    assert_eq!((bridge.kind, bridge.severity), (Kind::Bridge, Severity::Note));
    assert!(near(bridge.value, 20.0), "{bridge:?}");
    // The direction of the bridge does not matter.
    let turned = single(&format!("rotate(23) {{ {} }}", gate.replace("10, 20", "1, 20").replace("10, 5", "1, 5")));
    assert!(turned.kind == Kind::Bridge && (turned.value - 20.0).abs() < 0.2, "{turned:?}");
    let long = single(&gate.replace("25", "65").replace("30", "70"));
    assert_eq!((long.kind, long.severity), (Kind::Bridge, Severity::Warning));
    let ledge = single("cube([20, 20, 20]); translate([-1, 0, 20]) cube([21, 20, 5]);");
    assert_eq!((ledge.kind, ledge.severity), (Kind::Overhang, Severity::Note));
    // Horizontal holes for screws.
    assert_clean(
        "difference() { cube([20, 20, 20]); translate([10, -1, 10]) rotate([-90, 0, 0]) cylinder(h = 22, r = 2, $fn = 40); }",
    );
}

#[test]
fn spirals_are_held_at_their_foot_only() {
    let screw = |outside| {
        let blade = format!("translate([2, -1]) square([{outside}, 2]);");
        report(&format!("cylinder(r = 3, h = 40, $fn = 48); linear_extrude(40, twist = -720, slices = 200) {blade}"))
    };
    let auger = screw(12).findings.remove(0);
    assert_eq!((auger.kind, auger.severity), (Kind::Overhang, Severity::Warning));
    // The flanks of a thread rest on its core.
    assert!(screw(2).findings.is_empty());
}

#[test]
fn a_table_needs_supports() {
    let table = "for (x = [0, 95], y = [0, 95]) translate([x, y, 0]) cube([5, 5, 40]); translate([0, 0, 40]) cube([100, 100, 4]);";
    assert_eq!(single(table).severity, Severity::Warning);
    // The middle of three legs is too short.
    let legs = "for (x = [0, 20, 40]) translate([x, 0, x == 20 ? 5 : 0]) cube([5, 5, 30]); translate([0, 0, 25]) cube([45, 5, 10]);";
    let short = report(legs).findings.remove(0);
    assert!(short.message.contains("starts in the air") && short.min[2] == 5.0, "{short:?}");
}

#[test]
fn parts_and_floating_parts() {
    let two = single("cube(10); translate([20, 0, 0]) cube(5);");
    assert_eq!((two.kind, two.severity, two.value), (Kind::Parts, Severity::Note, 2.0));
    assert_eq!((two.min, two.max), ([20.0, 0.0, 0.0], [25.0, 5.0, 5.0]));
    let findings = report("cube(10); translate([20, 0, 3]) cube(5);").findings;
    let kinds: Vec<_> = findings.iter().map(|finding| (finding.kind, finding.severity, finding.value)).collect();
    assert_eq!(kinds, [(Kind::Floating, Severity::Error, 3.0), (Kind::Parts, Severity::Note, 2.0)]);
    // A model as a whole may be anywhere.
    assert_clean("translate([0, 0, 50]) cube(10);");
    // A cavity is no part, a ball inside it is.
    let hollow = "difference() { translate([0, 0, 10]) cube(20, center = true); translate([0, 0, 10]) cube(16, center = true); }";
    assert!(report(hollow).findings.iter().all(|finding| finding.kind != Kind::Parts));
    let rattle = format!("{hollow} translate([0, 0, 8]) cube(6, center = true);");
    assert!(report(&rattle).findings.iter().any(|finding| finding.kind == Kind::Parts));
    // Hinges that are printed in one go have parts that lie on others.
    let stacked = report("cube(10); translate([0, 0, 10.2]) cube(10);").findings;
    assert_eq!(stacked.iter().map(|finding| finding.kind).collect::<Vec<_>>(), [Kind::Parts]);
}

#[test]
fn overlapping_shells_of_other_programs_are_one_part() {
    let mut mesh = model("cube(10);");
    mesh.append(&model("translate([8, 2, 2]) cube([10, 0.9, 6]);"));
    mesh.append(&model("translate([9.7, 5, 0]) cube([3, 3, 10]);"));
    mesh.append(&model("translate([3, 3, 3]) cube(2);"));
    mesh.append(&model("translate([3, 3, 10]) cube(2);"));
    let findings = check(&mesh, &Settings::default()).findings;
    assert!(findings.iter().all(|finding| finding.kind == Kind::Overhang), "{findings:#?}");
}

#[test]
fn holes_in_the_surface_are_errors() {
    let mut mesh = model("cube(10);");
    let removed = mesh.triangles.pop().unwrap();
    mesh.colors.pop();
    let findings = check(&mesh, &Settings::default()).findings;
    let hole = findings.iter().find(|finding| finding.kind == Kind::Open).unwrap();
    assert_eq!((hole.severity, hole.triangles.len()), (Severity::Error, 3));
    assert!(near(hole.value, 10.0), "{hole:?}");
    mesh.triangles.push([removed[1], removed[0], removed[2]]);
    mesh.colors.push(Default::default());
    assert!(check(&mesh, &Settings::default()).has_errors());
}

#[test]
fn the_model_must_fit_on_the_bed() {
    let large = single("cube([230, 10, 10]);");
    assert!(large.message.contains("only if you turn it") && large.severity == Severity::Note, "{large:?}");
    assert_eq!(single("cube([400, 10, 10]);").severity, Severity::Error);
    assert_eq!(single("cube([10, 10, 251]);").kind, Kind::Bed);
    let narrow = Settings { bed: [300.0, 100.0, 100.0], ..Settings::default() };
    assert!(check(&model("cube([90, 290, 10]);"), &narrow).findings.is_empty());
}

#[test]
fn many_findings_are_cut_short() {
    let report = report("for (i = [1:150]) translate([i % 20 * 3, floor(i / 20) * 3, i == 1 ? 0 : 2]) cube(1);");
    assert_eq!(report.findings.iter().filter(|finding| finding.kind == Kind::Floating).count(), 100);
    assert_eq!(report.omitted, 49);
}

#[test]
fn wrong_settings_are_refused() {
    let default = Settings::default;
    assert!(default().validate().is_ok());
    for wrong in [
        Settings { nozzle: 0.0, ..default() },
        Settings { wall: Some(f64::NAN), ..default() },
        Settings { angle: 90.0, ..default() },
        Settings { bed: [220.0, -1.0, 250.0], ..default() },
    ] {
        assert!(wrong.validate().is_err(), "{wrong:?}");
    }
}

#[test]
fn nothing_and_damaged_triangles_do_no_harm() {
    assert!(check(&Mesh::default(), &Settings::default()).findings.is_empty());
    let flat = Mesh::new(vec![[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]], vec![[0, 1, 2], [2, 1, 0]]);
    check(&flat, &Settings::default());
    let infinite = Mesh::new(vec![[f64::NAN; 3], [f64::INFINITY, 0.0, 0.0], [0.0, 1.0, 0.0]], vec![[0, 1, 2]]);
    check(&infinite, &Settings::default());
}

/// Run with `cargo test --release -p scad-check -- --ignored --nocapture`.
#[test]
fn a_turned_model_can_fit_on_the_bed() {
    let turned = report("rotate(45) cube([200, 200, 10]);");
    assert_eq!(turned.findings.iter().map(|f| (f.kind, f.severity)).collect::<Vec<_>>(), [(Kind::Bed, Severity::Note)]);
}

#[test]
fn a_thin_wall_counts_more_than_a_thin_floor() {
    let tray = report("difference() { cube([30, 30, 10]); translate([0.3, 0.3, 0.1]) cube([29.4, 29.4, 10]); }");
    assert!(tray.has_errors());
}

#[test]
fn many_parts_in_rows_are_quick_and_can_be_stopped() {
    let mut mesh = Mesh::default();
    let part = model("cube([5, 0.6, 0.6]);");
    for i in 0..40_000 {
        let mut part = part.clone();
        part.vertices.iter_mut().for_each(|p| *p = [p[0], p[1] + f64::from(i % 200), p[2] + f64::from(i / 200)]);
        mesh.append(&part);
    }
    let start = std::time::Instant::now();
    assert!(!check(&mesh, &Settings::default()).findings.is_empty());
    assert!(start.elapsed().as_secs() < 20);
    assert!(scad_check::check(&mesh, &Settings::default(), &|| true).is_none());
}

#[test]
#[ignore = "slow without optimisation"]
fn large_models_take_less_than_five_seconds() {
    let noisy = "function f(x, y) = 3 * sin(x * 7) * cos(y * 5) + rands(0, 0.6, 1, x * 1000 + y)[0];
        n = 385; linear_extrude(1) square(n); translate([0, 0, 0.5]) polyhedron(
            [for (z = [0, 1], y = [0:n], x = [0:n]) [x, y, z ? 8 + f(x, y) : 0]],
            [for (y = [0:n - 1], x = [0:n - 1]) let (i = y * (n + 1) + x) each [[i, i + 1, i + n + 2, i + n + 1]],
             for (y = [0:n - 1], x = [0:n - 1]) let (i = (y + n + 1) * (n + 1) + x) each [[i, i + n + 1, i + n + 2, i + 1]],
             for (k = [0:n - 1], s = [0:3]) let (
                 m = n + 1, a = [k, k * m + n, m * m - 1 - k, (n - k) * m][s], b = [k + 1, (k + 1) * m + n, m * m - 2 - k, (n - k - 1) * m][s],
             ) [a, a + m * m, b + m * m, b]]);";
    for (name, source) in [
        ("sphere", "sphere(100, $fn = 776);"),
        ("sphere with a thin shell", "difference() { sphere(100, $fn = 560); sphere(99.7, $fn = 560); }"),
        ("rough plate", noisy),
        (
            "plate with 2500 holes",
            "difference() { cube([200, 200, 5]); for (x = [2:4:198], y = [2:4:198]) translate([x, y, -1]) cylinder(r = 1.7, h = 7, $fn = 32); }",
        ),
    ] {
        let mesh = model(source);
        let start = std::time::Instant::now();
        let report = check(&mesh, &Settings::default());
        let seconds = start.elapsed().as_secs_f64();
        println!(
            "{name}: {} triangles, {} findings, {seconds:.2} s",
            mesh.triangles.len(),
            report.findings.len() + report.omitted
        );
        assert!(seconds < 5.0);
    }
}
