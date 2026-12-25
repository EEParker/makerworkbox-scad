#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod engine;
mod home;
mod watch;

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The installed app is also the MCP server, so that nothing else has to be installed for it.
    if let [first, folder] = args.as_slice()
        && first == "mcp"
    {
        return match scad_mcp::serve(Path::new(folder)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Can't serve '{folder}': {error}");
                ExitCode::FAILURE
            }
        };
    }
    let home = match home::Home::open() {
        Ok(home) => home,
        Err(error) => {
            eprintln!("Can't use the folder for settings: {error}");
            return ExitCode::FAILURE;
        }
    };
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(home)
        .manage(engine::Engines::default())
        .manage(watch::Watch::default())
        .invoke_handler(tauri::generate_handler![
            commands::request,
            commands::cancel,
            commands::set_text,
            commands::initial_project,
            commands::projects,
            commands::pick_project,
            commands::pick_scad,
            commands::create_project,
            commands::open_project,
            commands::forget_project,
            commands::show_project,
            commands::list_files,
            commands::read_file,
            commands::write_file,
            commands::remove_file,
            commands::rename_file,
            commands::save_export,
            commands::libraries,
            commands::write_library_file,
            commands::remove_library,
            commands::program_path,
        ])
        .run(tauri::generate_context!());
    match app {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("The app can't start: {error}");
            ExitCode::FAILURE
        }
    }
}
