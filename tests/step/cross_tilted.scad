// faces = cylinder 2, plane 2
difference() {
    rotate([0, 90, 0]) cylinder(h = 40, r = 5, center = true);
    rotate([0, 35, 0]) translate([0, 0.7, 0]) cylinder(h = 40, r = 3, center = true);
}
