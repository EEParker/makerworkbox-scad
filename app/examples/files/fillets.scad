// A bracket for a shelf. The rounded inner corner makes it strong, and the round edges are pleasant
// to touch. It is printed lying on its side as it is here, so that the layers run around the corner.

/* [Size] */
// Length of both arms in mm
arm = 60; // [60:1:150]
width = 24; // [15:1:60]
thickness = 6; // [4:0.5:8]
// Diameter of the screws in mm
screw = 4; // [2:0.5:5]

/* [Edges] */
// Radius of the inner corner in mm
corner = 12; // [1:0.5:15]
// Radius of the upper edges in mm
edge = 1.5; // [0.2:0.1:1.5]

/* [Hidden] */
$fn = $preview ? 48 : 96;

module arms() {
    cube([arm, thickness, width]);
    cube([thickness, arm, width]);
}

// A hole through an arm that lies along X, with room for the head of the screw.
module hole(x) {
    translate([x, thickness, width / 2]) rotate([90, 0, 0]) {
        translate([0, 0, -1]) cylinder(h = thickness + 2, d = screw);
        translate([0, 0, -0.01]) cylinder(h = screw / 2, d1 = 2 * screw, d2 = screw);
    }
}

// Each call takes the solid behind it and changes the edges that the text describes.
chamfer_edges(0.4, "<Z") // Lets the first layer spread a little.
fillet_edges(edge, ">Z")
difference() {
    fillet_edges(thickness / 2.5, "|Z and convex")
    fillet_edges(corner, "concave")
    arms();

    for (x = [0.5, 0.85] * arm) {
        hole(x);
        mirror([1, -1, 0]) hole(x);
    }
}
