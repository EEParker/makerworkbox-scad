import '@fontsource/barlow-semi-condensed/latin-400.css';
import '@fontsource/barlow-semi-condensed/latin-500.css';
import '@fontsource/barlow-semi-condensed/latin-600.css';
import '@fontsource-variable/jetbrains-mono/index.css';
import './styles.css';
import { createRoot } from 'react-dom/client';
import { encode, unpackLink } from './lib/files.ts';
import { loadExample, starter } from './lib/examples.ts';
import { embedded, isGuest, lastProject, mayLeave, notify, setOverrides, showProject, useApp } from './store.ts';
import { App } from './ui/app.tsx';

/** Opens what the link contains, or the last project, or an example on the first visit. */
async function openFirst() {
  const { host } = useApp.getState();
  const initial = await host.initial?.();
  if (initial) return showProject(initial.project, initial.file);
  const { hash } = location;
  try {
    const shared = unpackLink(hash);
    if (shared) {
      history.replaceState(null, '', location.pathname + location.search);
      const files = Object.fromEntries(Object.entries(shared.files).map(([path, text]) => [path, encode(text)]));
      const project = await host.create(shared.name.slice(0, 100), files);
      if (project) {
        await showProject(project, shared.main);
        if (shared.overrides) setOverrides(shared.main, shared.overrides);
        return;
      }
    }
  } catch (error) {
    notify(`The link could not be opened: ${(error as Error).message}`, 'error');
  }
  const known = await host.projects();
  const last = known.find((info) => info.id === lastProject()) ?? known[0];
  if (last) return showProject(await host.open(last.id));
  const project = await host.create(starter.title, await loadExample(starter));
  if (project) await showProject(project, starter.file);
}

async function start() {
  if (import.meta.env.MODE === 'desktop') {
    const host = (await import('./host/desktop.ts')).desktopHost();
    host.onClose?.(mayLeave);
    useApp.setState({ host });
  } else if (embedded !== undefined) {
    useApp.setState({ phonePane: 'model' });
    (await import('./embed.ts')).startEmbedding();
    createRoot(document.getElementById('root')!).render(<App />);
    return;
  } else useApp.setState({ host: (await import('./host/web.ts')).webHost() });
  createRoot(document.getElementById('root')!).render(<App />);
  await openFirst().catch((error: Error) => notify(error.message, 'error'));
  if (import.meta.env.MODE === 'desktop' && import.meta.env.PROD) {
    void import('./host/updates.ts').then(({ checkUpdates }) => {
      void checkUpdates(true);
      window.setInterval(() => void checkUpdates(true), 86_400_000);
    });
  }
  if (import.meta.env.MODE !== 'desktop' && isGuest) (await import('./embed.ts')).startEmbedding();
  if (import.meta.env.PROD && 'serviceWorker' in navigator && useApp.getState().host.platform === 'web') {
    navigator.serviceWorker.register('./service-worker.js').catch(() => {
      // Without it the app needs a network connection, but it works.
    });
  }
}

void start();
