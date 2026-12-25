import { createServer, type ViteDevServer } from 'vite';
import { chromium, type Browser, type Page } from 'playwright-core';
import { afterAll, afterEach, beforeAll, beforeEach, expect, onTestFinished, test } from 'vitest';
import { readFile } from 'node:fs/promises';
import { createServer as createWebServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { unzipSync } from 'fflate';
import { examples } from '../src/lib/examples.ts';

let server: ViteDevServer;
let browser: Browser;
let page: Page;
let address: string;
let problems: string[];

beforeAll(async () => {
  server = await createServer({ server: { port: 0, strictPort: false }, logLevel: 'error' });
  await server.listen();
  address = server.resolvedUrls!.local[0]!;
  browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL ?? 'msedge' });
}, 60_000);
afterAll(async () => {
  await browser?.close();
  await server?.close();
});

beforeEach(async () => {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, acceptDownloads: true });
  page = await context.newPage();
  problems = [];
  page.on('pageerror', (error) => problems.push(error.message));
  page.on('console', (message) => message.type() === 'error' && problems.push(message.text()));
  await page.goto(address);
  await finished();
});
afterEach(async () => {
  await page.context().close();
  expect(problems).toEqual([]);
});

const status = () => page.locator('.status [role=status]');
const finished = () =>
  status()
    .filter({ hasText: /Previewed|Rendered/ })
    .waitFor({ timeout: 20_000 });
const size = async () => (await page.locator('.readout output').allTextContents()).map(Number);
const log = () => page.locator('.log').innerText();

async function write(text: string) {
  await page.locator('.cm-content').click();
  await page.keyboard.press('Control+A');
  await page.keyboard.insertText(text);
}

async function download(action: () => Promise<unknown>) {
  const [file] = await Promise.all([page.waitForEvent('download'), action()]);
  return { name: file.suggestedFilename(), data: await readFile(await file.path()) };
}

const menu = async (button: string, entry: string) => {
  await page.getByRole('button', { name: button, exact: true }).click();
  await page.getByRole('menuitem', { name: entry }).click();
};

test('keeps view options in the compass and separates editing from inspection', async () => {
  await page.getByRole('group', { name: 'Modeling' }).getByRole('button', { name: 'Move and resize parts' }).waitFor();
  await page.getByRole('group', { name: 'Inspection' }).getByRole('button', { name: 'Measure' }).waitFor();
  await menu('View options', 'Isometric');
  await page.getByRole('button', { name: 'View options' }).click();
  expect(await page.getByRole('menuitem', { name: 'Orthographic' }).innerText()).toContain('✓');
  await page.getByRole('menuitem', { name: 'Wireframe' }).click();
  await page.getByRole('button', { name: 'Ground grid' }).click();
});

test('imports a public GitHub library by revision and resolves nested includes', async () => {
  const sha = 'b'.repeat(40);
  await page.route('https://api.github.com/repos/maker/parts/commits/v2', (route) => route.fulfill({ json: { sha } }));
  await page.route(`https://api.github.com/repos/maker/parts/git/trees/${sha}?recursive=1`, (route) =>
    route.fulfill({ json: { truncated: false, tree: [{ path: 'src/box.scad', type: 'blob', mode: '100644', size: 48 }] } }),
  );
  await page.route(`https://raw.githubusercontent.com/maker/parts/${sha}/src/box.scad`, (route) =>
    route.fulfill({ body: 'module block(){cube([9,3,7]);}' }),
  );
  await menu('File', 'Libraries');
  await page.getByText('Add from a ZIP file').waitFor();
  const input = page.getByLabel('Public GitHub repository');
  await input.fill('https://example.org/user/repo');
  await page.getByRole('button', { name: 'Add from GitHub' }).click();
  await page.getByRole('alert').filter({ hasText: 'Enter a public' }).waitFor();
  await input.fill('https://github.com/maker/parts.git');
  await page.getByLabel('Branch, tag, or commit').fill('v2');
  await page.getByRole('button', { name: 'Add from GitHub' }).click();
  expect(await page.getByRole('textbox', { name: 'Library folder name' }).inputValue()).toBe('parts');
  await page.getByRole('button', { name: 'Add library' }).click();
  await page.getByText('parts', { exact: true }).waitFor();
  await page.keyboard.press('Escape');
  await write('include <parts/src/box.scad>\nblock();');
  await expect.poll(size).toEqual([9, 3, 7]);
});

test('the first visit shows a model with its size and parameters', async () => {
  expect(await size()).toEqual([63.2, 43.2, 43.2]);
  await expect.poll(() => page.locator('.parameter').count()).toBeGreaterThan(5);
});

test('typing updates the model, and an error is marked and links to its line', async () => {
  await write('cube([1, 2, 3]);');
  await expect.poll(size).toEqual([1, 2, 3]);
  await write('cube(5);\n\ncube(;');
  await expect.poll(log).toContain('line 3');
  await expect.poll(() => page.locator('.cm-lint-marker-error').count()).toBe(1);
  await page.locator('.log button').first().click();
  await expect.poll(() => page.locator('.status').innerText()).toContain('Line 3');
  // The last good model stays.
  expect(await size()).toEqual([1, 2, 3]);
});

test('completion, documentation and indentation work in the editor', async () => {
  await write('');
  await page.keyboard.type('module part(length = 10) {');
  await page.keyboard.press('Enter');
  await page.keyboard.type('cube(length);');
  await page.keyboard.press('Control+End');
  await page.keyboard.press('Enter');
  await page.keyboard.type('par');
  await page.locator('.cm-tooltip-autocomplete li', { hasText: 'part' }).first().waitFor();
  // Completions ignore keys that follow at once, so that typing is not disturbed.
  await page.waitForTimeout(150);
  await page.keyboard.press('Tab');
  await expect.poll(() => page.locator('.cm-content').innerText()).toContain('\n    cube(length);\n}\npart(');
  // The help for the call would cover the line above it.
  await page.locator('.doc-signature', { hasText: 'part(' }).waitFor();
  await page.keyboard.press('Escape');
  await page.locator('.cm-content >> text=cube').hover();
  await page.locator('.doc').filter({ hasText: 'A box' }).waitFor();
});

/** The text in the editor, which shows an empty line after the last line end. */
const source = async () => (await page.locator('.cm-content').innerText()).trimEnd();

test('formatting is one step for undo and keeps the cursor at its token', async () => {
  const text = 'size=4;module part( ){cube( size );}\npart();';
  await write(text);
  await page.keyboard.press('Control+End');
  for (let i = 0; i < 3; i++) await page.keyboard.press('ArrowLeft');
  await page.keyboard.press('Shift+Alt+F');
  await expect.poll(source).toBe('size = 4;\nmodule part() {\n    cube(size);\n}\npart();');
  await page.keyboard.type('X');
  await expect.poll(source).toContain('\npartX();');
  await page.keyboard.press('Control+z');
  await expect.poll(source).toContain('\npart();');
  await page.keyboard.press('Control+z');
  await expect.poll(source).toBe(text);

  await write('cube( 1;');
  await page.keyboard.press('Shift+Alt+F');
  await page.locator('.notice', { hasText: "Can't format" }).waitFor();
  expect(await source()).toBe('cube( 1;');
});

test('a name is renamed in all files, but not where it means something else', async () => {
  const text = 'module plate(size) cube(size);\r\n';
  await page
    .locator('.sidebar input[type=file]')
    .setInputFiles([{ name: 'plate.scad', mimeType: 'text/plain', buffer: Buffer.from('/* two\r\nlines */\n' + text) }]);
  await page.locator('.tab.current', { hasText: 'plate.scad' }).waitFor();
  await page.getByRole('button', { name: 'Close plate.scad' }).click();
  await page.locator('.file', { hasText: 'parts-box.scad' }).locator('.file-name').click();
  await write('use <plate.scad>\n/* 😀 */ size = 5;\nmodule plates(size) plate(size);\nplates(size); plate(size);');

  // The cursor is at the outer variable.
  await page.keyboard.press('ArrowLeft');
  await page.keyboard.press('ArrowLeft');
  await page.keyboard.press('Shift+F12');
  await page.locator('.dialog', { hasText: "3 places with 'size'" }).waitFor();
  expect(await page.locator('.places li').count()).toBe(3);
  await page.locator('.places button', { hasText: 'definition' }).click();
  await expect.poll(() => page.locator('.status').innerText()).toMatch(/Line 2, column 10/i);
  await page.keyboard.press('F2');
  await page.locator('.dialog input').fill('w');
  await page.keyboard.press('Enter');
  await expect.poll(source).toBe('use <plate.scad>\n/* 😀 */ w = 5;\nmodule plates(size) plate(size);\nplates(w); plate(w);');

  await page.keyboard.press('Control+End');
  for (let i = 0; i < 6; i++) await page.keyboard.press('ArrowLeft');
  await page.keyboard.press('F2');
  await page.locator('.dialog input').fill('sheet');
  await page.keyboard.press('Enter');
  await expect.poll(source).toContain('module plates(size) sheet(size);\nplates(w); sheet(w);');
  await expect.poll(size).toEqual([5, 5, 5]);
  await page.locator('.tab', { hasText: 'plate.scad' }).click();
  await expect.poll(source).toContain('two\nlines */\nmodule sheet(size) cube(size);');

  await page.keyboard.press('Control+Home');
  await page.locator('.cm-content >> text=cube').click();
  await page.keyboard.press('F2');
  await page.locator('.notice', { hasText: "'cube' is built in." }).waitFor();
});

test('parameters change the model and can be written to the file', async () => {
  await write('width = 20; // [10:50]\ncube([width, 5, 5]);');
  const field = page.getByLabel('Width', { exact: true });
  await expect.poll(() => field.inputValue()).toBe('20');
  await field.fill('33');
  await expect.poll(size).toEqual([33, 5, 5]);
  await page.getByRole('button', { name: 'Write to file' }).click();
  await expect.poll(() => page.locator('.cm-content').innerText()).toContain('width = 33;');
  await expect.poll(size).toEqual([33, 5, 5]);
});

test('presets are stored in a file next to the program', async () => {
  await write('width = 20; // [10:50]\ncube([width, 5, 5]);');
  const field = page.getByLabel('Width', { exact: true });
  await field.fill('40');
  await menu('Presets', 'Save as preset');
  await page.getByRole('textbox', { name: 'Name of the preset' }).fill('Wide');
  await page.keyboard.press('Enter');
  await page.locator('.file', { hasText: 'parts-box.json' }).waitFor();
  await page.getByRole('button', { name: 'Reset all' }).click();
  await expect.poll(size).toEqual([20, 5, 5]);
  await menu('Presets', 'Wide');
  await expect.poll(size).toEqual([40, 5, 5]);
});

test('models are exported', async () => {
  await write('color("red") cube(10);');
  await expect.poll(size).toEqual([10, 10, 10]);
  const stl = await download(() => page.keyboard.press('F7'));
  expect(stl.name).toBe('parts-box.stl');
  expect(stl.data.readUInt32LE(80)).toBe(12);
  const packed = await download(() => menu('Export (F7)', '3MF'));
  expect(Object.keys(unzipSync(packed.data))).toContain('3D/3dmodel.model');
  await write('hull() { cube(10); translate([20, 0, 0]) cylinder(h = 10, r = 5); }\nsphere(12);');
  await expect.poll(async () => (await size())[2]).toBeGreaterThan(20);
  const solid = await download(() => menu('Export (F7)', 'STEP'));
  expect(solid.name).toBe('parts-box.step');
  expect(solid.data.toString()).toContain('SPHERICAL_SURFACE');
  await page.getByText('hull() has no exact form').waitFor();
  // Another run keeps the message, and a change of the model removes it.
  await page.keyboard.press('F5');
  await expect.poll(() => page.locator('.status').innerText()).toContain('Previewed');
  expect(await page.getByText('hull() has no exact form').count()).toBe(1);
  const picture = await download(() => menu('Export (F7)', 'PNG'));
  expect(picture.data.subarray(1, 4).toString()).toBe('PNG');
  await write('square(10);');
  await expect.poll(async () => (await size()).slice(0, 2)).toEqual([10, 10]);
  const drawing = await download(() => menu('Export (F7)', 'SVG'));
  expect(drawing.data.toString()).toContain('<svg');
});

test('work is there again after a reload', async () => {
  await write('cube([7, 8, 9]);');
  await expect.poll(size).toEqual([7, 8, 9]);
  await page.waitForTimeout(1500);
  await page.reload();
  await expect.poll(size, { timeout: 15_000 }).toEqual([7, 8, 9]);
});

test('a link carries the project', async () => {
  await write('width = 4; // [1:9]\ncube([width, 5, 6]);');
  await page.getByLabel('Width', { exact: true }).fill('8');
  await expect.poll(size).toEqual([8, 5, 6]);
  await page.getByRole('button', { name: 'Share a link' }).click();
  const link = page.getByLabel('Link', { exact: true });
  await expect.poll(() => link.inputValue()).toContain('#project=');
  const other = await browser.newContext();
  const visitor = await other.newPage();
  await visitor.goto(await link.inputValue());
  await expect
    .poll(async () => (await visitor.locator('.readout output').allTextContents()).map(Number), { timeout: 20_000 })
    .toEqual([8, 5, 6]);
  expect(visitor.url()).not.toContain('#');
  await other.close();
});

test('files can be added, used, renamed and deleted', async () => {
  await page
    .locator('.sidebar input[type=file]')
    .setInputFiles([{ name: 'plate.scad', mimeType: 'text/plain', buffer: Buffer.from('module plate() cube([30, 20, 2]);') }]);
  await page.locator('.tab.current', { hasText: 'plate.scad' }).waitFor();
  await page.locator('.file', { hasText: 'parts-box.scad' }).locator('.file-name').click();
  await write('use <plate.scad>\nplate();');
  await expect.poll(size).toEqual([30, 20, 2]);
  await menu('Actions for plate.scad', 'Rename');
  await page.getByLabel('New name').fill('sheet.scad');
  await page.keyboard.press('Enter');
  await page.locator('.file', { hasText: 'sheet.scad' }).waitFor();
  await menu('Actions for sheet.scad', 'Delete');
  await page.locator('.dialog').getByRole('button', { name: 'Delete' }).click();
  await expect.poll(() => page.locator('.file').count()).toBe(1);
});

test('replacing an open file shows the new text and does not write the old one back', async () => {
  const add = (text: string) =>
    page.locator('.sidebar input[type=file]').setInputFiles([{ name: 'part.scad', mimeType: 'text/plain', buffer: Buffer.from(text) }]);
  await add('cube([1, 2, 3]);');
  await expect.poll(size).toEqual([1, 2, 3]);
  await add('cube([4, 5, 6]);');
  await page.locator('.dialog').getByRole('button', { name: 'Replace' }).click();
  await expect.poll(size).toEqual([4, 5, 6]);
  expect(await page.locator('.cm-content').innerText()).toContain('[4, 5, 6]');
  await page.locator('.cm-content').click();
  await page.keyboard.press('Control+End');
  await page.keyboard.type(' // more');
  await page.reload();
  await expect.poll(size).toEqual([4, 5, 6]);
  expect(await page.locator('.cm-content').innerText()).toContain('[4, 5, 6]); // more');
});

test('text that was not saved comes back without replacing newer text', async () => {
  const leave = (text: string, stored: string) =>
    page.evaluate(
      ([text, stored]) => {
        const { id } = JSON.parse(localStorage.getItem('makerworkbox-scad last project')!);
        // Written as the page goes away, after the app has done the same.
        addEventListener('pagehide', () =>
          localStorage.setItem('makerworkbox-scad unsaved ' + id, JSON.stringify({ 'parts-box.scad': { text, stored } })),
        );
      },
      [text, stored],
    );
  await write('cube(5);');
  await expect.poll(size).toEqual([5, 5, 5]);
  await page.waitForTimeout(1000);
  await leave('cube(6);', 'cube(5);');
  await page.reload();
  await expect.poll(size).toEqual([6, 6, 6]);
  await leave('cube(7);', 'cube(5);');
  await page.reload();
  await page.locator('.file', { hasText: 'parts-box 2.scad' }).waitFor();
  await expect.poll(size).toEqual([6, 6, 6]);
});

test('fonts of a project can be used, and are gone in the next project', async () => {
  const font = await readFile('../crates/scad-engine/fonts/LiberationMono-Bold.ttf');
  // The same font under another name, which nothing else has.
  const renamed = Buffer.from(
    font
      .toString('latin1')
      .replaceAll('L\0i\0b\0e\0r\0a\0t\0i\0o\0n', 'Z\0i\0b\0e\0r\0a\0t\0i\0o\0n')
      .replaceAll('\0L\0i\0b\0e\0r', '\0Z\0i\0b\0e\0r')
      .replaceAll('Liberation', 'Ziberation'),
    'latin1',
  );
  await page.locator('.sidebar input[type=file]').setInputFiles([
    { name: 'z.ttf', mimeType: 'font/ttf', buffer: renamed },
    { name: 'z.scad', mimeType: 'text/plain', buffer: Buffer.from('text("a", font = "Ziberation Mono:style=Bold");') },
  ]);
  await page.locator('.tab.current', { hasText: 'z.scad' }).waitFor();
  await finished();
  expect(await log()).not.toContain('not available');
  await page.getByRole('button', { name: 'Examples', exact: true }).click();
  await page.locator('.tiles').getByRole('button', { name: 'Logo with text', exact: true }).click();
  await page.locator('.tab.current', { hasText: 'logo_and_text.scad' }).waitFor();
  await write('text("a", font = "Ziberation Mono:style=Bold");');
  await expect.poll(log).toContain('not available');
});

test('a backup brings all projects back', async () => {
  await page.keyboard.press('Control+,');
  const backup = await download(() => page.getByRole('button', { name: 'Back up all projects' }).click());
  expect(Object.keys(unzipSync(backup.data))).toEqual(['Parts box/parts-box.scad']);
  await page.locator('.dialog input[type=file]').setInputFiles([{ name: backup.name, mimeType: 'application/zip', buffer: backup.data }]);
  await page.locator('.notice', { hasText: 'Restored 1 project' }).waitFor();
  await page.keyboard.press('Escape');
  await page.locator('.dialog').waitFor({ state: 'detached' });
  await page.keyboard.press('Control+O');
  await expect.poll(() => page.locator('.list li').count()).toBe(2);
});

test('a run can be stopped', async () => {
  await write('for (i = [0:3000]) translate([i % 60, floor(i / 60), 0]) minkowski() { sphere(2, $fn = 60); cube(i / 1000); }');
  await page.getByRole('button', { name: 'Stop' }).click({ timeout: 10_000 });
  await expect.poll(() => status().innerText()).not.toContain('Running');
  await write('cube(3);');
  await expect.poll(size, { timeout: 15_000 }).toEqual([3, 3, 3]);
});

test('a phone shows one pane at a time', async () => {
  await page.setViewportSize({ width: 375, height: 800 });
  await page.locator('.phone-tabs button', { hasText: 'Model' }).click();
  await page.locator('.model-pane canvas').waitFor();
  expect(await page.locator('.cm-editor').isVisible()).toBe(false);
  await page.locator('.phone-tabs button', { hasText: 'Parameters' }).click();
  await page.getByLabel('Width', { exact: true }).waitFor();
  expect(await page.locator('.model-pane').isVisible()).toBe(false);
});

test('a print check lists what is wrong, shows it in the model and notices changes', async () => {
  const command = async () => {
    await page.keyboard.press('Control+Shift+P');
    await page.keyboard.insertText('check for printing');
    await page.keyboard.press('Enter');
  };
  const panel = page.getByRole('region', { name: 'Print check' });
  const result = () => panel.getByRole('status').innerText();
  const picture = () => page.locator('.model-pane canvas').screenshot();
  await write('cube([30, 0.3, 20]);\ntranslate([0, 10, 5]) cube(8);');
  await expect.poll(size).toEqual([30, 18, 20]);
  await command();
  await expect.poll(result, { timeout: 20_000 }).toBe('2 errors, 1 note');
  const findings = panel.locator('.findings button');
  expect(await findings.allInnerTexts()).toEqual([
    expect.stringContaining('This part floats 5 mm above the bed.'),
    expect.stringContaining('Wall of 0.3 mm'),
    expect.stringContaining('2 separate parts'),
  ]);

  // The keyboard is enough to look at a finding.
  const before = await picture();
  await findings.nth(1).focus();
  await page.keyboard.press('Enter');
  await expect.poll(() => findings.nth(1).getAttribute('aria-pressed')).toBe('true');
  await expect.poll(async () => (await picture()).equals(before)).toBe(false);
  const near = await picture();
  await page.keyboard.press('Control+0');
  await expect.poll(async () => (await picture()).equals(near)).toBe(false);

  await write('cube([30, 2, 20]);');
  await expect.poll(size).toEqual([30, 2, 20]);
  expect(await result()).toContain('has changed since');
  await panel.getByRole('button', { name: 'Check again' }).click();
  await expect.poll(result).toBe('Nothing found that makes the model hard to print.');

  // Stopping leaves no check behind that goes on.
  const live = page.getByRole('switch', { name: 'Live' });
  await live.click();
  await write('for (i = [0:3000]) translate([i % 60, floor(i / 60), 0]) minkowski() { sphere(2, $fn = 60); cube(i / 1000); }');
  await command();
  await panel.getByRole('button', { name: 'Stop' }).click();
  await expect.poll(result).toContain('Press Check');
  await write('cube([30, 2, 20]);');
  await live.click();

  await panel.getByRole('button', { name: 'Printer' }).click();
  await panel.getByLabel('Thinnest wall in mm').fill('3');
  await page.reload();
  await finished();
  await panel.getByRole('button', { name: 'Check', exact: true }).click();
  await expect.poll(result, { timeout: 20_000 }).toBe('1 warning');
  await write('square(5);');
  await expect.poll(async () => (await size()).slice(0, 2)).toEqual([5, 5]);
  await command();
  await expect.poll(result).toContain('The model is 2D.');
  await page.setViewportSize({ width: 375, height: 800 });
  await findings.first().waitFor({ state: 'detached' });
  expect(await panel.isVisible()).toBe(true);
  expect(await page.locator('.model-pane').isVisible()).toBe(true);
});

test('another page can embed the app and drive it', async () => {
  const outside = await page.context().newPage();
  const around = createWebServer((_, response) =>
    response.setHeader('content-type', 'text/html').end(
      `<iframe id="app" src="${address}?embed" style="width:1200px;height:700px"></iframe>
        <script>
          const seen = (window.seen = []);
          addEventListener('message', (event) => seen.push(event.data));
          window.tell = (message) => document.getElementById('app').contentWindow.postMessage(message, '*');
        </script>`,
    ),
  );
  onTestFinished(() => void around.close());
  await new Promise<void>((resolve) => around.listen(0, 'localhost', resolve));
  await outside.goto(`http://localhost:${(around.address() as AddressInfo).port}/`);
  type Message = Record<string, any>;
  const message = async (test: (message: Message) => boolean) => {
    let found: Message | undefined;
    await expect.poll(async () => (found = (await seen()).find(test)) !== undefined, { timeout: 15_000 }).toBe(true);
    return found!;
  };
  const seen = () => outside.evaluate(() => (window as any).seen as Message[]);
  const tell = (message: Message) => outside.evaluate((message) => (window as any).tell(message), message);

  await message(({ type }) => type === 'ready');
  await tell({ type: 'open', id: 1, name: 'Knob', files: { 'knob.scad': 'size = 5; // [1:20]\ncube(size);' } });
  await message(({ type, id }) => type === 'reply' && id === 1);
  await message(({ type, summary }) => type === 'model' && summary?.max?.[0] === 5);
  await tell({ type: 'parameters', id: 2, values: { size: 12 } });
  await message(({ type, summary }) => type === 'model' && summary?.max?.[0] === 12);
  await tell({ type: 'export', id: 3, format: 'off' });
  const { ok, name } = await message(({ type, id }) => type === 'reply' && id === 3);
  expect([ok, name]).toEqual([true, 'knob.off']);
  await tell({ type: 'write', id: 4, path: 'knob.scad', text: 'cube(3);' });
  expect((await message(({ type }) => type === 'changed')).content).toBe('cube(3);');
  await tell({ type: 'nonsense', id: 5 });
  expect((await message(({ type, id }) => type === 'reply' && id === 5)).ok).toBe(false);
  // Projects that are stored in the app stay out of reach.
  expect(await outside.frameLocator('#app').getByRole('button', { name: 'Open or create a project' }).count()).toBe(0);
});

test('a site can have the app as one of its tools', async () => {
  // The page has the origin of the app, as its projects are stored in the browser.
  const context = await browser.newContext();
  onTestFinished(() => context.close());
  const outside = await context.newPage();
  await outside.route('**/site.html', (route) =>
    route.fulfill({
      contentType: 'text/html',
      body: `<iframe id="app" src="./?embed=site" style="width:1200px;height:700px"></iframe>
        <script>
          window.seen = [];
          addEventListener('message', ({ data }) => seen.push(data));
          window.tell = (message) => document.getElementById('app').contentWindow.postMessage(message, location.origin);
        </script>`,
    }),
  );
  await outside.goto(new URL('site.html', address).href);
  type Message = Record<string, any>;
  const seen = (type: string) =>
    outside.evaluate((type) => (window as any).seen.filter((message: any) => message.type === type) as Message[], type);
  const tell = (message: Message) => outside.evaluate((message) => (window as any).tell(message), message);
  const app = outside.frameLocator('#app');
  await expect.poll(async () => (await seen('ready')).length, { timeout: 15_000 }).toBe(1);

  await tell({ type: 'theme', theme: 'dark' });
  await expect.poll(() => app.locator('html').getAttribute('data-theme')).toBe('dark');
  await tell({ type: 'actions', actions: [{ action: 'queue', label: 'Add to print queue', format: '3mf' }] });
  await tell({ type: 'open', id: 1, name: 'Tray', files: { 'tray.scad': 'size = 5; // [1:20]\ncube(size);' }, parameters: { size: 8 } });
  await expect.poll(async () => (await seen('reply')).find(({ id }) => id === 1)?.ok).toBe(true);
  await expect.poll(async () => (await seen('model')).at(-1)?.summary?.max?.[0]).toBe(8);
  await app.getByRole('button', { name: 'Export' }).click();
  await app.getByText('Add to print queue').click();
  await expect.poll(async () => (await seen('action')).length).toBe(1);
  const size = await outside.evaluate(
    () => (window as any).seen.find((message: any) => message.type === 'action').data.byteLength as number,
  );
  const { action, project, name } = (await seen('action'))[0]!;
  expect([action, project, name, size > 500]).toEqual(['queue', 'Tray', 'tray.3mf', true]);

  // The project is still there the next time.
  await outside.reload();
  await expect.poll(() => app.locator('.cm-content').innerText(), { timeout: 15_000 }).toContain('size = 5;');
  expect(await app.getByRole('button', { name: 'Open or create a project' }).count()).toBe(1);
});

test('sample previews leave room for the name and filename at every width', async () => {
  await page.getByRole('button', { name: 'Examples', exact: true }).click();
  await page.locator('.tiles img').evaluateAll((images) => Promise.all(images.map((image) => (image as HTMLImageElement).decode())));
  for (const width of [1440, 760, 480, 390]) {
    await page.setViewportSize({ width, height: 720 });
    const clipped = await page
      .locator('.tiles button')
      .evaluateAll((buttons) =>
        buttons
          .filter((button) => button.scrollHeight > button.clientHeight + 1 || button.scrollWidth > button.clientWidth + 1)
          .map((button) => button.textContent),
      );
    expect(clipped).toEqual([]);
  }
});

test('every example runs', async () => {
  const failed: string[] = [];
  for (const example of examples) {
    await page.getByRole('button', { name: 'Examples', exact: true }).click();
    await page.locator('.tiles').getByRole('button', { name: example.title, exact: true }).click();
    await page.locator('.tab.current', { hasText: example.file }).waitFor();
    await status()
      .filter({ hasText: /Previewed|Stopped by/ })
      .waitFor({ timeout: 30_000 });
    const text = await log();
    if (/ERROR|WARNING/.test(text) || (await status().innerText()).includes('Stopped')) failed.push(`${example.title}: ${text}`);
  }
  expect(failed).toEqual([]);
}, 180_000);

test('measures faces that are selected in the model, also where a section cuts it', async () => {
  await write('cube([40, 30, 12]);');
  await expect.poll(size).toEqual([40, 30, 12]);
  const canvas = page.locator('.model-pane canvas');
  const readout = page.locator('.readout');
  await page.getByRole('button', { name: 'Default view' }).click();
  await page.getByRole('button', { name: 'Measure', exact: true }).click();
  await menu('View options', 'Top');
  await canvas.click();
  expect(await readout.innerText()).toContain('Flat face of 1200.0 mm²');
  await page.getByRole('button', { name: 'Look from the other side' }).click();
  await canvas.click();
  expect(await readout.innerText()).toContain('Between the two flat faces');
  expect(await size()).toEqual([0, 0, 12, 12]);
  // A front view shows the distance as a line along Z.
  await menu('View options', 'Front');
  await expect.poll(() => page.locator('.dimensions span').allInnerTexts()).toEqual(['Z 12.00']);
  await canvas.press('Escape');
  expect(await page.locator('.dimensions').count()).toBe(0);

  await page.getByRole('button', { name: 'Look inside with a section' }).click();
  await page.locator('.float-bar').getByRole('button', { name: 'Z', exact: true }).click();
  await menu('View options', 'Bottom');
  await canvas.click();
  expect((await size())[2]).toBe(6);
  await page.getByRole('button', { name: 'Close the section' }).click();
  await canvas.click();
  expect((await size())[2]).toBe(6);

  // The highest of many edges counts, not one below it at the same place on screen.
  await menu('View options', 'Orthographic');
  await page.getByRole('button', { name: 'Measure', exact: true }).click();
  await write('for (i = [0 : 7]) translate([0, 0, i * 0.1]) cube([100, 100, 0.05]);');
  await expect.poll(size).toEqual([100, 100, 0.75]);
  await page.getByRole('button', { name: 'Default view' }).click();
  await menu('View options', 'Top');
  await page.getByRole('button', { name: 'Measure', exact: true }).click();
  const { width, height } = (await canvas.boundingBox())!;
  let x = width / 2;
  // Goes to the right until an edge is below the cursor.
  for (; x < width; x += 4) {
    await canvas.press('Escape');
    await canvas.click({ position: { x, y: height / 2 + 30 } });
    if ((await readout.innerText()).includes('Length of the edge')) break;
  }
  expect(await size()).toEqual([0, 100, 0, 100]);
  await canvas.click({ position: { x: width / 2, y: height / 2 } });
  expect((await size())[2]).toBe(0);
});

/** Goes from the middle of the view to the right in small steps, until a click has an effect. */
async function clickToTheRight(isDone: () => Promise<boolean>) {
  const canvas = page.locator('.model-pane canvas');
  const { width, height } = (await canvas.boundingBox())!;
  for (let x = width / 2; x < width; x += 6) {
    await canvas.click({ position: { x, y: height / 2 + 30 } });
    if (await isDone()) return;
  }
  throw Error('Nothing was there.');
}

test('rounds edges that are selected in the model, and undoes it in one step', async () => {
  const source = 'w = 40;\ncube([w, 30, 12]);';
  await write(source);
  await expect.poll(size).toEqual([40, 30, 12]);
  await page.getByRole('button', { name: 'Default view' }).click();
  await menu('View options', 'Top');
  const text = () => page.locator('.cm-content').innerText();
  const bar = page.getByRole('form', { name: 'Round or slant edges' });
  const status = bar.getByRole('status');
  await page.getByRole('button', { name: 'Fillet or chamfer edges' }).click();
  expect(await bar.getByRole('button', { name: 'Apply' }).isDisabled()).toBe(true);
  await clickToTheRight(async () => !(await status.innerText()).startsWith('Click'));
  await expect.poll(() => status.innerText()).toBe('fillet_edges(1, ">Z and >X")');
  // The code stays as it is until the change is accepted.
  expect(await text()).toBe(source);
  await bar.getByLabel('Radius').fill('50');
  await expect.poll(() => status.innerText()).toContain('The largest that fits is 11.9');
  expect(await bar.getByRole('button', { name: 'Apply' }).isDisabled()).toBe(true);
  await bar.getByRole('button', { name: 'Use 11.9' }).click();
  await expect.poll(() => status.innerText()).toBe('fillet_edges(11.9, ">Z and >X")');
  await bar.getByRole('button', { name: 'Chamfer' }).click();
  await bar.getByLabel('Distance').fill('2');
  await expect.poll(() => status.innerText()).toBe('chamfer_edges(2, ">Z and >X")');
  await bar.getByLabel('Distance').press('Enter');
  await expect.poll(text).toBe('w = 40;\nchamfer_edges(2, ">Z and >X")\ncube([w, 30, 12]);');
  await expect.poll(() => page.locator('.readout').innerText()).toContain('14.34 cm³');
  await expect.poll(() => status.innerText()).toMatch(/^Click/);
  await page.locator('.cm-content').press('Control+Z');
  expect(await text()).toBe(source);
});

test('finds the code of a surface', async () => {
  await write('module post() {\n  cylinder(h = 9, r = 40, $fn = 40);\n}\ncube(5);\ntranslate([0, 0, 1]) post();');
  await expect.poll(size).toEqual([80, 80, 10]);
  await page.getByRole('button', { name: 'Default view' }).click();
  const canvas = page.locator('.model-pane canvas');
  await canvas.click({ modifiers: ['Control'] });
  const bar = page.getByLabel('Code of the surface');
  await expect.poll(() => bar.getByRole('button').allInnerTexts()).toEqual(['translate', 'post', 'cylinder', '']);
  const line = () => page.locator('.cm-activeLine').innerText();
  await expect.poll(line).toBe('  cylinder(h = 9, r = 40, $fn = 40);');
  await bar.getByRole('button', { name: 'translate' }).click();
  await expect.poll(line).toBe('translate([0, 0, 1]) post();');
});

/** Presses the mouse on a handle of the selected part and moves it by so many pixels. */
async function dragHandle(name: string, x: number, y: number) {
  const handle = page.getByRole('slider', { name, exact: true });
  await page.locator('.part-handles[data-ready=true]').waitFor({ state: 'attached', timeout: 10_000 });
  const box = (await handle.locator('.tip, rect').first().boundingBox())!;
  const [fromX, fromY] = [box.x + box.width / 2, box.y + box.height / 2];
  await page.mouse.move(fromX, fromY);
  await page.mouse.down();
  await page.mouse.move(fromX + x / 2, fromY + y / 2);
  await page.mouse.move(fromX + x, fromY + y, { steps: 4 });
}

test('moves and resizes parts with handles, one undo step each', async () => {
  const source = 'w = 40;\ncube([w, 30, 12]);\nrotate([0, 0, 90]) cube([4, 5, 6]);';
  await write(source);
  await expect.poll(size).toEqual([45, 30, 12]);
  await page.getByRole('button', { name: 'Default view' }).click();
  await menu('View options', 'Top');
  const text = () => page.locator('.cm-content').innerText();
  const bar = page.getByRole('group', { name: 'Move and resize' });
  const status = bar.getByRole('status');
  await page.getByRole('button', { name: 'Move and resize parts' }).click();
  const canvas = page.locator('.model-pane canvas');
  await canvas.click();
  await expect.poll(() => status.innerText()).toBe('Computed in the code: Width = w');

  await bar.getByRole('button', { name: 'Move', exact: true }).click();
  await dragHandle('Move along X', 60, 0);
  // The editor previews the change before release.
  await expect.poll(() => status.innerText()).toMatch(/^translate\(\[\d+, 0, 0\]\)$/);
  expect(await text()).toContain(await status.innerText());
  expect(await page.locator('.cm-preview-edit').count()).toBeGreaterThan(0);
  await page.mouse.up();
  await expect.poll(() => page.locator('.cm-preview-edit').count()).toBe(0);
  await expect.poll(text).toMatch(/^w = 40;\ntranslate\(\[\d+, 0, 0\]\) cube\(\[w, 30, 12\]\);\nrotate/);
  const x = Number(await bar.getByLabel('X').inputValue());
  expect(x).toBeGreaterThan(5);
  await expect.poll(async () => (await size())[0]).toBe(45 + x);

  // The part stays selected, so the next change belongs to the new call.
  await bar.getByLabel('Y').fill('-7.5');
  await expect.poll(() => status.innerText()).toBe(`translate([${x}, -7.5, 0])`);
  await bar.getByLabel('Y').press('Enter');
  const moved = `w = 40;\ntranslate([${x}, -7.5, 0]) cube([w, 30, 12]);\nrotate([0, 0, 90]) cube([4, 5, 6]);`;
  await expect.poll(text).toBe(moved);
  await bar.getByRole('button', { name: 'Resize', exact: true }).click();
  await dragHandle('Depth', 0, -50);
  await page.mouse.up();
  await expect.poll(text).toMatch(/cube\(\[w, (3[1-9]|[4-9]\d)(\.5)?, 12\]\)/);

  // Each step can be undone alone, and the numbers follow.
  await page.locator('.cm-content').press('Control+Z');
  await expect.poll(text).toBe(moved);
  await expect.poll(() => bar.getByLabel('Depth').inputValue()).toBe('30');
  await page.locator('.cm-content').press('Control+Z');
  await page.locator('.cm-content').press('Control+Z');
  await expect.poll(text).toBe(source);
  await expect.poll(() => status.innerText()).toMatch(/^Click/);
});

test('leaves the code alone when a drag is given up, and says what cannot change', async () => {
  const source = 'translate([0, 0, 5]) cube([30, 30, 12]);';
  await write(source);
  await expect.poll(size).toEqual([30, 30, 12]);
  await page.getByRole('button', { name: 'Default view' }).click();
  await menu('View options', 'Top');
  const text = () => page.locator('.cm-content').innerText();
  const bar = page.getByRole('group', { name: 'Move and resize' });
  const status = bar.getByRole('status');
  await page.getByRole('button', { name: 'Move and resize parts' }).click();
  await page.locator('.model-pane canvas').click();
  await dragHandle('Width', 60, 0);
  await expect.poll(() => status.innerText()).toMatch(/^cube/);
  expect(await text()).not.toBe(source);
  await page.keyboard.press('Escape');
  await page.mouse.up();
  await expect.poll(text).toBe(source);
  await expect.poll(() => bar.getByLabel('Width').inputValue()).toBe('30');
  // A press without a move changes nothing.
  await dragHandle('Width', 0, 0);
  await page.mouse.up();
  expect(await text()).toBe(source);

  await bar.getByLabel('Width').fill('-3');
  await expect.poll(() => status.innerText()).toBe('Width has to be above 0.');
  await bar.getByLabel('Width').press('Enter');
  await expect.poll(() => bar.getByLabel('Width').inputValue()).toBe('30');
  expect(await text()).toBe(source);

  // An empty field is no number, also after another one was typed.
  await bar.getByLabel('Width').fill('25');
  await expect.poll(() => status.innerText()).toMatch(/^cube\(\[25/);
  await bar.getByLabel('Width').fill('');
  await bar.getByLabel('Width').press('Enter');
  await expect.poll(() => bar.getByLabel('Width').inputValue()).toBe('30');
  expect(await text()).toBe(source);

  // A run in the middle of a drag ends it, because the handle can belong to other code then.
  await dragHandle('Width', 60, 0);
  await expect.poll(() => status.innerText()).toMatch(/^cube/);
  await page.keyboard.press('F6');
  await status.filter({ hasText: /^Drag/ }).waitFor();
  await page.mouse.move(900, 300, { steps: 3 });
  await page.mouse.up();
  expect(await text()).toBe(source);
  expect(await bar.getByLabel('Width').inputValue()).toBe('30');

  // The browser can take a drag away.
  await dragHandle('Width', 60, 0);
  await expect.poll(() => status.innerText()).toMatch(/^cube/);
  await page.getByRole('slider', { name: 'Width', exact: true }).dispatchEvent('pointercancel', { pointerId: 1 });
  await page.mouse.up();
  await expect.poll(() => bar.getByLabel('Width').inputValue()).toBe('30');
  expect(await text()).toBe(source);

  await bar.getByRole('button', { name: 'Move', exact: true }).click();
  // The keys do what the mouse does. The arrow for Z points at the eye here.
  expect(await page.getByRole('slider', { name: 'Move along Z' }).isVisible()).toBe(false);
  await page.getByRole('slider', { name: 'Move along Y' }).press('ArrowRight');
  await expect.poll(text).toMatch(/^translate\(\[0, (0\.5|1), 5\]\)/);
});

test('the outline, the code and the view select the same call', async () => {
  const source =
    '$fn = 24;\ndifference() {\n  cube([40, 30, 12]);\n  for (x = [10, 30])\n    translate([x, 15, 4]) cylinder(h = 30, r = 5);\n}\n';
  await write(source);
  await expect.poll(size).toEqual([40, 30, 12]);
  await page.getByRole('button', { name: 'Default view' }).click();
  await menu('View options', 'Top');
  const tree = page.getByRole('tree', { name: 'Outline' });
  const row = (name: string) => tree.getByRole('treeitem', { name });
  const selected = async () =>
    (await tree.locator('[aria-selected="true"]').allInnerTexts()).map((text) => text.replace(/\s+/g, ' ').trim());
  const marked = async () => (await page.locator('.cm-selected-call').allInnerTexts()).join('').trim();
  const bar = page.getByRole('group', { name: 'Move and resize' });
  const text = () => page.locator('.cm-content').innerText();
  await expect
    .poll(async () => (await tree.getByRole('treeitem').allInnerTexts()).map((text) => text.trim().split(/\s/)[0]))
    .toEqual(['difference', 'cube', 'for', 'translate', 'cylinder', 'translate', 'cylinder']);
  expect(await bar.count()).toBe(0);

  // The object that cuts can be selected, although it is no surface that one can click everywhere.
  await row('cylinder').nth(1).click();
  await expect.poll(() => bar.getByLabel('Radius').inputValue()).toBe('5');
  expect(await marked()).toBe('cylinder(h = 30, r = 5);');
  // The arrow keys go through the outline. Left closes a call, and right opens it again.
  await tree.press('ArrowUp');
  await expect.poll(marked).toBe('translate([x, 15, 4]) cylinder(h = 30, r = 5);');
  await tree.press('ArrowLeft');
  expect(await tree.getByRole('treeitem').count()).toBe(6);
  await tree.press('ArrowRight');
  expect(await tree.getByRole('treeitem').count()).toBe(7);

  // The cursor in the code selects as well, and typing does not.
  await page.locator('.cm-line', { hasText: 'cube' }).getByText('cube').click();
  await expect.poll(selected).toEqual(['cube [40, 30, 12]']);
  await expect.poll(() => bar.getByLabel('Height').inputValue()).toBe('12');
  // So does the view.
  const canvas = page.locator('.model-pane canvas');
  const { width, height } = (await canvas.boundingBox())!;
  await page.getByRole('button', { name: 'Close', exact: true }).click();
  await expect.poll(selected).toEqual([]);
  await page.getByRole('button', { name: 'Move and resize parts' }).click();
  await canvas.click({ position: { x: width / 2, y: height / 2 } });
  await expect.poll(selected).toEqual(['cube [40, 30, 12]']);
  await expect.poll(marked).toBe('cube([40, 30, 12]);');

  // A change keeps the selection, also where it adds a call.
  await bar.getByLabel('X').fill('4');
  await bar.getByLabel('X').press('Enter');
  await expect.poll(text).toContain('translate([4, 0, 0]) cube([40, 30, 12]);');
  await expect.poll(selected).toEqual(['cube [40, 30, 12]']);

  // Another tool stays when the cursor moves.
  await page.getByRole('button', { name: 'Measure' }).click();
  await page.locator('.cm-line', { hasText: 'cylinder' }).getByText('cylinder').click();
  await expect.poll(selected).toEqual(['cylinder h = 30, r = 5']);
  expect(await bar.count()).toBe(0);
  await page.getByRole('button', { name: 'Measure' }).click();
});

test('the outline keeps to the code when it changes', async () => {
  const tree = page.getByRole('tree', { name: 'Outline' });
  const bar = page.getByRole('group', { name: 'Move and resize' });
  const selected = async () =>
    (await tree.locator('[aria-selected="true"]').allInnerTexts()).map((text) => text.replace(/\s+/g, ' ').trim());
  const marked = async () => (await page.locator('.cm-selected-call').allInnerTexts()).join('').trim();
  const row = (name: string) => tree.getByRole('treeitem', { name });

  // The handles belong to the extrusion, but the selection is the outline in it.
  await write('linear_extrude(10) square(5);');
  await row('square').click();
  await expect.poll(() => bar.getByLabel('Height').inputValue()).toBe('10');
  await write('linear_extrude(10) circle(5);');
  await row('circle').waitFor();
  await expect.poll(selected).toEqual([]);

  // Closing a call with the selection in it selects the call.
  await row('circle').click();
  await row('linear_extrude').locator(':scope > svg').click();
  await expect.poll(selected).toEqual(['linear_extrude 10']);
  expect(await tree.getAttribute('aria-activedescendant')).toBe(await row('linear_extrude').getAttribute('id'));

  // The cursor before a call means that one, and after the last character the one that ends there.
  await write('cube(1);sphere(10);');
  await row('sphere').waitFor();
  await page.locator('.cm-content').press('Home');
  await expect.poll(selected).toEqual(['cube 1']);
  for (let i = 0; i < 8; i++) await page.locator('.cm-content').press('ArrowRight');
  await expect.poll(selected).toEqual(['sphere 10']);
  await page.locator('.cm-content').press('End');
  await expect.poll(marked).toBe('sphere(10);');

  // What was chosen last counts, also shortly after the cursor moved.
  await page.locator('.cm-content').press('Home');
  await row('sphere').click();
  await page.waitForTimeout(400);
  expect(await selected()).toEqual(['sphere 10']);

  // A row of an older run marks no other code.
  await page.getByRole('switch', { name: 'Live' }).click();
  await write('// a new line\ncube(1);sphere(10);');
  await row('cube').click();
  await expect.poll(() => bar.innerText()).toContain('Run it first');
  expect(await marked()).toBe('');
  await page.getByRole('switch', { name: 'Live' }).click();
});

test('a selected part is not mixed up with a new one in front of it', async () => {
  await write('cube(10);');
  await expect.poll(size).toEqual([10, 10, 10]);
  await page.getByRole('button', { name: 'Default view' }).click();
  const bar = page.getByRole('group', { name: 'Move and resize' });
  await page.getByRole('button', { name: 'Move and resize parts' }).click();
  await page.locator('.model-pane canvas').click();
  await expect.poll(() => bar.getByLabel('Width').inputValue()).toBe('10');
  await write('cube(2);\ncube(10);');
  await finished();
  await expect.poll(() => bar.getByLabel('Width').count()).toBe(0);
});

test('draws on a face, and adds the sketch or cuts it out', async () => {
  const source =
    '$fn = 40;\ndifference() {\n  cube([40, 30, 12]);\n  translate([20, 15, 4]) cylinder(h = 30, r = 6);\n}\ntranslate([20, 15, 0]) sphere(5);';
  await write(source);
  await expect.poll(size).toEqual([40, 30, 16.98]);
  await page.getByRole('button', { name: 'Default view' }).click();
  await menu('View options', 'Top');
  const text = () => page.locator('.cm-content').innerText();
  const bar = page.getByRole('form', { name: 'Draw on a face' });
  const status = bar.getByRole('status');
  await page.getByRole('button', { name: 'Draw a sketch on a face' }).click();
  const canvas = page.locator('.model-pane canvas');
  const { x: left, y: top, width, height } = (await canvas.boundingBox())!;
  const [middleX, middleY] = [left + width / 2, top + height / 2];
  // The ball at the bottom of the hole is round.
  await page.mouse.click(middleX + 14, middleY);
  await expect.poll(() => status.innerText()).toBe('This surface is not flat. Click a flat face.');
  await page.mouse.click(middleX - 110, middleY);
  await expect.poll(() => status.innerText()).toMatch(/^Press at a corner/);

  // From near the centre of the hole, which takes the cursor, to a corner of the plate.
  await page.mouse.move(middleX + 4, middleY - 3);
  await expect.poll(() => page.locator('.sketch-lines .dimensions').innerText()).toBe('20, 15');
  await page.mouse.down();
  const scale = await page.evaluate(() => {
    const [low, high] = [
      ...document
        .querySelector('.sketch-lines .snaps')!
        .getAttribute('d')!
        .matchAll(/M([\d.]+) ([\d.]+)/g),
    ]
      .map((match) => Number(match[1]))
      .reduce(([low, high], x) => [Math.min(low!, x), Math.max(high!, x)], [Infinity, -Infinity]);
    return (high! - low!) / 40;
  });
  await page.mouse.move(middleX + 10 * scale, middleY - 10 * scale, { steps: 3 });
  await page.mouse.move(middleX + 20 * scale + 3, middleY - 15 * scale - 3, { steps: 3 });
  await expect.poll(() => page.locator('.sketch-lines .dimensions').innerText()).toBe('20 × 15');
  await page.mouse.up();
  await expect.poll(() => status.innerText()).toBe('translate([0, 0, 12]) linear_extrude(5) sketch()');
  expect(await text()).toBe(source);

  // Sizes can be typed, and a second shape inside is a hole.
  await bar.getByLabel('Width').fill('16');
  await bar.getByLabel('Length').fill('10');
  await bar.getByRole('button', { name: 'Circle' }).click();
  await page.mouse.click(middleX + 8 * scale, middleY - 5 * scale);
  await page.mouse.click(middleX + 11 * scale, middleY - 5 * scale);
  await bar.getByLabel('X').fill('28');
  await bar.getByLabel('Y').fill('20');
  await bar.getByLabel('Radius').fill('2');
  await bar.getByRole('button', { name: 'Cut' }).click();
  await bar.getByLabel('Depth').fill('0');
  await expect.poll(() => status.innerText()).toBe('The depth has to be above 0.');
  await bar.getByLabel('Depth').fill('3');
  await expect.poll(() => status.innerText()).toBe('translate([0, 0, 9]) linear_extrude(3.01) sketch()');
  await bar.getByRole('button', { name: 'Apply' }).click();
  const code = `  translate([0, 0, 9]) linear_extrude(3.01) sketch() {
      point("a", [20, 15], fixed = true);
      point("b", [36, 15]);
      point("c", [36, 25]);
      point("d", [20, 25]);`;
  await expect.poll(text).toContain(code);
  expect(await text()).toContain('distance("a", "b", 16);');
  expect(await text()).toContain('radius("round2", 2);');
  await expect.poll(() => status.innerText()).toBe('Click a flat face to draw on it.');
  await finished();
  expect(await log()).toMatch(/^Output of echo/);
  await page.locator('.cm-content').press('Control+Z');
  expect(await text()).toBe(source);
});

test('draws an outline on a side by clicking its corners', async () => {
  await write('cube([40, 30, 20]);');
  await expect.poll(size).toEqual([40, 30, 20]);
  await page.getByRole('button', { name: 'Default view' }).click();
  await menu('View options', 'Right');
  const bar = page.getByRole('form', { name: 'Draw on a face' });
  const status = bar.getByRole('status');
  await page.getByRole('button', { name: 'Draw a sketch on a face' }).click();
  const { x: left, y: top, width, height } = (await page.locator('.model-pane canvas').boundingBox())!;
  const click = (x: number, y: number) => page.mouse.click(left + width / 2 + x, top + height / 2 + y);
  await click(0, 0);
  await expect.poll(() => status.innerText()).toMatch(/^Press at a corner/);
  await bar.getByRole('button', { name: 'Outline' }).click();
  for (const [x, y] of [
    [-60, 40],
    [60, 40],
    [90, -90],
  ] as const)
    await click(x, y);
  // Escape gives up a press, and then the last corner.
  await page.mouse.move(left + width / 2 + 20, top + height / 2 - 90);
  await page.mouse.down();
  await page.keyboard.press('Escape');
  await page.mouse.up();
  await page.keyboard.press('Escape');
  await click(0, -40);
  expect(await status.innerText()).toMatch(/^Click the corners/);
  // Another finger does not draw.
  const canvas = page.locator('.model-pane canvas');
  await page.mouse.move(left + width / 2 - 57, top + height / 2 + 43);
  await page.mouse.down();
  for (const type of ['pointerdown', 'pointerup'])
    await canvas.dispatchEvent(type, { pointerId: 99, button: 0, clientX: left + width / 2 + 90, clientY: top + height / 2 - 90 });
  await page.mouse.up();
  await expect.poll(() => status.innerText()).toBe('translate([40, 0, 0]) rotate([90, 0, 90]) linear_extrude(5) sketch()');
  await bar.getByRole('button', { name: 'Apply' }).click();
  await expect.poll(size).toEqual([45, 30, 20]);
  await expect.poll(() => page.locator('.cm-content').innerText()).toContain('line("side3", "p3", "p1");');
});

test('writes into a closed file with other line ends, at the right place', async () => {
  await page
    .locator('.sidebar input[type=file]')
    .setInputFiles([{ name: 'plate.scad', mimeType: 'text/plain', buffer: Buffer.from('// a\r\n// b\r\ncube([40, 30, 12]);\r\n') }]);
  await expect.poll(size).toEqual([40, 30, 12]);
  await menu('Actions for plate.scad', 'Always run this file');
  await page.getByRole('button', { name: 'Close plate.scad' }).click();
  await page.getByRole('button', { name: 'Default view' }).click();
  await menu('View options', 'Top');
  await expect.poll(() => page.locator('.tab').allInnerTexts()).toEqual(['parts-box.scad']);
  await finished();
  await page.getByRole('button', { name: 'Fillet or chamfer edges' }).click();
  const bar = page.getByRole('form', { name: 'Round or slant edges' });
  await clickToTheRight(async () => !(await bar.getByRole('status').innerText()).startsWith('Click'));
  await bar.getByRole('button', { name: 'Apply' }).click();
  await expect
    .poll(() => page.locator('.cm-content').innerText())
    .toMatch(/^\/\/ a\n\/\/ b\nfillet_edges\(1, ">Z and >X"\)\ncube\(\[40, 30, 12\]\);\n+$/);
});

test('does not mix up an old model and new code', async () => {
  await write('cube([40, 30, 12]);');
  await expect.poll(size).toEqual([40, 30, 12]);
  await page.getByRole('button', { name: 'Default view' }).click();
  await menu('View options', 'Top');
  await page.getByRole('switch', { name: 'Live' }).click();
  await write('// new\ncube([40, 30, 12]);');
  await page.getByRole('button', { name: 'Fillet or chamfer edges' }).click();
  const bar = page.getByRole('form', { name: 'Round or slant edges' });
  const status = bar.getByRole('status');
  await clickToTheRight(async () => !(await status.innerText()).startsWith('Click'));
  await expect.poll(() => status.innerText()).toContain('older than the code');
  // Without the live preview, the change shows its result too.
  await page.keyboard.press('F5');
  await expect.poll(() => status.innerText()).toMatch(/^Click/);
  await clickToTheRight(async () => !(await status.innerText()).startsWith('Click'));
  await bar.getByRole('button', { name: 'Apply' }).click();
  await expect.poll(() => status.innerText()).toMatch(/^Click/);
  await expect.poll(() => page.locator('.cm-content').innerText()).toBe('// new\nfillet_edges(1, ">Z and >X")\ncube([40, 30, 12]);');
});

test('rotation rings snap by radius and scale boxes edit factors', async () => {
  const source = 'rotate([0,0,0]) scale([1,1,1]) cube([40,30,12], center=true);';
  await write(source);
  await expect.poll(size).toEqual([40, 30, 12]);
  await page.getByRole('button', { name: 'Default view' }).click();
  await menu('View options', 'Top');
  const row = (name: string) => page.getByRole('treeitem', { name }).first();
  const text = () => page.locator('.cm-content').innerText();
  await page.locator('.cm-line').getByText('rotate', { exact: true }).click();
  const ring = page.getByRole('slider', { name: 'Rotate Z' });
  const line = ring.locator('.line');
  await line.waitFor({ state: 'visible', timeout: 5000 });
  expect(await page.locator('[data-ring]').count()).toBe(3);
  expect(await page.locator('[data-move]').count()).toBe(0);
  const bar = page.getByRole('group', { name: 'Move and resize' });
  expect(await bar.getByLabel('Z°').inputValue()).toBe('0');
  const box = (await line.boundingBox())!;
  const x = box.x + box.width / 2,
    y = box.y + box.height / 2,
    r = box.width / 2;
  await page.mouse.move(x + r, y);
  await page.mouse.down();
  const angle = (38 * Math.PI) / 180;
  for (const [radius, value] of [
    [0.5, 45],
    [1, 40],
    [1.35, 38],
    [0.5, 45],
  ] as const) {
    await page.mouse.move(x + radius * r * Math.cos(angle), y - radius * r * Math.sin(angle));
    await expect.poll(() => ring.getAttribute('aria-valuenow')).toBe(String(value));
  }
  await expect.poll(text).toBe(source.replace('0,0,0', '0,0,45'));
  await page.mouse.up();
  await expect.poll(() => page.locator('.cm-preview-edit').count()).toBe(0);
  await expect.poll(text).toBe(source.replace('0,0,0', '0,0,45'));
  await row('scale').click();
  const scale = page.getByRole('slider', { name: 'Scale X' });
  await scale.locator('rect').waitFor({ state: 'visible', timeout: 5000 });
  expect(await page.locator('[data-ring],[data-move]').count()).toBe(0);
  expect(await bar.getByLabel('X×').inputValue()).toBe('1');
  expect(await page.locator('[data-size]').count()).toBe(14);
  await dragHandle('Scale X', 35, -35);
  await page.mouse.up();
  await expect.poll(text).toMatch(/^rotate\(\[0,0,45\]\) scale\(\[1\.\d+,1,1\]/);
});

test('resize shows face and corner boxes and edits the selected call', async () => {
  const source = 'resize([40,30,12]) cube(2,center=true);';
  await write(source);
  await expect.poll(size).toEqual([40, 30, 12]);
  await page.getByRole('button', { name: 'Default view' }).click();
  await menu('View options', 'Top');
  await page.locator('.cm-line').getByText('resize', { exact: true }).click();
  await expect.poll(() => page.locator('[data-size]').count()).toBe(14);
  expect(await page.locator('[data-move]').count()).toBe(0);
  const text = () => page.locator('.cm-content').innerText();
  await dragHandle('Proportional corner 8', 32, -24);
  await page.mouse.up();
  await expect.poll(async () => (await size())[0]).toBeGreaterThan(40);
  const [x, y, z] = await size();
  expect(y).toBeCloseTo(x! * 0.75, 1);
  expect(z).toBeCloseTo(x! * 0.3, 1);
  expect(await text()).toMatch(/^resize\(\[.*\]\) cube\(2,center=true\);$/);
  await dragHandle('Width opposite X', -40, 0);
  await page.mouse.up();
  await expect.poll(async () => (await size())[0]).toBeGreaterThan(x!);
  expect((await size()).slice(1)).toEqual([y, z]);
});

test('outline eyes hide individual instances without editing code', async () => {
  const source = 'for (x=[0,30]) translate([x,0,0]) cube(10);';
  await write(source);
  await expect.poll(size).toEqual([40, 10, 10]);
  const tree = page.getByRole('tree', { name: 'Outline' });
  const eye = (name: string) => tree.getByRole('button', { name });
  await eye('Hide translate').first().click();
  await expect.poll(size).toEqual([10, 10, 10]);
  expect(await page.locator('.cm-content').innerText()).toBe(source);
  await eye('Show translate').click();
  await expect.poll(size).toEqual([40, 10, 10]);
  await eye('Hide for').click();
  await eye('Show for').waitFor();
  await page.getByRole('button', { name: 'Show all', exact: true }).click();
  await expect.poll(size).toEqual([40, 10, 10]);
});

test('eyes keep the active render branch', async () => {
  await write('if ($preview) cube(8); else cube(16); translate([30,0,0]) cube(4);');
  await expect.poll(size).toEqual([34, 8, 8]);
  await page.keyboard.press('F6');
  await expect.poll(size).toEqual([34, 16, 16]);
  await page.getByRole('button', { name: 'Hide translate on line 1' }).click();
  await expect.poll(size).toEqual([16, 16, 16]);
});
