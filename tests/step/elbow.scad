// volume = 20 * PI * 200 / 360 * (80 - 16 + 4 * PI) * 1.5
// faces = plane 4, cylinder 2, torus 4
rotate_extrude(angle = 200, start = 30) offset(2) translate([12, 2]) square([6, 4]);
