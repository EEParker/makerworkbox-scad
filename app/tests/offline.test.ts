/// Builds the web app and starts it again after its server is gone.
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { chromium } from 'playwright-core';
import { expect, onTestFinished, test } from 'vitest';
import { build, preview } from 'vite';

test('the web app starts without a network after the first visit', async () => {
  const outDir = mkdtempSync(join(tmpdir(), 'makerworkbox-scad-web-'));
  // Tests run with NODE_ENV=test, which would end up in the build.
  const environment = process.env.NODE_ENV;
  process.env.NODE_ENV = 'production';
  await build({ build: { outDir, emptyOutDir: true }, logLevel: 'error' });
  process.env.NODE_ENV = environment;
  const server = await preview({ build: { outDir }, preview: { port: 0, strictPort: false }, logLevel: 'error' });
  const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL ?? 'msedge' });
  onTestFinished(() => browser.close());

  const page = await browser.newPage();
  const previewed = () => page.locator('.status [role=status]', { hasText: 'Previewed' }).waitFor({ timeout: 20_000 });
  await page.goto(server.resolvedUrls!.local[0]!);
  await previewed();
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => undefined));

  await server.close();
  await page.reload();
  await previewed();
  await page.locator('.cm-content').click();
  await page.keyboard.press('Control+A');
  await page.keyboard.insertText('cube([20, 20, 5]); translate([5, 5, 0]) linear_extrude(6) text("a");');
  await expect.poll(async () => (await page.locator('.readout output').allTextContents()).map(Number)).toEqual([20, 20, 6]);

  await page.goto(new URL('licenses.txt', page.url()).href);
  expect(await page.locator('body').innerText()).toContain('GNU Affero General Public License, version 3 or later');
});
