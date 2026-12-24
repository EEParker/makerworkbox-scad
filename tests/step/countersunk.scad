// volume = 4500 - 162 * PI
// faces = plane 6, cylinder 4, cone 4
difference() {
    cube([30, 30, 5]);
    for (x = [7.5, 22.5], y = [7.5, 22.5]) translate([x, y, 0]) {
        translate([0, 0, -1]) cylinder(h = 7, r = 2.25);
        translate([0, 0, 0.5]) cylinder(h = 4.51, r1 = 0, r2 = 4.51);
    }
}
