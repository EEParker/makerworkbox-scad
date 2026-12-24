// volume = PI * 4 * (64 + 28 + 12.25) - 48 * PI
// faces = cone 1, cylinder 1, plane 2
difference() {
    cylinder(h = 12, r1 = 8, r2 = 3.5);
    translate([0, 0, -4]) cylinder(h = 20, r = 2);
}
