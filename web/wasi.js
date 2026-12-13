// The part of WASI (preview 1) that Balm's WebAssembly build uses, for a web page: a file system
// that lives in memory, clocks, random numbers, environment variables and an output stream.
// It has no access to anything outside the page. Used by worker.js, and by test.mjs under Node.

const ERRNO = { SUCCESS: 0, BADF: 8, EXIST: 20, INVAL: 28, ISDIR: 31, NOENT: 44, NOTDIR: 54, NOTEMPTY: 55, NOTSUP: 58, SPIPE: 70 };
const FILETYPE = { CHARACTER_DEVICE: 2, DIRECTORY: 3, REGULAR_FILE: 4 };
const OFLAGS = { CREAT: 1, DIRECTORY: 2, EXCL: 4, TRUNC: 8 };
const FDFLAGS_APPEND = 1;
const ALL_RIGHTS = 0x1fffffffn;

/** Thrown out of the WebAssembly code when the program calls exit(). */
export class Exit extends Error {
  constructor(code) {
    super(`exit ${code}`);
    this.code = code;
  }
}

const now = () => BigInt(Date.now()) * 1000000n;
let nextIno = 1n;

function newDir() {
  return { dir: true, entries: new Map(), mtime: now(), ino: nextIno++ };
}

function newFile(bytes = new Uint8Array(0)) {
  return { dir: false, data: bytes, size: bytes.length, mtime: now(), ino: nextIno++ };
}

/** A tree of directories and files held in memory. Paths are absolute, with `/` separators. */
export class MemoryFS {
  constructor() {
    this.root = newDir();
  }

  /** Walk from `start` along `path`. Returns {parent, name, node}; node is undefined when the
   *  last part does not exist, and the whole result is null when a directory on the way is missing. */
  walk(start, path) {
    const stack = [start];
    const parts = path.split("/").filter((p) => p !== "" && p !== ".");
    let name = "";
    for (let i = 0; i < parts.length; i++) {
      const part = parts[i];
      if (part === "..") {
        if (stack.length > 1) stack.pop();
        continue;
      }
      const dir = stack[stack.length - 1];
      if (!dir.dir) return null;
      const child = dir.entries.get(part);
      if (i === parts.length - 1) {
        return { parent: dir, name: part, node: child };
      }
      if (!child || !child.dir) return null;
      stack.push(child);
      name = part;
    }
    // the path named a directory we are already at ("", ".", "a/..")
    return { parent: null, name, node: stack[stack.length - 1] };
  }

  mkdirs(path) {
    let dir = this.root;
    for (const part of path.split("/").filter(Boolean)) {
      if (!dir.entries.has(part)) dir.entries.set(part, newDir());
      dir = dir.entries.get(part);
    }
    return dir;
  }

  writeFile(path, text) {
    const at = path.lastIndexOf("/");
    const bytes = typeof text === "string" ? new TextEncoder().encode(text) : text;
    this.mkdirs(path.slice(0, at)).entries.set(path.slice(at + 1), newFile(bytes));
  }

  readFile(path) {
    const found = this.walk(this.root, path);
    if (!found || !found.node || found.node.dir) return null;
    return found.node.data.subarray(0, found.node.size);
  }

  /** Every file below `path`, as [{path, size}], sorted. */
  list(path = "/") {
    const out = [];
    const visit = (dir, prefix) => {
      for (const name of [...dir.entries.keys()].sort()) {
        const node = dir.entries.get(name);
        if (node.dir) visit(node, `${prefix}${name}/`);
        else out.push({ path: prefix + name, size: node.size });
      }
    };
    const found = this.walk(this.root, path);
    if (found && found.node && found.node.dir) visit(found.node, path.endsWith("/") ? path : path + "/");
    return out;
  }
}

/** The imports for one WebAssembly instance. Set `memory` once the instance exists. */
export class Wasi {
  /**
   * @param {object} options
   * @param {MemoryFS} options.fs
   * @param {Record<string, string>} [options.env]
   * @param {(fd: number, bytes: Uint8Array) => void} options.output  called for stdout (1) and stderr (2)
   * @param {() => (Uint8Array | null)} [options.input]  called when the program reads standard input
   *   and nothing is left of the last answer: more text (a line typed, with its newline), or null for
   *   the end of input. It may block. Without it, standard input is always at its end.
   */
  constructor({ fs, env = {}, output, input = () => null }) {
    this.fs = fs;
    this.env = Object.entries(env).map(([k, v]) => new TextEncoder().encode(`${k}=${v}\0`));
    this.output = output;
    this.input = input;
    this.stdin = new Uint8Array(0); // what is left of the last answer
    this.memory = null;
    this.fds = new Map([
      [0, { stdio: true }],
      [1, { stdio: true }],
      [2, { stdio: true }],
      [3, { node: fs.root, preopen: "/" }],
    ]);
    this.nextFd = 4;
    const names = [
      "random_get", "environ_get", "environ_sizes_get", "clock_time_get", "fd_close", "fd_fdstat_get",
      "fd_filestat_get", "fd_filestat_set_times", "fd_prestat_get", "fd_prestat_dir_name", "fd_read",
      "fd_readdir", "fd_seek", "fd_write", "path_create_directory", "path_filestat_get", "path_open",
      "path_remove_directory", "path_rename", "path_unlink_file", "poll_oneoff", "proc_exit",
    ];
    this.imports = { wasi_snapshot_preview1: Object.fromEntries(names.map((n) => [n, this[n].bind(this)])) };
  }

  // ---------------------------------------------------------------- memory

  view() {
    return new DataView(this.memory.buffer);
  }

  bytes(ptr, len) {
    return new Uint8Array(this.memory.buffer, ptr, len);
  }

  path(ptr, len) {
    return new TextDecoder().decode(this.bytes(ptr, len));
  }

  /** The (pointer, length) pairs of an iovec array. */
  iovecs(ptr, count) {
    const view = this.view();
    const out = [];
    for (let i = 0; i < count; i++) {
      out.push([view.getUint32(ptr + 8 * i, true), view.getUint32(ptr + 8 * i + 4, true)]);
    }
    return out;
  }

  writeFilestat(ptr, node) {
    const view = this.view();
    view.setBigUint64(ptr, 1n, true); // device
    view.setBigUint64(ptr + 8, node.ino ?? 0n, true);
    view.setUint8(ptr + 16, node.stdio ? FILETYPE.CHARACTER_DEVICE : node.dir ? FILETYPE.DIRECTORY : FILETYPE.REGULAR_FILE);
    view.setBigUint64(ptr + 24, 1n, true); // links
    view.setBigUint64(ptr + 32, BigInt(node.dir || node.stdio ? 0 : node.size), true);
    const time = node.mtime ?? 0n;
    view.setBigUint64(ptr + 40, time, true);
    view.setBigUint64(ptr + 48, time, true);
    view.setBigUint64(ptr + 56, time, true);
  }

  /** Find what a path names, starting at the directory open as `fd`. */
  locate(fd, pathPtr, pathLen) {
    const open = this.fds.get(fd);
    if (!open || !open.node || !open.node.dir) return null;
    return this.fs.walk(open.node, this.path(pathPtr, pathLen));
  }

  // ------------------------------------------------- environment and time

  environ_sizes_get(countPtr, sizePtr) {
    const view = this.view();
    view.setUint32(countPtr, this.env.length, true);
    view.setUint32(sizePtr, this.env.reduce((n, e) => n + e.length, 0), true);
    return ERRNO.SUCCESS;
  }

  environ_get(environPtr, bufPtr) {
    const view = this.view();
    for (const entry of this.env) {
      view.setUint32(environPtr, bufPtr, true);
      this.bytes(bufPtr, entry.length).set(entry);
      environPtr += 4;
      bufPtr += entry.length;
    }
    return ERRNO.SUCCESS;
  }

  clock_time_get(id, _precision, timePtr) {
    const time = id === 0 ? now() : BigInt(Math.round(performance.now() * 1e6));
    this.view().setBigUint64(timePtr, time, true);
    return ERRNO.SUCCESS;
  }

  /** Only used for sleeping: wait for the clock subscription with the shortest timeout. */
  poll_oneoff(inPtr, outPtr, count, eventsPtr) {
    const view = this.view();
    let wait = null;
    let userdata = 0n;
    for (let i = 0; i < count; i++) {
      const sub = inPtr + 48 * i;
      if (view.getUint8(sub + 8) !== 0) continue; // not a clock
      let nanos = view.getBigUint64(sub + 24, true);
      if (view.getUint16(sub + 40, true) & 1) {
        // an absolute time
        const clock = view.getUint32(sub + 16, true);
        const current = clock === 0 ? now() : BigInt(Math.round(performance.now() * 1e6));
        nanos = nanos > current ? nanos - current : 0n;
      }
      if (wait === null || nanos < wait) {
        wait = nanos;
        userdata = view.getBigUint64(sub, true);
      }
    }
    if (wait === null) return ERRNO.NOTSUP;
    sleep(Number(wait) / 1e6);
    view.setBigUint64(outPtr, userdata, true);
    view.setUint16(outPtr + 8, 0, true); // no error
    view.setUint8(outPtr + 10, 0); // a clock event
    view.setUint32(eventsPtr, 1, true);
    return ERRNO.SUCCESS;
  }

  random_get(ptr, len) {
    const target = this.bytes(ptr, len);
    for (let at = 0; at < len; at += 65536) {
      // getRandomValues refuses a view of shared or large memory in some engines: fill a copy
      const chunk = new Uint8Array(Math.min(65536, len - at));
      crypto.getRandomValues(chunk);
      target.set(chunk, at);
    }
    return ERRNO.SUCCESS;
  }

  proc_exit(code) {
    throw new Exit(code);
  }

  // ----------------------------------------------------------- open files

  fd_prestat_get(fd, ptr) {
    const open = this.fds.get(fd);
    if (!open || !open.preopen) return ERRNO.BADF;
    const view = this.view();
    view.setUint8(ptr, 0); // a directory
    view.setUint32(ptr + 4, new TextEncoder().encode(open.preopen).length, true);
    return ERRNO.SUCCESS;
  }

  fd_prestat_dir_name(fd, ptr, len) {
    const open = this.fds.get(fd);
    if (!open || !open.preopen) return ERRNO.BADF;
    this.bytes(ptr, len).set(new TextEncoder().encode(open.preopen).subarray(0, len));
    return ERRNO.SUCCESS;
  }

  fd_fdstat_get(fd, ptr) {
    const open = this.fds.get(fd);
    if (!open) return ERRNO.BADF;
    const view = this.view();
    view.setUint8(ptr, open.stdio ? FILETYPE.CHARACTER_DEVICE : open.node.dir ? FILETYPE.DIRECTORY : FILETYPE.REGULAR_FILE);
    view.setUint16(ptr + 2, open.append ? FDFLAGS_APPEND : 0, true);
    // every right, seeking included: that is also what tells the program that output is not a terminal
    view.setBigUint64(ptr + 8, ALL_RIGHTS, true);
    view.setBigUint64(ptr + 16, ALL_RIGHTS, true);
    return ERRNO.SUCCESS;
  }

  fd_filestat_get(fd, ptr) {
    const open = this.fds.get(fd);
    if (!open) return ERRNO.BADF;
    this.writeFilestat(ptr, open.stdio ? { stdio: true } : open.node);
    return ERRNO.SUCCESS;
  }

  fd_filestat_set_times(fd, _accessed, modified, flags) {
    const open = this.fds.get(fd);
    if (!open || !open.node) return ERRNO.BADF;
    if (flags & 4) open.node.mtime = modified;
    if (flags & 8) open.node.mtime = now();
    return ERRNO.SUCCESS;
  }

  fd_close(fd) {
    if (!this.fds.has(fd)) return ERRNO.BADF;
    if (fd > 3) this.fds.delete(fd);
    return ERRNO.SUCCESS;
  }

  fd_read(fd, iovsPtr, iovsLen, readPtr) {
    const open = this.fds.get(fd);
    if (!open) return ERRNO.BADF;
    let total = 0;
    if (open.node) {
      if (open.node.dir) return ERRNO.ISDIR;
      for (const [ptr, len] of this.iovecs(iovsPtr, iovsLen)) {
        const n = Math.min(len, open.node.size - open.pos);
        if (n <= 0) break;
        this.bytes(ptr, n).set(open.node.data.subarray(open.pos, open.pos + n));
        open.pos += n;
        total += n;
      }
    } else if (fd === 0) {
      // standard input: what the host gives, as a terminal would, one answer at a time; reading
      // nothing means the end of input
      if (this.stdin.length === 0) this.stdin = this.input() ?? new Uint8Array(0);
      for (const [ptr, len] of this.iovecs(iovsPtr, iovsLen)) {
        const n = Math.min(len, this.stdin.length);
        if (n <= 0) break;
        this.bytes(ptr, n).set(this.stdin.subarray(0, n));
        this.stdin = this.stdin.subarray(n);
        total += n;
      }
    }
    this.view().setUint32(readPtr, total, true);
    return ERRNO.SUCCESS;
  }

  // Move the place where the next read or write of a file happens (hash_file's {offset}).
  // whence: 0 = from the start, 1 = from here, 2 = from the end. A pipe cannot be moved in.
  fd_seek(fd, offset, whence, newPtr) {
    const open = this.fds.get(fd);
    if (!open) return ERRNO.BADF;
    if (!open.node || open.node.dir) return ERRNO.SPIPE;
    const base = whence === 0 ? 0 : whence === 1 ? open.pos : open.node.size;
    const pos = base + Number(offset);
    if (pos < 0) return ERRNO.INVAL;
    open.pos = pos;
    this.view().setBigUint64(newPtr, BigInt(pos), true);
    return ERRNO.SUCCESS;
  }

  fd_write(fd, iovsPtr, iovsLen, writtenPtr) {
    const open = this.fds.get(fd);
    if (!open) return ERRNO.BADF;
    let total = 0;
    for (const [ptr, len] of this.iovecs(iovsPtr, iovsLen)) {
      if (len === 0) continue;
      const chunk = this.bytes(ptr, len);
      if (open.stdio) {
        if (fd !== 0) this.output(fd, chunk.slice());
      } else {
        const node = open.node;
        if (node.dir) return ERRNO.ISDIR;
        if (open.append) open.pos = node.size;
        const end = open.pos + len;
        if (end > node.data.length) {
          const grown = new Uint8Array(Math.max(end, node.data.length * 2, 256));
          grown.set(node.data.subarray(0, node.size));
          node.data = grown;
        }
        node.data.set(chunk, open.pos);
        open.pos = end;
        node.size = Math.max(node.size, end);
        node.mtime = now();
      }
      total += len;
    }
    this.view().setUint32(writtenPtr, total, true);
    return ERRNO.SUCCESS;
  }

  fd_readdir(fd, bufPtr, bufLen, cookie, usedPtr) {
    const open = this.fds.get(fd);
    if (!open || !open.node || !open.node.dir) return ERRNO.BADF;
    const names = [...open.node.entries.keys()].sort();
    const view = this.view();
    let used = 0;
    for (let i = Number(cookie); i < names.length && used < bufLen; i++) {
      const node = open.node.entries.get(names[i]);
      const name = new TextEncoder().encode(names[i]);
      const entry = new Uint8Array(24 + name.length);
      const head = new DataView(entry.buffer);
      head.setBigUint64(0, BigInt(i + 1), true); // the cookie of the next entry
      head.setBigUint64(8, node.ino, true);
      head.setUint32(16, name.length, true);
      head.setUint8(20, node.dir ? FILETYPE.DIRECTORY : FILETYPE.REGULAR_FILE);
      entry.set(name, 24);
      // an entry that does not fit is cut off: a full buffer tells the caller to ask again
      const n = Math.min(entry.length, bufLen - used);
      this.bytes(bufPtr + used, n).set(entry.subarray(0, n));
      used += n;
    }
    view.setUint32(usedPtr, used, true);
    return ERRNO.SUCCESS;
  }

  // ---------------------------------------------------------------- paths

  path_open(fd, _dirflags, pathPtr, pathLen, oflags, _rights, _inheriting, fdflags, fdPtr) {
    const found = this.locate(fd, pathPtr, pathLen);
    if (!found) return ERRNO.NOENT;
    let node = found.node;
    if (node) {
      if (oflags & OFLAGS.EXCL) return ERRNO.EXIST;
      if (oflags & OFLAGS.DIRECTORY && !node.dir) return ERRNO.NOTDIR;
      if (oflags & OFLAGS.TRUNC) {
        if (node.dir) return ERRNO.ISDIR;
        node.data = new Uint8Array(0);
        node.size = 0;
        node.mtime = now();
      }
    } else {
      if (!(oflags & OFLAGS.CREAT) || !found.parent) return ERRNO.NOENT;
      node = newFile();
      found.parent.entries.set(found.name, node);
      found.parent.mtime = now();
    }
    const opened = this.nextFd++;
    this.fds.set(opened, { node, pos: 0, append: (fdflags & FDFLAGS_APPEND) !== 0 });
    this.view().setUint32(fdPtr, opened, true);
    return ERRNO.SUCCESS;
  }

  path_filestat_get(fd, _flags, pathPtr, pathLen, ptr) {
    const found = this.locate(fd, pathPtr, pathLen);
    if (!found || !found.node) return ERRNO.NOENT;
    this.writeFilestat(ptr, found.node);
    return ERRNO.SUCCESS;
  }

  path_create_directory(fd, pathPtr, pathLen) {
    const found = this.locate(fd, pathPtr, pathLen);
    if (!found) return ERRNO.NOENT;
    if (found.node) return ERRNO.EXIST;
    found.parent.entries.set(found.name, newDir());
    found.parent.mtime = now();
    return ERRNO.SUCCESS;
  }

  path_remove_directory(fd, pathPtr, pathLen) {
    const found = this.locate(fd, pathPtr, pathLen);
    if (!found || !found.node) return ERRNO.NOENT;
    if (!found.node.dir) return ERRNO.NOTDIR;
    if (found.node.entries.size > 0) return ERRNO.NOTEMPTY;
    if (!found.parent) return ERRNO.INVAL; // the root
    found.parent.entries.delete(found.name);
    return ERRNO.SUCCESS;
  }

  path_unlink_file(fd, pathPtr, pathLen) {
    const found = this.locate(fd, pathPtr, pathLen);
    if (!found || !found.node) return ERRNO.NOENT;
    if (found.node.dir) return ERRNO.ISDIR;
    found.parent.entries.delete(found.name);
    return ERRNO.SUCCESS;
  }

  path_rename(oldFd, oldPtr, oldLen, newFd, newPtr, newLen) {
    const from = this.locate(oldFd, oldPtr, oldLen);
    const to = this.locate(newFd, newPtr, newLen);
    if (!from || !from.node || !to) return ERRNO.NOENT;
    if (!from.parent || !to.parent) return ERRNO.INVAL;
    if (to.node) {
      if (to.node === from.node) return ERRNO.SUCCESS;
      if (to.node.dir !== from.node.dir) return to.node.dir ? ERRNO.ISDIR : ERRNO.NOTDIR;
      if (to.node.dir && to.node.entries.size > 0) return ERRNO.NOTEMPTY;
    }
    from.parent.entries.delete(from.name);
    to.parent.entries.set(to.name, from.node);
    return ERRNO.SUCCESS;
  }
}

/** Block for some milliseconds. A page's worker has no other way to wait in the middle of
 *  WebAssembly code: sleep properly where that is allowed, and count the time otherwise. */
function sleep(ms) {
  if (ms <= 0) return;
  try {
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
    return;
  } catch {
    // no shared memory on this page (it needs special response headers)
  }
  const until = performance.now() + ms;
  while (performance.now() < until) {
    // busy
  }
}
