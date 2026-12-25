// Exercise the real updater on a disposable Windows runner, using the public GitHub feed.
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { chromium } from 'playwright-core';
import assert from 'node:assert/strict';

const { FROM, TO, RUNNER_TEMP, LOCALAPPDATA, RUNNER_KIND } = process.env;
assert.equal(RUNNER_KIND, 'github-hosted');
assert.match(FROM, /^\d+\.\d+\.\d+$/);
assert.match(TO, /^\d+\.\d+\.\d+$/);
const program = join(LOCALAPPDATA, 'makerworkbox-scad', 'makerworkbox-scad-desktop.exe');
const home = join(RUNNER_TEMP, 'upgrade-test');
const file = join(home, 'test.scad');
mkdirSync(home);
writeFileSync(file, 'cube([17,11,5]);\n');
const server = createServer().listen(0, '127.0.0.1');
await once(server, 'listening');
const { port } = server.address();
server.close();

const app = spawn(program, [file], {
  stdio: 'ignore',
  env: {
    ...process.env,
    MAKERWORKBOX_SCAD_HOME: join(RUNNER_TEMP, 'scad-settings'),
    WEBVIEW2_USER_DATA_FOLDER: join(RUNNER_TEMP, 'scad-webview'),
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=' + port,
  },
});
const exited = once(app, 'exit');
let browser;
let page;
async function connect() {
  for (let attempt = 0; attempt < 60; attempt++) {
    if (app.exitCode !== null) throw Error('Unexpected app exit: ' + app.exitCode);
    if (!browser) browser = await chromium.connectOverCDP('http://127.0.0.1:' + port, { timeout: 1500 }).catch(() => undefined);
    page = browser?.contexts()[0]?.pages()[0];
    if (page) return;
    await delay(400);
  }
  throw Error('No WebView2 window');
}
async function check() {
  await page.locator('.project-button').click();
  await page.getByRole('menuitem', { name: 'Check for updates' }).click();
}
async function notice(message) {
  await page.locator('.notice').filter({ hasText: message }).waitFor({ timeout: 25000 });
  console.log(message);
}
try {
  await connect();
  page.setDefaultTimeout(15000);
  await page.locator('.project-button').waitFor();
  await notice('Version ' + TO + ' is available');
  const editor = page.locator('.cm-content');
  await editor.click();
  await page.keyboard.press('Control+End');
  await page.keyboard.insertText('// saved before upgrade');
  await page.locator('.tab .unsaved').waitFor();
  await check();
  await notice('Save or close all changed files');
  await editor.click();
  await page.keyboard.press('Control+S');
  await page.locator('.tab .unsaved').waitFor({ state: 'detached' });
  const saved = readFileSync(file, 'utf8');
  assert.match(saved, /saved before upgrade/);
  await check();
  const dialog = page.getByRole('dialog', { name: 'Update from ' + FROM + ' to ' + TO + '?' });
  await dialog.getByRole('button', { name: 'Download and install' }).click({ timeout: 25000 });
  console.log('Accepted signed update from ' + FROM + ' to ' + TO);
  const timer = new AbortController();
  try {
    await Promise.race([
      exited,
      delay(120000, null, { signal: timer.signal }).then(() => {
        throw Error('Update did not exit');
      }),
    ]);
  } finally {
    timer.abort();
  }
  assert.equal(readFileSync(file, 'utf8'), saved);
  console.log('Original process exited with saved contents intact');
} catch (error) {
  console.error(
    await page
      ?.locator('.notice, dialog h2')
      .allTextContents()
      .catch(() => []),
  );
  throw error;
} finally {
  await browser?.close().catch(() => {});
  if (app.exitCode === null) app.kill();
}
