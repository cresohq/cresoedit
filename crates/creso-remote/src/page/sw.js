// Takes the place of the service worker of the web app, which is gone: deletes what it cached,
// removes itself, and loads the open windows again, so they show the page of today.
self.addEventListener("install", () => self.skipWaiting());

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      for (const key of await caches.keys()) await caches.delete(key);
      await self.registration.unregister();
      for (const client of await self.clients.matchAll({ type: "window" })) {
        await client.navigate(client.url).catch(() => {});
      }
    })(),
  );
});
