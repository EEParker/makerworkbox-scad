// Built by the `offline` plugin in vite.config.ts, which fills in the version and the files.
const cacheName = 'makerworkbox-scad-' + '__VERSION__';
const files = ['__FILES__'];

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches
      .open(cacheName)
      .then((cache) => cache.addAll(files))
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener('activate', (event) => {
  const removeOld = async () => {
    for (const name of await caches.keys()) {
      if (name.startsWith('makerworkbox-scad-') && name !== cacheName) await caches.delete(name);
    }
    await self.clients.claim();
  };
  event.waitUntil(removeOld());
});

self.addEventListener('fetch', (event) => {
  const { request } = event;
  if (request.method !== 'GET' || new URL(request.url).origin !== location.origin) return;
  const answer = async () => {
    const cache = await caches.open(cacheName);
    // The page itself comes from the network when there is one, so that updates arrive.
    const page = async () => (await cache.match(request, { ignoreVary: true })) ?? cache.match('./', { ignoreVary: true });
    if (request.mode === 'navigate') return fetch(request).catch(page);
    // Servers that vary answers by origin would make the match fail. The names of the files change with their contents.
    return (await cache.match(request, { ignoreVary: true })) ?? fetch(request);
  };
  event.respondWith(answer());
});
