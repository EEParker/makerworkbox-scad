// volume = 4000 - 250 * PI
// faces = plane 7, cylinder 1
// The hole touches a side of the plate.
difference() {
    cube([20, 20, 10]);
    translate([5, 10, -1]) cylinder(h = 12, r = 5);
}
