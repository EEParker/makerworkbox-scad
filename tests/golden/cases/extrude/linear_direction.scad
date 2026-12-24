linear_extrude(height = 2, v = [0, 0, -1]) square();
translate([5, 0]) linear_extrude(height = 2, v = [1, 0, 1]) square();
translate([10, 0]) linear_extrude(height = 2, v = [0, 0, -1], center = true) square();
translate([15, 0]) linear_extrude(height = 2, v = [0, 0, 0]) square();
translate([20, 0]) linear_extrude(v = [0, 0, 3]) square();
