// The edges of both boxes lose their chamfers. The foot gets one around the outline of the boss, which
// has eight corners by then.
// volume = 40 * 36 * 13 + 5 * 8 * 13 - 0.32 * 89 + 0.384 - 0.08 * 78 + 0.192 + (22.8 + 1.6 * sqrt(2)) * 0.08 + 8 * (sqrt(2) - 1) * 0.064 / 3
// faces = plane 39
chamfer_edges(0.4) {
    cube([40, 36, 13]);
    translate([29, 10, 9]) cube([5, 8, 17]);
}
