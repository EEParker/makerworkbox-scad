// volume = 2 * PI * 4 * 4 * (30 - 4) / 3
// faces = sphere 2
intersection() {
    translate([0, 0, 6]) sphere(10);
    translate([0, 0, -6]) sphere(10);
}
