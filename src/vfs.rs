//! The file system as a script sees it.
//!
//! In a normal run that is the disk, and every function here is the plain std call. In a dry
//! run nothing is written, so without help a later step would not find what an earlier one
//! "made": `mkdir("out"); cp(a, "out/a"); read("out/a")` would fail in the dry run and work in
//! the real one, and the list of steps would stop short or name the wrong files. So the dry run
//! remembers each step it skips (a file written, a directory made, something deleted, copied or
//! moved), and Balm's own file functions ask here and get the answer a real run would get at
//! that point of the script.
//!
//! What it cannot know is what a program would have written (programs are not started) and what
//! a download would hold: such a file is known to be there, and reading it says why it cannot be
//! read. A program that `--allow` lets run sees the disk, not this.
//!
//! The safety of a dry run does not rest on this module: no function here changes the disk. It
//! only decides what the script is told.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// The bytes of a file a dry run "wrote" are kept up to this size. A larger one is only known
/// to be there (a script that writes a gigabyte should not need a gigabyte to be previewed).
const KEEP: u64 = 64 * 1024 * 1024;

pub const FROM_A_PROGRAM: &str = "a program would write it";
pub const FROM_THE_NET: &str = "it would be downloaded";
const TOO_LARGE: &str = "it is larger than a dry run keeps in memory";

#[derive(Clone)]
pub enum Content {
    /// Written by the script.
    Bytes(Arc<Vec<u8>>),
    /// The bytes of this file on the disk: a copy or a move of it. (The disk stays as it is.)
    Disk(String),
    /// It would be there, but only a real run can tell what is in it.
    Unknown { why: &'static str, len: u64 },
}

impl Content {
    fn len(&self) -> u64 {
        match self {
            Content::Bytes(b) => b.len() as u64,
            Content::Disk(path) => std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
            Content::Unknown { len, .. } => *len,
        }
    }
}

#[derive(Clone)]
enum Node {
    /// Deleted, or moved away.
    Gone,
    /// A directory the dry run made. Nothing of the disk shows below it: what it holds is in the map.
    Dir,
    File(Content),
}

struct Entry {
    /// The absolute path as the script wrote it (the key is this, made comparable).
    path: String,
    node: Node,
}

/// What a script would find at a path.
pub enum Seen {
    /// Whatever the disk has: the dry run did nothing there.
    Disk,
    Gone,
    Dir,
    File(Content),
}

/// What is at a path, in the words a report needs.
pub enum What {
    Nothing,
    Dir,
    File(u64),
    Link(u64),
}

/// Where to read a file from.
pub enum Source {
    Disk(String),
    Bytes(Arc<Vec<u8>>),
}

struct World {
    entries: BTreeMap<String, Entry>,
    /// The directory the script is "in" after cd() into one that only the dry run knows.
    cwd: Option<String>,
}

static WORLD: Mutex<World> = Mutex::new(World { entries: BTreeMap::new(), cwd: None });
/// Does the dry run remember anything yet? Until then every question goes straight to the disk.
static ACTIVE: AtomicBool = AtomicBool::new(false);

fn world() -> MutexGuard<'static, World> {
    WORLD.lock().unwrap_or_else(|e| e.into_inner())
}

fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// File names are compared without regard to case on Windows.
fn fold(text: &str) -> String {
    if cfg!(windows) {
        text.chars().flat_map(char::to_lowercase).collect()
    } else {
        text.to_string()
    }
}

/// The absolute path of what a script names, and the key it is compared by.
fn locate(path: &str) -> (String, String) {
    let abs = crate::builtins::fs::abs_path(path);
    (key_of(&abs), abs)
}

fn key_of(abs: &str) -> String {
    fold(abs.trim_end_matches('/'))
}

fn child(abs: &str, name: &str) -> String {
    if abs.ends_with('/') {
        format!("{}{}", abs, name)
    } else {
        format!("{}/{}", abs, name)
    }
}

fn base(abs: &str) -> &str {
    let t = abs.trim_end_matches('/');
    t.rsplit('/').next().unwrap_or(t)
}

/// How much of an absolute path is its root: `C:`, `//server/share`, or nothing before a `/`.
fn root_len(abs: &str) -> usize {
    if let Some(rest) = abs.strip_prefix("//") {
        let mut parts = rest.splitn(3, '/');
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        return 2 + server.len() + if share.is_empty() { 0 } else { 1 + share.len() };
    }
    if cfg!(windows) && abs.len() >= 2 && abs.as_bytes()[1] == b':' {
        return 2;
    }
    0
}

/// The directories above a path, from the top down, without the root.
fn parents(abs: &str) -> Vec<&str> {
    let t = abs.trim_end_matches('/');
    let root = root_len(t);
    t.match_indices('/').map(|(i, _)| i).filter(|&i| i > root).map(|i| &t[..i]).collect()
}

fn real_names(dir: &str) -> io::Result<Vec<String>> {
    let mut names: Vec<String> = std::fs::read_dir(dir)?.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    Ok(names)
}

fn real_what(path: &str) -> What {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => What::Link(m.len()),
        Ok(m) if m.is_dir() => What::Dir,
        Ok(m) => What::File(m.len()),
        Err(_) => What::Nothing,
    }
}

impl World {
    fn seen(&self, key: &str) -> Seen {
        if let Some(entry) = self.entries.get(key) {
            return match &entry.node {
                Node::Gone => Seen::Gone,
                Node::Dir => Seen::Dir,
                Node::File(content) => Seen::File(content.clone()),
            };
        }
        // Below something the dry run deleted, made or wrote, nothing of the disk shows: what is
        // there now has its own entry.
        let mut above = key;
        while let Some(i) = above.rfind('/') {
            above = &above[..i];
            if self.entries.contains_key(above) {
                return Seen::Gone;
            }
        }
        Seen::Disk
    }

    fn is_dir(&self, key: &str, abs: &str) -> bool {
        match self.seen(key) {
            Seen::Disk => Path::new(abs).is_dir(),
            Seen::Dir => true,
            _ => false,
        }
    }

    /// A directory itself, not a link to one.
    fn is_dir_itself(&self, key: &str, abs: &str) -> bool {
        match self.seen(key) {
            Seen::Disk => std::fs::symlink_metadata(abs).map(|m| m.is_dir()).unwrap_or(false),
            Seen::Dir => true,
            _ => false,
        }
    }

    fn what(&self, key: &str, abs: &str) -> What {
        match self.seen(key) {
            Seen::Disk => real_what(abs),
            Seen::Gone => What::Nothing,
            Seen::Dir => What::Dir,
            Seen::File(content) => What::File(content.len()),
        }
    }

    /// The names in a directory, sorted.
    fn names(&self, key: &str, abs: &str) -> io::Result<Vec<String>> {
        // compared by -> as written
        let mut names: BTreeMap<String, String> = BTreeMap::new();
        match self.seen(key) {
            Seen::Gone => return Err(io::ErrorKind::NotFound.into()),
            Seen::File(_) => return Err(io::Error::other("it is a file, not a directory")),
            Seen::Dir => {}
            Seen::Disk => {
                for name in real_names(abs)? {
                    names.insert(fold(&name), name);
                }
            }
        }
        let prefix = format!("{}/", key);
        for (k, entry) in self.entries.range(prefix.clone()..) {
            let Some(rest) = k.strip_prefix(&prefix) else { break };
            if rest.contains('/') {
                continue;
            }
            match entry.node {
                Node::Gone => {
                    names.remove(rest);
                }
                _ => {
                    names.insert(rest.to_string(), base(&entry.path).to_string());
                }
            }
        }
        let mut out: Vec<String> = names.into_values().collect();
        out.sort();
        Ok(out)
    }

    fn forget_below(&mut self, key: &str) {
        let prefix = format!("{}/", key);
        let below: Vec<String> = self.entries.range(prefix.clone()..).take_while(|(k, _)| k.starts_with(&prefix)).map(|(k, _)| k.clone()).collect();
        for k in below {
            self.entries.remove(&k);
        }
    }

    /// Put something at a path. The directories above it come with it, as they do in a real
    /// run, and what was remembered below it is forgotten.
    fn put(&mut self, abs: &str, node: Node) {
        for parent in parents(abs) {
            let key = key_of(parent);
            if !self.is_dir(&key, parent) {
                self.entries.insert(key, Entry { path: parent.to_string(), node: Node::Dir });
            }
        }
        let key = key_of(abs);
        self.forget_below(&key);
        self.entries.insert(key, Entry { path: abs.trim_end_matches('/').to_string(), node });
    }

    fn content(&self, key: &str, abs: &str) -> Option<Content> {
        match self.seen(key) {
            Seen::File(content) => Some(content),
            Seen::Disk if std::fs::symlink_metadata(abs).is_ok() => Some(Content::Disk(abs.to_string())),
            _ => None,
        }
    }

    fn copy(&mut self, from: &str, to: &str) {
        let (from_key, to_key) = (key_of(from), key_of(to));
        if self.is_dir(&from_key, from) {
            if !self.is_dir(&to_key, to) {
                self.put(to, Node::Dir);
            }
            for name in self.names(&from_key, from).unwrap_or_default() {
                self.copy(&child(from, &name), &child(to, &name));
            }
        } else if let Some(content) = self.content(&from_key, from) {
            self.put(to, Node::File(content));
        }
    }
}

// ------------------------------------------------------------ what a script is told

/// The directory a dry run is "in", if that is one only it knows about.
pub fn cwd() -> Option<String> {
    if !active() {
        return None;
    }
    world().cwd.clone()
}

pub fn seen(path: &str) -> Seen {
    if !active() {
        return Seen::Disk;
    }
    let (key, _) = locate(path);
    world().seen(&key)
}

pub fn exists(path: &str) -> bool {
    if !active() {
        return std::fs::symlink_metadata(path).is_ok();
    }
    let (key, abs) = locate(path);
    !matches!(world().what(&key, &abs), What::Nothing)
}

pub fn is_dir(path: &str) -> bool {
    if !active() {
        return Path::new(path).is_dir();
    }
    let (key, abs) = locate(path);
    world().is_dir(&key, &abs)
}

/// A directory itself, not a link to one.
pub fn is_dir_itself(path: &str) -> bool {
    if !active() {
        return std::fs::symlink_metadata(path).map(|m| m.is_dir()).unwrap_or(false);
    }
    let (key, abs) = locate(path);
    world().is_dir_itself(&key, &abs)
}

pub fn is_file(path: &str) -> bool {
    if !active() {
        return Path::new(path).is_file();
    }
    let (key, abs) = locate(path);
    match world().seen(&key) {
        Seen::Disk => Path::new(&abs).is_file(),
        Seen::File(_) => true,
        _ => false,
    }
}

/// What is at a path (a link is named as a link, not followed).
pub fn what(path: &str) -> What {
    if !active() {
        return real_what(path);
    }
    let (key, abs) = locate(path);
    world().what(&key, &abs)
}

/// Like `what`, but only for a path the dry run has an answer of its own for. None: ask the disk.
pub fn what_virtual(path: &str) -> Option<What> {
    if !active() {
        return None;
    }
    let (key, abs) = locate(path);
    let world = world();
    match world.seen(&key) {
        Seen::Disk => None,
        _ => Some(world.what(&key, &abs)),
    }
}

/// The size of what a write would replace (a link followed, as a write follows it), or None
/// if nothing is there.
pub fn len_to_replace(path: &str) -> Option<u64> {
    if !active() {
        return std::fs::metadata(path).ok().map(|m| m.len());
    }
    let (key, abs) = locate(path);
    match world().seen(&key) {
        Seen::Disk => std::fs::metadata(&abs).ok().map(|m| m.len()),
        Seen::Gone => None,
        Seen::Dir => Some(0),
        Seen::File(content) => Some(content.len()),
    }
}

/// The names in a directory, sorted.
pub fn names(dir: &str) -> io::Result<Vec<String>> {
    if !active() {
        return real_names(dir);
    }
    let (key, abs) = locate(dir);
    world().names(&key, &abs)
}

/// Where the bytes of a file are.
pub fn source(path: &str) -> io::Result<Source> {
    if !active() {
        return Ok(Source::Disk(path.to_string()));
    }
    let (key, abs) = locate(path);
    match world().seen(&key) {
        Seen::Disk => Ok(Source::Disk(abs)),
        Seen::Gone => Err(io::ErrorKind::NotFound.into()),
        Seen::Dir => Err(io::Error::other("it is a directory")),
        Seen::File(Content::Bytes(bytes)) => Ok(Source::Bytes(bytes)),
        Seen::File(Content::Disk(real)) => Ok(Source::Disk(real)),
        Seen::File(Content::Unknown { why, .. }) => {
            Err(io::Error::other(format!("this is a dry run, and only a real run can tell what is in it ({})", why)))
        }
    }
}

pub fn read(path: &str) -> io::Result<Vec<u8>> {
    if !active() {
        return std::fs::read(path);
    }
    match source(path)? {
        Source::Disk(real) => std::fs::read(real),
        Source::Bytes(bytes) => Ok(bytes.to_vec()),
    }
}

// ------------------------------------------------------------ what a dry run remembers

/// A file would be written, or added to.
pub fn wrote(path: &str, data: &[u8], append: bool) {
    let (key, abs) = locate(path);
    ACTIVE.store(true, Ordering::Relaxed);
    let mut world = world();
    if !append {
        let content = if data.len() as u64 > KEEP { Content::Unknown { why: TOO_LARGE, len: data.len() as u64 } } else { Content::Bytes(Arc::new(data.to_vec())) };
        world.put(&abs, Node::File(content));
        return;
    }
    // adding to what the dry run wrote itself happens in place, so that many appends stay cheap
    if let Some(Entry { node: Node::File(Content::Bytes(bytes)), .. }) = world.entries.get_mut(&key) {
        if (bytes.len() + data.len()) as u64 <= KEEP {
            Arc::make_mut(bytes).extend_from_slice(data);
            return;
        }
    }
    let content = match world.content(&key, &abs) {
        None => Content::Bytes(Arc::new(data.to_vec())),
        Some(Content::Unknown { why, len }) => Content::Unknown { why, len: len + data.len() as u64 },
        Some(before) if before.len() + data.len() as u64 > KEEP => Content::Unknown { why: TOO_LARGE, len: before.len() + data.len() as u64 },
        Some(Content::Bytes(bytes)) => {
            let mut all = bytes.to_vec();
            all.extend_from_slice(data);
            Content::Bytes(Arc::new(all))
        }
        Some(Content::Disk(real)) => match std::fs::read(&real) {
            Ok(mut all) => {
                all.extend_from_slice(data);
                Content::Bytes(Arc::new(all))
            }
            Err(_) => Content::Unknown { why: "what it would be added to cannot be read", len: data.len() as u64 },
        },
    };
    world.put(&abs, Node::File(content));
}

/// A file would be there whose content only a real run can tell.
pub fn made_file(path: &str, why: &'static str) {
    let (_, abs) = locate(path);
    ACTIVE.store(true, Ordering::Relaxed);
    world().put(&abs, Node::File(Content::Unknown { why, len: 0 }));
}

/// A directory would be made (with those above it). Does nothing if it is there.
pub fn made_dir(path: &str) {
    let (key, abs) = locate(path);
    ACTIVE.store(true, Ordering::Relaxed);
    let mut world = world();
    if !world.is_dir(&key, &abs) {
        world.put(&abs, Node::Dir);
    }
}

pub fn removed(path: &str) {
    let (_, abs) = locate(path);
    ACTIVE.store(true, Ordering::Relaxed);
    world().put_gone(&abs);
}

pub fn copied(from: &str, to: &str) {
    let ((_, from), (_, to)) = (locate(from), locate(to));
    ACTIVE.store(true, Ordering::Relaxed);
    world().copy(&from, &to);
}

pub fn moved(from: &str, to: &str) {
    let ((from_key, from), (to_key, to)) = (locate(from), locate(to));
    ACTIVE.store(true, Ordering::Relaxed);
    let mut world = world();
    if from_key == to_key {
        // the same place: at most the name is written differently
        if let Some(entry) = world.entries.get_mut(&from_key) {
            entry.path = to.trim_end_matches('/').to_string();
        }
        return;
    }
    world.copy(&from, &to);
    world.put_gone(&from);
}

impl World {
    fn put_gone(&mut self, abs: &str) {
        let key = key_of(abs);
        self.forget_below(&key);
        self.entries.insert(key, Entry { path: abs.trim_end_matches('/').to_string(), node: Node::Gone });
    }
}

/// cd() in a dry run. True: the directory is one only the dry run knows, and the script is now
/// "in" it. False: it is a directory of the disk (or nothing), and the caller goes there.
pub fn entered(path: &str) -> bool {
    if !active() {
        return false;
    }
    let (key, abs) = locate(path);
    let mut world = world();
    if matches!(world.seen(&key), Seen::Dir) {
        world.cwd = Some(abs);
        true
    } else {
        false
    }
}

/// Put the script back "in" a directory it was in before (None: wherever the process is).
pub fn set_cwd(dir: Option<String>) {
    if active() {
        world().cwd = dir;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> World {
        World { entries: BTreeMap::new(), cwd: None }
    }

    /// A path that is on no disk, so that every answer comes from the map.
    fn p(rest: &str) -> String {
        if cfg!(windows) {
            format!("Q:/nowhere/{}", rest)
        } else {
            format!("/nowhere-balm-test/{}", rest)
        }
    }

    fn names(w: &World, dir: &str) -> Vec<String> {
        w.names(&key_of(dir), dir).unwrap_or_else(|e| vec![format!("error: {:?}", e.kind())])
    }

    #[test]
    fn what_is_written_is_found() {
        let mut w = world();
        w.put(&p("out/deep/a.txt"), Node::File(Content::Bytes(Arc::new(b"hello".to_vec()))));
        assert!(w.is_dir(&key_of(&p("out")), &p("out")));
        assert!(w.is_dir(&key_of(&p("out/deep")), &p("out/deep")));
        assert!(matches!(w.what(&key_of(&p("out/deep/a.txt")), &p("out/deep/a.txt")), What::File(5)));
        assert!(matches!(w.what(&key_of(&p("out/deep/b.txt")), &p("out/deep/b.txt")), What::Nothing));
        assert_eq!(names(&w, &p("out")), ["deep"]);
        assert_eq!(names(&w, &p("out/deep")), ["a.txt"]);
    }

    #[test]
    fn what_is_deleted_is_gone_with_all_below_it() {
        let mut w = world();
        w.put(&p("d/x/1"), Node::File(Content::Bytes(Arc::new(vec![]))));
        w.put(&p("d/y"), Node::File(Content::Bytes(Arc::new(vec![]))));
        w.put_gone(&p("d/x"));
        assert_eq!(names(&w, &p("d")), ["y"]);
        assert!(matches!(w.seen(&key_of(&p("d/x/1"))), Seen::Gone));
        // made again, it is empty
        w.put(&p("d/x"), Node::Dir);
        assert_eq!(names(&w, &p("d/x")), Vec::<String>::new());
        w.put_gone(&p("d"));
        assert_eq!(names(&w, &p("d")), ["error: NotFound"]);
    }

    #[test]
    fn a_copy_and_a_move_take_the_tree_along() {
        let mut w = world();
        w.put(&p("src/a"), Node::File(Content::Bytes(Arc::new(b"A".to_vec()))));
        w.put(&p("src/sub/b"), Node::File(Content::Bytes(Arc::new(b"BB".to_vec()))));
        w.copy(&p("src"), &p("copy"));
        assert_eq!(names(&w, &p("copy")), ["a", "sub"]);
        assert!(matches!(w.what(&key_of(&p("copy/sub/b")), &p("copy/sub/b")), What::File(2)));
        assert_eq!(names(&w, &p("src")), ["a", "sub"]);
        w.copy(&p("src"), &p("moved"));
        w.put_gone(&p("src"));
        assert_eq!(names(&w, &p("moved/sub")), ["b"]);
        assert!(matches!(w.seen(&key_of(&p("src/a"))), Seen::Gone));
    }

    #[test]
    fn names_compare_as_the_system_compares_them() {
        let mut w = world();
        w.put(&p("Dir/File.TXT"), Node::File(Content::Bytes(Arc::new(vec![]))));
        let other = p("dir/file.txt");
        assert_eq!(matches!(w.seen(&key_of(&other)), Seen::File(_)), cfg!(windows));
        // listed as it was written
        assert_eq!(names(&w, &p("Dir")), ["File.TXT"]);
    }

    #[test]
    fn roots_are_never_shadowed() {
        assert_eq!(parents("/a/b/c"), ["/a", "/a/b"]);
        assert_eq!(parents("//server/share/x/y"), ["//server/share/x"]);
        if cfg!(windows) {
            assert_eq!(parents("C:/a/b"), ["C:/a"]);
            assert_eq!(parents("C:/a"), Vec::<&str>::new());
        }
    }
}
