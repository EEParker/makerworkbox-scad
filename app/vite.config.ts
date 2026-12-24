import { readFileSync } from 'node:fs';
import react from '@vitejs/plugin-react';
import type { Plugin } from 'vite';
import { defineConfig } from 'vitest/config';

/** Adds a service worker that knows every built file, so that the web app starts without a network. */
function offline(): Plugin {
  return {
    name: 'offline',
    apply: 'build',
    generateBundle(_, bundle) {
      const files = ['./', ...Object.keys(bundle).filter((name) => name !== 'index.html'), 'icon.svg', 'manifest.webmanifest', 'licenses.txt'];
      const version = Object.keys(bundle)
        .sort()
        .join()
        .split('')
        .reduce((hash, c) => (hash * 31 + c.charCodeAt(0)) >>> 0, 7);
      const source = readFileSync(new URL('./src/service-worker.js', import.meta.url), 'utf8')
        .replace("'__VERSION__'", JSON.stringify(version.toString(36)))
        .replace("['__FILES__']", JSON.stringify(files));
      this.emitFile({ type: 'asset', fileName: 'service-worker.js', source });
    },
  };
}

export default defineConfig(({ mode }) => ({
  base: './',
  plugins: [react(), mode !== 'desktop' && offline()],
  worker: { format: 'es' },
  server: { port: 5178, strictPort: true, fs: { allow: ['..'] } },
  build: { target: 'es2023', assetsInlineLimit: 0, chunkSizeWarningLimit: 1500 },
  test: { testTimeout: 60_000, hookTimeout: 60_000 },
}));
