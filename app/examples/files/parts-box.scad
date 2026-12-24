// A box with a lid that slides on. Change the values here or in the Parameters panel.

/* [Size] */
// Inside width in mm
width = 60; // [20:1:200]
// Inside depth in mm
depth = 40; // [20:1:200]
// Inside height in mm
height = 25; // [10:1:100]
wall = 1.6; // [0.8:0.4:4]

/* [Style] */
corner = 5; // [0:0.5:15]
label = "PARTS"; // 12
show = "both"; // [both:Box and lid, box:Box, lid:Lid]
color_name = "steelblue"; // [steelblue, goldenrod, tomato, slategray]

/* [Hidden] */
gap = 0.25;
$fn = $preview ? 48 : 96;

// The outline of the inside, grown by `grow`.
module outline(grow = 0) {
    offset(r = corner + grow) offset(delta = -corner) square([width, depth], center = true);
}

module box() {
    difference() {
        linear_extrude(height + wall) outline(wall);
        translate([0, 0, wall]) linear_extrude(height + 1) outline();
    }
}

module lid() {
    difference() {
        linear_extrude(wall) outline(wall);
        translate([0, 0, wall - 0.6]) linear_extrude(1)
            text(label, size = min(width / len(label), depth / 3), halign = "center", valign = "center");
    }
    translate([0, 0, -3]) linear_extrude(3) difference() {
        outline(-gap);
        outline(-gap - wall);
    }
}

if (show != "lid") color(color_name) box();
if (show == "both") color("silver") translate([0, 0, height + wall + 15]) lid();
if (show == "lid") color(color_name) translate([0, 0, wall]) rotate([180, 0, 0]) lid();

echo(str("Outside: ", width + 2 * wall, " x ", depth + 2 * wall, " x ", height + 2 * wall, " mm"));
