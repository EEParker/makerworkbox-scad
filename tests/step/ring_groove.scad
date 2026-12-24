// volume = 3000 * PI - 4 * PI * PI * (10 - 8 / (3 * PI))
// faces = cylinder 2, plane 2, torus 1
// A shaft with a groove for a sealing ring.
difference() {
    cylinder(h = 30, r = 10);
    translate([0, 0, 15]) rotate_extrude() translate([10, 0]) circle(2);
}
