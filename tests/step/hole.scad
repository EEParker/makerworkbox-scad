// volume = 8000 - 320 * PI
// faces = plane 6, cylinder 1
difference() {
    cube(20);
    translate([10, 10, -2]) cylinder(h = 24, r = 4);
}
