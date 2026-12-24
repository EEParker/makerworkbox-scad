// faces = plane 6, sphere 1, torus 1
fillet_edges(0.8, "%circle") difference() {
    cube([24, 24, 12]);
    translate([12, 12, 12]) sphere(4);
}
