// Run in app after building the web engine. Capture the actual viewport or console output.
import { mkdir, writeFile } from 'node:fs/promises';
import { chromium } from 'playwright-core';
import { createServer } from 'vite';

const server = await createServer({ server: { port: 0, strictPort: false }, logLevel: 'error' });
await server.listen();
const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL ?? 'msedge' });
try {
  const page = await browser.newPage({ viewport: { width: 1380, height: 840 }, colorScheme: 'dark' });
  page.setDefaultTimeout(15000);
  await page.goto(server.resolvedUrls.local[0]);
  await page.locator('.status .done').waitFor();
  await page.addStyleTag({
    content:
      '.model-pane { flex:none!important; width:360px!important; height:224px!important } .log {width:360px!important;height:224px!important;flex:none!important;padding:12px!important;background:#182330!important;color:white!important;overflow:hidden!important}',
  });
  await page.evaluate(async () => {
    const { changeSettings } = await import('/src/store.ts');
    changeSettings({ grid: false, axes: false, showConsole: true, followCode: false, edges: false, modelColor: '#e6aa4e' });
  });
  await mkdir('examples/previews', { recursive: true });
  const files = await page.evaluate(async () => (await import('/src/lib/examples.ts')).examples.map((e) => e.file));
  for (const file of files) {
    await page.evaluate(async (file) => {
      const { examples, loadExample } = await import('/src/lib/examples.ts');
      const { createProject } = await import('/src/store.ts');
      const example = examples.find((e) => e.file === file);
      await createProject(example.title, await loadExample(example), file);
    }, file);
    await page.locator('.status .done').waitFor();
    const image = await page.evaluate(async () => {
      const { useApp } = await import('/src/store.ts');
      const { viewportActions } = await import('/src/commands.ts');
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      if (!useApp.getState().run.report.scene?.parts.length) return null;
      return Array.from(new Uint8Array(await viewportActions.picture()));
    });
    const path = 'examples/previews/' + file.replace('.scad', '.png');
    if (image) await writeFile(path, Buffer.from(image));
    else {
      await page.locator('.log').evaluate((el) => (el.scrollTop = 0));
      await page.locator('.log').screenshot({ path });
    }
    console.log(file, image?.length ?? 'console');
  }
} finally {
  await browser.close();
  await server.close();
}
