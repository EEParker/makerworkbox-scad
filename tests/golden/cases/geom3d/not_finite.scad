// Nothing is drawn for sizes and angles that are not finite.
cylinder(h = 1/0);
cylinder(h = 0/0, r = 2);
rotate([0, 0, 1/0]) cube();
rotate([0/0, 0, 0]) cube();
linear_extrude(1) square(1/0);
for() cube(2);
intersection_for() cube(3);
translate([5, 0, 0]) cylinder(h = "a");
