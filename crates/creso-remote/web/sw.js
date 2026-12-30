const CACHE_NAME = "creso-remote-v57";
const STATIC_ASSETS = [
  "/",
  "/index.html",
  "/styles.css",
  "/app.js",
  "/api.js",
  "/background.js",
  "/chat_choice.js",
  "/chat_live.js",
  "/chat_scroll.js",
  "/chat_switch.js",
  "/clipboard.js",
  "/host_theme.js",
  "/image_viewer.js",
  "/images.js",
  "/markdown.js",
  "/message_author.js",
  "/message_time.js",
  "/notice.js",
  "/pilot.js",
  "/pilot_runs.js",
  "/preferences.js",
  "/restore.js",
  "/routine_form.js",
  "/routine_sheet.js",
  "/routines.js",
  "/schedule.js",
  "/send_guard.js",
  "/subagents.js",
  "/swipe_archive.js",
  "/theme_picker.js",
  "/usage.js",
  "/manifest.json",
  "/icon-192.png",
  "/icon-512.png",
];

self.addEventListener("install", (event) => {
  event.waitUntil(
    caches
      .open(CACHE_NAME)
      .then((cache) => cache.addAll(STATIC_ASSETS))
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) =>
        Promise.all(
          keys
            .filter((key) => key !== CACHE_NAME)
            .map((key) => caches.delete(key)),
        ),
      )
      .then(() => self.clients.claim()),
  );
});

self.addEventListener("fetch", (event) => {
  const url = new URL(event.request.url);
  if (event.request.method !== "GET" || url.pathname.startsWith("/api/")) {
    return;
  }

  event.respondWith(
    fetch(event.request)
      .then((response) => {
        if (response.ok) {
          const copy = response.clone();
          caches.open(CACHE_NAME).then((cache) => cache.put(event.request, copy));
        }
        return response;
      })
      .catch(() => caches.match(event.request)),
  );
});
