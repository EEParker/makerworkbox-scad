//! File access. Paths are plain strings with `/` separators, so the engine behaves the same on
//! disk and in a browser.

use rustc_hash::FxHashMap;
use std::sync::Arc;

/// Where source files, libraries and imported geometry come from.
pub trait FileSource {
    /// Reads a file by its resolved path.
    fn read(&self, path: &str) -> Option<Arc<[u8]>>;

    /// Folders searched for `include`, `use` and `import` after the including file's folder.
    fn library_paths(&self) -> Vec<String> {
        Vec::new()
    }

    /// Finds `name` relative to `base` (a folder), then in the library folders.
    fn resolve(&self, base: &str, name: &str) -> Option<(String, Arc<[u8]>)> {
        std::iter::once(base.to_owned()).chain(self.library_paths()).find_map(|folder| {
            let path = join_path(&folder, name);
            self.read(&path).map(|data| (path, data))
        })
    }
}

/// Files held in memory, used by the browser build, the editor and tests.
#[derive(Clone, Debug, Default)]
pub struct MemoryFiles {
    files: FxHashMap<String, Arc<[u8]>>,
    library_paths: Vec<String>,
}

impl MemoryFiles {
    pub fn insert(&mut self, path: &str, data: impl Into<Arc<[u8]>>) {
        self.files.insert(normalize_path(path), data.into());
    }

    pub fn remove(&mut self, path: &str) {
        self.files.remove(&normalize_path(path));
    }

    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    pub fn add_library_path(&mut self, path: &str) {
        self.library_paths.push(normalize_path(path));
    }
}

impl FileSource for MemoryFiles {
    fn read(&self, path: &str) -> Option<Arc<[u8]>> {
        self.files.get(&normalize_path(path)).cloned()
    }

    fn library_paths(&self) -> Vec<String> {
        self.library_paths.clone()
    }
}

fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || path.as_bytes().get(1) == Some(&b':')
}

/// Joins `name` to `base` unless `name` is absolute, and normalizes the result.
pub fn join_path(base: &str, name: &str) -> String {
    let name = name.replace('\\', "/");
    if is_absolute(&name) || base.is_empty() {
        normalize_path(&name)
    } else {
        normalize_path(&format!("{base}/{name}"))
    }
}

/// Uses `/` separators and removes `.` and `..` components where possible.
pub fn normalize_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    let root = if path.starts_with("//") {
        "//"
    } else if path.starts_with('/') {
        "/"
    } else {
        ""
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != ".." && !last.ends_with(':')) => {
                parts.pop();
            }
            ".." if !root.is_empty() => {}
            _ => parts.push(part),
        }
    }
    format!("{root}{}", parts.join("/"))
}

/// The folder part of a path, or an empty string.
pub fn parent_path(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) => "/",
        Some(index) => &path[..index],
        None => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(normalize_path("a/./b/../c.scad"), "a/c.scad");
        assert_eq!(normalize_path("/../a"), "/a");
        assert_eq!(normalize_path("D:\\x\\..\\y"), "D:/y");
        assert_eq!(join_path("lib/sub", "../a.scad"), "lib/a.scad");
        assert_eq!(join_path("lib", "/abs.scad"), "/abs.scad");
        assert_eq!(parent_path("/a.scad"), "/");
        assert_eq!(parent_path("a.scad"), "");
    }
}
