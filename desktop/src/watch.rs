use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use scad_project::Project;
use serde::Serialize;
use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

/// Programs write files in several steps, which are reported together after this pause.
const PAUSE: Duration = Duration::from_millis(120);
const LONGEST_WAIT: Duration = Duration::from_secs(1);

/// Tells the user interface when other programs change files of the open project.
#[derive(Default)]
pub struct Watch(Mutex<Option<RecommendedWatcher>>);

#[derive(Clone, Serialize)]
struct Changed {
    project: String,
    paths: BTreeSet<String>,
}

impl Watch {
    /// Watches this project instead of the one before.
    pub fn start(&self, app: AppHandle, id: String, project: Project) -> notify::Result<()> {
        let (sender, receiver) = channel();
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            // The other end is gone when another project was opened.
            if let Ok(event) = event {
                let _ = sender.send(event);
            }
        })?;
        watcher.watch(project.root(), RecursiveMode::Recursive)?;
        std::thread::spawn(move || {
            while let Some(paths) = next_changes(&receiver, &project) {
                if !paths.is_empty() {
                    let _ = app.emit("files-changed", Changed { project: id.clone(), paths });
                }
            }
        });
        // Dropping the old watcher ends its thread.
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(watcher);
        Ok(())
    }
}

/// Waits for changes and collects them until there is a pause. `None` when watching ended.
fn next_changes(events: &Receiver<Event>, project: &Project) -> Option<BTreeSet<String>> {
    let mut paths = BTreeSet::new();
    let mut collect = |event: Event| {
        if !event.kind.is_access() {
            paths.extend(event.paths.iter().filter_map(|path| project.relative(path)));
        }
    };
    collect(events.recv().ok()?);
    let start = Instant::now();
    while start.elapsed() < LONGEST_WAIT {
        match events.recv_timeout(PAUSE) {
            Ok(event) => collect(event),
            Err(RecvTimeoutError::Timeout) => break,
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
    Some(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_changes_together() {
        let folder = tempfile::tempdir().unwrap();
        let project = Project::new(folder.path()).unwrap();
        let (sender, receiver) = channel();
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            let _ = sender.send(event.unwrap());
        })
        .unwrap();
        watcher.watch(project.root(), RecursiveMode::Recursive).unwrap();
        project.write("a.scad", "cube();").unwrap();
        project.write("b.scad", "cube();").unwrap();
        std::fs::write(folder.path().join("ignored.tmp"), "").unwrap();
        let changes = next_changes(&receiver, &project).unwrap();
        assert_eq!(changes.into_iter().collect::<Vec<_>>(), ["a.scad", "b.scad"]);
    }
}
