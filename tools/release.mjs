// Run from the repository root. Only the signing phase needs private credentials.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, copyFileSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { parseArgs } from 'node:util';

const {
  positionals: [phase, target],
} = parseArgs({ allowPositionals: true });
const read = (file) => readFileSync(file, 'utf8').trim();
const { version } = JSON.parse(read('app/package.json'));
const tag = 'v' + version;
const repository = 'MakerWorkbox/makerworkbox-scad';
const config = JSON.parse(read('desktop/tauri.conf.json'));
const releases = 'https://github.com/' + repository + '/releases';
if (
  !/^\d+\.\d+\.\d+$/.test(version) ||
  !read('Cargo.toml').includes('version = "' + version + '"') ||
  config.plugins.updater.endpoints[0] !== releases + '/latest/download/latest.json' ||
  !config.plugins.updater.requireSignedVersion
)
  throw Error('Check version and updater configuration');
if (
  process.env.GITHUB_ACTIONS &&
  ((process.env.GITHUB_REF !== 'refs/tags/' + tag && !(phase === 'stage' && process.env.GITHUB_REF === 'refs/heads/release/' + version)) ||
    process.env.GITHUB_REPOSITORY !== repository)
)
  throw Error('Unexpected release tag or repository');

const targets = {
  'windows-x86_64': ['-setup.exe'],
  'linux-x86_64': ['.AppImage'],
  'darwin-aarch64': ['.app.tar.gz', '.dmg'],
  'darwin-x86_64': ['.app.tar.gz', '.dmg'],
};
const folder = 'target/desktop-' + tag;
const asset = (platform, extension) => 'makerworkbox-scad-' + version + '-' + platform + extension;
const names = Object.entries(targets).flatMap(([platform, extensions]) => extensions.map((ext) => asset(platform, ext)));
const path = (name) => join(folder, name);
const run = (command, args) => execFileSync(command, args, { stdio: 'inherit', timeout: command === 'cargo' ? 600000 : 120000 });
function bundle(dir, suffix) {
  const source = join('target/release/bundle', dir);
  const matches = readdirSync(source).filter((file) => file.endsWith(suffix) && (suffix === '.app' || file.includes('_' + version + '_')));
  if (matches.length !== 1) throw Error('Expected one ' + suffix + ' in ' + source);
  return join(source, matches[0]);
}

if (phase === 'stage') {
  const expected =
    { win32: 'windows', linux: 'linux', darwin: 'darwin' }[process.platform] + '-' + { x64: 'x86_64', arm64: 'aarch64' }[process.arch];
  if (target !== expected || !Object.hasOwn(targets, target)) throw Error('Wrong build host for ' + target);
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, 'folder=' + folder + '\n');
  mkdirSync(folder, { recursive: true });
  const output = (extension) => path(asset(target, extension));
  if (target.startsWith('darwin')) {
    const app = bundle('macos', '.app');
    run('codesign', ['--verify', '--deep', '--strict', app]);
    process.env.COPYFILE_DISABLE = '1';
    run('tar', ['-czf', output('.app.tar.gz'), '-C', 'target/release/bundle/macos', basename(app)]);
    copyFileSync(bundle('dmg', '.dmg'), output('.dmg'));
  } else if (target.startsWith('windows')) {
    copyFileSync(bundle('nsis', '-setup.exe'), output('-setup.exe'));
  } else {
    copyFileSync(bundle('appimage', '.AppImage'), output('.AppImage'));
  }
} else if (phase === 'sign') {
  if (!process.env.TAURI_SIGNING_PRIVATE_KEY || !process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD) throw Error('Missing signing credentials');
  if (target && (!Object.hasOwn(targets, target) || process.env.GITHUB_ACTIONS)) throw Error('Invalid partial signing request');
  for (const name of target ? targets[target].map((ext) => asset(target, ext)) : names) {
    if (!statSync(path(name)).size) throw Error('Empty artifact ' + name);
    run(process.execPath, ['app/node_modules/@tauri-apps/cli/tauri.js', 'signer', 'sign', '--app-version', version, path(name)]);
  }
} else if (phase === 'assemble') {
  const files = names.flatMap((name) => [name, name + '.sig']);
  if (readdirSync(folder).some((name) => !files.includes(name))) throw Error('Unexpected release file');
  run('cargo', ['run', '--locked', '-p', 'verify-update', '--', ...names.map(path)]);
  const platforms = {};
  for (const [platform, [extension]] of Object.entries(targets)) {
    const name = asset(platform, extension);
    platforms[platform] = {
      signature: read(path(name + '.sig')),
      url: releases + '/download/' + tag + '/' + name,
    };
  }
  const notes = read('docs/releases/' + tag + '.md');
  writeFileSync(path('latest.json'), JSON.stringify({ version, notes, pub_date: new Date().toISOString(), platforms }, null, 2) + '\n');
  const sums = [...files, 'latest.json'].sort().map(
    (name) =>
      createHash('sha256')
        .update(readFileSync(path(name)))
        .digest('hex') +
      '  ' +
      name,
  );
  writeFileSync(path('SHA256SUMS'), sums.join('\n') + '\n');
} else throw Error('Expected stage, sign or assemble');
