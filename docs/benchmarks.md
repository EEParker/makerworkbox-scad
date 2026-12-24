# Benchmarks

Measured on 24 December 2026, shortly before the first public version. The numbers are from one PC. Run your own models before you rely on them.

## Speed in the browser, against NeoSCAD 0.7.1

Both engines in Chrome 159 on a Ryzen 9 7900X3D, each in its own worker, one at a time. Time from source text to a binary STL file, in a fresh engine that had loaded fonts and `BOSL2/std.scad`. Best of 3, or of 2 for the metaballs and the tree. Both got the same copy of BOSL2.

| Model | makerworkbox-scad, ms | NeoSCAD, ms | NeoSCAD / makerworkbox-scad |
| --- | ---: | ---: | ---: |
| OpenSCAD's CSG example | 14 | 25 | 1.8 |
| Twisted extrusion, 400 slices | 25 | 117 | 4.7 |
| 30 lines of text | 136 | 885 | 6.5 |
| 800 rotated cubes | 146 | 208 | 1.4 |
| STL import with two cuts | 115 | 211 | 1.8 |
| Menger sponge, level 3 | 364 | 465 | 1.3 |
| Evaluation only | 201 | 182 | 0.9 |
| BOSL2 helical gear | 69 | 126 | 1.8 |
| BOSL2 block with cylinder | 67 | 109 | 1.6 |
| Minkowski, convex | 14 | 11 | 0.8 |
| **Minkowski, L shape** | **62** | **24** | **0.4** |
| Cube minus 125 spheres | 549 | 1157 | 2.1 |
| BOSL2 screws | 447 | 720 | 1.6 |
| BOSL2 metaballs | 2883 | 2321 | 0.8 |
| BOSL2 spring | 643 | 873 | 1.4 |
| Gridfinity bin of MakerWorkbox | 100 | 206 | 2.1 |
| **BOSL2 fractal tree** (later run) | **4598** | **3103** | **0.7** |

Geometric mean of the ratios: 1.48 times as fast as NeoSCAD.

The row of the tree is from a later run on the same day. Both engines were faster in that run than in the first one, so compare its ratio with the other rows, not its times.

| | makerworkbox-scad | NeoSCAD |
| --- | ---: | ---: |
| Engine start to first model | 36 ms | 104 ms |
| Engine download, gzip | 1.9 MB | 3.0 MB |
| Edit: CSG example, one object moved | 1.0 ms | 3.6 ms |
| Edit: BOSL2 block, other height | 49 ms | 68 ms |
| Edit: cube beside the 125 spheres | 90 ms | 317 ms |
| Edit: cube beside the 30 lines of text | 97 ms | 348 ms |

The native programs have not been compared with each other.

## Correctness

77 golden cases of this repository were judged by ECHO lines, volume and size as OpenSCAD 2026.06.04 gives them: NeoSCAD matched 74, makerworkbox-scad 67. This was not repeated. Some of the differences are deliberate or come from the way of exporting. NeoSCAD follows a later nightly.

NeoSCAD states that it passes 1773 regression tests of OpenSCAD and gives the same ECHO output for 3569 BOSL2 files. makerworkbox-scad runs 562 of OpenSCAD's test models, and all 1046 tests of BOSL2. [Testing](testing.md) says how.

NeoSCAD is GPL-2.0-or-later. It was run through its published npm package. None of its code is in this repository.
