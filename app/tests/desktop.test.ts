/// Drives the built desktop app. Skipped until `npm run desktop build -- --no-bundle` made it.
import { type ChildProcess, spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { createServer, type AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { type Browser, type Page, chromium } from 'playwright-core';
import { afterAll, beforeAll, describe, expect, test, vi } from 'vitest';

const program = resolve('../target/release/makerworkbox-scad-desktop.exe');

const freePort = () =>
  new Promise<number>((done) => {
    const server = createServer().listen(0, () => {
      const { port } = server.address() as AddressInfo;
      server.close(() => done(port));
    });
  });

// The window is reached through the debugging port of WebView2, which only Windows has.
describe.skipIf(process.platform !== 'win32' || !existsSync(program))('desktop app', () => {
  // The app's own settings and projects of the user stay out of this.
  const home = mkdtempSync(join(tmpdir(), 'makerworkbox-scad-'));
  const folder = join(home, 'bracket');
  let app: ChildProcess;
  let browser: Browser;
  let page: Page;

  const size = async () => (await page.locator('.readout output').allTextContents()).map(Number);
  const write = async (text: string) => {
    await page.locator('.cm-content').click();
    await page.keyboard.press('Control+A');
    await page.keyboard.insertText(text);
  };

  beforeAll(async () => {
    mkdirSync(folder);
    writeFileSync(join(folder, 'size.scad'), 'size = 4;');
    writeFileSync(join(folder, 'bracket.scad'), 'include <size.scad>\r\ncube([size, 5, 6]);\r\n');
    const port = await freePort();
    app = spawn(program, [join(folder, 'bracket.scad')], {
      env: {
        ...process.env,
        MAKERWORKBOX_SCAD_HOME: home,
        WEBVIEW2_USER_DATA_FOLDER: join(home, 'webview'),
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
      },
    });
    await vi.waitFor(
      async () => {
        browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
        if (!browser.contexts()[0]?.pages().length) throw Error('There is no window yet.');
      },
      { timeout: 30_000, interval: 250 },
    );
    page = browser.contexts()[0]!.pages()[0]!;
    page.setDefaultTimeout(8000);
  });
  afterAll(async () => {
    await browser?.close();
    app?.kill();
  });

  test('opens the file it was started with', async () => {
    await expect.poll(size, { timeout: 15_000 }).toEqual([4, 5, 6]);
    expect(await page.locator('.project-button').innerText()).toContain('bracket');
  });

  test('offers update checks in the project menu', async () => {
    await page.getByRole('button', { name: 'Check for updates' }).waitFor({ timeout: 3000 });
    await page.locator('.project-button').click();
    await page.getByRole('menuitem', { name: 'Check for updates' }).waitFor({ timeout: 3000 });
    await page.keyboard.press('Escape');
  });

  test('uses unsaved text and saves with the line ends of the file', async () => {
    await page.locator('.file', { hasText: 'size.scad' }).locator('.file-name').click();
    await write('size = 9;');
    await page.locator('.file', { hasText: 'bracket.scad' }).locator('.file-name').click();
    await expect.poll(size).toEqual([9, 5, 6]);
    expect(readFileSync(join(folder, 'size.scad'), 'utf8')).toBe('size = 4;');
    await page.locator('.cm-content').click();
    await page.keyboard.press('Control+End');
    await page.keyboard.type('// end');
    await page.keyboard.press('Control+S');
    await expect.poll(() => readFileSync(join(folder, 'size.scad'), 'utf8')).toBe('size = 9;');
    expect(readFileSync(join(folder, 'bracket.scad'), 'utf8')).toBe('include <size.scad>\r\ncube([size, 5, 6]);\r\n// end');
    await expect.poll(() => page.locator('.unsaved').count()).toBe(0);
  });

  test('shows changes by other programs, and asks when there are unsaved ones', async () => {
    writeFileSync(join(folder, 'size.scad'), 'size = 7;');
    await expect.poll(size, { timeout: 10_000 }).toEqual([7, 5, 6]);
    writeFileSync(join(folder, 'new.scad'), 'cube(1);');
    await page.locator('.file', { hasText: 'new.scad' }).waitFor();
    await write('cube(2);');
    writeFileSync(join(folder, 'bracket.scad'), 'cube(3);');
    await page.locator('.banner').waitFor();
    await page.keyboard.press('Control+S');
    await page.locator('.dialog').getByRole('button', { name: 'Cancel' }).click();
    expect(readFileSync(join(folder, 'bracket.scad'), 'utf8')).toBe('cube(3);');
    expect(await page.locator('.cm-content').innerText()).toContain('cube(2);');
    await page.getByRole('button', { name: 'Load that version' }).click();
    await expect.poll(size).toEqual([3, 3, 3]);
  });

  test('stops a long run', async () => {
    await write('for (i = [0:3000]) translate([i % 60, floor(i / 60), 0]) minkowski() { sphere(2, $fn = 60); cube(i / 1000); }');
    await page.getByRole('button', { name: 'Stop' }).click({ timeout: 10_000 });
    await write('cube(8);');
    await expect.poll(size, { timeout: 20_000 }).toEqual([8, 8, 8]);
    await page.keyboard.press('Control+S');
  });

  test('searches settings and browses project folders', async () => {
    await page.keyboard.press('Control+,');
    await page.getByLabel('Search settings').fill('gizmo', { timeout: 4000 });
    expect(await page.locator('.settings label').count()).toBe(1);
    await page.getByLabel('Search settings').fill('orthographic');
    await page.getByText('Without perspective').waitFor({ timeout: 3000 });
    await page.getByRole('dialog').getByRole('button', { name: 'Close', exact: true }).click({ timeout: 4000 });
    await page.keyboard.press('Control+o');
    await page.getByLabel('Search projects').fill('bracket', { timeout: 4000 });
    await expect.poll(() => page.locator('.project-results .main').count()).toBe(1);
    await page.getByRole('button', { name: 'Basics', exact: true }).click();
    await page.getByLabel('Search examples').fill('logo');
    expect(await page.locator('.tiles button').count()).toBe(2);
    await page.getByLabel('Search examples').clear();
    await page.locator('.tiles img').evaluateAll((images) => Promise.all(images.map((image) => (image as HTMLImageElement).decode())));
    expect(
      await page
        .locator('.tiles button')
        .evaluateAll((buttons) => buttons.every((button) => button.scrollHeight <= button.clientHeight + 1)),
    ).toBe(true);
    await page.locator('.dialog').screenshot({ path: '../target/examples12.png' });
    await page.getByRole('dialog').getByRole('button', { name: 'Close', exact: true }).click({ timeout: 4000 });
  });

  test('creates projects in its folder', async () => {
    await page.getByRole('button', { name: 'Examples', exact: true }).click();
    await page.locator('.tiles').getByRole('button', { name: 'Logo with text', exact: true }).click();
    await page.locator('.tab.current', { hasText: 'logo_and_text.scad' }).waitFor();
    const sample = join(home, 'Maker Workbox SCAD Examples', 'Logo with text');
    expect(readdirSync(sample).sort()).toEqual(['LICENSE.txt', 'logo.scad', 'logo_and_text.scad', 'preview.png']);
    expect(readFileSync(join(sample, 'LICENSE.txt'), 'utf8')).toContain('Creative Commons');
    expect(readFileSync(join(sample, 'preview.png'))).toEqual(readFileSync('examples/previews/logo_and_text.png'));
    await expect.poll(() => page.locator('.status [role=status]').innerText()).toContain('Previewed');
  });

  test('tells how to connect an assistant', async () => {
    await page.keyboard.press('Control+Shift+P');
    await page.getByLabel('Search commands').fill('assistant');
    await page.keyboard.press('Enter');
    await page.locator('.example', { hasText: 'claude mcp add' }).waitFor();
    expect(await page.locator('.example').first().innerText()).toContain('makerworkbox-scad-desktop.exe');
    await page.screenshot({ path: '../target/desktop.png' });
  });
});
