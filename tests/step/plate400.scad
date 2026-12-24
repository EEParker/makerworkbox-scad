// volume = 200000 - 18000 * PI
// faces = plane 6, cylinder 400
difference() {
    cube([200, 200, 5]);
    for (x = [0 : 19], y = [0 : 19]) translate([5 + 10 * x, 5 + 10 * y, -1]) cylinder(h = 7, r = 3);
}
