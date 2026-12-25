//! What the user interface can ask for. `app/src/host/desktop.ts` is the other side.

use crate::engine::Engines;
use crate::home::{Home, ProjectInfo, library, library_folder};
use crate::watch::Watch;
use percent_encoding::percent_decode_str;
use scad_service::Request;
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::ipc::{InvokeBody, Response};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

type Result<T> = std::result::Result<T, String>;

/// Runs something slow away from the threads that serve the user interface.
async fn in_background<T: Send + 'static>(action: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let crashed = |_| "The engine crashed while running this.".to_owned();
    tauri::async_runtime::spawn_blocking(action).await.map_err(crashed)?
}

/// Asks the engine. `run` numbers the runs of models, so that they can be cancelled.
#[tauri::command]
pub async fn request(app: AppHandle, request: Request, run: Option<u64>) -> Result<Response> {
    in_background(move || app.state::<Engines>().answer(&request, run)).await.map(Response::new)
}

#[tauri::command]
pub fn cancel(engines: State<Engines>, run: u64) {
    engines.cancel(run);
}

#[tauri::command]
pub fn set_text(engines: State<Engines>, path: &str, text: Option<String>) {
    engines.set_text(path, text);
}

#[derive(Serialize)]
pub struct Initial {
    project: ProjectInfo,
    file: Option<String>,
}

/// The file or folder that the app was started with.
#[tauri::command]
pub fn initial_project(home: State<Home>) -> Result<Option<Initial>> {
    let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) else { return Ok(None) };
    let path = std::path::absolute(&path).map_err(|e| e.to_string())?;
    let (folder, file) = if path.is_dir() {
        (path.as_path(), None)
    } else if path.is_file() {
        (path.parent().unwrap_or(&path), path.file_name().map(|name| name.to_string_lossy().into_owned()))
    } else {
        return Err(format!("There is no file '{}'.", path.display()));
    };
    Ok(Some(Initial { project: home.remember(folder)?, file }))
}

#[tauri::command]
pub fn projects(home: State<Home>) -> Vec<ProjectInfo> {
    home.projects()
}

/// Open the original file with its sibling libraries and imports.
#[tauri::command]
pub async fn pick_scad(app: AppHandle) -> Result<Option<Initial>> {
    in_background(move || {
        let Some(file) = app.dialog().file().add_filter("OpenSCAD", &["scad"]).blocking_pick_file() else {
            return Ok(None);
        };
        let path = file.into_path().map_err(|e| e.to_string())?;
        let folder = path.parent().ok_or("The file has no project folder.")?;
        let file = path.file_name().and_then(|name| name.to_str()).ok_or("Invalid file name.")?.to_owned();
        let message = format!("Open {} as the project folder for {file}? Project exports and shared links can include other files in this folder.", folder.display());
        if !app.dialog().message(message).buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancel).blocking_show() {
            return Ok(None);
        }
        Ok(Some(Initial { project: app.state::<Home>().remember(folder)?, file: Some(file) }))
    })
    .await
}

/// Lets the user choose a folder.
#[tauri::command]
pub async fn pick_project(app: AppHandle) -> Result<Option<ProjectInfo>> {
    in_background(move || {
        let Some(folder) = app.dialog().file().set_title("Open a folder").blocking_pick_folder() else {
            return Ok(None);
        };
        let folder = folder.into_path().map_err(|e| e.to_string())?;
        app.state::<Home>().remember(&folder).map(Some)
    })
    .await
}

#[tauri::command]
pub fn create_project(home: State<Home>, name: &str, example: Option<bool>) -> Result<ProjectInfo> {
    if example.unwrap_or(false) { home.create_example(name) } else { home.create(name) }
}

/// Moves a project to the top of the list.
#[tauri::command]
pub fn open_project(home: State<Home>, id: &str) -> Result<ProjectInfo> {
    let project = home.project(id)?;
    home.remember(project.root())
}

/// Takes a project off the list. Its files stay.
#[tauri::command]
pub fn forget_project(home: State<Home>, id: &str) {
    home.forget(id);
}

/// Makes this the project that the engine works on, and watches its files.
#[tauri::command]
pub fn show_project(
    app: AppHandle,
    home: State<Home>,
    engines: State<Engines>,
    watch: State<Watch>,
    id: String,
) -> Result<()> {
    let project = home.project(&id)?;
    engines.show(project.clone());
    // Some network drives can't be watched. The project works without it.
    if let Err(error) = watch.start(app, id, project) {
        eprintln!("Changes by other programs will not show up: {error}");
    }
    Ok(())
}

#[tauri::command]
pub async fn list_files(app: AppHandle, project: String) -> Result<Vec<String>> {
    in_background(move || Ok(app.state::<Home>().project(&project)?.list())).await
}

#[tauri::command]
pub fn read_file(home: State<Home>, project: &str, path: &str) -> Result<Response> {
    home.project(project)?.read_data(path).map(Response::new)
}

/// The bytes that a request carries, and one of its headers.
struct Upload<'a>(&'a tauri::ipc::Request<'a>);

impl Upload<'_> {
    fn data(&self) -> Result<&[u8]> {
        match self.0.body() {
            InvokeBody::Raw(data) => Ok(data),
            InvokeBody::Json(_) => Err("The file has no contents.".into()),
        }
    }

    fn header(&self, name: &str) -> Result<String> {
        let value = self.0.headers().get(name).and_then(|value| value.to_str().ok());
        let value = value.ok_or_else(|| format!("The request has no '{name}'."))?;
        percent_decode_str(value).decode_utf8().map(Into::into).map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub fn write_file(home: State<Home>, request: tauri::ipc::Request) -> Result<()> {
    let upload = Upload(&request);
    home.project(&upload.header("project")?)?.write_data(&upload.header("path")?, upload.data()?)
}

#[tauri::command]
pub fn remove_file(home: State<Home>, project: &str, path: &str) -> Result<()> {
    home.project(project)?.remove(path)
}

#[tauri::command]
pub fn rename_file(home: State<Home>, project: &str, from: &str, to: &str) -> Result<()> {
    home.project(project)?.rename(from, to)
}

/// Asks where to save an exported file. Returns whether it was saved.
#[tauri::command]
pub async fn save_export(app: AppHandle, request: tauri::ipc::Request<'_>) -> Result<bool> {
    let upload = Upload(&request);
    let (name, folder, data) = (upload.header("name")?, upload.header("project")?, upload.data()?.to_vec());
    in_background(move || {
        let mut dialog = app.dialog().file().set_file_name(&name);
        if let Some(extension) = Path::new(&name).extension() {
            let extension = extension.to_string_lossy();
            dialog = dialog.add_filter(extension.to_uppercase(), &[&*extension]);
        }
        if let Ok(project) = app.state::<Home>().project(&folder) {
            dialog = dialog.set_directory(project.root());
        }
        let Some(file) = dialog.blocking_save_file() else { return Ok(false) };
        let file = file.into_path().map_err(|e| e.to_string())?;
        std::fs::write(&file, data).map_err(|e| format!("Can't write '{}': {e}", file.display()))?;
        Ok(true)
    })
    .await
}

/// Names of the folders with libraries.
#[tauri::command]
pub fn libraries() -> Result<Vec<String>> {
    let Ok(entries) = std::fs::read_dir(library_folder()?) else { return Ok(Vec::new()) };
    let folders = entries.flatten().filter(|entry| entry.path().is_dir());
    let mut names: Vec<String> = folders.map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    names.retain(|name| !name.starts_with('.'));
    names.sort();
    Ok(names)
}

#[tauri::command]
pub fn write_library_file(request: tauri::ipc::Request) -> Result<()> {
    let upload = Upload(&request);
    let folder = library(&upload.header("library")?)?;
    // Somebody who links a library works on it elsewhere, where nothing may be overwritten.
    if folder.is_symlink() {
        return Err(format!("'{}' is a link to another folder. Delete it first.", folder.display()));
    }
    std::fs::create_dir_all(&folder).map_err(|e| format!("Can't create '{}': {e}", folder.display()))?;
    let library = scad_project::Project::new(&folder).map_err(|e| e.to_string())?;
    library.write_data(&upload.header("path")?, upload.data()?)
}

#[tauri::command]
pub async fn remove_library(name: String) -> Result<()> {
    in_background(move || {
        let folder = library(&name)?;
        // For a link, only the link goes away, not what it leads to.
        std::fs::remove_dir_all(&folder).map_err(|e| format!("Can't delete '{}': {e}", folder.display()))
    })
    .await
}

/// This program, which assistants start as their MCP server.
#[tauri::command]
pub fn program_path() -> Result<String> {
    std::env::current_exe().map(|path| path.to_string_lossy().into_owned()).map_err(|e| e.to_string())
}
