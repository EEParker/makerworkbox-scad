// volume = 6 * (1200 - 64 + 16 * PI - 25 * PI)
// faces = plane 6, cylinder 5
rotate([33, 21, 77]) linear_extrude(6) difference() {
    translate([4, 4]) offset(4) square([32, 22]);
    translate([20, 15]) circle(5);
}
