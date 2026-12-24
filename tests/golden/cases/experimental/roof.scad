roof() square([10,6]); translate([20,0,0]) roof(method="straight") polygon([[0,0],[10,0],[10,4],[4,4],[4,10],[0,10]]); translate([40,0,0]) roof(method="voronoi") square(8);
