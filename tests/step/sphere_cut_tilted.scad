// volume = 4000 * PI / 3 - PI * 36 * 24 / 3
// faces = sphere 1, plane 1
difference() {
    sphere(10);
    rotate([25, 40, 0]) translate([-20, -20, 4]) cube(40);
}
