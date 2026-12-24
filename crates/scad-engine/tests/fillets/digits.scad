// Straight, round and free edges, turned so that every coordinate has all its digits.
rotate([31, 17, 53]) {
    fillet_edges(1.3, [[0, 0, 5], [11, 7, 8]]) difference() {
        cube([20, 16, 8]);
        translate([8, 7, -1]) cylinder(h = 10, r = 3);
    }
    translate([40, 0, 0]) chamfer_edges(0.7) {
        cube([12, 12, 4]);
        translate([3, 3, 0]) cube([5, 6, 9]);
    }
    translate([0, 40, 0]) fillet_edges(1, "concave") {
        cylinder(h = 12, r = 5);
        translate([0, 0, 6]) rotate([90, 0, 0]) cylinder(h = 8, r = 2);
    }
}
