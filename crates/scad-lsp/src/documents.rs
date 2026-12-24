use crate::text::Text;
use lsp_types::{InitializeParams, TextDocumentItem, Uri, VersionedTextDocumentIdentifier};
use scad_engine::{DiskFiles, FileSource, normalize_path, parent_path};
use scad_project::Project;
use std::collections::BTreeMap;
use std::path::Path;

struct Document {
    /// As the client wrote it, which it expects in replies.
    uri: Uri,
    version: i32,
}

/// Open files and the folders that the client works in.
pub(crate) struct Documents {
    /// Everything on disk, with the text of open files on top.
    pub files: DiskFiles,
    open: BTreeMap<String, Document>,
    folders: Vec<Project>,
}

impl Documents {
    pub fn new(params: &InitializeParams) -> Self {
        let folders = params.workspace_folders.iter().flatten().map(|folder| &folder.uri);
        #[allow(deprecated, reason = "older clients send only this")]
        let root = params.root_uri.iter().filter(|_| params.workspace_folders.is_none());
        let folders = folders.chain(root).filter_map(|uri| Project::new(Path::new(&path_of(uri))).ok()).collect();
        Self { files: DiskFiles::new(), open: BTreeMap::new(), folders }
    }

    pub fn open(&mut self, document: TextDocumentItem) -> String {
        let path = path_of(&document.uri);
        self.files.unsaved.insert(&path, document.text.into_bytes());
        self.open.insert(path.clone(), Document { uri: document.uri, version: document.version });
        path
    }

    pub fn change(&mut self, document: &VersionedTextDocumentIdentifier, text: String) -> String {
        let path = path_of(&document.uri);
        self.files.unsaved.insert(&path, text.into_bytes());
        if let Some(known) = self.open.get_mut(&path) {
            known.version = document.version;
        }
        path
    }

    pub fn close(&mut self, uri: &Uri) -> String {
        let path = path_of(uri);
        self.files.unsaved.remove(&path);
        self.open.remove(&path);
        path
    }

    pub fn open_paths(&self) -> impl Iterator<Item = String> {
        self.open.keys().cloned()
    }

    pub fn version(&self, path: &str) -> Option<i32> {
        self.open.get(path).map(|document| document.version)
    }

    pub fn text(&self, path: &str) -> Result<Text, String> {
        let data = self.files.read(path).ok_or_else(|| format!("Can't open file '{path}'"))?;
        Ok(Text::new(String::from_utf8_lossy(&data).into_owned()))
    }

    pub fn uri(&self, path: &str) -> Uri {
        self.open.get(path).map_or_else(|| uri_of(path), |document| document.uri.clone())
    }

    /// The source files that belong together with `path`: those in the folders of the client, or
    /// those next to it when it is outside of them.
    pub fn project(&self, path: &str) -> Result<Vec<String>, String> {
        let is_inside = |path: &str| {
            self.folders
                .iter()
                .any(|folder| path.starts_with(&format!("{}/", folder.engine_path("").trim_end_matches('/'))))
        };
        let mut paths = Vec::new();
        if is_inside(path) {
            for folder in &self.folders {
                paths.extend(folder.sources()?.iter().map(|path| folder.engine_path(path)));
            }
            // New files may not be on disk yet.
            paths.extend(self.open_paths().filter(|path| is_inside(path)));
        } else {
            let entries = std::fs::read_dir(parent_path(path)).into_iter().flatten().flatten();
            let neighbours = entries.map(|entry| normalize_path(&entry.path().to_string_lossy()));
            paths.extend(neighbours.filter(|path| path.to_lowercase().ends_with(".scad")));
        }
        Ok(paths)
    }
}

/// The path that the engine uses for a file. Text that is not in a file keeps its URI.
pub(crate) fn path_of(uri: &Uri) -> String {
    let Some(rest) = uri.as_str().strip_prefix("file://") else { return normalize_path(uri.as_str()) };
    let path = decode(rest);
    let is_drive =
        |path: &str| path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && path[1..].starts_with(':');
    match path.strip_prefix('/') {
        // Clients write the drive in either case.
        Some(path) if is_drive(path) => normalize_path(&(path[..1].to_uppercase() + &path[1..])),
        Some(_) => normalize_path(&path),
        // The name of a server comes first.
        None => normalize_path(&format!("//{path}")),
    }
}

fn decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        let code = tail.get(..2).filter(|_| first == b'%').and_then(|hex| str::from_utf8(hex).ok());
        match code.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) => {
                bytes.push(byte);
                rest = &tail[2..];
            }
            None => {
                bytes.push(first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn uri_of(path: &str) -> Uri {
    let mut text = String::from(match path {
        _ if path.starts_with("//") => "file:",
        _ if path.starts_with('/') => "file://",
        _ => "file:///",
    });
    for byte in path.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b':' | b'-' | b'.' | b'_' | b'~' => {
                text.push(char::from(byte));
            }
            _ => text.push_str(&format!("%{byte:02X}")),
        }
    }
    text.parse().expect("every other character is escaped")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_and_paths() {
        let path = |uri: &str| path_of(&uri.parse().unwrap());
        assert_eq!(path("file:///d%3A/a%20b/gr%C3%B6%C3%9Fe.scad"), "D:/a b/größe.scad");
        assert_eq!(path("file:///home/me/a.scad"), "/home/me/a.scad");
        assert_eq!(path("file://server/share/a.scad"), "//server/share/a.scad");
        assert_eq!(path("untitled:Untitled-1"), "untitled:Untitled-1");
        for name in ["D:/a b/größe#1.scad", "/home/me/a%.scad", "//server/share/a.scad"] {
            assert_eq!(path(uri_of(name).as_str()), name);
        }
    }
}
