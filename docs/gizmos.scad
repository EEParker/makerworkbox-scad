// Select rotate, scale, resize or translate in the Outline.
// Click an eye beside a cutter to see how it changes the part.
rotate([0, 0, 0])
scale([1, 1, 1])
resize([64, 24, 12])
translate([0, 0, 0])
color("Tomato")
difference() {
    hull() {
        for (x = [-20, 20])
            translate([x, 0, 0])
                cylinder(h = 12, r = 12, center = true, $fn = 64);
    }
    for (x = [-20, 20])
        translate([x, 0, 0])
            cylinder(h = 16, r = 4, center = true, $fn = 48);
    translate([5, 10, 0])
        cube([12, 12, 16], center = true);
}
