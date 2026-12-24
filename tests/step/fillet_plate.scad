// The rounded box, without the hole and what the fillets take from its rims. By Pappus, that is the
// area between a corner and an arc on its way around the axis.
// volume = 27 * 27 * 7 + 3 * (27 * 27 + 2 * 27 * 7) + PI * 2.25 * 61 + 4.5 * PI - 360 * PI - 4 * PI * (13.5 * (1 - PI / 4) + 2.8125 - 0.84375 * PI)
// faces = cylinder 13, plane 6, sphere 8, torus 2
fillet_edges(1.5) difference() {
    cube([30, 30, 10]);
    translate([15, 15, -1]) cylinder(h = 12, r = 6);
}
