//! A folder of OpenSCAD files. Nothing outside it can be read or changed through a [`Project`],
//! except that programs may include installed libraries.

use scad_engine::{DiskFiles, join_path, normalize_path, replace_file};
use std::collections::VecDeque;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

const MAX_LISTED: usize = 1000;
/// Keeps listing quick when somebody opens a file in a large folder, such as the home folder.
const MAX_FOLDERS: usize = 2000;
const MAX_SOURCE_FOLDERS: usize = 20_000;
const SKIPPED_FOLDERS: [&str; 3] = ["node_modules", "target", "dist"];
/// Files that may be read and changed as text.
const TEXT_FILES: [&str; 6] = ["scad", "json", "txt", "csv", "dat", "svg"];
/// Files that models use.
const MODEL_FILES: [&str; 10] = ["stl", "off", "obj", "amf", "3mf", "dxf", "png", "ttf", "otf", "csg"];

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug)]
pub struct Project {
    root: PathBuf,
    /// The folder without links, to compare with.
    real_root: PathBuf,
}

fn extension(path: &Path) -> String {
    path.extension().map(|extension| extension.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Identifies a version of a file, to notice changes by others.
pub fn version(text: &str) -> String {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

impl Project {
    pub fn new(root: &Path) -> std::io::Result<Self> {
        let root = std::path::absolute(root)?;
        let real_root = root.canonicalize()?;
        if !real_root.is_dir() {
            return Err(std::io::Error::new(std::io::ErrorKind::NotADirectory, "The project is not a folder."));
        }
        Ok(Self { root, real_root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn files(&self) -> Result<DiskFiles> {
        DiskFiles::new().restricted_to(&self.root).map_err(|e| e.to_string())
    }

    /// The path as the engine wants it.
    pub fn engine_path(&self, path: &str) -> String {
        join_path(&normalize_path(&self.root.to_string_lossy()), path)
    }

    /// The path of a file to run, which has to exist in the project.
    pub fn program(&self, path: &str) -> Result<String> {
        if self.inside(path)?.is_file() {
            Ok(self.engine_path(path))
        } else {
            Err(format!("There is no file '{path}'."))
        }
    }

    /// Checks that a path stays inside the project. The file itself does not have to exist.
    fn inside(&self, path: &str) -> Result<PathBuf> {
        let outside = || format!("'{path}' is outside the project.");
        let full = PathBuf::from(self.engine_path(path));
        let name = full.file_name().ok_or_else(outside)?;
        // On Windows, a colon in a name opens a hidden stream of the file.
        if name.to_string_lossy().contains(':') {
            return Err(format!("'{path}' is not a valid name."));
        }
        let folder = full.parent().ok_or_else(outside)?;
        let folder = folder.canonicalize().map_err(|_| format!("The folder of '{path}' does not exist."))?;
        // An existing file may be a link that leads elsewhere.
        let real = match full.canonicalize() {
            Ok(real) => real,
            Err(_) if full.symlink_metadata().is_ok() => return Err(outside()),
            Err(_) => folder.join(name),
        };
        if real.starts_with(&self.real_root) { Ok(real) } else { Err(outside()) }
    }

    fn text_file(&self, path: &str) -> Result<PathBuf> {
        let file = self.inside(path)?;
        if TEXT_FILES.contains(&extension(&file).as_str()) {
            Ok(file)
        } else {
            Err(format!("'{path}' is not one of the supported text files: {}.", TEXT_FILES.join(", ")))
        }
    }

    pub fn read(&self, path: &str) -> Result<String> {
        std::fs::read_to_string(self.text_file(path)?).map_err(|e| format!("Can't read '{path}': {e}"))
    }

    /// The text of a file, or `None` when it does not exist yet.
    pub fn read_if_present(&self, path: &str) -> Result<Option<String>> {
        if self.text_file(path)?.exists() { self.read(path).map(Some) } else { Ok(None) }
    }

    pub fn write(&self, path: &str, text: &str) -> Result<()> {
        replace_file(&self.text_file(path)?, text.as_bytes()).map_err(|e| format!("Can't write '{path}': {e}"))
    }

    /// Writes an exported model. The extension has to match the format.
    pub fn export(&self, path: &str, format: &str, data: &[u8]) -> Result<()> {
        let file = self.inside(path)?;
        if extension(&file) != format {
            return Err(format!("The name of a {format} file must end in .{format}."));
        }
        replace_file(&file, data).map_err(|e| format!("Can't write '{path}': {e}"))
    }

    /// The contents of any file of the project.
    pub fn read_data(&self, path: &str) -> Result<Vec<u8>> {
        std::fs::read(self.inside(path)?).map_err(|e| format!("Can't read '{path}': {e}"))
    }

    /// Writes any kind of file that models use, and creates its folder.
    pub fn write_data(&self, path: &str, data: &[u8]) -> Result<()> {
        self.create_folder_of(path)?;
        let file = self.model_file(path)?;
        replace_file(&file, data).map_err(|e| format!("Can't write '{path}': {e}"))
    }

    pub fn remove(&self, path: &str) -> Result<()> {
        std::fs::remove_file(self.model_file(path)?).map_err(|e| format!("Can't delete '{path}': {e}"))
    }

    pub fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.create_folder_of(to)?;
        let (source, target) = (self.model_file(from)?, self.model_file(to)?);
        // Changing only the case of a name finds the file itself on Windows.
        if target.exists() && target.canonicalize().ok() != source.canonicalize().ok() {
            return Err(format!("There is already a file '{to}'."));
        }
        std::fs::rename(source, target.with_file_name(Path::new(to).file_name().unwrap_or_default()))
            .map_err(|e| format!("Can't rename '{from}': {e}"))
    }

    fn create_folder_of(&self, path: &str) -> Result<()> {
        let full = PathBuf::from(self.engine_path(path));
        let folder = full.parent().unwrap_or(&self.root);
        // The closest folder that exists decides whether the new ones are inside the project.
        let existing = folder.ancestors().find_map(|folder| folder.canonicalize().ok());
        if !existing.is_some_and(|folder| folder.starts_with(&self.real_root)) {
            return Err(format!("'{path}' is outside the project."));
        }
        std::fs::create_dir_all(folder).map_err(|e| format!("Can't create the folder of '{path}': {e}"))
    }

    fn model_file(&self, path: &str) -> Result<PathBuf> {
        let file = self.inside(path)?;
        if is_listed(&file) { Ok(file) } else { Err(format!("'{path}' is not a kind of file that models use.")) }
    }

    /// Files that models can use, as paths below the project.
    pub fn list(&self) -> Vec<String> {
        self.find(MAX_FOLDERS, MAX_LISTED, |_| true).0
    }

    /// All source files, as paths below the project.
    pub fn sources(&self) -> Result<Vec<String>> {
        match self.find(MAX_SOURCE_FOLDERS, usize::MAX, |path| path.to_lowercase().ends_with(".scad")) {
            (found, true) => Ok(found),
            _ => Err(format!("'{}' has too many folders to search.", self.root.display())),
        }
    }

    /// The listed files that are wanted, and whether these are all.
    fn find(&self, max_folders: usize, max_files: usize, wanted: impl Fn(&str) -> bool) -> (Vec<String>, bool) {
        let mut found = Vec::new();
        let mut folders = VecDeque::from([self.root.clone()]);
        let mut visited = 0;
        while let Some(folder) = folders.pop_front() {
            visited += 1;
            if visited > max_folders {
                found.sort();
                return (found, false);
            }
            let Ok(entries) = std::fs::read_dir(folder) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_dir() && !is_skipped(&entry.file_name().to_string_lossy()) {
                    folders.push_back(path);
                } else if kind.is_file()
                    && let Some(relative) = self.relative(&path).filter(|path| wanted(path))
                {
                    found.push(relative);
                }
                if found.len() >= max_files {
                    found.sort();
                    return (found, false);
                }
            }
        }
        found.sort();
        (found, true)
    }

    /// The path below the project of a file that [`Project::list`] would contain.
    pub fn relative(&self, path: &Path) -> Option<String> {
        let relative = path.strip_prefix(&self.root).ok()?;
        let skipped = relative.parent()?.components().any(|part| is_skipped(&part.as_os_str().to_string_lossy()));
        (!skipped && is_listed(path)).then(|| relative.to_string_lossy().replace('\\', "/"))
    }
}

fn is_skipped(folder: &str) -> bool {
    folder.starts_with('.') || SKIPPED_FOLDERS.contains(&folder)
}

fn is_listed(path: &Path) -> bool {
    let extension = extension(path);
    TEXT_FILES.contains(&extension.as_str()) || MODEL_FILES.contains(&extension.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_inside_the_project() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("secret.txt"), "x").unwrap();
        std::fs::create_dir(folder.path().join("project")).unwrap();
        let project = Project::new(&folder.path().join("project")).unwrap();
        project.write("a.scad", "cube();").unwrap();
        assert_eq!(project.read("./a.scad").unwrap(), "cube();");
        assert!(project.read("../secret.txt").unwrap_err().contains("outside"));
        assert!(project.write(&folder.path().join("b.scad").to_string_lossy(), "").is_err());
        assert!(project.write("a.scad:hidden.scad", "").is_err());
        assert!(project.write("a.exe", "").is_err());
        assert!(project.export("a.scad", "stl", b"").is_err());
        assert_eq!(project.list(), ["a.scad"]);
        project.write_data("parts/b.stl", b"x").unwrap();
        assert!(project.write_data("../other/b.stl", b"x").is_err());
        assert!(!folder.path().join("other").exists());
        assert!(project.rename("a.scad", "parts/b.stl").is_err());
        project.rename("a.scad", "A.scad").unwrap();
        project.rename("A.scad", "parts/c.scad").unwrap();
        project.remove("parts/b.stl").unwrap();
        assert_eq!(project.list(), ["parts/c.scad"]);
        project.write_data("d.stl", b"x").unwrap();
        assert_eq!(project.sources().unwrap(), ["parts/c.scad"]);
        assert_eq!(project.relative(&project.root().join("target/x.scad")), None);
    }
}
