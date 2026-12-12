// The Balm interpreter, off the page's main thread: a program that loops forever cannot freeze
// the page, and the page can stop it by ending this worker and starting another.
//
// Messages in:   {id, op: "boot", module, restore}   start; `restore` = files to put back, or null
//                {id, op: "run", code, args}         run a program (args: one per line)
//                {id, op: "enter", text, flags, columns}   an entry typed at the prompt
//                {id, op: "banner"}                  print the greeting
//                {id, op: "read", path}              the text of a file
// Messages out:  {out: fd, text}                     output as it is printed (1 = stdout, 2 = stderr)
//                {ask: key}                          the program waits for a line: send it to sw.js
//                {cannotAsk: true}                   it wanted one, but sw.js is not there to pass it on
//                {id, result, files, snapshot}       the request is finished (after "boot": also
//                                                    canAsk, whether sw.js was there to wait with, and build)
//                {id, crashed}                       the interpreter broke; it cannot be used again

import { Exit, MemoryFS, Wasi } from "./wasi.js";

const BUILD = "dev"; // the commit: pages.yml writes it here (see playground.js)

// Programs start in this directory, which holds a few files for them to read (web/samples/).
const WORK = "/work";
const SAMPLES = ["config.json", "notes.txt", "people.csv"];
// Files are handed to the page after every request, so that it can put them back when it
// replaces this worker. Past this size they are not, and a restart begins with the samples.
const SNAPSHOT_LIMIT = 4 * 1024 * 1024;

let api, fs;
const encoder = new TextEncoder();
const decoders = { 1: new TextDecoder(), 2: new TextDecoder() };

async function boot(module, restore) {
  fs = new MemoryFS();
  fs.mkdirs("/tmp");
  fs.mkdirs("/home/me");
  fs.mkdirs(WORK);
  if (restore) {
    for (const [path, bytes] of restore) fs.writeFile(path, bytes);
  } else {
    for (const name of SAMPLES) {
      const response = await fetch(`samples/${name}`);
      if (response.ok) fs.writeFile(`${WORK}/${name}`, new Uint8Array(await response.arrayBuffer()));
    }
  }
  const wasi = new Wasi({
    fs,
    env: { FORCE_COLOR: "1", HOME: "/home/me", USER: "me", BALM_PLAYGROUND: "1" },
    output: (fd, bytes) => postMessage({ out: fd, text: decoders[fd].decode(bytes, { stream: true }) }),
    input: typedLine,
  });
  const instance = await WebAssembly.instantiate(module, wasi.imports);
  wasi.memory = instance.exports.memory;
  api = instance.exports;
  if (api._initialize) api._initialize();
  call("run", { code: `cd(${JSON.stringify(WORK)})`, args: "" });
  canAsk = fromServiceWorker("ping")?.ready === true;
}

// ---- standard input: a line typed on the page
//
// WebAssembly code cannot pause here to wait for a message, but a synchronous request blocks it
// until the request is answered. The page's service worker (sw.js) holds that request until the
// page sends what was typed.

const STDIN = new URL("__balm_stdin", import.meta.url).href;
const session = self.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random()}`;
let asked = 0;
let canAsk = false;

/** GET a URL of sw.js and wait for the answer. Null if it did not answer (it is not running). */
function fromServiceWorker(query) {
  try {
    const xhr = new XMLHttpRequest();
    xhr.open("GET", `${STDIN}?${query}`, false);
    xhr.send();
    return xhr.status === 200 ? JSON.parse(xhr.responseText) : null;
  } catch {
    return null;
  }
}

/** The next line typed for the program, with its newline; null for the end of input. */
function typedLine() {
  canAsk ||= fromServiceWorker("ping")?.ready === true;
  if (!canAsk) {
    postMessage({ cannotAsk: true });
    return null;
  }
  const key = `${session}-${++asked}`;
  postMessage({ ask: key });
  for (;;) {
    const answer = fromServiceWorker(`key=${encodeURIComponent(key)}`);
    if (answer === null) {
      postMessage({ cannotAsk: true });
      return null;
    }
    if (!answer.wait) return typeof answer.text === "string" ? encoder.encode(answer.text) : null;
  }
}

/** Call a function of the interpreter that takes texts (and then numbers). */
function withTexts(name, texts, ...numbers) {
  const given = texts.map((text) => {
    const bytes = encoder.encode(text);
    const ptr = api.balm_alloc(bytes.length);
    new Uint8Array(api.memory.buffer, ptr, bytes.length).set(bytes);
    return [ptr, bytes.length];
  });
  try {
    return api[name](...given.flat(), ...numbers);
  } finally {
    for (const [ptr, len] of given) api.balm_free(ptr, len);
  }
}

function call(op, request) {
  switch (op) {
    case "run":
      return withTexts("balm_run", [request.code, request.args ?? ""]);
    case "enter":
      return withTexts("balm_enter", [request.text], request.flags ?? 0, request.columns ?? 0);
    case "banner":
      return api.balm_banner();
    case "read": {
      const bytes = fs.readFile(request.path);
      return bytes === null ? null : new TextDecoder().decode(bytes);
    }
    default:
      throw new Error(`unknown request: ${op}`);
  }
}

function state() {
  const files = fs.list(WORK);
  const size = files.reduce((sum, file) => sum + file.size, 0);
  const snapshot = size <= SNAPSHOT_LIMIT ? files.map((file) => [file.path, fs.readFile(file.path).slice()]) : null;
  return { files, snapshot };
}

let ready = null;
let broken = null;

onmessage = async ({ data }) => {
  if (data.op === "boot") {
    ready = boot(data.module, data.restore).then(
      () => postMessage({ id: data.id, result: "ready", canAsk, build: BUILD, ...state() }),
      (error) => {
        broken = String(error && error.message ? error.message : error);
        postMessage({ id: data.id, crashed: broken });
      },
    );
    return;
  }
  await ready;
  if (broken !== null) {
    postMessage({ id: data.id, crashed: broken });
    return;
  }
  let result;
  try {
    result = call(data.op, data);
  } catch (error) {
    if (error instanceof Exit) {
      result = error.code;
    } else {
      // a trap inside the interpreter (out of memory, the stack ran out): its memory can be
      // in any state now
      broken = String(error && error.message ? error.message : error);
      postMessage({ id: data.id, crashed: broken });
      return;
    }
  }
  postMessage({ id: data.id, result, ...state() });
};
