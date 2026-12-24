// flat = A tube of rotate_extrude
// Of a tube that crosses the axis only a part has a form in STEP files.
rotate_extrude() intersection() {
    translate([3, 0]) circle(5);
    translate([0, -9]) square(18);
}
