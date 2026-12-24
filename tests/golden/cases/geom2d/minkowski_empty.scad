minkowski() { square(1); circle(r = 0); }
minkowski() { square(2); group(); }
translate([5, 0]) minkowski() { square(3); circle(1, $fn = 8); }
