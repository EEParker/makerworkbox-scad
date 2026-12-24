import type { FileData } from '../host/types.ts';

const urls = import.meta.glob<string>('../../examples/files/*', { query: '?url', import: 'default', eager: true });
const url = (name: string) => urls[`../../examples/files/${name}`]!;

export interface Example {
  file: string;
  title: string;
  group: string;
  /** Files that the example needs besides its own. */
  extra?: string[];
}

export const starter: Example = { file: 'parts-box.scad', title: 'Parts box', group: 'Start here' };

/** Everything but the starter, the sketch and the fillets comes with OpenSCAD and is in the public domain (CC0). */
export const examples: Example[] = [
  starter,
  { file: 'CSG.scad', title: 'Combine shapes', group: 'Basics' },
  { file: 'CSG-modules.scad', title: 'Modules', group: 'Basics' },
  { file: 'linear_extrude.scad', title: 'Linear extrude', group: 'Basics' },
  { file: 'rotate_extrude.scad', title: 'Rotate extrude', group: 'Basics' },
  { file: 'hull.scad', title: 'Hull', group: 'Basics' },
  { file: 'offset.scad', title: 'Offset', group: 'Basics' },
  { file: 'LetterBlock.scad', title: 'Letter block', group: 'Basics' },
  { file: 'sketch.scad', title: 'Sketch with constraints', group: 'Basics' },
  { file: 'fillets.scad', title: 'Fillets and chamfers', group: 'Basics' },
  { file: 'text_on_cube.scad', title: 'Text on a cube', group: 'Basics' },
  { file: 'logo.scad', title: 'Logo', group: 'Basics' },
  { file: 'logo_and_text.scad', title: 'Logo with text', group: 'Basics', extra: ['logo.scad'] },
  { file: 'candleStand.scad', title: 'Candle stand', group: 'With parameters', extra: ['candleStand.json'] },
  { file: 'sign.scad', title: 'Sign', group: 'With parameters', extra: ['sign.json'] },
  { file: 'functions.scad', title: 'Functions', group: 'Programming' },
  { file: 'recursion.scad', title: 'Recursion', group: 'Programming' },
  { file: 'list_comprehensions.scad', title: 'List comprehensions', group: 'Programming' },
  { file: 'polygon_areas.scad', title: 'Polygon areas', group: 'Programming' },
  { file: 'echo.scad', title: 'Echo', group: 'Programming' },
  { file: 'assert.scad', title: 'Assert', group: 'Programming' },
  { file: 'children.scad', title: 'Children', group: 'Programming' },
  { file: 'children_indexed.scad', title: 'Children by index', group: 'Programming' },
  { file: 'module_recursion.scad', title: 'Recursive tree', group: 'Programming' },
  { file: 'animation.scad', title: 'Animation', group: 'More' },
  { file: 'GEB.scad', title: 'Gödel, Escher, Bach', group: 'More' },
  { file: 'surface_image.scad', title: 'Surface from an image', group: 'More', extra: ['surface_image.png'] },
  { file: 'example009.scad', title: 'Fan from a drawing', group: 'More', extra: ['example009.dxf'] },
  { file: 'example017.scad', title: 'Laser-cut box', group: 'More' },
  { file: 'example020.scad', title: 'Screw, nut and spring', group: 'More' },
  { file: 'example006.scad', title: 'Rounded dice', group: 'More' },
  { file: 'example021.scad', title: 'Projection', group: 'More' },
  { file: 'example024.scad', title: 'Menger sponge', group: 'More' },
];

export async function loadExample(example: Example): Promise<FileData> {
  const load = async (name: string): Promise<[string, Uint8Array]> => {
    const response = await fetch(url(name));
    if (!response.ok) throw Error(`Could not load the example (HTTP ${response.status}).`);
    return [name, new Uint8Array(await response.arrayBuffer())];
  };
  return Object.fromEntries(await Promise.all([example.file, ...(example.extra ?? [])].map(load)));
}
