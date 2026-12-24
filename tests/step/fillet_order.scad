// The upright edges come before the foot, and the foot before the outline on top.
// faces = cylinder 24, plane 11, sphere 12, torus 4
fillet_edges(1) {
    cube([60, 40, 6]);
    translate([10, 10, 0]) cube([20, 20, 20]);
}
