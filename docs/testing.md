# Testing

Run these in PowerShell from the root of the repository. `. .\tools\env.ps1` first puts the C++ tools on the path, and `cargo build --release` makes the program that some of them need. The Python scripts need Python 3.11.

| What | Command |
| --- | --- |
| Rust | `cargo test --workspace` |
| Print check of large models | `cargo test --release -p scad-check -- --ignored --nocapture` |
| Same results as OpenSCAD | `node tests/golden/golden.mjs run tests/golden/cases target/golden --engine target/release/makerworkbox-scad.exe`, then `node tests/golden/golden.mjs compare tests/golden/expected target/golden` |
| Formatter with BOSL2 | `$env:BOSL2_DIR = "D:\path\to\BOSL2"`, then `cargo test -p scad-format -- --nocapture` |
| BOSL2's own tests | `git clone --depth 1 https://github.com/BelfrySCAD/BOSL2 target/BOSL2`, then `python tests/bosl2.py target/BOSL2 target/release/makerworkbox-scad.exe` |
| STEP files in FreeCAD | `python tests/step.py FREECAD_PYTHON target/release/makerworkbox-scad.exe tests/step`, where FREECAD_PYTHON is `bin\python.exe` of FreeCAD |
| WebAssembly | `.\tools\build-wasm.ps1`, then `npm test` in `wasm` |
| Web app | `npx vitest run tests/browser.test.ts tests/offline.test.ts` in `app` |
| Desktop app | `npm run desktop -- build --no-bundle`, then `npx vitest run tests/desktop.test.ts`, both in `app` |
| Damaged input | `cargo run --release -p scad-engine --example fuzz -- tests/golden/cases 100 1` |

The tests of the apps drive an installed Chrome or Edge, and the WebView2 of the desktop app.

## Golden cases

`tests/golden/expected` holds the output of OpenSCAD 2026.06.04 for the cases: the console, and where there is one, the CSG tree and a summary of the mesh. The comparison does not pass completely. These differences are accepted:

- Not implemented: `roof()`, lazy unions, swizzling of vectors, `fragments()`, the `style` of a sphere.
- `-0` is not printed in matrices.
- `rands` with a seed that is not an integer gives other numbers.
- Some warnings are additional.
- A font that is missing is replaced by Liberation Sans.
- `minkowski` of solids is exact here. OpenSCAD 2026.06.04 can be off by up to 3 %, for example with a cube and a sphere.
- Faces of a polyhedron that are not flat may be split along the other diagonal.
- Faces of a polyhedron that point in different directions are turned to agree. OpenSCAD drops such an object from a union.
- Numbers too large for a float are `inf`. OpenSCAD drops them from the program.
- `hull` and `minkowski` drop colours. Faces that a cut makes get the colour of the body.

Record new cases with the reference engine, never with this one.

## STEP files

The models in `tests/step` say in comments which volume, faces and warnings they should have. `cargo test` compares them with what `meshbrep` rebuilt, `tests/step.py` with what FreeCAD reads. The script takes any folder of models. Without such comments it compares the volume with that of the mesh.

FreeCAD's own volume can be wrong for faces with many curved edges. The script also measures a mesh that FreeCAD makes of the solid, and one of the two has to be right.

Of the examples of the app, `GEB.scad` has no STEP file, because the outline of a plate touches itself.

## OpenSCAD's own test models

`golden.mjs` also runs the models in `tests/data/scad` of OpenSCAD's source. Record them with the reference engine first, then run and compare them like the golden cases. Imports leave the folder of the model, so the WebAssembly build of OpenSCAD needs all of `tests/data`. Give it `--timeout 5`, because some models are meant to run into limits.

## Evaluator reference

The programs in `crates/scad-eval/tests/reference` have recorded output too. `node tools/record.mjs FOLDER` records it again, where FOLDER holds `openscad.js` and `openscad.wasm`.

## Fuzzing

The fuzzer changes the files of a folder at random and runs them, with the number of seconds and a seed. It writes what crashes, or takes more than 20 seconds, to `target/fuzz`.
