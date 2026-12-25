# Licences

makerworkbox-scad is GPL-2.0-or-later, as OpenSCAD. The text is in [LICENSE](../LICENSE).

Built programs contain Manifold and other software under the Apache License 2.0. That licence fits version 3 of the GPL but not version 2, so distribute built programs under version 3. [licenses.txt](../app/public/licenses.txt) has its text, and the licences of all software and fonts inside. The apps show it too.

The sample projects in [app/examples](../app/examples) use [CC0 1.0](../app/examples/COPYING-CC0.txt). Parts box, Sketch with constraints, and Fillets and chamfers come from this project. The other 30 examples come from [OpenSCAD](https://github.com/openscad/openscad/tree/737235573b8d8b0adfb6144ebce3eab2b188abfb/examples). Keep the notices in each source file. The DXF drawing, surface image, and both JSON presets match the files in that collection.

The previews show the local viewport or console output. Run `node render-examples.mjs` in `app` after building the web engine to regenerate them. Opening an example from the browser copies the source, dependencies, preview, and license notice into a new project. Keep these files together when sharing a copy.
