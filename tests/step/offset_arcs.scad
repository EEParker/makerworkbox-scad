// volume = 5 * (36 - 4) * PI
// faces = plane 2, cylinder 2
linear_extrude(5) offset(1) difference() {
    circle(5);
    circle(3);
}
