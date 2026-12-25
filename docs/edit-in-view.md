# Changing the model in the 3D view

The buttons beside the model write OpenSCAD code. Each operation is one step for undo (Ctrl+Z in the editor).

## Go to the code

"Find the code of a surface" shows the calls that made a clicked surface, the innermost last. Ctrl+click does the same at any time.

## The outline

The outline beside the code lists the calls that made the model. Selecting a call in one place selects it everywhere:

| Select it in | How |
| --- | --- |
| The outline | Click it, or use the arrow keys. Double-click or Enter puts the cursor into its code |
| The code | Put the cursor into it. "Show handles for the call at the cursor" in the settings turns this off |
| The view | Click it with "Move and resize parts" |

Click the eye beside an operation to hide it in the preview. Click again to restore it, or choose **Show all**. Space toggles the selected row. Editing the model or running a full render resets visibility. Model exports include all operations.

The code of the call is highlighted, and the view shows its handles and sizes. A call without any shows those of the calls around it.

- A call in a loop or a module is listed each time it runs. The cursor in the code selects the first one.
- Objects that cut others can be selected here, although the view does not show them.
- The outline has the calls of the main file, up to 3000. It follows after each run.

## Move and resize parts

1. Choose "Move and resize parts" and click a part.
2. Drag a face box to resize one dimension or a teal corner to keep proportions. For a shape with both controls, choose **Move** for arrows or **Resize** for boxes. Shift makes the steps finer, and Escape gives up. The numbers can be typed in the bar, too.
3. Watch the underlined numbers change in the editor as you drag. Release to apply the edit in one undo step, or press Escape to cancel.

The bar lists the calls around the clicked part. Choose an outer one, such as `difference`, to move everything in it.

| Part | What changes |
| --- | --- |
| `cube`, `sphere`, `cylinder`, `linear_extrude` | The numbers of the call. Sizes that were left out are added |
| `rotate` | Drag an axis ring to change the angle in degrees. A single angle turns around Z or the specified axis |
| `resize` | Change the target dimensions. Dragging a corner preserves automatic dimensions |
| `scale` | Drag a box to change its axis factor. A single factor scales all axes together |
| Any other call with a `translate([..])` around it | The numbers of that `translate` |
| Any other call | A new `translate([..])` goes before it, and before calls such as `rotate` and `color` that belong to it alone |

To rotate, select `rotate` in the code, outline, or bar. Start dragging on a ring. Move toward the pivot for 45° steps, along the ring for 5°, or beyond it for 1°. Hold Shift for 0.1°. For a ring seen edge-on, drag along its diameter.

- Formulas and names stay. The bar shows sizes that the code computes. A move along an axis with a formula gets its own `translate([..])`.
- A part of a module or a loop changes in all its copies.
- Parts from other files can't change here. The bar names the file and the line.

## Draw a sketch on a face

1. Choose "Draw a sketch on a face" and click a flat face. The view turns to look straight at it.
2. Draw a rectangle, a circle or an outline. The cursor takes round numbers, corners, and the centres of circles.
3. Type exact sizes in the bar if needed. Shapes inside others are holes.
4. Choose "Add" or "Cut" and the height or depth. The model shows the result.
5. Choose "Apply".

The code is a [sketch](sketches.md) with the sizes as `distance()` and `radius()`:

```openscad
difference() {
    cube([40, 30, 12]);
    translate([0, 0, 9]) linear_extrude(3.01) sketch() {
        point("center", [20, 15], fixed = true);
        circle("round", "center", 6);
        radius("round", 6);
    }
}
```

- What is added comes after the statement that made the face. A cut puts `difference()` around that statement, or joins the one that is there.
- A cut starts 0.01 mm above the face, so that no thin skin stays. On slanted faces, what is added starts 0.01 mm below, so that no gap stays.
- On the sides of an object, X goes to the right and Y goes up. On the top, both are those of the model.
- The place is written as numbers. It does not follow when the object changes its size.
- The view can be turned as usual when nothing is being drawn. While drawing, use the right mouse button and the wheel.

## Round and slant edges

See [Fillets](fillets.md).
