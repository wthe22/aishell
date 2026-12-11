// Serves the playground from this directory, for working on it:
//
//   cargo build --release -p balm-web --target wasm32-wasip1
//   node web/serve.mjs [port]          then open http://localhost:8377/
//
// balm.wasm is taken straight from the build output, so a rebuild only needs a reload.

import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { dirname, extname, join, normalize, sep } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const wasm = join(here, "../target/wasm32-wasip1/release/balm_web.wasm");
const port = Number(process.argv[2] ?? process.env.PORT ?? 8377);
const types = {
  ".html": "text/html; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".json": "application/json",
  ".wasm": "application/wasm",
};

createServer(async (request, response) => {
  let path = decodeURIComponent(new URL(request.url, "http://localhost").pathname);
  if (path.endsWith("/")) path += "index.html";
  const file = path === "/balm.wasm" ? wasm : normalize(join(here, path));
  if (file !== wasm && !file.startsWith(here + sep)) {
    response.writeHead(403).end("forbidden");
    return;
  }
  try {
    const body = await readFile(file);
    response.writeHead(200, {
      "content-type": types[extname(file)] ?? "text/plain; charset=utf-8",
      "cache-control": "no-store",
    });
    response.end(body);
  } catch {
    response.writeHead(404, { "content-type": "text/plain" }).end("not found");
  }
}).listen(port, "127.0.0.1", () => console.log(`Balm playground: http://localhost:${port}/`));
