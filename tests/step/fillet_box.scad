// volume = 26 * 16 * 6 + 4 * (26 * 16 + 16 * 6 + 6 * 26) + 4 * PI * (26 + 16 + 6) + 32 / 3 * PI
// faces = cylinder 12, plane 6, sphere 8
rotate([31, 17, 53]) fillet_edges(2) cube([30, 20, 10]);
