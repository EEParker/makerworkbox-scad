//! Loads source files and prepares them for evaluation: includes are expanded in place, and each
//! scope is split into assignments, functions, modules and module calls.

use crate::files::{FileSource, join_path, parent_path};
use rustc_hash::FxHashMap;
use scad_syntax::ast::{Arg, Assignment, FunctionDef, Lambda, Modifiers, Param, Stmt, StmtKind};
use scad_syntax::{Diagnostic, FileId, LineIndex, Parsed, Span, Symbol, parse};
use std::sync::Arc;

#[derive(Debug)]
pub struct SourceFile {
    pub path: String,
    pub text: Arc<str>,
    pub lines: LineIndex,
    pub parsed: Parsed,
}

/// The contents of one scope.
#[derive(Debug, Default)]
pub(crate) struct Body {
    pub assignments: Vec<Assignment>,
    pub functions: FxHashMap<Symbol, Arc<Lambda>>,
    pub modules: FxHashMap<Symbol, Arc<Module>>,
    pub instances: Vec<Instance>,
}

#[derive(Debug)]
pub(crate) struct Module {
    pub name: Symbol,
    pub span: Span,
    pub params: Arc<Vec<Param>>,
    pub body: Arc<Body>,
}

#[derive(Debug)]
pub(crate) struct Instance {
    pub name: Symbol,
    pub span: Span,
    pub args: Arc<Vec<Arg>>,
    pub children: Arc<Body>,
    pub otherwise: Option<Arc<Body>>,
    pub modifiers: Modifiers,
}

/// A file as seen by `use`: its own scope and the files it uses in turn.
#[derive(Debug, Default)]
pub(crate) struct Unit {
    pub body: Arc<Body>,
    pub uses: Vec<usize>,
}

/// A loaded program, ready to evaluate.
#[derive(Debug, Default)]
pub struct Program {
    pub(crate) units: Vec<Unit>,
    /// Everything the session knows, so that a [`FileId`] is an index.
    files: Vec<Arc<SourceFile>>,
    used: Vec<usize>,
    /// Syntax errors and unresolved includes, in every loaded file.
    pub diagnostics: Vec<Diagnostic>,
}

impl Program {
    pub fn file(&self, id: FileId) -> Option<&SourceFile> {
        self.files.get(id.0 as usize).map(Arc::as_ref)
    }

    /// The files that this program consists of, the main one first.
    pub fn files(&self) -> impl Iterator<Item = &SourceFile> {
        self.used.iter().map(|index| &*self.files[*index])
    }

    /// The path and one-based line at which `span` starts.
    pub fn location(&self, span: Span) -> (&str, u32) {
        self.file(span.file).map_or(("", 0), |file| (&file.path, file.lines.line(span.start)))
    }

    pub(crate) fn folder(&self, span: Span) -> &str {
        self.file(span.file).map_or("", |file| parent_path(&file.path))
    }
}

/// Keeps parsed files between runs, so that editing one file does not reparse its libraries.
#[derive(Default)]
pub struct Session {
    files: Vec<Arc<SourceFile>>,
    by_path: FxHashMap<String, usize>,
}

impl Session {
    /// Loads `path` and everything it refers to.
    ///
    /// `overrides` replace or add top-level variables, like `-D name=value` on the command line.
    pub fn load(&mut self, path: &str, source: &dyn FileSource, overrides: &[(String, String)]) -> Program {
        let mut loader = Loader {
            session: self,
            source,
            units: Vec::new(),
            unit_by_file: FxHashMap::default(),
            diagnostics: Vec::new(),
            including: Vec::new(),
            used: Vec::new(),
        };
        let path = join_path("", path);
        let main = source.read(&path).map(|data| loader.file(&path, &data));
        match main {
            Some(file) => {
                loader.unit(file, overrides);
            }
            None => {
                loader.units.push(Unit::default());
                loader.diagnostics.push(Diagnostic::error(format!("Can't open file '{path}'"), Span::default()));
            }
        }
        let Loader { units, diagnostics, used, .. } = loader;
        Program { units, files: self.files.clone(), used, diagnostics }
    }
}

struct Loader<'a> {
    session: &'a mut Session,
    source: &'a dyn FileSource,
    units: Vec<Unit>,
    unit_by_file: FxHashMap<usize, usize>,
    diagnostics: Vec<Diagnostic>,
    /// The file being read and the files that include it, to stop at cycles.
    including: Vec<usize>,
    /// Files that this program consists of, in the order of their first use.
    used: Vec<usize>,
}

/// Statements of one scope, collected before they become a [`Body`].
#[derive(Default)]
struct BodyBuilder {
    body: Body,
    uses: Vec<usize>,
}

impl Loader<'_> {
    /// Parses a file unless the session already holds the same text.
    fn file(&mut self, path: &str, data: &[u8]) -> usize {
        let text = decode(data);
        let known = self.session.by_path.get(path).copied();
        let index = match known {
            Some(index) if *self.session.files[index].text == *text => index,
            _ => {
                let index = known.unwrap_or(self.session.files.len());
                let file = Arc::new(SourceFile {
                    path: path.to_owned(),
                    lines: LineIndex::new(&text),
                    parsed: parse(&text, FileId(index as u32)),
                    text: text.into(),
                });
                match self.session.files.get_mut(index) {
                    Some(slot) => *slot = file,
                    None => self.session.files.push(file),
                }
                self.session.by_path.insert(path.to_owned(), index);
                index
            }
        };
        if !self.used.contains(&index) {
            self.used.push(index);
            self.diagnostics.extend(self.session.files[index].parsed.diagnostics.iter().cloned());
        }
        index
    }

    fn unit(&mut self, file: usize, overrides: &[(String, String)]) -> usize {
        if let Some(&unit) = self.unit_by_file.get(&file) {
            return unit;
        }
        let index = self.units.len();
        self.units.push(Unit::default());
        self.unit_by_file.insert(file, index);
        let mut builder = BodyBuilder::default();
        let source = self.session.files[file].clone();
        let outer = std::mem::replace(&mut self.including, vec![file]);
        self.statements(&source.parsed.stmts, &mut builder);
        self.including = outer;
        for (name, value) in overrides {
            self.apply_override(name, value, &mut builder);
        }
        self.units[index] = Unit { body: Arc::new(builder.body), uses: builder.uses };
        index
    }

    fn apply_override(&mut self, name: &str, value: &str, builder: &mut BodyBuilder) {
        let path = format!("<override {name}>");
        let index = self.file(&path, format!("{name}={value};").as_bytes());
        let file = self.session.files[index].clone();
        self.statements(&file.parsed.stmts, builder);
    }

    fn statements(&mut self, stmts: &[Stmt], out: &mut BodyBuilder) {
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::Assign(assignment) => self.assign(&mut out.body.assignments, assignment),
                StmtKind::Function(FunctionDef { name, lambda, .. }) => {
                    out.body.functions.insert(*name, lambda.clone());
                }
                StmtKind::Module(def) => {
                    let body = self.nested(&def.body, &mut out.uses);
                    let module = Module { name: def.name, span: stmt.span, params: def.params.clone(), body };
                    out.body.modules.insert(def.name, Arc::new(module));
                }
                StmtKind::Instance(instance) if instance.modifiers.disable => {}
                StmtKind::Instance(instance) => {
                    let children = self.nested(&instance.children, &mut out.uses);
                    let otherwise = instance.otherwise.as_ref().map(|stmts| self.nested(stmts, &mut out.uses));
                    out.body.instances.push(Instance {
                        name: instance.name,
                        span: stmt.span,
                        args: instance.args.clone(),
                        children,
                        otherwise,
                        modifiers: instance.modifiers,
                    });
                }
                StmtKind::Block(stmts) => self.statements(stmts, out),
                StmtKind::Include(name) => self.include(name, stmt.span, out),
                StmtKind::Use(name) => self.use_file(name, stmt.span, &mut out.uses),
            }
        }
    }

    /// The last value assigned to a name wins, but it is evaluated where the name first appeared.
    fn assign(&mut self, assignments: &mut Vec<Assignment>, new: &Assignment) {
        let Some(existing) = assignments.iter_mut().find(|a| a.name == new.name) else {
            assignments.push(new.clone());
            return;
        };
        // Replacing a value from another file is how libraries are configured, and a file that is
        // included twice replaces its own values.
        if existing.name_span.file == new.name_span.file && existing.name_span != new.name_span {
            let file = &self.session.files[new.name_span.file.0 as usize];
            let line = file.lines.line(existing.name_span.start);
            let text = format!("\"{}\" was assigned on line {line} but was overwritten", new.name);
            self.diagnostics.push(Diagnostic::warning(text, new.name_span));
        }
        *existing = new.clone();
    }

    fn nested(&mut self, stmts: &[Stmt], uses: &mut Vec<usize>) -> Arc<Body> {
        let mut builder = BodyBuilder { body: Body::default(), uses: std::mem::take(uses) };
        self.statements(stmts, &mut builder);
        *uses = builder.uses;
        Arc::new(builder.body)
    }

    fn find(&mut self, name: &str, span: Span, action: &str) -> Option<usize> {
        let base = parent_path(&self.session.files[span.file.0 as usize].path).to_owned();
        let found = self.source.resolve(&base, name);
        if found.is_none() {
            self.diagnostics.push(Diagnostic::warning(format!("Can't {action} '{name}'."), span));
        }
        found.map(|(path, data)| self.file(&path, &data))
    }

    fn include(&mut self, name: &str, span: Span, out: &mut BodyBuilder) {
        let Some(index) = self.find(name, span, "find include file") else { return };
        if self.including.contains(&index) {
            self.diagnostics.push(Diagnostic::warning(format!("File '{name}' includes itself."), span));
            return;
        }
        let file = self.session.files[index].clone();
        self.including.push(index);
        self.statements(&file.parsed.stmts, out);
        self.including.pop();
    }

    fn use_file(&mut self, name: &str, span: Span, uses: &mut Vec<usize>) {
        let is_font = [".ttf", ".otf", ".ttc"].iter().any(|ext| name.to_ascii_lowercase().ends_with(ext));
        if is_font {
            return;
        }
        if let Some(file) = self.find(name, span, "open library") {
            let unit = self.unit(file, &[]);
            // A later `use` of the same file keeps its original position.
            if !uses.contains(&unit) {
                uses.push(unit);
            }
        }
    }
}

/// Reads UTF-8. Other bytes are taken as Latin-1, which old files often use.
fn decode(data: &[u8]) -> String {
    let mut text = String::with_capacity(data.len());
    for chunk in data.utf8_chunks() {
        text.push_str(chunk.valid());
        text.extend(chunk.invalid().iter().map(|byte| char::from(*byte)));
    }
    text
}
