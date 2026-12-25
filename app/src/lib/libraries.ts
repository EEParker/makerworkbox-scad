import { problemWithName } from './files.ts';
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

const get = async (url: string, signal?: AbortSignal) => {
  const response = await fetch(url, { signal, credentials: 'omit', referrerPolicy: 'no-referrer' });
  if (!response.ok) throw Error(`The library could not be downloaded (HTTP ${response.status}).`);
  return response;
};

export async function downloadLibrary(source: string, progress: (done: number, total: number) => void): Promise<FileData> {
  const versions = (await (await get(`https://data.jsdelivr.com/v1/packages/gh/${source}/resolved`)).json()) as { version: string | null };
  const version = versions.version ?? 'HEAD';
  const listing = (await (await get(`https://data.jsdelivr.com/v1/packages/gh/${source}@${version}?structure=flat`)).json()) as {
    files: { name: string }[];
  };
  const names = listing.files.map((file) => file.name).filter((name) => needed.test(name));
  return fetchFiles(names, (name) => `https://cdn.jsdelivr.net/gh/${source}@${version}${name}`, progress);
}

export function githubSource(input: string) {
  const match = /^(?:https:\/\/github\.com\/)?([\w-]+)\/([\w.-]+?)(?:\.git)?\/?$/i.exec(input.trim());
  if (!match || /^\.+$/.test(match[2]!)) throw Error('Enter a public GitHub repository URL or owner/repository.');
  return { source: match[1] + '/' + match[2], name: match[2]! };
}

export async function downloadGithub(input: string, revision: string, progress: (done: number, total: number) => void) {
  const { source } = githubSource(input);
  const ref = revision.trim() || 'HEAD';
  if (/^(\.|\.\.)$/.test(ref)) throw Error('Enter a branch, tag, or commit.');
  const api = `https://api.github.com/repos/${source}`;
  const { sha } = await (await get(`${api}/commits/${encodeURIComponent(ref)}`)).json();
  if (!/^[0-9a-f]{40}$/.test(sha)) throw Error('GitHub could not resolve this revision.');
  const listing: { truncated: boolean; tree: { path: string; type: string; mode: string; size: number }[] } = await (
    await get(`${api}/git/trees/${sha}?recursive=1`)
  ).json();
  if (listing.truncated) throw Error('This repository is too large. Import the library from a ZIP file.');
  const names: string[] = [];
  const seen = new Set<string>();
  let bytes = 0;
  for (const { path, type, mode, size } of listing.tree) {
    if (type !== 'blob' || !mode.startsWith('100') || !/\.(scad|stl|dxf|svg|ttf|otf)$/i.test(path)) continue;
    if (problemWithName(path) || seen.has(path.toLowerCase()) || /[. ]\//.test(path))
      throw Error(`Unsupported or duplicate file path: ${path}`);
    seen.add(path.toLowerCase());
    names.push('/' + path);
    bytes += size;
  }
  if (!names.some((name) => /\.scad$/i.test(name))) throw Error('The repository has no OpenSCAD files.');
  if (bytes > 100 * 1024 * 1024 || names.length > 2000)
    throw Error('This library exceeds 100 MB or 2,000 files. Import a smaller ZIP file.');
  return fetchFiles(
    names,
    (name) => `https://raw.githubusercontent.com/${source}/${sha}${name.split('/').map(encodeURIComponent).join('/')}`,
    progress,
  );
}

async function fetchFiles(names: string[], url: (name: string) => string, progress: (done: number, total: number) => void) {
  const files: FileData = {};
  const controller = new AbortController();
  let done = 0;
  const next = async () => {
    for (let name = names.pop(); name; name = names.pop()) {
      const response = await get(url(name), controller.signal);
      files[name.slice(1)] = new Uint8Array(await response.arrayBuffer());
      if (controller.signal.aborted) return;
      progress(++done, total);
    }
  };
  const total = names.length;
  if (!total) throw Error('The library has no OpenSCAD files.');
  try {
    await Promise.all(Array.from({ length: 8 }, next));
  } finally {
    controller.abort();
  }
  return files;
}
