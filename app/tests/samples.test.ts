import { readFileSync } from 'node:fs';
import { expect, test } from 'vitest';
import { examples, origin, preview } from '../src/lib/examples.ts';

test.each(examples)('$file has a preview, its dependencies and the expected license', (example) => {
  expect(preview(example)).toBeTruthy();
  const picture = readFileSync('examples/previews/' + example.file.replace(/\.scad$/, '.png'));
  expect(picture.subarray(1, 4).toString()).toBe('PNG');
  expect(picture.readUInt32BE(16)).toBe(360);
  expect(picture.readUInt32BE(20)).toBe(224);
  for (const file of [example.file, ...(example.extra ?? [])]) {
    const contents = readFileSync('examples/files/' + file);
    expect(contents.length).toBeGreaterThan(0);
    if (file.endsWith('.scad') && origin(example) === 'OpenSCAD') expect(contents.toString()).toContain('CC0 Public Domain');
  }
});
