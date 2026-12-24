//! The engine as a plain WebAssembly module. `js/engine.js` is the other side of this interface.
//!
//! Text and bytes cross the border as a pointer and a length. The caller allocates its arguments
//! with [`scad_alloc`]; the module takes ownership of them.

use scad_engine::command::{self, Host};
use scad_engine::{Engine, FileSource};
use scad_service::{Reply, Request, Service};
use std::cell::RefCell;
use std::sync::Arc;

/// Folder searched for libraries after the folder of the including file.
const LIBRARY_FOLDER: &str = "/libraries";

mod imports {
    #[link(wasm_import_module = "host")]
    unsafe extern "C" {
        /// Size of a file, or -1 when it does not exist.
        pub fn file_size(path: *const u8, path_len: usize) -> i32;
        /// Copies the file that `file_size` was last asked about.
        pub fn copy_file(target: *mut u8);
        pub fn write_file(path: *const u8, path_len: usize, data: *const u8, data_len: usize);
        /// `stream` is 1 for output and 2 for messages.
        pub fn print(stream: u32, text: *const u8, text_len: usize);
    }
}

/// Files and console of the JavaScript side.
struct JavaScript;

impl FileSource for JavaScript {
    fn read(&self, path: &str) -> Option<Arc<[u8]>> {
        // SAFETY: the host reads `path` during the call only.
        let size = unsafe { imports::file_size(path.as_ptr(), path.len()) };
        let mut data = vec![0; usize::try_from(size).ok()?];
        // SAFETY: `data` has the size that the host reported for this file.
        unsafe { imports::copy_file(data.as_mut_ptr()) };
        Some(data.into())
    }

    fn library_paths(&self) -> Vec<String> {
        vec![LIBRARY_FOLDER.into()]
    }
}

fn print(stream: u32, text: &str) {
    // SAFETY: the host reads `text` during the call only.
    unsafe { imports::print(stream, text.as_ptr(), text.len()) }
}

impl Host for JavaScript {
    fn files(&self) -> &(dyn FileSource + Sync) {
        self
    }

    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
        // SAFETY: the host copies both slices during the call.
        unsafe { imports::write_file(path.as_ptr(), path.len(), data.as_ptr(), data.len()) };
        Ok(())
    }

    fn print(&mut self, line: &str) {
        print(1, line.trim_end_matches('\n'));
    }

    fn print_data(&mut self, data: &[u8]) {
        self.print(&String::from_utf8_lossy(data));
    }

    fn log(&mut self, line: &str) {
        print(2, line);
    }
}

/// Where the reply to the last request is, as `js/engine.js` reads it.
#[repr(C)]
struct ReplyHeader {
    ok: u32,
    json: *const u8,
    json_len: usize,
    data: *const u8,
    data_len: usize,
}

struct State {
    service: Service,
    json: Vec<u8>,
    data: Vec<u8>,
    header: ReplyHeader,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        service: Service::default(),
        json: Vec::new(),
        data: Vec::new(),
        header: ReplyHeader { ok: 0, json: std::ptr::null(), json_len: 0, data: std::ptr::null(), data_len: 0 },
    });
}

/// Allocates memory for an argument.
#[unsafe(no_mangle)]
pub extern "C" fn scad_alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// Takes back an argument that the caller filled.
///
/// # Safety
/// `pointer` must come from `scad_alloc(len)` and must not be used again.
unsafe fn take(pointer: *mut u8, len: usize) -> Vec<u8> {
    // SAFETY: `scad_alloc` made this box with the same length.
    unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(pointer, len)) }.into_vec()
}

/// Call once, after the constructors.
#[unsafe(no_mangle)]
pub extern "C" fn scad_start() {
    std::panic::set_hook(Box::new(|panic| print(2, &format!("ERROR: Internal error: {panic}"))));
}

/// Adds the faces of a font file and returns how many it has.
///
/// # Safety
/// The argument must come from `scad_alloc`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scad_add_font(data: *mut u8, len: usize) -> usize {
    // SAFETY: passed on to the caller.
    let data = unsafe { take(data, len) };
    STATE.with_borrow_mut(|state| state.service.engine.fonts_mut().add(data))
}

/// Answers a JSON request. The reply stays valid until the next call.
///
/// # Safety
/// The argument must come from `scad_alloc`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scad_request(request: *mut u8, len: usize) -> *const u8 {
    // SAFETY: passed on to the caller.
    let request = unsafe { take(request, len) };
    STATE.with_borrow_mut(|state| {
        let result = serde_json::from_slice::<Request>(&request)
            .map_err(|e| format!("Invalid request: {e}"))
            .and_then(|request| state.service.handle(&JavaScript, &request, &|| false));
        let ok = result.is_ok();
        let Reply { json, data } = result.unwrap_or_else(|error| Reply { json: error.into(), data: Vec::new() });
        state.json = serde_json::to_vec(&json).unwrap_or_default();
        state.data = data;
        state.header = ReplyHeader {
            ok: ok.into(),
            json: state.json.as_ptr(),
            json_len: state.json.len(),
            data: state.data.as_ptr(),
            data_len: state.data.len(),
        };
        (&raw const state.header).cast()
    })
}

/// Runs an OpenSCAD command line, given as a JSON list, and returns the exit code.
///
/// # Safety
/// The argument must come from `scad_alloc`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn scad_command(arguments: *mut u8, len: usize) -> i32 {
    // SAFETY: passed on to the caller.
    let arguments = unsafe { take(arguments, len) };
    let Ok(arguments) = serde_json::from_slice::<Vec<String>>(&arguments) else { return 1 };
    STATE.with_borrow_mut(|state| {
        let engine: &mut Engine = &mut state.service.engine;
        command::run(engine, &arguments, &mut JavaScript)
    })
}
