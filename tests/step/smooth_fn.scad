// A large $fn asks for a round object, a small one for a polygon.
// volume = PI * 100 * 10 - 6 * 16 * sqrt(3) / 4 * 10
// faces = plane 8, cylinder 1
$fn = 64;
difference() {
    cylinder(h = 10, r = 10);
    translate([0, 0, -1]) cylinder(h = 12, r = 4, $fn = 6);
}
