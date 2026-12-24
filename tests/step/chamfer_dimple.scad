// The chamfer is measured along each face. On the sphere that is an arc of 30 degrees.
// volume = 24 * 24 * 12 - 128 / 3 * PI - PI * 2 / 3 * ((4 + 2 * PI / 3) * (4 + 2 * PI / 3) + (4 + 2 * PI / 3) * 2 * sqrt(3) + 12) + PI * (32 - 8 / 3)
// faces = cone 1, plane 6, sphere 1
chamfer_edges(2 * PI / 3, "%circle") difference() {
    cube([24, 24, 12]);
    translate([12, 12, 12]) sphere(4);
}
