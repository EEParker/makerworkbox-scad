// volume = PI * 5 * (100 + 50 + 25) - 45 * PI
// faces = cone 1, plane 3, cylinder 1
difference() {
    linear_extrude(15, scale = 0.5) circle(10);
    translate([0, 0, -1]) linear_extrude(4) circle(sqrt(15));
}
