//! Talks to the built program as an editor does.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(20);

struct Editor {
    server: Child,
    messages: Receiver<Value>,
    sent: u64,
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.server.kill();
    }
}

fn read(input: &mut impl BufRead) -> Option<Value> {
    let mut length = 0;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        match line.trim_end().split_once(": ") {
            Some((name, value)) if name.eq_ignore_ascii_case("content-length") => length = value.parse().ok()?,
            Some(_) => {}
            None => break,
        }
    }
    let mut body = vec![0; length];
    input.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

impl Editor {
    fn start(folder: &str) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_makerworkbox-scad"));
        let mut server = command.arg("lsp").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut output = BufReader::new(server.stdout.take().unwrap());
        let (sender, messages) = channel();
        std::thread::spawn(move || {
            while let Some(message) = read(&mut output) {
                if sender.send(message).is_err() {
                    break;
                }
            }
        });
        let mut editor = Self { server, messages, sent: 0 };
        let snippets = json!({ "textDocument": { "completion": { "completionItem": { "snippetSupport": true } } } });
        let folders = json!([{ "uri": folder, "name": "project" }]);
        let start =
            json!({ "processId": null, "rootUri": folder, "workspaceFolders": folders, "capabilities": snippets });
        let result = editor.ask("initialize", start).unwrap();
        for (capability, value) in result["capabilities"].as_object().unwrap() {
            assert!(!value.is_null(), "{capability}");
        }
        assert_eq!(result["capabilities"]["positionEncoding"], "utf-16");
        editor.tell("initialized", json!({}));
        editor
    }

    fn send(&mut self, message: &Value) {
        let body = message.to_string();
        let input = self.server.stdin.as_mut().unwrap();
        write!(input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        input.flush().unwrap();
    }

    fn tell(&mut self, method: &str, params: Value) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// The first message that fits.
    fn wait(&self, fits: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + LIMIT;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let message = self.messages.recv_timeout(left).expect("no answer in time");
            if fits(&message) {
                return message;
            }
        }
    }

    fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.sent += 1;
        let id = self.sent;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let mut message = self.wait(|message| message["id"] == id);
        match message["error"]["message"].as_str() {
            Some(error) => Err(error.to_owned()),
            None => Ok(message["result"].take()),
        }
    }

    fn open(&mut self, uri: &str, text: &str) {
        let document = json!({ "uri": uri, "languageId": "openscad", "version": 1, "text": text });
        self.tell("textDocument/didOpen", json!({ "textDocument": document }));
    }

    fn diagnostics(&self, uri: &str) -> Vec<Value> {
        let message =
            self.wait(|message| message["params"]["uri"] == uri && message["params"]["diagnostics"].is_array());
        message["params"]["diagnostics"].as_array().unwrap().clone()
    }

    fn end(mut self) {
        self.ask("shutdown", Value::Null).unwrap();
        self.tell("exit", Value::Null);
        let end = Instant::now() + LIMIT;
        while Instant::now() < end {
            if let Some(status) = self.server.try_wait().unwrap() {
                assert!(status.success());
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the server did not stop in time");
    }
}

fn uri(path: &Path) -> String {
    format!("file:///{}", path.to_str().unwrap().replace('\\', "/").trim_start_matches('/').replace(' ', "%20"))
}

fn position(line: u32, character: u32) -> Value {
    json!({ "line": line, "character": character })
}

fn at(uri: &str, line: u32, character: u32) -> Value {
    json!({ "textDocument": { "uri": uri }, "position": position(line, character) })
}

/// Line, first and last column of each range.
fn ranges(places: &Value) -> Vec<(u64, u64, u64)> {
    let number = |value: &Value| value.as_u64().unwrap();
    let range = |place: &Value| {
        let (start, end) = (&place["range"]["start"], &place["range"]["end"]);
        (number(&start["line"]), number(&start["character"]), number(&end["character"]))
    };
    places.as_array().unwrap().iter().map(range).collect()
}

const MAIN: &str = "\
use <part.scad>
/* 😀 */ width = 1; echo(width);
module box(width, height = 2) {
    cube([width, width, height]);
}
box(width = width);
part(width);
";

#[test]
fn an_editor_can_use_everything() {
    let temporary = tempfile::tempdir().unwrap();
    let folder = temporary.path().join("project");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("part.scad"), "// A part.\nmodule part(size) cube(size);\n").unwrap();
    let [main, part, user] = ["main", "part", "user"].map(|name| uri(&folder.join(name).with_extension("scad")));
    let (root, library) = (uri(&folder), uri(&temporary.path().join("library.scad")));
    let mut editor = Editor::start(&root);

    editor.open(&main, "use <none.scad>\n/* 😀 */ cube(;\n");
    let problems = editor.diagnostics(&main);
    let error = problems.iter().find(|problem| problem["severity"] == 1).unwrap();
    assert_eq!(error["range"]["start"], position(1, 14));
    assert!(problems.iter().any(|problem| problem["range"]["start"]["line"] == 0), "{problems:?}");
    let change = json!({ "textDocument": { "uri": main, "version": 2 }, "contentChanges": [{ "text": MAIN }] });
    editor.tell("textDocument/didChange", change);
    assert_eq!(editor.diagnostics(&main), Vec::<Value>::new());

    // The outer variable, which the parameter of the module shadows.
    let outer = [(1, 9, 14), (1, 25, 30), (5, 12, 17), (6, 5, 10)];
    let inner = [(2, 11, 16), (3, 10, 15), (3, 17, 22), (5, 4, 9)];
    let mut find = at(&main, 1, 27);
    find["context"] = json!({ "includeDeclaration": true });
    assert_eq!(ranges(&editor.ask("textDocument/references", find).unwrap()), outer);
    let mut rename = at(&main, 1, 9);
    rename["newName"] = "w".into();
    let changes = editor.ask("textDocument/rename", rename.clone()).unwrap();
    assert_eq!(ranges(&changes["changes"][&main]), outer);
    rename["position"] = position(3, 12);
    let changes = editor.ask("textDocument/rename", rename.clone()).unwrap();
    assert_eq!(ranges(&changes["changes"][&main]), inner);
    rename["newName"] = "height".into();
    assert!(editor.ask("textDocument/rename", rename.clone()).unwrap_err().contains("already means something else"));
    rename["position"] = position(3, 5);
    assert_eq!(editor.ask("textDocument/rename", rename).unwrap_err(), "'cube' is built in.");
    assert_eq!(editor.ask("textDocument/prepareRename", at(&main, 3, 5)).unwrap_err(), "'cube' is built in.");
    let prepared = editor.ask("textDocument/prepareRename", at(&main, 1, 10)).unwrap();
    assert_eq!((&prepared["placeholder"], &prepared["range"]["start"]), (&json!("width"), &position(1, 9)));
    let mut rename = at(&main, 6, 1);
    rename["newName"] = "piece".into();
    let changes = editor.ask("textDocument/rename", rename).unwrap();
    assert_eq!(ranges(&changes["changes"][&main]), [(6, 0, 4)]);
    assert_eq!(ranges(&changes["changes"][&part]), [(1, 7, 11)]);

    // Open files outside of the folder stay as they are.
    editor.open(&library, "module tool() {}\n");
    editor.open(&user, "use <../library.scad>\ntool();\n");
    let mut rename = at(&user, 1, 1);
    rename["newName"] = "knife".into();
    assert!(editor.ask("textDocument/rename", rename).unwrap_err().contains("not part of the project"));

    let definition = editor.ask("textDocument/definition", at(&main, 6, 2)).unwrap();
    assert_eq!((&definition[0]["uri"], ranges(&definition)), (&json!(part), vec![(1, 7, 11)]));
    let hover = editor.ask("textDocument/hover", at(&main, 6, 2)).unwrap();
    assert!(hover["contents"]["value"].as_str().unwrap().contains("part(size)"), "{hover}");
    let signature = editor.ask("textDocument/signatureHelp", at(&main, 3, 9)).unwrap();
    assert!(signature["signatures"][0]["label"].as_str().unwrap().starts_with("cube(size"), "{signature}");
    assert_eq!(signature["activeParameter"], 0);
    assert_eq!(signature["signatures"][0]["parameters"][1]["label"], "center = false");
    let completions = editor.ask("textDocument/completion", at(&main, 6, 2)).unwrap();
    let item = completions["items"].as_array().unwrap().iter().find(|item| item["label"] == "part").unwrap();
    assert_eq!(item["textEdit"]["range"]["start"], position(6, 0));
    let symbols = editor.ask("textDocument/documentSymbol", json!({ "textDocument": { "uri": main } })).unwrap();
    let names: Vec<_> = symbols.as_array().unwrap().iter().map(|symbol| &symbol["name"]).collect();
    assert_eq!(names, ["width", "box"]);
    assert_eq!(symbols[0]["selectionRange"]["start"], position(1, 9));
    let folds = editor.ask("textDocument/foldingRange", json!({ "textDocument": { "uri": main } })).unwrap();
    assert_eq!(folds, json!([{ "startLine": 2, "endLine": 3 }]));

    let options = json!({ "tabSize": 4, "insertSpaces": true });
    let format = json!({ "textDocument": { "uri": main }, "options": options });
    let edits = editor.ask("textDocument/formatting", format).unwrap();
    assert_eq!(edits, json!([{ "range": { "start": position(1, 19), "end": position(1, 20) }, "newText": "\n" }]));

    assert!(editor.ask("textDocument/unknown", json!({})).unwrap_err().contains("not supported"));
    editor.end();
}
