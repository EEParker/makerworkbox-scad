// volume = 1000 - 90 * PI + 40 * PI
// faces = plane 8, cylinder 2
color("red") difference() {
    cube(10);
    translate([5, 5, -1]) cylinder(h = 12, r = 3);
}
color("blue") translate([5, 5, 10]) translate([-5, -5, 0]) translate([20, 0, 0]) cylinder(h = 10, r = 2);
