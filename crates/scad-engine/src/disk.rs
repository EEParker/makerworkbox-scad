use scad_eval::{FileSource, MemoryFiles, normalize_path};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Files on disk, with unsaved editor contents on top.
#[derive(Clone, Debug, Default)]
pub struct DiskFiles {
    /// Contents that take precedence over the file on disk.
    pub unsaved: MemoryFiles,
    library_paths: Vec<String>,
    /// When set, only files below these folders can be read.
    allowed: Option<Vec<PathBuf>>,
}

impl DiskFiles {
    /// Reads any file and uses the same library folders as OpenSCAD.
    pub fn new() -> Self {
        let mut library_paths: Vec<String> = Vec::new();
        if let Some(paths) = std::env::var_os("OPENSCADPATH") {
            let paths = std::env::split_paths(&paths).filter(|path| !path.as_os_str().is_empty());
            library_paths.extend(paths.map(|path| normalize_path(&path.to_string_lossy())));
        }
        #[allow(deprecated)]
        if let Some(home) = std::env::home_dir() {
            let folder = if cfg!(target_os = "linux") {
                home.join(".local/share/OpenSCAD/libraries")
            } else {
                home.join("Documents/OpenSCAD/libraries")
            };
            library_paths.push(normalize_path(&folder.to_string_lossy()));
        }
        Self { library_paths, ..Self::default() }
    }

    /// Limits reading to files below `root` and the library folders.
    pub fn restricted_to(mut self, root: &Path) -> std::io::Result<Self> {
        let libraries = self.library_paths.iter().filter_map(|path| Path::new(path).canonicalize().ok());
        let mut allowed = vec![root.canonicalize()?];
        allowed.extend(libraries);
        self.allowed = Some(allowed);
        Ok(self)
    }
}

impl FileSource for DiskFiles {
    fn read(&self, path: &str) -> Option<Arc<[u8]>> {
        if let Some(allowed) = &self.allowed {
            // Resolves links and `..`, so neither leads out of the allowed folders.
            let real = Path::new(path).canonicalize().ok()?;
            if !allowed.iter().any(|folder| real.starts_with(folder)) {
                return None;
            }
        }
        if let Some(data) = self.unsaved.read(path) {
            return Some(data);
        }
        std::fs::read(path).ok().map(Arc::from)
    }

    fn library_paths(&self) -> Vec<String> {
        self.library_paths.clone()
    }
}

/// A new file. It never opens one that is there, which might be a link to somewhere else.
fn temporary_beside(path: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    for number in 0..100 {
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(format!(".{}-{number}.tmp", std::process::id()));
        let temporary = path.with_file_name(name);
        match std::fs::File::create_new(&temporary) {
            Ok(file) => return Ok((temporary, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// Writes a file so that its old contents remain if that fails.
pub fn replace_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    // A link stays, and the file that it leads to changes.
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let (temporary, mut file) = temporary_beside(&path)?;
    let mut write = || {
        file.write_all(data)?;
        file.sync_all()?;
        if let Ok(old) = std::fs::metadata(&path) {
            if old.permissions().readonly() {
                return Err(std::io::ErrorKind::PermissionDenied.into());
            }
            std::fs::set_permissions(&temporary, old.permissions())?;
        }
        // Windows does not replace a file that another program has open, but it may be written to.
        std::fs::rename(&temporary, &path).or_else(|_| std::fs::write(&path, data))
    };
    let result = write();
    drop(file);
    if temporary.exists() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_replaced_as_a_whole() {
        let folder = std::env::temp_dir().join(format!("scad-replace-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("a.scad");
        replace_file(&file, b"old, and longer").unwrap();
        replace_file(&file, b"new").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        let open = std::fs::File::open(&file).unwrap();
        replace_file(&file, b"while it is open").unwrap();
        drop(open);
        assert_eq!(std::fs::read(&file).unwrap(), b"while it is open");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        // Whatever has the name of the temporary file is left alone.
        let other = folder.join(format!("a.scad.{}-0.tmp", std::process::id()));
        std::fs::write(&other, "other").unwrap();
        replace_file(&file, b"beside it").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"beside it");
        assert_eq!(std::fs::read(&other).unwrap(), b"other");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn restricted_source_cannot_leave_its_folder() {
        let folder = std::env::temp_dir().join(format!("scad-disk-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("project")).unwrap();
        std::fs::write(folder.join("outside.scad"), "x").unwrap();
        std::fs::write(folder.join("project/inside.scad"), "x").unwrap();
        let files = DiskFiles::default().restricted_to(&folder.join("project")).unwrap();
        let base = normalize_path(&folder.join("project").to_string_lossy());
        assert!(files.read(&format!("{base}/inside.scad")).is_some());
        assert!(files.read(&format!("{base}/../outside.scad")).is_none());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
