// A groove for a ring in a turned part, from an arc that bends inwards.
// volume = PI * 100 * 20 - (2 * PI * 10 * PI * 9 / 2 - 2 * PI * 18)
// faces = plane 2, cylinder 2, torus 1
rotate_extrude() sketch($fn = 48) {
    line("low", [0, 0], [10, 0]);
    line("under", "low.end", [10, 7]);
    line("over", [10, 13], [10, 20]);
    arc("groove", [10, 10], "over.start", "under.end");
    line("top", "over.end", [0, 20]);
    line("axis", "top.end", "low.start");
    fix("low");
    fix("top");
    fix("groove.center");
    radius("groove", 3);
    vertical("under");
    vertical("over");
}
