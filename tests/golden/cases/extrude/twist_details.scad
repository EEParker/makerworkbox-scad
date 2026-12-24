// Outlines are refined by $fa and $fs, holes and mirrored twists choose their diagonals.
module ring() difference() { square(20, center = true); circle(5, $fn = 8); }
linear_extrude(20, twist = 90, slices = 12, $fa = 1, $fs = 1) ring();
translate([40, 0]) linear_extrude(20, twist = -90, slices = 3, $fn = 30) ring();
translate([80, 0]) linear_extrude(20, twist = 90, slices = 12, $fa = 1, $fs = 1, scale = [2, 0.5]) square([10, 7]);
translate([0, 60]) linear_extrude(20, twist = 30, slices = 2, segments = 0)
    difference() { translate([-1, -1]) square(10); square(8); }
translate([40, 60]) linear_extrude(10, scale = [1, 0], slices = 2) polygon([[20, 0], [0, 10], [0, -10]]);
