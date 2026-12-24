// A link with a nose that touches both edges, nearly as large as shapes can be.
u = 1e8;
sketch($fn = 24) {
    point("o", [0, 0], fixed = true);
    point("a", [55, 2] * u);
    point("b", [58, 28] * u);
    point("d", [1, 18] * u);
    line("bottom", "o", "a");
    arc("nose", [57, 13] * u, "a", "b");
    line("top", "b", "d");
    line("back", "d", "o");
    circle("bore", "nose.center", r = 4 * u);
    angle("bottom", "back", 97);
    distance("nose.center", "o", 61 * u);
    vertical("back");
    distance("o", "d", 20 * u);
    radius("nose", 15 * u);
    tangent("bottom", "nose");
    tangent("top", "nose");
    radius("bore", 5 * u);
}
