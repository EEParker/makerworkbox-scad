// The edge where the cylinders meet is no circle.
// faces = bspline 2, cylinder 2, plane 3
fillet_edges(1.5, "concave") {
    cylinder(h = 40, r = 10);
    translate([0, 0, 20]) rotate([90, 0, 0]) cylinder(h = 25, r = 6);
}
