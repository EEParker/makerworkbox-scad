// The arcs of the outline have other sides than the circles that continue them.
// faces = cylinder 4, plane 3, torus 3
fillet_edges(1.5, ">Z") fillet_edges(3, "|Z") linear_extrude(8) intersection() {
    circle(20);
    translate([-30, 0]) square(60);
}
