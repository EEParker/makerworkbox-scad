import type { FileData } from '../host/types.ts';

/** Libraries that can be added with one click. They come from jsDelivr's copy of GitHub. */
export const catalog = [
  { name: 'BOSL2', source: 'BelfrySCAD/BOSL2', description: 'Shapes, rounding, threads, gears and attachments' },
  { name: 'MCAD', source: 'openscad/MCAD', description: 'Parts for mechanical designs, included with OpenSCAD' },
  { name: 'NopSCADlib', source: 'nophead/NopSCADlib', description: 'Models of screws, motors, bearings and electronics' },
  { name: 'threads-scad', source: 'rcolyer/threads-scad', description: 'Fast metric threads, nuts and bolts' },
  { name: 'Round-Anything', source: 'Irev-Dev/Round-Anything', description: 'Rounded corners for polygons and extrusions' },
] as const;

const needed = /^\/(?!(examples|tests|tutorials|docs|scripts|images)\/).*\.(scad|stl|dxf|svg|ttf|otf)$/i;

export async function downloadLibrary(source: string, progress: (done: number, total: number) => void): Promise<FileData> {
  const get = async (url: string) => {
    const response = await fetch(url, { credentials: 'omit', referrerPolicy: 'no-referrer' });
    if (!response.ok) throw Error(`The library could not be downloaded (HTTP ${response.status}).`);
    return response;
  };
  const versions = (await (await get(`https://data.jsdelivr.com/v1/packages/gh/${source}/resolved`)).json()) as { version: string | null };
  const version = versions.version ?? 'HEAD';
  const listing = (await (await get(`https://data.jsdelivr.com/v1/packages/gh/${source}@${version}?structure=flat`)).json()) as {
    files: { name: string }[];
  };
  const names = listing.files.map((file) => file.name).filter((name) => needed.test(name));
  const files: FileData = {};
  let done = 0;
  const next = async () => {
    for (let name = names.pop(); name; name = names.pop()) {
      const response = await get(`https://cdn.jsdelivr.net/gh/${source}@${version}${name}`);
      files[name.slice(1)] = new Uint8Array(await response.arrayBuffer());
      progress(++done, total);
    }
  };
  const total = names.length;
  if (!total) throw Error('The library has no OpenSCAD files.');
  await Promise.all(Array.from({ length: 8 }, next));
  return files;
}
