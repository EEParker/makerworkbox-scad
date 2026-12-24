// The arcs of a sketch run smoothly into its lines.
// volume = 8 * (sqrt(3600 - 81) * 27 + 324 * PI * (90 + asin(9 / 60)) / 180 + 81 * PI * (90 - asin(9 / 60)) / 180 - 58 * PI)
// faces = plane 4, cylinder 4
linear_extrude(8) sketch() {
    point("shaft", [0, 0], fixed = true);
    point("bolt", [58, 1]);
    line("under", [0, -18], [60, -9]);
    line("over", [60, 9], [0, 18]);
    arc("nose", "bolt", "under.end", "over.start");
    arc("back", "shaft", "over.end", "under.start");
    circle("shaft hole", "shaft", 6);
    circle("bolt hole", "bolt", 3);
    tangent("under", "nose");
    tangent("over", "nose");
    tangent("under", "back");
    tangent("over", "back");
    horizontal("shaft", "bolt");
    distance("shaft", "bolt", 60);
    diameter("back", 36);
    diameter("nose", 18);
    diameter("shaft hole", 14);
    diameter("bolt hole", 6);
}
