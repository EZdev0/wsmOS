//! In-memory virtual file system with a compact binary snapshot format.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    Dir,
    File(Vec<u8>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VfsError {
    NotFound,
    Exists,
    NotADir,
    IsADir,
    NotEmpty,
    Invalid,
}

impl VfsError {
    pub fn message(&self) -> &'static str {
        match self {
            VfsError::NotFound => "No such file or directory",
            VfsError::Exists => "File exists",
            VfsError::NotADir => "Not a directory",
            VfsError::IsADir => "Is a directory",
            VfsError::NotEmpty => "Directory not empty",
            VfsError::Invalid => "Invalid argument",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: usize,
}

#[derive(Clone)]
pub struct Vfs {
    entries: BTreeMap<String, Entry>,
}

/// Resolve `path` against `cwd` into a normalised absolute path.
pub fn normalize(cwd: &str, path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if !path.starts_with('/') {
        parts.extend(cwd.split('/').filter(|s| !s.is_empty()));
    }
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    let mut out = String::from("/");
    out.push_str(&parts.join("/"));
    out
}

fn parent_of(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) | None => "/",
        Some(p) => &path[..p],
    }
}

impl Default for Vfs {
    fn default() -> Self {
        Self::new()
    }
}

impl Vfs {
    /// An empty file system containing only `/`.
    pub fn empty() -> Self {
        let mut entries = BTreeMap::new();
        entries.insert("/".to_string(), Entry::Dir);
        Vfs { entries }
    }

    /// A file system with the default Aurora directory layout.
    pub fn new() -> Self {
        let mut v = Vfs::empty();
        for d in [
            "/bin",
            "/etc",
            "/home",
            "/home/user",
            "/tmp",
            "/www",
            "/var",
        ] {
            let _ = v.mkdir(d);
        }
        let _ = v.write(
            "/etc/os-release",
            b"NAME=\"Aurora OS\"\nVERSION=\"0.1.0\"\nID=aurora\nHOME_URL=\"about:home\"\n",
        );
        let _ = v.write("/etc/hostname", b"aurora\n");
        let _ = v.write(
            "/home/user/welcome.txt",
            b"Welcome to Aurora OS!\nType `help` to list commands.\nTry: ls /, cat /etc/os-release, calc 6*7, spawn worker 3 50, ps\n",
        );
        let _ = v.write(
            "/www/index.html",
            b"<html><head><title>Local page</title></head><body style=\"background:#10192b;color:#e8eefc\"><h1>Hello from the Aurora VFS</h1><p>This page lives in the in-memory file system and is rendered by the Rust engine.</p><p><a href=\"about:home\" style=\"color:#7fd1ff\">Back to home</a></p></body></html>",
        );
        v
    }

    pub fn exists(&self, path: &str) -> bool {
        self.entries.contains_key(path)
    }

    pub fn is_dir(&self, path: &str) -> bool {
        matches!(self.entries.get(path), Some(Entry::Dir))
    }

    pub fn mkdir(&mut self, path: &str) -> Result<(), VfsError> {
        if path.is_empty() || !path.starts_with('/') {
            return Err(VfsError::Invalid);
        }
        if self.exists(path) {
            return Err(VfsError::Exists);
        }
        match self.entries.get(parent_of(path)) {
            Some(Entry::Dir) => {}
            Some(_) => return Err(VfsError::NotADir),
            None => return Err(VfsError::NotFound),
        }
        self.entries.insert(path.to_string(), Entry::Dir);
        Ok(())
    }

    pub fn mkdir_p(&mut self, path: &str) -> Result<(), VfsError> {
        let mut cur = String::new();
        for seg in path.split('/').filter(|s| !s.is_empty()) {
            cur.push('/');
            cur.push_str(seg);
            match self.entries.get(&cur) {
                Some(Entry::Dir) => {}
                Some(_) => return Err(VfsError::NotADir),
                None => {
                    self.entries.insert(cur.clone(), Entry::Dir);
                }
            }
        }
        Ok(())
    }

    pub fn write(&mut self, path: &str, data: &[u8]) -> Result<(), VfsError> {
        if path == "/" || !path.starts_with('/') {
            return Err(VfsError::Invalid);
        }
        if self.is_dir(path) {
            return Err(VfsError::IsADir);
        }
        match self.entries.get(parent_of(path)) {
            Some(Entry::Dir) => {}
            Some(_) => return Err(VfsError::NotADir),
            None => return Err(VfsError::NotFound),
        }
        self.entries
            .insert(path.to_string(), Entry::File(data.to_vec()));
        Ok(())
    }

    pub fn append(&mut self, path: &str, data: &[u8]) -> Result<(), VfsError> {
        match self.entries.get_mut(path) {
            Some(Entry::File(f)) => {
                f.extend_from_slice(data);
                Ok(())
            }
            Some(Entry::Dir) => Err(VfsError::IsADir),
            None => self.write(path, data),
        }
    }

    pub fn read(&self, path: &str) -> Result<&[u8], VfsError> {
        match self.entries.get(path) {
            Some(Entry::File(f)) => Ok(f),
            Some(Entry::Dir) => Err(VfsError::IsADir),
            None => Err(VfsError::NotFound),
        }
    }

    pub fn list(&self, path: &str) -> Result<Vec<DirEntry>, VfsError> {
        match self.entries.get(path) {
            Some(Entry::Dir) => {}
            Some(_) => return Err(VfsError::NotADir),
            None => return Err(VfsError::NotFound),
        }
        let prefix = if path == "/" {
            "/".to_string()
        } else {
            alloc::format!("{}/", path)
        };
        let mut out = Vec::new();
        for (k, v) in self.entries.range(prefix.clone()..) {
            if !k.starts_with(&prefix) {
                break;
            }
            let rest = &k[prefix.len()..];
            if rest.is_empty() || rest.contains('/') {
                continue;
            }
            out.push(match v {
                Entry::Dir => DirEntry {
                    name: rest.to_string(),
                    is_dir: true,
                    size: 0,
                },
                Entry::File(f) => DirEntry {
                    name: rest.to_string(),
                    is_dir: false,
                    size: f.len(),
                },
            });
        }
        Ok(out)
    }

    pub fn remove(&mut self, path: &str, recursive: bool) -> Result<(), VfsError> {
        if path == "/" {
            return Err(VfsError::Invalid);
        }
        match self.entries.get(path) {
            None => return Err(VfsError::NotFound),
            Some(Entry::File(_)) => {
                self.entries.remove(path);
                return Ok(());
            }
            Some(Entry::Dir) => {}
        }
        let prefix = alloc::format!("{}/", path);
        let children: Vec<String> = self
            .entries
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect();
        if !children.is_empty() && !recursive {
            return Err(VfsError::NotEmpty);
        }
        for c in children {
            self.entries.remove(&c);
        }
        self.entries.remove(path);
        Ok(())
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), VfsError> {
        if from == "/" || to == "/" || to.starts_with(&alloc::format!("{}/", from)) {
            return Err(VfsError::Invalid);
        }
        if !self.exists(from) {
            return Err(VfsError::NotFound);
        }
        if self.exists(to) {
            return Err(VfsError::Exists);
        }
        match self.entries.get(parent_of(to)) {
            Some(Entry::Dir) => {}
            Some(_) => return Err(VfsError::NotADir),
            None => return Err(VfsError::NotFound),
        }
        let prefix = alloc::format!("{}/", from);
        let keys: Vec<String> = self
            .entries
            .keys()
            .filter(|k| *k == from || k.starts_with(&prefix))
            .cloned()
            .collect();
        for k in keys {
            let v = self.entries.remove(&k).unwrap();
            let nk = alloc::format!("{}{}", to, &k[from.len()..]);
            self.entries.insert(nk, v);
        }
        Ok(())
    }

    pub fn copy_file(&mut self, from: &str, to: &str) -> Result<(), VfsError> {
        let data = self.read(from)?.to_vec();
        self.write(to, &data)
    }

    pub fn total_bytes(&self) -> usize {
        self.entries
            .values()
            .map(|e| if let Entry::File(f) = e { f.len() } else { 0 })
            .sum()
    }

    pub fn count(&self) -> usize {
        self.entries.len()
    }

    /// Serialise to a binary snapshot.
    pub fn serialize(&self) -> Vec<u8> {
        let mut out = b"AVFS1".to_vec();
        for (path, e) in &self.entries {
            if path == "/" {
                continue;
            }
            out.push(if matches!(e, Entry::Dir) { 0 } else { 1 });
            out.extend_from_slice(&(path.len() as u32).to_le_bytes());
            out.extend_from_slice(path.as_bytes());
            if let Entry::File(f) = e {
                out.extend_from_slice(&(f.len() as u32).to_le_bytes());
                out.extend_from_slice(f);
            }
        }
        out
    }

    /// Restore a snapshot. Returns `None` if the data is malformed.
    pub fn deserialize(data: &[u8]) -> Option<Vfs> {
        if !data.starts_with(b"AVFS1") {
            return None;
        }
        let mut v = Vfs::empty();
        let mut i = 5;
        let u32_at = |i: usize| -> Option<usize> {
            let b = data.get(i..i + 4)?;
            Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        };
        while i < data.len() {
            let kind = data[i];
            let plen = u32_at(i + 1)?;
            i += 5;
            let path = core::str::from_utf8(data.get(i..i + plen)?)
                .ok()?
                .to_string();
            i += plen;
            if !path.starts_with('/') {
                return None;
            }
            match kind {
                0 => {
                    v.entries.insert(path, Entry::Dir);
                }
                1 => {
                    let dlen = u32_at(i)?;
                    i += 4;
                    let body = data.get(i..i + dlen)?.to_vec();
                    i += dlen;
                    v.entries.insert(path, Entry::File(body));
                }
                _ => return None,
            }
        }
        Some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_paths() {
        assert_eq!(normalize("/a/b", "../c"), "/a/c");
        assert_eq!(normalize("/a", "/x/./y/"), "/x/y");
        assert_eq!(normalize("/", ".."), "/");
        assert_eq!(normalize("/a", "b/c"), "/a/b/c");
    }

    #[test]
    fn files_and_dirs() {
        let mut v = Vfs::empty();
        assert_eq!(v.write("/f", b"x"), Ok(()));
        assert_eq!(v.read("/f"), Ok(&b"x"[..]));
        assert_eq!(v.mkdir("/d"), Ok(()));
        assert_eq!(v.mkdir("/d"), Err(VfsError::Exists));
        assert_eq!(v.mkdir("/nope/x"), Err(VfsError::NotFound));
        assert_eq!(v.write("/f/x", b""), Err(VfsError::NotADir));
        assert_eq!(v.write("/d", b""), Err(VfsError::IsADir));
        assert_eq!(v.read("/d"), Err(VfsError::IsADir));
        v.append("/f", b"yz").unwrap();
        assert_eq!(v.read("/f").unwrap(), b"xyz");
    }

    #[test]
    fn listing_is_direct_children_only() {
        let mut v = Vfs::empty();
        v.mkdir_p("/a/b/c").unwrap();
        v.write("/a/f.txt", b"hello").unwrap();
        v.write("/a/b/deep", b"").unwrap();
        let l = v.list("/a").unwrap();
        let names: Vec<_> = l.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["b", "f.txt"]);
        assert_eq!(l[1].size, 5);
        assert_eq!(v.list("/a/f.txt"), Err(VfsError::NotADir));
    }

    #[test]
    fn remove_and_rename() {
        let mut v = Vfs::empty();
        v.mkdir_p("/a/b").unwrap();
        v.write("/a/b/f", b"1").unwrap();
        assert_eq!(v.remove("/a", false), Err(VfsError::NotEmpty));
        v.rename("/a", "/z").unwrap();
        assert_eq!(v.read("/z/b/f").unwrap(), b"1");
        assert!(!v.exists("/a"));
        assert_eq!(v.rename("/z", "/z/inner"), Err(VfsError::Invalid));
        v.remove("/z", true).unwrap();
        assert_eq!(v.count(), 1);
        assert_eq!(v.remove("/", true), Err(VfsError::Invalid));
    }

    #[test]
    fn snapshot_roundtrip() {
        let v = Vfs::new();
        let bytes = v.serialize();
        let w = Vfs::deserialize(&bytes).unwrap();
        assert_eq!(w.read("/etc/hostname").unwrap(), b"aurora\n");
        assert_eq!(w.count(), v.count());
        assert!(Vfs::deserialize(b"nope").is_none());
        assert!(Vfs::deserialize(&bytes[..bytes.len() - 3]).is_none());
    }
}
