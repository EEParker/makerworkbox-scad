// volume = (8000 - 320 * PI) * 3.375
// faces = plane 6, cylinder 1
// Even scaling keeps the cylinder.
scale(1.5) mirror([1, 2, 3]) difference() {
    cube(20);
    translate([10, 10, -2]) cylinder(h = 24, r = 4);
}
