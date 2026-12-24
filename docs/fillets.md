# Fillets and chamfers

`fillet_edges()` rounds edges of a solid, and `chamfer_edges()` cuts them off at a slant. They work on the finished solid, so also where parts were joined or cut. OpenSCAD does not have these modules.

```openscad
fillet_edges(2, "|Z")
difference() {
    cube([40, 30, 10]);
    translate([20, 15, -1]) cylinder(h = 12, d = 8);
}
```

| | |
| --- | --- |
| `fillet_edges(r, edges)` | `r` is the radius |
| `chamfer_edges(d, edges)` | `d` is the distance from the edge, measured along both faces |

Outer edges lose material. Inner ones, such as the foot of a boss, gain some.

`$fn`, `$fa` and `$fs` divide the arcs as usual, but a circle has at least 32 sides here, and a multiple of 4. This also holds for the circles in the children, except those with a `$fn` below 24: they stay polygons.

## Which edges

Without `edges`, all of them. Otherwise it is a text:

| | |
| --- | --- |
| `"\|Z"` | Straight edges along Z. Also with X or Y, as below |
| `"#Z"` | Straight edges at a right angle to Z |
| `">Z"`, `"<Z"` | The edges whose centre is highest or lowest |
| `"%line"`, `"%circle"` | Straight edges, circles and their arcs |
| `"convex"`, `"concave"` | Outer edges, inner edges |
| `"\|Z and not >X"` | `and`, `or`, `not` and brackets combine them. `not` comes first, then `and` |

Or it is a point such as `[20, 0, 10]`, or a list of points. The edge nearest to each is taken.

- Edges that continue a chosen one smoothly belong to it, such as the whole outline of a rounded plate. A corner of less than 0.1 degrees counts as smooth.
- Where faces continue each other smoothly there is no edge.
- The directions are those of the axes at the call. `rotate()` outside does not change the choice, one inside does.

Several calls work one after another:

```openscad
chamfer_edges(0.5, "<Z")
fillet_edges(1, ">Z")
fillet_edges(4, "|Z")
cube([40, 30, 10]);
```

The new round faces have at most 512 sides for a full circle.

## In the app

"Fillet or chamfer edges" beside the model writes these calls. Click edges, type the size, and the model shows the result. Apply writes the call before the statement that the edges belong to. The app chooses a text such as `"|Z"` if one means exactly the selected edges, because it still fits when sizes change. Otherwise it writes points.

Objects that share the edge are rounded together. An object that lies hidden beside the edge without touching it stays as it is, and can stick out of the rounded corner. The preview shows this. Put such objects into one `union()` first.

## Messages

All of these are errors at the call. The object is left out then, so that nothing wrong is printed.

| | |
| --- | --- |
| ... cannot use a radius of 6. The largest that fits is 4.99 | Rounded down to three digits. Fillets must leave something of each face |
| ... cannot use a radius of 6, but 4.5 fits | The search for the largest one took too long |
| ... cannot do all of these edges at once with any radius | Choose fewer edges, or use one call after another. See the limits below |
| ... finds no edge for edges = "..." | Nothing on the object fits the text |
| ... has a mistake in edges = "...". Character 4: ... | |
| ... needs a closed object, and this one has gaps | A `polyhedron()` or an imported file is not closed |
| ... cannot find the edges of this object: ... | Surfaces nearly touch or overlap, such as a hole that just misses an edge. Move them a little |

## Limits

- Each face must stay, and must not be cut in two. A fillet cannot swallow a small face or run into the next hole.
- Where an arc meets another edge at a corner, as on a half disc, round the corner first. Then the outline is smooth.
- An arc that ends at a wall may be refused, depending on the angle.
- The edge where two round parts meet works, but the edges beside such a fillet do not.
- Three chamfers at a corner of a box meet in a point.
- Objects from triangles, such as an STL file or `sphere()` inside `minkowski()`, have an edge between any two triangles that are not in a plane.

## STEP and CSG

- In [STEP files](command-line.md#step-files) fillets are true cylinders, tori and spheres, and chamfers planes and cones. Where round parts meet, they are free surfaces (B-splines). A face that cannot be made exact is flat in the file, and a warning says so.
- A STEP file is computed separately from the display. Rarely, edges that just fit there do not fit in the file. Then the export says so and writes nothing.
- CSG files contain the call with its children. OpenSCAD does not know it and ignores it with its children.
