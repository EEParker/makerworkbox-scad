import { strFromU8, strToU8, unzipSync, zipSync } from 'fflate';
import type { FileData, Overrides, TextEdit } from '../host/types.ts';

const textFiles = /\.(scad|json|txt|csv|dat|svg|csg|md)$/i;

export const isText = (path: string) => textFiles.test(path);
export const isSource = (path: string) => /\.scad$/i.test(path);
export const fileName = (path: string) => path.slice(path.lastIndexOf('/') + 1);
export const encode = (text: string) => new TextEncoder().encode(text);
export const decode = (data: Uint8Array) => new TextDecoder().decode(data);
/** Keeps a byte order mark, so that positions are those in the file. */
export const decodeExactly = (data: Uint8Array) => new TextDecoder('utf-8', { ignoreBOM: true }).decode(data);

export function applyEdits(text: string, edits: TextEdit[]) {
  let end = 0;
  let result = '';
  for (const edit of edits) {
    result += text.slice(end, edit.from) + edit.text;
    end = edit.to;
  }
  return result + text.slice(end);
}

/** What is wrong with a file name, if anything. */
export function problemWithName(path: string): string | undefined {
  if (!path.trim()) return 'Enter a name.';
  if (/[<>:"|?*\\]/.test(path)) return 'A name cannot contain < > : " | ? * \\';
  if (path.split('/').some((part) => !part.trim() || part === '.' || part === '..')) return 'This is not a valid path.';
  return undefined;
}

/** A name that is not taken, by adding a number. */
export function freeName(wanted: string, taken: readonly string[]) {
  const [, stem, extension] = /^(.*?)(\.[^./]*)?$/.exec(wanted)!;
  let name = wanted;
  for (let i = 2; taken.includes(name); i++) name = `${stem} ${i}${extension ?? ''}`;
  return name;
}

export const zip = (files: FileData) => zipSync(files) as Uint8Array<ArrayBuffer>;

/** Far more than any library, so that a damaged or hostile archive cannot fill the memory. */
const MAX_UNPACKED_SIZE = 512 << 20;
const MAX_UNPACKED_FILES = 20_000;

/** The files of a ZIP archive, without folders and clutter from macOS. */
export function unzip(data: Uint8Array): FileData {
  let size = 0;
  let count = 0;
  const files = unzipSync(data, {
    filter: (file) => {
      if (file.name.endsWith('/') || /(^|\/)(__MACOSX|\.git|\.DS_Store)(\/|$)/.test(file.name)) return false;
      size += file.originalSize;
      count++;
      if (size > MAX_UNPACKED_SIZE || count > MAX_UNPACKED_FILES) throw Error('This archive is too large.');
      return true;
    },
  });
  return Object.fromEntries(Object.entries(files).map(([path, bytes]) => [path.replaceAll('\\', '/').replace(/^\/+/, ''), bytes]));
}

/** Removes a folder that contains everything, such as `BOSL2-master/`. */
export function withoutTopFolder(files: FileData): { folder: string | undefined; files: FileData } {
  const paths = Object.keys(files);
  const folder = paths[0]?.split('/')[0];
  if (!folder || !paths.every((path) => path.startsWith(folder + '/'))) return { folder: undefined, files };
  return { folder, files: Object.fromEntries(paths.map((path) => [path.slice(folder.length + 1), files[path]!])) };
}

export interface Shared {
  name: string;
  main: string;
  files: Record<string, string>;
  overrides?: Overrides;
}

const toBase64Url = (data: Uint8Array) => {
  let binary = '';
  for (const byte of data) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '');
};
const fromBase64Url = (text: string) => Uint8Array.from(atob(text.replaceAll('-', '+').replaceAll('_', '/')), (c) => c.charCodeAt(0));

/** Largest unpacked size of a shared project, so that a small link cannot fill the memory. */
const MAX_SHARED_SIZE = 4 << 20;

/** Packs text files into the part of a link after `#`, which browsers do not send to servers. */
export const packLink = (shared: Shared) => 'project=' + toBase64Url(zipSync({ p: [strToU8(JSON.stringify(shared)), { level: 9 }] }));

export function unpackLink(hash: string): Shared | undefined {
  const packed = /^#?project=([\w-]+)$/.exec(hash)?.[1];
  if (!packed) return undefined;
  const { p } = unzipSync(fromBase64Url(packed), { filter: (file) => file.name === 'p' && file.originalSize <= MAX_SHARED_SIZE });
  if (!p) throw Error('The shared project is too large.');
  const shared = JSON.parse(strFromU8(p)) as Shared;
  if (typeof shared.name !== 'string' || typeof shared.main !== 'string' || !shared.files || !(shared.main in shared.files)) {
    throw Error('The link does not contain a project.');
  }
  for (const [path, text] of Object.entries(shared.files)) {
    if (problemWithName(path) || typeof text !== 'string') throw Error('The link does not contain a project.');
  }
  return shared;
}
