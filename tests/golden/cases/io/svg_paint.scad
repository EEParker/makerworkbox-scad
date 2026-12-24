// OpenSCAD fills closed outlines and draws open ones as lines, whatever the paint says.
import("paint.svg");
translate([200, 0]) import("paint.svg", id = "hidden");
