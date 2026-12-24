// flat = hull
// A hull is flat, but the hole in it stays round.
difference() {
    hull() {
        cylinder(h = 5, r = 10);
        translate([30, 0, 0]) cylinder(h = 5, r = 5);
    }
    translate([0, 0, -1]) cylinder(h = 7, r = 4);
}
