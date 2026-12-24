// volume = 750 * sqrt(3) - 80 * PI
// faces = plane 8, cylinder 1
difference() {
    cylinder(h = 5, r = 10, $fn = 6);
    translate([0, 0, -1]) cylinder(h = 7, r = 4);
}
