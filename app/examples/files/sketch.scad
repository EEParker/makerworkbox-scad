// A lever for a shaft and a bolt. Its outline is drawn roughly, and the constraints say what must
// hold. No coordinate of an edge or an arc has to be calculated. Change the sizes and see.

/* [Size] */
// Distance between the holes in mm
length = 60; // [40:1:120]
// Diameter of the end at the shaft in mm
hub = 36; // [20:1:50]
// Diameter of the end at the bolt in mm
tip = 18; // [10:1:30]
thickness = 8; // [2:0.5:20]

/* [Holes] */
shaft = 14; // [4:0.5:18]
bolt = 6; // [2:0.5:8]

/* [Hidden] */
$fn = $preview ? 64 : 128;

linear_extrude(thickness) sketch() {
    // Roughly where things are. The arcs run counter-clockwise.
    point("shaft", [0, 0], fixed = true);
    point("bolt", [length, 0]);
    line("under", [0, -hub / 2], [length, -tip / 2]);
    line("over", [length, tip / 2], [0, hub / 2]);
    arc("nose", "bolt", "under.end", "over.start");
    arc("back", "shaft", "over.end", "under.start");
    circle("shaft hole", "shaft", shaft / 2);
    circle("bolt hole", "bolt", bolt / 2);

    // The edges run smoothly into the round ends.
    tangent("under", "nose");
    tangent("over", "nose");
    tangent("under", "back");
    tangent("over", "back");

    // Sizes
    horizontal("shaft", "bolt");
    distance("shaft", "bolt", length);
    diameter("back", hub);
    diameter("nose", tip);
    diameter("shaft hole", shaft);
    diameter("bolt hole", bolt);
}
