// volume = 5 * (200 + 25 * PI)
// faces = plane 4, cylinder 2
linear_extrude(5) {
    translate([0, -5]) square([20, 10]);
    circle(5);
    translate([20, 0]) circle(5);
}
