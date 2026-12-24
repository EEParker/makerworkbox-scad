"""Writes models as STEP files and checks them in FreeCAD.

    python tests/step.py FREECAD_PYTHON ENGINE FOLDER [OUTPUT]

FREECAD_PYTHON is `bin/python.exe` of FreeCAD. FOLDER has the .scad files. A file must open as a
valid, closed solid. Comments in a model can say what else is expected:

    // volume = 8000 - 320 * PI
    // faces = plane 6, cylinder 1

Without a volume, the solid is compared with a fine mesh of the same model, which is less precise.
"""

import json
import math
import os
import re
import struct
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

MOST = 1e-4  # The largest relative error of a volume.
MOST_OF_MESH = 0.01  # The same for a comparison with a mesh.
FINE = ["-D", "$fa=3", "-D", "$fs=0.1"]
SECONDS = 300


def inspect(files):
    """Runs inside FreeCAD's Python. Prints a line of JSON for each file."""
    # FreeCAD empties this module when it is imported, so nothing from above can be used.
    import json
    import os
    import sys
    from collections import Counter

    folder = os.path.dirname(sys.executable)
    sys.path += [folder, os.path.join(os.path.dirname(folder), "lib")]
    import FreeCAD  # noqa: F401 (Part needs it)
    import MeshPart
    import Part

    names = {
        "Plane": "plane",
        "Cylinder": "cylinder",
        "Cone": "cone",
        "Sphere": "sphere",
        "Toroid": "torus",
        "BSplineSurface": "bspline",
    }
    for file in files:
        shape = Part.Shape()
        shape.read(file)

        def mesh(deviation):
            return MeshPart.meshFromShape(
                Shape=shape, LinearDeflection=deviation, AngularDeflection=1.0, Relative=False
            ).Volume

        size = shape.BoundBox.DiagonalLength
        coarse, fine = mesh(size / 5e3), mesh(size / 2e4)
        kinds = Counter(type(face.Surface).__name__ for face in shape.Faces)
        result = {
            "valid": shape.isValid(),
            "closed": bool(shape.Shells) and all(shell.isClosed() for shell in shape.Shells),
            "solids": len(shape.Solids),
            "volume": shape.Volume,
            # The error of a mesh falls in proportion to its deviation, a quarter here.
            "meshed": fine + (fine - coarse) / 3,
            "faces": {names.get(kind, kind): count for kind, count in kinds.items()},
        }
        print(json.dumps(result), flush=True)


def stl_volume(file):
    data = open(file, "rb").read()
    total = 0
    for i in range(struct.unpack_from("<I", data, 80)[0]):
        a, b, c = (struct.unpack_from("<3f", data, 84 + 50 * i + 12 * k) for k in (1, 2, 3))
        total += sum(a[k] * (b[k - 2] * c[k - 1] - b[k - 1] * c[k - 2]) for k in range(3))
    return total / 6


def expected(source, name):
    found = re.search(rf"^// {name} = (.*)$", source, re.M)
    return found and found[1]


def check(python, engine, model, output):
    """The problems of a model and a description of its solid."""
    source = open(model, encoding="utf-8", errors="replace").read()
    step = os.path.join(output, os.path.splitext(os.path.basename(model))[0] + ".step")
    if os.path.exists(step):
        os.remove(step)
    volume = expected(source, "volume")
    options = [engine, "-q", *([] if volume else FINE)]
    run = subprocess.run([*options, "-o", step, model], capture_output=True, text=True, timeout=SECONDS)
    if not os.path.exists(step):
        return ["no file: " + (run.stderr.strip().splitlines() or ["?"])[-1]], ""
    seen = subprocess.run([python, __file__, "--inspect", step], capture_output=True, text=True, timeout=SECONDS)
    lines = [line for line in seen.stdout.splitlines() if line.startswith("{")]
    if not lines:
        return ["FreeCAD cannot read the file: " + seen.stderr.strip()[-200:]], ""
    solid = json.loads(lines[-1])

    problems = [name for name in ("valid", "closed", "solids") if not solid[name]]
    problems = [f"not {name}" if name != "solids" else "no solid" for name in problems]
    most = MOST
    if volume:
        volume = eval(volume, {"PI": math.pi, "sqrt": math.sqrt, "asin": lambda x: math.degrees(math.asin(x))})
    else:
        stl = step[:-5] + ".stl"
        subprocess.run([*options, "--export-format=binstl", "-o", stl, model], capture_output=True, timeout=SECONDS)
        volume, most = stl_volume(stl), MOST_OF_MESH
    # FreeCAD's own volume can be off for faces with many curved edges, so its mesh counts too.
    errors = [abs(solid[measure] / volume - 1) for measure in ("volume", "meshed")]
    if min(errors) > most:
        problems.append(f"the volume is {solid['volume']:.6g} instead of {volume:.6g}")
    faces = expected(source, "faces")
    if faces and dict((kind, int(count)) for kind, count in (part.split() for part in faces.split(", "))) != solid["faces"]:
        problems.append("expected " + faces)
    kinds = ", ".join(f"{kind} {count}" for kind, count in sorted(solid["faces"].items()))
    return problems, f"{solid['solids']} solid, error {errors[0]:.1e} meshed {errors[1]:.1e}, {kinds}"


def main():
    if len(sys.argv) not in (4, 5):
        sys.exit(__doc__)
    python, engine = (os.path.abspath(path) for path in sys.argv[1:3])
    folder = sys.argv[3]
    output = sys.argv[4] if len(sys.argv) > 4 else os.path.join("target", "step")
    os.makedirs(output, exist_ok=True)
    models = sorted(os.path.join(folder, name) for name in os.listdir(folder) if name.endswith(".scad"))
    if not models:
        sys.exit(f"No models in {folder}")
    failed = 0
    with ThreadPoolExecutor(6) as pool:
        results = pool.map(lambda model: check(python, engine, model, output), models)
        for model, (problems, solid) in zip(models, results):
            failed += bool(problems)
            print(f"{'FAIL' if problems else 'ok  '} {os.path.basename(model):26} {solid} {'; '.join(problems)}")
    print(f"{len(models) - failed} of {len(models)} models are right")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--inspect"]:
        inspect(sys.argv[2:])
    else:
        main()
