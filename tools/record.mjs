// Records reference output for the evaluator tests.
//
//   node tools/record.mjs <engine dir>
import { spawnSync } from 'node:child_process';
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const folder = path.join(root, 'crates/scad-eval/tests/reference');
const names = readdirSync(folder).filter(name => name.endsWith('.scad') && name !== 'lib.scad');
const files = names.map(name => path.join(folder, name));
const run = spawnSync(process.execPath, [path.join(root, 'tools/reference.mjs'), process.argv[2], 'csg', ...files], {
  stdio: 'inherit',
  timeout: 300_000,
});
if (run.status !== 0) process.exit(1);

// Drop what depends on the machine: the mount point, file times and a startup notice.
for (const file of files) {
  for (const extension of ['log', 'csg']) {
    const target = file.replace(/scad$/, extension);
    const text = readFileSync(target, 'utf8')
      .replace(/^Could not initialize localization.*\n/m, '')
      .replaceAll('/work/', '')
      .replace(/, timestamp = \d+/g, '');
    writeFileSync(target, text);
  }
}
