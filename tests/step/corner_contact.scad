// volume = 1000
// Two blocks that touch along an edge.
linear_extrude(5) {
    square(10);
    translate([10, 10]) square(10);
}
