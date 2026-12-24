// volume = 8000 - 24 * 48 * sqrt(3) / 2 * 20 / 24
// faces = plane 12
// $fn asks for a hexagonal hole.
difference() {
    cube(20);
    translate([10, 10, -2]) cylinder(h = 24, r = 4, $fn = 6);
}
