use scad_engine::{DiskFiles, FileSource, MemoryFiles};
use scad_project::Project;
use scad_service::{Reply, Request, Service};
use std::path::{Component, Prefix};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The files of the open project as the user sees them: unsaved text wins over the disk.
///
/// The engine uses paths below the project, so its messages do too. As in OpenSCAD, a program may
/// also refer to files next to its folder, but not on other computers: opening a downloaded model
/// should not contact anyone.
#[derive(Clone, Default)]
struct OpenFiles {
    project: Option<Project>,
    unsaved: MemoryFiles,
    libraries: Vec<String>,
}

impl FileSource for OpenFiles {
    fn read(&self, path: &str) -> Option<Arc<[u8]>> {
        if let Some(text) = self.unsaved.read(path) {
            return Some(text);
        }
        // Joining an absolute path, such as that of a library, gives that path.
        let root = self.project.as_ref()?.root();
        let path = root.join(path);
        if let Some(Component::Prefix(prefix)) = path.components().next()
            && matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..) | Prefix::DeviceNS(_))
            && !path.starts_with(root)
            && !self.libraries.iter().any(|folder| path.starts_with(folder))
        {
            return None;
        }
        std::fs::read(path).ok().map(Arc::from)
    }

    fn library_paths(&self) -> Vec<String> {
        self.libraries.clone()
    }
}

/// Two engines: one answers the editor while the other runs a model.
pub struct Engines {
    editor: Mutex<Service>,
    models: Mutex<Service>,
    files: Mutex<OpenFiles>,
    /// Runs up to this number are to stop.
    cancelled: AtomicU64,
}

impl Default for Engines {
    fn default() -> Self {
        let files = OpenFiles { libraries: DiskFiles::new().library_paths(), ..OpenFiles::default() };
        Self {
            editor: Mutex::default(),
            models: Mutex::default(),
            files: Mutex::new(files),
            cancelled: AtomicU64::new(0),
        }
    }
}

impl Engines {
    fn files(&self) -> MutexGuard<'_, OpenFiles> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn show(&self, project: Project) {
        let mut files = self.files();
        files.project = Some(project);
        files.unsaved = MemoryFiles::default();
    }

    /// Makes unsaved text visible to the engine. `None` returns to the file on disk.
    pub fn set_text(&self, path: &str, text: Option<String>) {
        let mut files = self.files();
        match text {
            Some(text) => files.unsaved.insert(path, text.into_bytes()),
            None => files.unsaved.remove(path),
        }
    }

    /// Answers with the length of the JSON part, the JSON part and the data.
    pub fn answer(&self, request: &Request, run: Option<u64>) -> Result<Vec<u8>, String> {
        let engine = if run.is_some() { &self.models } else { &self.editor };
        // After a crash the engine may be in any state, so a new one takes over.
        let mut service = engine.lock().unwrap_or_else(|poisoned| {
            engine.clear_poison();
            let mut service = poisoned.into_inner();
            *service = Service::default();
            service
        });
        let cancelled = || run.is_some_and(|run| run <= self.cancelled.load(Ordering::Relaxed));
        // A copy, so that typing does not wait for a run.
        let files = self.files().clone();
        let Reply { json, data } = service.handle(&files, request, &cancelled)?;
        let json = serde_json::to_vec(&json).map_err(|e| e.to_string())?;
        let mut reply = Vec::with_capacity(4 + json.len() + data.len());
        reply.extend((json.len() as u32).to_le_bytes());
        reply.extend(json);
        reply.extend(data);
        Ok(reply)
    }

    pub fn cancel(&self, run: u64) {
        self.cancelled.fetch_max(run, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn echo(engines: &Engines) -> String {
        let request = serde_json::from_value(json!({ "op": "render", "path": "parts/main.scad" })).unwrap();
        let reply = engines.answer(&request, Some(1)).unwrap();
        let end = 4 + u32::from_le_bytes(reply[..4].try_into().unwrap()) as usize;
        let json: Value = serde_json::from_slice(&reply[4..end]).unwrap();
        json["log"][0]["text"].as_str().unwrap_or_default().to_owned()
    }

    #[test]
    fn unsaved_text_wins_and_paths_stay_below_the_project() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("parts")).unwrap();
        std::fs::write(folder.path().join("size.scad"), "size = 1;").unwrap();
        std::fs::write(folder.path().join("parts/main.scad"), "include <../size.scad>\necho(size); cube(size);")
            .unwrap();
        let engines = Engines::default();
        engines.show(Project::new(folder.path()).unwrap());
        assert_eq!(echo(&engines), "ECHO: 1");
        engines.set_text("size.scad", Some("size = 2;".into()));
        assert_eq!(echo(&engines), "ECHO: 2");
        engines.set_text("parts/main.scad", Some("x = ;".into()));
        assert!(echo(&engines).contains("in file parts/main.scad, line 1"));
        engines.set_text("parts/main.scad", None);
        engines.set_text("size.scad", None);
        assert_eq!(echo(&engines), "ECHO: 1");
    }

    #[cfg(windows)]
    #[test]
    fn files_on_other_computers_are_not_read() {
        // This share leads back to the local disk and exists on every Windows PC.
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.scad"), "x = 1;").unwrap();
        let local = folder.path().canonicalize().unwrap().join("a.scad").to_string_lossy().replace('\\', "/");
        let local = local.trim_start_matches("//?/").to_owned();
        let share = format!("//localhost/{}", local.replacen(':', "$", 1));
        let files = OpenFiles { project: Some(Project::new(folder.path()).unwrap()), ..OpenFiles::default() };
        assert!(files.read("a.scad").is_some());
        assert!(files.read(&local).is_some());
        for path in [share.as_str(), "//./C:/x", "//?/UNC/localhost/C$/x"] {
            assert!(files.read(path).is_none(), "{path}");
        }
    }
}
