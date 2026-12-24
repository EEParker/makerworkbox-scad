# Sketches

`sketch()` makes a 2D shape from points, lines, arcs and circles. You draw it roughly, and say what must hold: this edge is horizontal, this one touches that arc, these are 60 mm apart. The exact coordinates follow. OpenSCAD does not have this module.

```openscad
linear_extrude(5) sketch() {
    point("a", [0, 0], fixed = true);
    point("b", [55, 3]);
    point("c", [60, 20]);
    point("d", [0, 20]);
    line("base", "a", "b");
    line("right", "b", "c");
    line("top", "c", "d");
    line("left", "d", "a");
    circle("hole", [20, 10], r = 4);

    horizontal("base");
    vertical("right");
    parallel("top", "base");
    vertical("left");
    distance("a", "b", 60);
    distance("base", "top", 20);
    radius("hole", 4);
    distance("hole.center", "left", 25);
    distance("hole.center", "base", 10);
}
```

The result works like `square()` or `circle()`: extrude it, move it, or combine it with others.

## Drawing

| | |
| --- | --- |
| `point(name, at, fixed = false)` | `fixed = true` keeps the point where it is drawn |
| `line(name, from, to)` | |
| `arc(name, center, from, to)` | Counter-clockwise |
| `circle(name, center, r)` | `r` is only drawn. `radius()` or `diameter()` sets it |

- A name is a text without a dot. Each is used once.
- Where a point is needed, write its name or coordinates. Two parts are joined if they use the same named point, or by `coincident()`. Equal coordinates do not join them.
- `"base.start"`, `"base.end"` and `"nose.center"` are the points of a line, arc or circle.
- `construction = true` makes a line, arc or circle a help for others, which is not part of the shape.
- The closed outlines are the shape. Outlines inside others are holes. They must not touch or cross.
- Coordinates should be roughly right, because the drawing decides on which side things are.

## Constraints

| | |
| --- | --- |
| `fix(a)`, `fix(point, [x, y])` | Keeps a point or line in place, or puts a point somewhere |
| `coincident(a, b)` | Joins two points |
| `on(point, curve)` | Point on a line, arc or circle, or its continuation |
| `horizontal(line)`, `vertical(line)` | Also with two points |
| `parallel(a, b)`, `perpendicular(a, b)` | Lines |
| `tangent(a, b)` | A line and an arc or circle, or two of these |
| `equal(a, b)` | Same length or radius |
| `midpoint(point, line)` | |
| `symmetric(a, b, about)` | Two points, mirrored by a line or point |
| `distance(a, b, value)` | Points, a point and a line, or parallel lines |
| `angle(a, b, degrees)` | The corner between two lines, below 180. Without a common point, between their directions from start to end |
| `radius(name, value)`, `diameter(name, value)` | |

Sizes are above 0. The order of the calls does not matter.

## Tangent arcs

```openscad
// A slot: two lines and two half circles.
sketch($fn = 64) {
    line("low", [11, 7], [33, 6]);
    line("high", [32, 13], [12, 13]);
    arc("right", [33, 10], "low.end", "high.start");
    arc("left", [11, 9], "high.end", "low.start");
    horizontal("low");
    horizontal("high");
    tangent("low", "right");
    tangent("high", "right");
    tangent("high", "left");
    tangent("low", "left");

    fix("left.center", [12, 10]);
    radius("left", 3);
    distance("left.center", "right.center", 20);
}
```

`$fn`, `$fa` and `$fs` divide arcs as they do for `circle()`. Set them at `sketch()` or outside. Inside its braces they have no effect.

## Loops and modules

```openscad
module hole(name, x) {
    circle(name, [x, 10], r = 2);
    fix(str(name, ".center"), [x, 10]);
    diameter(name, 5);
}

sketch() {
    circle("disc", [30, 10], r = 40);
    fix("disc.center");
    radius("disc", 40);
    for (i = [0 : 3]) hole(str("hole", i), 15 * i + 7.5);
}
```

- Inside `sketch()`, only the modules above work, besides `for`, `if`, `let`, `echo`, `assert`, `children` and your own modules. Others, such as `translate()`, are errors. So is a plain `circle(r = 3)`, since a circle in a sketch needs a name.
- `*` turns a call off as usual. `%`, `#` and `!` have no effect inside the braces, which a warning says. Use `construction = true` for what does not belong to the shape.
- Outside `sketch()`, these names do not exist, and `circle()` is the ordinary one.
- Your own modules come first everywhere. If you or a library define `line()` or `circle()`, a sketch in the same file calls that. Put the sketch in a file of its own and load it with `use`.

## Messages

| | |
| --- | --- |
| The sketch lacks 2 dimensions or constraints | It is drawn anyway. The message names what can still move |
| ... repeats something that follows from ... | It is drawn. The constraint is not needed |
| ... contradicts ... | Nothing is drawn. The message is at the last of the constraints that do not go together |
| No solution was found ... | Nothing is drawn. The drawing is too far from the result, or the sizes are impossible |
| ... came out on another side than drawn | Draw it closer to the result |
| The outline is open at ... | Two ends are not joined |

A sketch can have up to 300 coordinates and radii, which are about 150 points. A large one in which everything is connected takes about half a second. The same sketch used again is not solved again.

## Export

STL, 3MF, SVG and the other formats get arcs as short lines, as with `circle()`. CSG gets the finished outline as a `polygon()`, which OpenSCAD can read. With very few segments, a hole close to a round edge can stick out of that polygon. Use a larger `$fn` then.
