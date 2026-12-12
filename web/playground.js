// The Balm playground: an editor, a prompt and the interpreter (as WebAssembly, in a worker).
//
//   worker.js   runs programs and the prompt's session; ending the worker is how Stop works
//   wasi.js     what the interpreter needs from its host: files in memory, a clock, output
//   sw.js       a service worker that passes a line typed here to a program waiting for it
//   this file   the page; a second copy of the interpreter here colors the text as you type

import { MemoryFS, Wasi } from "./wasi.js";

// The examples offered above the editor (web/examples/NAME.balm). test.mjs checks the list.
const EXAMPLES = [
  ["1-hello", "Hello"],
  ["2-files", "Files"],
  ["3-data", "CSV and JSON"],
  ["4-text", "Text and patterns"],
  ["5-errors", "Errors"],
  ["6-arguments", "Arguments"],
];

const $ = (id) => document.getElementById(id);
const el = {
  examples: $("examples"), revert: $("revert"), args: $("args"), run: $("run"), stop: $("stop"),
  code: $("code"), paint: $("paint"), gutter: $("gutter"), status: $("status"),
  console: $("console"), output: $("output"), prompt: $("prompt"), label: $("prompt-label"),
  entry: $("entry"), entryPaint: $("entry-paint"), clear: $("clear"), reset: $("reset"), files: $("files"),
};

// ------------------------------------------------------------ terminal colors

const SGR = /\x1b\[([0-9;]*)m/g;
const OTHER_ESCAPES = /\x1b\[[0-9;?]*[A-Za-ln-z]/g;

/** Turns text with ANSI color codes into [classes, text] pieces. Keeps its state between
 *  calls, because output arrives in chunks that can end in the middle of anything. */
class Ansi {
  constructor() {
    this.rest = "";
    this.reset();
  }

  reset() {
    this.color = "";
    this.flags = new Set();
  }

  classes() {
    return [this.color, ...this.flags].filter(Boolean).join(" ");
  }

  apply(codes) {
    for (const code of codes === "" ? [0] : codes.split(";").map(Number)) {
      if (code === 0) this.reset();
      else if (code === 1) this.flags.add("b");
      else if (code === 2) this.flags.add("d");
      else if (code === 3) this.flags.add("i");
      else if (code === 4) this.flags.add("u");
      else if (code === 7) this.flags.add("rev");
      else if (code === 22) (this.flags.delete("b"), this.flags.delete("d"));
      else if (code === 23) this.flags.delete("i");
      else if (code === 24) this.flags.delete("u");
      else if (code === 27) this.flags.delete("rev");
      else if (code === 39) this.color = "";
      else if ((code >= 30 && code <= 37) || (code >= 90 && code <= 97)) this.color = `c${code}`;
    }
  }

  feed(text) {
    text = (this.rest + text).replace(/\r\n?/g, "\n").replace(OTHER_ESCAPES, "");
    // an escape sequence cut off by the end of the chunk waits for the next one
    const cut = /\x1b(\[[0-9;?]*)?$/.exec(text);
    this.rest = cut ? cut[0] : "";
    if (cut) text = text.slice(0, cut.index);
    const pieces = [];
    let at = 0;
    for (const match of text.matchAll(SGR)) {
      if (match.index > at) pieces.push([this.classes(), text.slice(at, match.index)]);
      this.apply(match[1]);
      at = match.index + match[0].length;
    }
    if (at < text.length) pieces.push([this.classes(), text.slice(at)]);
    return pieces;
  }
}

function nodes(pieces) {
  const fragment = document.createDocumentFragment();
  for (const [classes, text] of pieces) {
    if (classes) {
      const span = document.createElement("span");
      span.className = classes;
      span.textContent = text;
      fragment.append(span);
    } else {
      fragment.append(text);
    }
  }
  return fragment;
}

const colored = (text) => nodes(new Ansi().feed(text));
const plain = (text) => text.replace(SGR, "").replace(OTHER_ESCAPES, "");

// ------------------------------------------------------------------ the console

const stream = new Ansi();
let queued = [];
let frame = 0;
let anchor = null; // where the answer to the newest entry begins

function write(pieces) {
  queued.push(...pieces);
  if (!frame) frame = requestAnimationFrame(flush);
}

function flush() {
  frame = 0;
  if (queued.length === 0) return;
  // a program that prints without end must not bury the page: keep the newest part
  let size = 0;
  let from = queued.length;
  while (from > 0 && size < 400000) size += queued[--from][1].length;
  if (from > 0) queued.splice(0, from, ["note", "\n... (earlier output skipped) ...\n"]);
  el.output.append(nodes(queued));
  queued = [];
  while (el.output.childNodes.length > 6000) el.output.firstChild.remove();
  el.console.scrollTop = el.console.scrollHeight;
}

/** A text to read was shown (help, a file): if it is taller than the console, go to its start. */
function readFromTop() {
  flush();
  const box = el.console;
  if (anchor && anchor.isConnected && box.scrollHeight - anchor.offsetTop > box.clientHeight) {
    box.scrollTop = Math.max(0, anchor.offsetTop - 6);
  }
}

function note(text) {
  stream.reset();
  write([["note", text.endsWith("\n") ? text : text + "\n"]]);
}

/** Mark the start of an answer. */
function mark() {
  flush();
  anchor = document.createElement("span");
  el.output.append(anchor);
}

/** How many characters fit on a line of the console. */
function columns() {
  const probe = document.createElement("span");
  probe.textContent = "0".repeat(50);
  probe.style.visibility = "hidden";
  el.output.append(probe);
  const width = probe.getBoundingClientRect().width / 50;
  probe.remove();
  const room = el.console.clientWidth - 24; // its padding
  return width > 0 ? Math.max(30, Math.min(100, Math.floor(room / width) - 1)) : 80;
}

// ------------------------------------------------- the interpreter in its worker

let wasmModule = null;
let worker = null;
let nextId = 1;
let busy = false;
let snapshot = null; // the files after the last request, to put back when the worker is replaced
const waiting = new Map();

async function loadModule() {
  try {
    return await WebAssembly.compileStreaming(fetch("balm.wasm"));
  } catch {
    // a server that does not say "application/wasm"
    const response = await fetch("balm.wasm");
    if (!response.ok) throw new Error(`balm.wasm: ${response.status} ${response.statusText}`);
    return WebAssembly.compile(await response.arrayBuffer());
  }
}

function startWorker(restore) {
  worker = new Worker(new URL("worker.js", import.meta.url), { type: "module" });
  worker.onmessage = ({ data }) => {
    if (data.out) {
      write(stream.feed(data.text));
      return;
    }
    if (data.ask !== undefined) {
      ask(data.ask);
      return;
    }
    if (data.cannotAsk) {
      cannotAsk();
      return;
    }
    const request = waiting.get(data.id);
    if (!request) return;
    waiting.delete(data.id);
    if (data.snapshot !== undefined) snapshot = data.snapshot;
    if (data.files) showFiles(data.files);
    if (data.crashed !== undefined || data.failed !== undefined) request.reject(new Crash(data.crashed ?? data.failed));
    else request.resolve(data.result);
  };
  worker.onerror = (event) => {
    event.preventDefault();
    for (const request of waiting.values()) request.reject(new Crash(event.message || "the worker failed to start"));
    waiting.clear();
  };
  return request("boot", { module: wasmModule, restore });
}

/** What a restart does to the files (they come back unless there were too many to keep a copy). */
const filesNote = () => (snapshot ? "files were kept" : "the files are as they were at the beginning");

class Crash extends Error {}
class Stopped extends Error {}

function request(op, fields = {}) {
  return new Promise((resolve, reject) => {
    const id = nextId++;
    waiting.set(id, { resolve, reject });
    worker.postMessage({ id, op, ...fields });
  });
}

/** Replace the worker: the only way to stop WebAssembly code that is running. */
async function restart(restore) {
  stopAsking();
  worker.terminate();
  for (const request of waiting.values()) request.reject(new Stopped());
  waiting.clear();
  await startWorker(restore);
}

function setBusy(now) {
  busy = now;
  el.run.disabled = now;
  el.stop.disabled = !now;
  el.prompt.classList.toggle("busy", now);
}

/** Run one request with the page showing that it is busy. Returns undefined if it was stopped
 *  or the interpreter crashed (both are reported in the console). */
async function work(op, fields) {
  if (busy) return undefined;
  setBusy(true);
  try {
    return await request(op, fields);
  } catch (error) {
    if (error instanceof Stopped) return undefined;
    stopAsking();
    flush();
    note(`\nThe interpreter stopped working (${error.message}). It was started again: variables are gone, ${filesNote()}.`);
    pending = "";
    showPrompt();
    try {
      await restart(snapshot);
    } catch (again) {
      note(`It could not be started again: ${again.message}. Reload the page.`);
    }
    return undefined;
  } finally {
    setBusy(false);
  }
}

// -------------------------------------------- coloring: a second interpreter, here

let local = null;

async function startLocal() {
  let text = "";
  const wasi = new Wasi({
    fs: new MemoryFS(),
    env: { FORCE_COLOR: "1" },
    output: (_fd, bytes) => (text += new TextDecoder().decode(bytes)),
  });
  const instance = await WebAssembly.instantiate(wasmModule, wasi.imports);
  wasi.memory = instance.exports.memory;
  const api = instance.exports;
  const encoder = new TextEncoder();
  let calls = 0;
  const call = (name, source, ...more) => {
    const bytes = encoder.encode(source);
    const ptr = api.balm_alloc(bytes.length);
    new Uint8Array(api.memory.buffer, ptr, bytes.length).set(bytes);
    text = "";
    let result;
    try {
      result = api[name](ptr, bytes.length, ...more);
    } finally {
      api.balm_free(ptr, bytes.length);
    }
    // the interpreter keeps every text it is asked to check, for its error messages: start
    // a new one now and then, in the background, so a long session does not fill the memory
    if (++calls === 2000) startLocal().catch(() => {});
    return { result, text };
  };
  local = {
    highlight: (source, kind) => call("balm_highlight", source, kind).text,
    check: (source) => call("balm_check", source),
  };
}

function highlight(source, kind = 0) {
  if (!local || source === "") return document.createTextNode(source);
  try {
    const text = local.highlight(source, kind);
    // coloring must never change what is shown: if the words differ, show them plain
    return plain(text) === source ? colored(text) : document.createTextNode(source);
  } catch {
    local = null;
    startLocal().then(paintAll, () => {});
    return document.createTextNode(source);
  }
}

// ------------------------------------------------------------------- the editor

let checkTimer = 0;
let badLine = 0;

function paintCode() {
  const source = el.code.value;
  // a last line that is empty still needs its height
  el.paint.replaceChildren(highlight(source), source.endsWith("\n") || source === "" ? " " : "");
  paintGutter();
  syncScroll();
}

function paintGutter() {
  const count = el.code.value.split("\n").length;
  const fragment = document.createDocumentFragment();
  for (let line = 1; line <= count; line++) {
    const row = document.createElement("div");
    row.textContent = line;
    if (line === badLine) row.className = "bad";
    fragment.append(row);
  }
  el.gutter.replaceChildren(fragment);
}

function syncScroll() {
  el.paint.style.transform = `translate(${-el.code.scrollLeft}px, ${-el.code.scrollTop}px)`;
  el.gutter.style.transform = `translateY(${-el.code.scrollTop}px)`;
}

const IDLE = "Ctrl+Enter runs the program. Tab indents; Esc, then Tab leaves the editor.";

function setStatus(text, bad = false) {
  el.status.textContent = text;
  el.status.title = text;
  el.status.classList.toggle("bad", bad);
}

/** Look for a syntax error a moment after the typing stops. */
function checkSoon() {
  clearTimeout(checkTimer);
  checkTimer = setTimeout(() => {
    if (!local) return;
    let line = 0;
    let message = IDLE;
    try {
      const { result, text } = local.check(el.code.value);
      if (result !== 0) {
        const lines = plain(text).split("\n");
        const where = /--> [^:]+:(\d+):(\d+)/.exec(lines[1] ?? "");
        line = where ? Number(where[1]) : 0;
        message = lines[0] + (where ? `  (line ${where[1]})` : "");
      }
    } catch {
      local = null;
      startLocal().catch(() => {});
    }
    // while a program waits for a line, the status says so: show this when it is done waiting
    if (asking !== null) statusBefore = [message, line > 0];
    else setStatus(message, line > 0);
    if (line !== badLine) {
      badLine = line;
      paintGutter();
    }
  }, 350);
}

function insert(textarea, text) {
  // execCommand keeps the browser's undo history; setRangeText is the fallback
  textarea.focus();
  if (!document.execCommand("insertText", false, text)) {
    textarea.setRangeText(text, textarea.selectionStart, textarea.selectionEnd, "end");
    textarea.dispatchEvent(new Event("input", { bubbles: true }));
  }
}

let leaving = false; // Esc was pressed: the next Tab moves the focus instead of indenting

el.code.addEventListener("keydown", (event) => {
  if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
    event.preventDefault();
    runProgram();
  } else if (event.key === "Escape") {
    leaving = true;
    return;
  } else if (event.key === "Tab" && !leaving && !event.ctrlKey && !event.altKey && !event.metaKey) {
    event.preventDefault();
    const { selectionStart: start, selectionEnd: end, value } = el.code;
    const lineStart = value.lastIndexOf("\n", start - 1) + 1;
    if (event.shiftKey) {
      const spaces = Math.min(4, /^ */.exec(value.slice(lineStart))[0].length);
      if (spaces > 0) {
        el.code.setSelectionRange(lineStart, lineStart + spaces);
        insert(el.code, "");
        el.code.setSelectionRange(Math.max(lineStart, start - spaces), Math.max(lineStart, end - spaces));
      }
    } else {
      insert(el.code, " ".repeat(4 - ((start - lineStart) % 4)));
    }
  } else if (event.key === "Enter" && !event.shiftKey && !event.altKey && !event.isComposing) {
    // keep the indentation of the line; one step deeper after an opening bracket
    const { selectionStart: start, value } = el.code;
    const line = value.slice(value.lastIndexOf("\n", start - 1) + 1, start);
    const indent = /^ */.exec(line)[0] + (/[{[(]\s*$/.test(line) ? "    " : "");
    if (indent) {
      event.preventDefault();
      insert(el.code, "\n" + indent);
    }
  }
  leaving = false;
});

el.code.addEventListener("input", () => {
  paintCode();
  checkSoon();
  remember();
});
el.code.addEventListener("scroll", syncScroll);

// what was typed into each example survives choosing another one, and a reload of the tab
const edits = new Map();
const KEY = "balm-playground:";

function remember() {
  const name = el.examples.value;
  edits.set(name, el.code.value);
  el.revert.disabled = false;
  try {
    sessionStorage.setItem(KEY + name, el.code.value);
    sessionStorage.setItem(KEY + "current", name);
  } catch {
    // storage is off or full: the text just lives as long as the page
  }
}

function recall(name) {
  if (edits.has(name)) return edits.get(name);
  try {
    return sessionStorage.getItem(KEY + name);
  } catch {
    return null;
  }
}

async function showExample(name) {
  let text = recall(name);
  el.revert.disabled = text === null;
  if (text === null) {
    try {
      const response = await fetch(`examples/${name}.balm`);
      text = response.ok ? await response.text() : `# could not load this example (${response.status})\n`;
    } catch (error) {
      text = `# could not load this example (${error.message})\n`;
    }
  }
  if (el.examples.value !== name) return; // another one was chosen meanwhile
  el.code.value = text;
  el.code.scrollTop = el.code.scrollLeft = 0;
  el.code.setSelectionRange(0, 0);
  badLine = 0;
  paintCode();
  checkSoon();
  try {
    sessionStorage.setItem(KEY + "current", name);
  } catch {
    // see remember()
  }
}

el.examples.addEventListener("change", () => showExample(el.examples.value));

el.revert.addEventListener("click", () => {
  const name = el.examples.value;
  edits.delete(name);
  try {
    sessionStorage.removeItem(KEY + name);
  } catch {
    // see remember()
  }
  showExample(name);
});

/** Split a command line as a shell would: spaces separate, quotes keep together. */
function splitArguments(line) {
  const out = [];
  for (const match of line.matchAll(/"([^"]*)"|'([^']*)'|(\S+)/g)) {
    out.push(match[1] ?? match[2] ?? match[3]);
  }
  return out;
}

async function runProgram() {
  if (busy) return;
  const args = splitArguments(el.args.value);
  mark();
  note(`\n▶ main.balm${args.length ? " " + args.join(" ") : ""}`);
  const started = performance.now();
  const code = await work("run", { code: el.code.value, args: args.join("\n") });
  if (code === undefined) return;
  flush();
  const took = performance.now() - started;
  const time = took < 1000 ? `${Math.max(1, Math.round(took))} ms` : `${(took / 1000).toFixed(1)} s`;
  note(code === 0 ? `(finished in ${time})` : `(exit code ${code}, after ${time})`);
  setStatus(code === 0 ? `Finished in ${time}.` : `Ended with exit code ${code} after ${time}.`, code !== 0);
}

el.run.addEventListener("click", runProgram);

el.stop.addEventListener("click", async () => {
  if (!busy) return;
  el.stop.disabled = true;
  stopAsking();
  flush();
  note(`\n(stopped: variables are gone, ${filesNote()})`);
  pending = "";
  showPrompt();
  try {
    await restart(snapshot);
  } catch (error) {
    note(`The interpreter could not be started again: ${error.message}. Reload the page.`);
  }
  setStatus("Stopped.");
});

// ------------------------------------------------------------------- the prompt

let pending = ""; // the lines of an entry that is not finished (an open bracket or string)
const history = [];
let historyAt = 0;
let draft = "";

function showPrompt() {
  el.label.textContent = pending ? "  ...>" : "balm>";
}

function paintEntry() {
  const text = el.entry.value;
  el.entry.rows = Math.min(12, text.split("\n").length);
  const painted = asking !== null ? document.createTextNode(text) : highlight(text, pending ? 0 : 1);
  el.entryPaint.replaceChildren(painted, text.endsWith("\n") ? " " : "");
  el.entryPaint.style.transform = `translate(${-el.entry.scrollLeft}px, ${-el.entry.scrollTop}px)`;
}

function setEntry(text) {
  el.entry.value = text;
  el.entry.setSelectionRange(text.length, text.length);
  paintEntry();
}

// ------------------------------------- a program waiting for a line (input(), read_stdin())

let asking = null; // the key of the line the program waits for (see worker.js and sw.js)
let shellDraft = ""; // what was typed at the prompt before the program asked
let statusBefore = ["", false];
let told = false; // that typing cannot reach programs on this page

/** The program asked for a line: the entry line becomes where it is typed, after the prompt
 *  the program printed (that unfinished last line of output moves into the label). */
function ask(key) {
  if (asking === null) {
    shellDraft = el.entry.value;
    statusBefore = [el.status.textContent, el.status.classList.contains("bad")];
  }
  asking = key;
  el.label.replaceChildren(...unfinishedLine());
  el.prompt.classList.add("asking");
  el.entry.placeholder = "the program waits for a line (Ctrl+D: end of input)";
  setEntry("");
  setStatus("The program is waiting for a line: type it in the shell. Enter sends it, Ctrl+D ends the input.");
  el.console.scrollTop = el.console.scrollHeight;
  el.entry.focus({ preventScroll: true });
}

/** Take the last line of the output out of it, if it is not finished yet. */
function unfinishedLine() {
  flush();
  const taken = [];
  for (let node = el.output.lastChild; node; ) {
    const text = node.textContent;
    const at = text.lastIndexOf("\n");
    const before = node.previousSibling;
    if (at === -1) {
      taken.unshift(node);
      node = before;
      continue;
    }
    if (at < text.length - 1) {
      // the line begins inside this piece (a text, or a colored span holding one)
      if (node.nodeType === Node.TEXT_NODE) {
        taken.unshift(node.splitText(at + 1));
      } else if (node.childNodes.length === 1 && node.firstChild.nodeType === Node.TEXT_NODE) {
        const rest = node.cloneNode(false);
        rest.append(node.firstChild.splitText(at + 1));
        taken.unshift(rest);
      }
    }
    break;
  }
  for (const node of taken) node.remove();
  return taken;
}

/** Send the program what was typed: a line, or null for the end of input. */
function answer(text) {
  const key = asking;
  const echo = document.createElement("span");
  if (text === null) echo.append(Object.assign(document.createElement("span"), { className: "note", textContent: "(end of input)" }));
  else echo.textContent = text;
  el.output.append(...el.label.childNodes, echo, "\n");
  doneAsking();
  navigator.serviceWorker.ready.then((registration) =>
    registration.active.postMessage({ key, text: text === null ? null : text + "\n" }),
  );
}

/** The program was stopped while it waited: put its prompt back into the output. */
function stopAsking() {
  if (asking === null) return;
  el.output.append(...el.label.childNodes);
  doneAsking();
}

function doneAsking() {
  asking = null;
  el.prompt.classList.remove("asking");
  el.entry.placeholder = "";
  showPrompt();
  setEntry(shellDraft);
  shellDraft = "";
  setStatus(...statusBefore);
  el.console.scrollTop = el.console.scrollHeight;
}

/** The program wanted a line, and nothing typed here can reach it. */
function cannotAsk() {
  stopAsking();
  if (told) return;
  told = true;
  note("\n(this page cannot pass what you type to the program: the browser did not start its service worker, " +
    "so the program sees the end of input. A reload may help; in a private window it may not work at all.)");
}

async function enter() {
  if (asking !== null) {
    answer(el.entry.value);
    return;
  }
  if (busy) return;
  const text = el.entry.value.replace(/\n+$/, "");
  if (text.trim() !== "" && history[history.length - 1] !== text) history.push(text);
  historyAt = history.length;
  draft = "";

  // show what was typed, as a terminal would
  if (!pending) mark();
  else flush();
  stream.reset();
  const echo = document.createElement("span");
  echo.append(Object.assign(document.createElement("span"), { className: "typed", textContent: el.label.textContent + " " }));
  echo.append(highlight(text, pending ? 0 : 1), "\n");
  el.output.append(echo);
  setEntry("");
  el.console.scrollTop = el.console.scrollHeight;

  const continuing = pending !== "";
  const lastLine = text.slice(text.lastIndexOf("\n") + 1);
  pending += text + "\n";
  const flags = (continuing ? 1 : 0) | (lastLine.trim() === "" ? 2 : 0);
  const step = await work("enter", { text: pending, flags, columns: columns() });
  if (step === undefined) return;
  flush();
  if (step !== 1) pending = "";
  if (step === 2) note("(the session ended: its variables are gone. The next line starts a new one.)");
  showPrompt();
  paintEntry();
  el.entry.focus({ preventScroll: true });
  if (step === 3) readFromTop();
}

el.prompt.addEventListener("submit", (event) => {
  event.preventDefault();
  enter();
});

el.entry.addEventListener("keydown", (event) => {
  const oneLine = !el.entry.value.includes("\n");
  const nothingSelected = el.entry.selectionStart === el.entry.selectionEnd;
  if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
    event.preventDefault();
    enter();
  } else if (asking !== null && event.ctrlKey && (event.key === "d" || event.key === "c")) {
    // as in a terminal: Ctrl+D on an empty line ends the input, Ctrl+C stops the program
    if (event.key === "c" && !nothingSelected) return;
    event.preventDefault();
    if (event.key === "c") el.stop.click();
    else if (el.entry.value === "") answer(null);
  } else if (asking !== null) {
    // the program's line is not an entry for the shell: no history here
  } else if (event.key === "ArrowUp" && oneLine && historyAt > 0) {
    event.preventDefault();
    if (historyAt === history.length) draft = el.entry.value;
    setEntry(history[--historyAt]);
  } else if (event.key === "ArrowDown" && oneLine && historyAt < history.length) {
    event.preventDefault();
    historyAt++;
    setEntry(historyAt === history.length ? draft : history[historyAt]);
  } else if (event.key === "l" && event.ctrlKey) {
    event.preventDefault();
    clearConsole();
  } else if (event.key === "c" && event.ctrlKey && nothingSelected) {
    // as in a terminal: give up the line being typed
    event.preventDefault();
    pending = "";
    setEntry("");
    showPrompt();
  }
});

el.entry.addEventListener("input", paintEntry);
el.entry.addEventListener("scroll", paintEntry);

// a click anywhere in the console goes to the prompt, unless it selected some text
el.console.addEventListener("click", (event) => {
  if (event.target.closest("button, a")) return;
  if (String(getSelection()) === "") el.entry.focus();
});

function clearConsole() {
  queued = [];
  anchor = null;
  stream.reset();
  el.output.replaceChildren();
  el.entry.focus();
}

el.clear.addEventListener("click", clearConsole);

el.reset.addEventListener("click", async () => {
  setBusy(true);
  try {
    await restart(null);
    clearConsole();
    pending = "";
    showPrompt();
    await request("banner");
    note("(started over: variables are gone and the files are as they were at the beginning)");
    setStatus(IDLE);
  } catch (error) {
    note(`The interpreter could not be started again: ${error.message}. Reload the page.`);
  } finally {
    setBusy(false);
  }
});

// -------------------------------------------------------------------- the files

function showFiles(files) {
  const fragment = document.createDocumentFragment();
  fragment.append(files.length ? "Files:" : "No files.");
  for (const file of files.slice(0, 60)) {
    const name = file.path.replace(/^\/work\//, "");
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = name;
    button.title = `${file.size} bytes. Click to show it.`;
    button.addEventListener("click", () => showFile(file.path, name));
    fragment.append(button);
  }
  if (files.length > 60) fragment.append(`and ${files.length - 60} more`);
  el.files.replaceChildren(fragment);
}

async function showFile(path, name) {
  if (busy) return;
  const text = await work("read", { path });
  if (text === undefined) return;
  mark();
  note(`\n── ${name} ──`);
  stream.reset();
  write([["", text === null ? "(it is gone)\n" : text.endsWith("\n") || text === "" ? text : text + "\n"]]);
  note("──");
  readFromTop();
}

// ------------------------------------------------------------------------ start

function paintAll() {
  paintCode();
  paintEntry();
}

/** Links to the repository, worked out from where the page is served (owner.github.io/repo/). */
function showLinks() {
  const owner = /^([a-z0-9-]+)\.github\.io$/i.exec(location.hostname)?.[1];
  const repo = location.pathname.split("/").filter(Boolean)[0];
  if (!owner || !repo) return;
  const home = `https://github.com/${owner}/${repo}`;
  for (const link of document.querySelectorAll("[data-repo]")) {
    link.href = home + link.dataset.repo;
    link.hidden = false;
  }
}

/** Start sw.js, which passes typed lines to a program (see there), before the worker it serves.
 *  Never fails: without it the page works, and a program reading its input finds it at its end. */
async function startServiceWorker() {
  if (!("serviceWorker" in navigator)) return;
  const giveUp = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  try {
    await navigator.serviceWorker.register("sw.js");
    await Promise.race([navigator.serviceWorker.ready, giveUp(5000)]);
    // the first time, it takes the page over a moment after it starts
    if (!navigator.serviceWorker.controller) {
      await Promise.race([new Promise((resolve) => navigator.serviceWorker.addEventListener("controllerchange", resolve, { once: true })), giveUp(1000)]);
    }
  } catch {
    // not allowed here (a private window in some browsers)
  }
}

async function start() {
  showLinks();
  for (const [name, title] of EXAMPLES) el.examples.append(new Option(title, name));
  let current = null;
  try {
    current = sessionStorage.getItem(KEY + "current");
  } catch {
    // see remember()
  }
  el.examples.value = EXAMPLES.some(([name]) => name === current) ? current : EXAMPLES[0][0];
  showPrompt();
  setBusy(true);
  el.stop.disabled = true;
  setStatus("Loading the interpreter...");
  const example = showExample(el.examples.value);
  try {
    if (typeof WebAssembly !== "object") throw new Error("this browser has no WebAssembly");
    [wasmModule] = await Promise.all([loadModule(), startServiceWorker()]);
    await Promise.all([startWorker(null), startLocal()]);
    await example;
    paintAll();
    await request("banner");
    setStatus(IDLE);
    checkSoon();
    setBusy(false);
    if (matchMedia("(min-width: 861px)").matches) el.entry.focus();
  } catch (error) {
    setStatus(`The interpreter could not be loaded: ${error.message}`, true);
    note(`The interpreter could not be loaded: ${error.message}`);
  }
}

start();
