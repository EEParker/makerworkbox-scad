// Solids without height take part in hulls and sums, but not in other operations.
hull() { scale([1, 1, 0]) cube(); translate([0, 0, 2]) cube(); }
translate([5, 0, 0]) hull() { scale([1, 1, 0]) translate([1, 0, 0]) cube(); translate([0, 0, 2]) cube(); }
translate([10, 0, 0]) minkowski() { scale([1, 1, 0]) cube(); cube(); }
translate([15, 0, 0]) union() { scale([1, 1, 0]) cube(); translate([0, 0, 2]) cube(); }
translate([20, 0, 0]) difference() { cube(); scale([1, 1, 0]) cube(); }
