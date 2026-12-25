use scad_engine::{DiskFiles, FileSource};
use scad_project::Project;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// Folder for settings and new projects. Tests set it, so that they stay away from the user's.
const HOME_VARIABLE: &str = "MAKERWORKBOX_SCAD_HOME";
const MAX_REMEMBERED: usize = 50;

#[derive(Clone, Deserialize, Serialize)]
struct Known {
    path: PathBuf,
    /// Milliseconds since 1970.
    opened: u64,
}

/// A project as the user interface lists it.
#[derive(Clone, Serialize)]
pub struct ProjectInfo {
    /// The folder, which identifies the project.
    id: String,
    name: String,
    modified: u64,
    location: String,
}

/// The projects that the user opened, and where the app keeps its own things.
///
/// The user interface can reach only the folders in this list. They get here through a dialog, the
/// command line or by creating a project.
pub struct Home {
    list: PathBuf,
    new_projects: PathBuf,
    known: Mutex<Vec<Known>>,
}

/// Projects of the desktop app show their folder without the prefix for long Windows paths.
fn shown(path: &Path) -> String {
    let path = path.to_string_lossy();
    path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned()
}

impl From<&Known> for ProjectInfo {
    fn from(known: &Known) -> Self {
        let id = shown(&known.path);
        let name = known.path.file_name().map_or_else(|| id.clone(), |name| name.to_string_lossy().into_owned());
        Self { location: id.clone(), id, name, modified: known.opened }
    }
}

impl Home {
    pub fn open() -> std::io::Result<Self> {
        let (settings, new_projects) = match std::env::var_os(HOME_VARIABLE) {
            Some(home) => (PathBuf::from(&home), PathBuf::from(home).join("projects")),
            None => {
                let missing = || std::io::Error::other("There is no home folder.");
                let settings = match std::env::var_os(if cfg!(windows) { "APPDATA" } else { "XDG_CONFIG_HOME" }) {
                    Some(folder) => PathBuf::from(folder),
                    None => std::env::home_dir().ok_or_else(missing)?.join(".config"),
                };
                let documents = std::env::home_dir().ok_or_else(missing)?.join("Documents");
                (settings.join("makerworkbox-scad"), documents.join("makerworkbox-scad"))
            }
        };
        Self::at(settings, new_projects)
    }

    fn at(settings: PathBuf, new_projects: PathBuf) -> std::io::Result<Self> {
        std::fs::create_dir_all(&settings)?;
        let list = settings.join("projects.json");
        // A damaged list is not worth failing for. The projects are still there.
        let known = std::fs::read(&list).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default();
        Ok(Self { list, new_projects, known: Mutex::new(known) })
    }

    fn change<T>(&self, action: impl FnOnce(&mut Vec<Known>) -> T) -> T {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let result = action(&mut known);
        // Without the list on disk, the projects are only missing from the menu next time.
        if let Ok(json) = serde_json::to_vec_pretty(&*known) {
            let _ = std::fs::write(&self.list, json);
        }
        result
    }

    /// Projects that still exist, the latest first.
    pub fn projects(&self) -> Vec<ProjectInfo> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.iter().filter(|known| known.path.is_dir()).map(ProjectInfo::from).collect()
    }

    /// Puts a folder that the user chose at the top of the list.
    pub fn remember(&self, folder: &Path) -> Result<ProjectInfo, String> {
        let path =
            Project::new(folder).map_err(|e| format!("Can't open '{}': {e}", folder.display()))?.root().to_owned();
        let opened = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_millis() as u64);
        Ok(self.change(|known| {
            known.retain(|other| other.path != path);
            known.insert(0, Known { path, opened });
            known.truncate(MAX_REMEMBERED);
            ProjectInfo::from(&known[0])
        }))
    }

    pub fn forget(&self, id: &str) {
        self.change(|known| known.retain(|known| shown(&known.path) != id));
    }

    /// A project from the list.
    pub fn project(&self, id: &str) -> Result<Project, String> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let found = known.iter().find(|known| shown(&known.path) == id).ok_or("This project is not open.")?;
        Project::new(&found.path).map_err(|e| format!("Can't open '{id}': {e}"))
    }

    /// Makes an empty folder for a new project.
    pub fn create(&self, name: &str) -> Result<ProjectInfo, String> {
        self.create_in(&self.new_projects, name)
    }

    pub fn create_example(&self, name: &str) -> Result<ProjectInfo, String> {
        // Keep samples outside the user project namespace, including a project named Examples.
        self.create_in(&self.new_projects.with_file_name("Maker Workbox SCAD Examples"), name)
    }

    fn create_in(&self, parent: &Path, name: &str) -> Result<ProjectInfo, String> {
        let name = folder_name(name);
        let fail = |e: std::io::Error| format!("Can't create a project in '{}': {e}", parent.display());
        std::fs::create_dir_all(parent).map_err(fail)?;
        let names = std::iter::once(name.clone()).chain((2..1000).map(|number| format!("{name} {number}")));
        for name in names {
            let folder = parent.join(name);
            match std::fs::create_dir(&folder) {
                Ok(()) => return self.remember(&folder),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(fail(e)),
            }
        }
        Err(format!("There are too many projects called '{name}'."))
    }
}

/// Changes a name until every system accepts it for a folder.
fn folder_name(name: &str) -> String {
    let allowed = |c: char| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '-' } else { c };
    let name: String = name.chars().map(allowed).take(80).collect();
    let name = name.trim().trim_matches('.').trim();
    let stem = name.split('.').next().unwrap_or_default().trim().to_ascii_uppercase();
    let is_device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(char::is_numeric));
    if name.is_empty() || is_device { format!("Project {name}").trim().to_owned() } else { name.to_owned() }
}

/// The folder for libraries, which OpenSCAD uses too.
pub fn library_folder() -> Result<PathBuf, String> {
    DiskFiles::new().library_paths().pop().map(PathBuf::from).ok_or_else(|| "There is no folder for libraries.".into())
}

/// Checks the name of a library, which is a folder right below the library folder.
pub fn library(name: &str) -> Result<PathBuf, String> {
    if folder_name(name) != name || name.starts_with('.') {
        return Err(format!("'{name}' is not a valid name for a library."));
    }
    Ok(library_folder()?.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_projects_and_gives_them_free_names() {
        let folder = tempfile::tempdir().unwrap();
        let open = || Home::at(folder.path().join("settings"), folder.path().join("projects")).unwrap();
        let home = open();
        let first = home.create("a/b: c").unwrap();
        let second = home.create("a/b: c").unwrap();
        assert_eq!([&*first.name, &*second.name], ["a-b- c", "a-b- c 2"]);
        home.project(&first.id).unwrap().write("x.scad", "cube();").unwrap();
        assert!(home.project(&folder.path().to_string_lossy()).is_err());
        home.forget(&second.id);
        let names: Vec<String> = open().projects().into_iter().map(|project| project.name).collect();
        assert_eq!(names, ["a-b- c"]);
        assert!(folder.path().join("projects/a-b- c 2").is_dir());
    }

    #[test]
    fn examples_never_write_into_a_project_named_examples() {
        let root = tempfile::tempdir().unwrap();
        let home = Home::at(root.path().join("settings"), root.path().join("projects")).unwrap();
        home.create("Examples").unwrap();
        let first = home.create_example("Box").unwrap();
        let next = home.create_example("Box").unwrap();
        assert_ne!(first.id, next.id);
        assert!(root.path().join("Maker Workbox SCAD Examples/Box").is_dir());
        assert!(!root.path().join("projects/Examples/Box").exists());
    }

    #[test]
    fn names_are_safe_on_every_system() {
        assert_eq!(
            ["..", "", "nul", "com1.x", " ok. "].map(folder_name),
            ["Project", "Project", "Project nul", "Project com1.x", "ok"]
        );
        assert!(library("../x").is_err());
        assert!(library("BOSL2").is_ok());
    }
}
