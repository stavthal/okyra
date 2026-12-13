// The notes page's backend for the benchmark: answers its API calls from a
// service worker, since the fixture server only serves files.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));
self.addEventListener("fetch", (event) => {
  const url = new URL(event.request.url);
  if (url.pathname.endsWith("/api/notes/4471") && event.request.method === "PUT") {
    const body = JSON.stringify({ error: "workspace storage quota exceeded", code: "QX-2207", retry: false });
    event.respondWith(new Response(body, { status: 500, headers: { "Content-Type": "application/json" } }));
  } else if (url.pathname.endsWith("/api/notes/4471")) {
    const body = JSON.stringify({ id: 4471, title: "Quarterly plan", text: "Ship the beta in March." });
    event.respondWith(new Response(body, { headers: { "Content-Type": "application/json" } }));
  }
});
