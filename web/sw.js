// The playground's service worker. It has one job: let a program wait for a line typed on the page.
//
// The interpreter runs in a Web Worker (worker.js), and WebAssembly code cannot pause to wait for
// an event. What the worker can do is make a synchronous request, which blocks it until the answer
// comes. So when a program reads its standard input (input(), read_stdin(), confirm()), the worker
// tells the page that it is waiting and requests __balm_stdin?key=K; this service worker holds that
// request until the page posts the line typed for K.
//
// Requests:  __balm_stdin?ping     {ready: true, build}: tells the worker that it can wait here
//            __balm_stdin?key=K    {text}: what was typed, null for the end of input;
//                                  {wait: true} when nothing came for a while: ask again
// Messages:  {key, text}           from the page: the answer for K
//
// Every other request goes to the network as if this file did not exist.

const BUILD = "dev"; // the commit: pages.yml writes it here (see playground.js)
const ROUTE = new URL("__balm_stdin", self.registration.scope).href;
// A browser stops a service worker that keeps one event open for minutes: answer before that.
const HOLD_MS = 20000;

const held = new Map(); // key -> respond(answer), for a request that is waiting
const early = new Map(); // key -> text, for an answer that came before its request

const reply = (body) =>
  new Response(JSON.stringify(body), { headers: { "content-type": "application/json", "cache-control": "no-store" } });

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));

self.addEventListener("message", (event) => {
  const { key, text } = event.data ?? {};
  if (typeof key !== "string") return;
  const respond = held.get(key);
  if (respond) respond({ text });
  else early.set(key, text);
});

self.addEventListener("fetch", (event) => {
  const url = new URL(event.request.url);
  if (url.origin + url.pathname !== ROUTE) return;
  if (url.searchParams.has("ping")) {
    event.respondWith(reply({ ready: true, build: BUILD }));
    return;
  }
  const key = url.searchParams.get("key") ?? "";
  if (early.has(key)) {
    const text = early.get(key);
    early.delete(key);
    event.respondWith(reply({ text }));
    return;
  }
  event.respondWith(
    new Promise((resolve) => {
      const respond = (answer) => {
        clearTimeout(timer);
        if (held.get(key) === respond) held.delete(key);
        resolve(reply(answer));
      };
      const timer = setTimeout(() => respond({ wait: true }), HOLD_MS);
      held.set(key, respond);
    }),
  );
});
