// volume = 5 * (240 + 136 + 9 - 9 * PI / 4)
// faces = plane 8, cylinder 1
// Rounds the inner corner and leaves the others as they were.
linear_extrude(5) offset(-3) offset(3) polygon([[0, 0], [30, 0], [30, 8], [8, 8], [8, 25], [0, 25]]);
