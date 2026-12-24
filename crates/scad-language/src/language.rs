use crate::context::Context;
use crate::definitions::{Definition, SourceIndex};
use crate::reference::{Entry, Kind, ParameterInfo, REFERENCE, SKETCH_GROUP, find_in};
use rustc_hash::{FxHashMap, FxHashSet};
use scad_eval::{FileSource, color_names, parent_path};
use serde::Serialize;
use std::sync::Arc;

const MAX_COMPLETIONS: usize = 200;

/// Text inserted for common statements. `${name}` marks a place to fill in.
const SNIPPETS: &[(&str, &str)] = &[
    ("cube", "cube([${10}, ${10}, ${10}]${});"),
    ("sphere", "sphere(d = ${10});"),
    ("cylinder", "cylinder(h = ${10}, d = ${10});"),
    ("square", "square([${10}, ${10}]${});"),
    ("circle", "circle(d = ${10});"),
    ("polygon", "polygon([${[0, 0], [10, 0], [0, 10]}]);"),
    ("text", "text(\"${text}\", size = ${10});"),
    ("import", "import(\"${file}\");"),
    ("sketch", "sketch() {\n\t${}\n}"),
    ("translate", "translate([${0}, ${0}, ${0}]) ${}"),
    ("rotate", "rotate([${0}, ${0}, ${0}]) ${}"),
    ("scale", "scale([${1}, ${1}, ${1}]) ${}"),
    ("mirror", "mirror([${1}, ${0}, ${0}]) ${}"),
    ("color", "color(\"${steelblue}\") ${}"),
    ("offset", "offset(r = ${1}) ${}"),
    ("linear_extrude", "linear_extrude(height = ${10}) ${}"),
    ("rotate_extrude", "rotate_extrude() ${}"),
    ("union", "union() {\n\t${}\n}"),
    ("difference", "difference() {\n\t${}\n}"),
    ("intersection", "intersection() {\n\t${}\n}"),
    ("hull", "hull() {\n\t${}\n}"),
    ("minkowski", "minkowski() {\n\t${}\n}"),
    ("fillet_edges", "fillet_edges(${1}) ${}"),
    ("chamfer_edges", "chamfer_edges(${1}) ${}"),
    ("for", "for (${i} = [${0}:${10}]) ${}"),
    ("if", "if (${condition}) {\n\t${}\n}"),
    ("module", "module ${name}(${}) {\n\t${}\n}"),
    ("function", "function ${name}(${x}) = ${x};"),
    ("include", "include <${file.scad}>"),
    ("use", "use <${file.scad}>"),
];

/// What chooses edges for `fillet_edges()` and `chamfer_edges()`.
#[rustfmt::skip]
const EDGES: &[(&str, &str)] = &[
    ("convex", "Outer edges"), ("concave", "Inner edges"),
    ("|X", "Along X"), ("|Y", "Along Y"), ("|Z", "Along Z"),
    ("#X", "Across X"), ("#Y", "Across Y"), ("#Z", "Across Z"),
    (">X", "Largest X"), (">Y", "Largest Y"), (">Z", "Highest"),
    ("<X", "Smallest X"), ("<Y", "Smallest Y"), ("<Z", "Lowest"),
    ("%line", "Straight edges"), ("%circle", "Round edges"),
    ("and", "Both"), ("or", "Either"), ("not", "All others"),
];

#[derive(Clone, Debug, Serialize)]
pub struct Completion {
    pub label: String,
    pub kind: Kind,
    pub detail: String,
    pub description: String,
    /// A snippet to insert instead of the label.
    pub snippet: Option<String>,
    /// Higher comes first.
    pub rank: i32,
}

/// Suggestions that replace the text between the byte offsets `from` and `to`.
#[derive(Clone, Debug, Default, Serialize)]
pub struct CompletionList {
    pub from: usize,
    pub to: usize,
    pub items: Vec<Completion>,
}

/// What is known about the name between the byte offsets `from` and `to`.
#[derive(Clone, Debug, Serialize)]
pub struct Hover {
    pub from: usize,
    pub to: usize,
    pub kind: Kind,
    pub signature: String,
    pub description: String,
    pub parameters: Vec<ParameterInfo>,
    pub example: String,
    /// Where the name is defined; nothing for built-in names.
    pub definition: Option<Definition>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SignatureHelp {
    pub name: String,
    pub description: String,
    pub parameters: Vec<ParameterInfo>,
    /// The parameter being written.
    pub active: Option<usize>,
}

/// Something a name can refer to.
enum Meaning {
    Defined(Definition),
    Builtin(&'static Entry),
}

impl Meaning {
    fn parameters(&self) -> &[ParameterInfo] {
        match self {
            Self::Defined(definition) => &definition.parameters,
            Self::Builtin(entry) => &entry.parameters,
        }
    }

    fn description(&self) -> &str {
        match self {
            Self::Defined(definition) => &definition.description,
            Self::Builtin(entry) => entry.description,
        }
    }
}

/// Answers questions about source files. Keeps an index of each file until its text changes.
#[derive(Clone, Default)]
pub struct Language {
    indexes: FxHashMap<String, (Arc<[u8]>, Arc<SourceIndex>)>,
}

impl Language {
    pub(crate) fn index(&mut self, files: &dyn FileSource, path: &str) -> Option<Arc<SourceIndex>> {
        let data = files.read(path)?;
        if let Some((known, index)) = self.indexes.get(path)
            && (Arc::ptr_eq(known, &data) || *known == data)
        {
            return Some(index.clone());
        }
        let index = Arc::new(SourceIndex::new(path, &String::from_utf8_lossy(&data)));
        self.indexes.insert(path.to_owned(), (data, index.clone()));
        Some(index)
    }

    /// The file and everything it includes or uses, directly or not. Closest files come first.
    fn related(&mut self, files: &dyn FileSource, main: &Arc<SourceIndex>) -> Vec<Arc<SourceIndex>> {
        let mut seen = FxHashSet::from_iter([main.path.clone()]);
        let mut found = vec![main.clone()];
        let mut next = 0;
        while let Some(index) = found.get(next).cloned() {
            next += 1;
            for link in index.links() {
                let Some((path, _)) = files.resolve(parent_path(&index.path), link) else { continue };
                if seen.insert(path.clone()) {
                    found.extend(self.index(files, &path));
                }
            }
        }
        found
    }

    fn resolve(
        &mut self,
        files: &dyn FileSource,
        main: &Arc<SourceIndex>,
        name: &str,
        context: &Context,
    ) -> Option<Meaning> {
        let offset = context.offset;
        let local = main.locals(offset).into_iter().rev().find(|definition| definition.name == name);
        let defined = local.or_else(|| {
            self.related(files, main)
                .iter()
                .find_map(|index| index.definitions.iter().find(|definition| definition.name == name).cloned())
        });
        defined.map(Meaning::Defined).or_else(|| {
            let in_sketch = self.sketch_names(files, main, context).is_some();
            find_in(name, in_sketch).map(Meaning::Builtin)
        })
    }

    /// The names in the sketch around a position. Nothing if `sketch()` is a module of the user.
    fn sketch_names(
        &mut self,
        files: &dyn FileSource,
        main: &Arc<SourceIndex>,
        context: &Context,
    ) -> Option<Vec<String>> {
        let names = context.sketch_names()?;
        let is_own = |definition: &Definition| definition.kind == Kind::Module && definition.name == "sketch";
        let is_defined = self.related(files, main).iter().any(|index| index.definitions.iter().any(is_own));
        (!is_defined).then_some(names)
    }

    /// Suggestions for `offset`. Unless `explicit`, nothing is suggested before a letter is typed.
    pub fn complete(&mut self, files: &dyn FileSource, path: &str, offset: usize, explicit: bool) -> CompletionList {
        let Some(main) = self.index(files, path) else { return CompletionList::default() };
        let context = Context::new(&main.text, offset);
        if context.in_comment() || context.is_definition() {
            return CompletionList::default();
        }
        let call = context.call();
        if let Some((text, span)) = context.string() {
            if let Some(call) = &call
                && ["fillet_edges", "chamfer_edges"].contains(&call.callee.as_str())
            {
                let typed = text.rsplit([' ', '(', ')']).next().unwrap_or_default();
                let items = EDGES.iter().filter(|(word, _)| word.starts_with(typed)).map(from_edges).collect();
                return CompletionList { from: offset - typed.len(), to: offset, items };
            }
            let items = match (call, self.sketch_names(files, &main, &context)) {
                (Some(call), _) if call.callee == "color" && call.position == 0 => colors(text),
                // The first argument of these is a new name.
                (Some(call), Some(names))
                    if call.position > 0 || !["point", "line", "arc", "circle"].contains(&call.callee.as_str()) =>
                {
                    names.into_iter().filter(|name| matches(name, text)).map(from_name).collect()
                }
                _ => Vec::new(),
            };
            return CompletionList { from: span.start as usize + 1, to: offset, items };
        }
        let head = &main.text[..offset];
        let from = head
            .rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
            .map_or(0, |i| i + head[i..].chars().next().map_or(1, char::len_utf8));
        let typed = &head[from..];
        let is_number = typed.starts_with(|c: char| c.is_ascii_digit());
        let is_member = head[..from].ends_with('.');
        if is_number || is_member || (typed.is_empty() && !explicit && !head.ends_with(['(', ',', ' '])) {
            return CompletionList::default();
        }

        let mut items = Vec::new();
        if let Some(call) = &call
            && call.current.is_none()
            && let Some(meaning) = self.resolve(files, &main, &call.callee, &context)
        {
            let unused =
                meaning.parameters().iter().filter(|p| !call.names.contains(&p.name) && !p.name.ends_with("..."));
            items.extend(unused.filter(|p| matches(&p.name, typed)).map(|parameter| Completion {
                label: parameter.name.clone(),
                kind: Kind::Parameter,
                detail: if parameter.default.is_empty() { String::new() } else { format!("= {}", parameter.default) },
                description: parameter.description.clone(),
                snippet: Some(format!("{} = ${{}}", parameter.name)),
                rank: 30,
            }));
        }
        if !typed.is_empty() || explicit {
            let is_statement = call.is_none() && !in_expression(head[..from].trim_end());
            let mut seen: FxHashSet<(String, Kind)> = FxHashSet::default();
            let mut add = |definition: &Definition, rank: i32| {
                if matches(&definition.name, typed) && seen.insert((definition.name.clone(), definition.kind)) {
                    items.push(from_definition(definition, rank, is_statement));
                }
            };
            main.locals(offset as u32).iter().rev().for_each(|definition| add(definition, 25));
            for (position, index) in self.related(files, &main).iter().enumerate() {
                index.definitions.iter().for_each(|definition| add(definition, if position == 0 { 20 } else { 10 }));
            }
            let in_sketch = self.sketch_names(files, &main, &context).is_some();
            let fits = |entry: &&Entry| match entry.kind {
                Kind::Module if in_sketch => {
                    is_statement
                        && [SKETCH_GROUP, "Flow"].contains(&entry.group)
                        && !["group", "intersection_for"].contains(&entry.name)
                }
                Kind::Module => is_statement && entry.group != SKETCH_GROUP,
                Kind::Function => !is_statement,
                _ => true,
            };
            let builtins = REFERENCE.iter().filter(fits).filter(|entry| matches(entry.name, typed));
            items.extend(builtins.map(|entry| from_entry(entry, is_statement)));
        }
        let exact = |item: &Completion| item.label.to_lowercase().starts_with(&typed.to_lowercase());
        items.sort_by_key(|item| (!exact(item), -item.rank, item.label.len()));
        items.truncate(MAX_COMPLETIONS);
        CompletionList { from, to: offset, items }
    }

    pub fn hover(&mut self, files: &dyn FileSource, path: &str, offset: usize) -> Option<Hover> {
        let main = self.index(files, path)?;
        let context = Context::new(&main.text, offset);
        if context.in_comment() {
            return None;
        }
        let (name, span, assigned) = context.name()?;
        let (from, to) = (span.start as usize, span.end as usize);
        if assigned
            && let Some(call) = context.call()
            && let Some(meaning) = self.resolve(files, &main, &call.callee, &context)
            && let Some(parameter) = meaning.parameters().iter().find(|parameter| parameter.name == name)
        {
            let default = if parameter.default.is_empty() { "" } else { " = " };
            return Some(Hover {
                from,
                to,
                kind: Kind::Parameter,
                signature: format!("{}{default}{}", parameter.name, parameter.default),
                description: parameter.description.clone(),
                parameters: Vec::new(),
                example: String::new(),
                definition: None,
            });
        }
        Some(match self.resolve(files, &main, name, &context)? {
            Meaning::Defined(definition) => Hover {
                from,
                to,
                kind: definition.kind,
                signature: definition.signature.clone(),
                description: definition.description.clone(),
                parameters: definition.parameters.clone(),
                example: String::new(),
                definition: Some(definition),
            },
            Meaning::Builtin(entry) => Hover {
                from,
                to,
                kind: entry.kind,
                signature: entry.signature.to_owned(),
                description: entry.description.to_owned(),
                parameters: entry.parameters.clone(),
                example: entry.example.to_owned(),
                definition: None,
            },
        })
    }

    /// The parameters of the call around `offset`.
    pub fn signature(&mut self, files: &dyn FileSource, path: &str, offset: usize) -> Option<SignatureHelp> {
        let main = self.index(files, path)?;
        let context = Context::new(&main.text, offset);
        if context.in_comment() {
            return None;
        }
        let call = context.call()?;
        let meaning = self.resolve(files, &main, &call.callee, &context)?;
        let parameters = meaning.parameters().to_vec();
        if parameters.is_empty() {
            return None;
        }
        let active = match &call.current {
            Some(name) => parameters.iter().position(|parameter| parameter.name == *name),
            None => (call.position < parameters.len()).then_some(call.position),
        };
        Some(SignatureHelp { name: call.callee, description: meaning.description().to_owned(), parameters, active })
    }
}

/// Whether the letters of `typed` appear in `name` in that order.
fn matches(name: &str, typed: &str) -> bool {
    let mut letters = name.chars().flat_map(char::to_lowercase);
    typed.chars().flat_map(char::to_lowercase).all(|wanted| letters.any(|letter| letter == wanted))
}

/// Whether the text before a name leads into an expression rather than a statement.
fn in_expression(before: &str) -> bool {
    before.ends_with(['=', '(', '[', ',', '+', '*', '/', '%', '^', '<', '>', '?', ':', '&', '|', '-', '!'])
        && !before.ends_with([';', '}', ')'])
        && !(before.ends_with(['!', '%', '*', '>']) && before[..before.len() - 1].trim_end().ends_with([';', '}', ')']))
}

fn from_definition(definition: &Definition, rank: i32, is_statement: bool) -> Completion {
    let snippet = match definition.kind {
        Kind::Module if is_statement => Some(format!("{}(${{}});", definition.name)),
        Kind::Module | Kind::Function => Some(format!("{}(${{}})", definition.name)),
        _ => None,
    };
    Completion {
        label: definition.name.clone(),
        kind: definition.kind,
        detail: definition.signature.clone(),
        description: definition.description.clone(),
        snippet,
        rank,
    }
}

fn from_entry(entry: &Entry, is_statement: bool) -> Completion {
    let has_snippet = entry.group != SKETCH_GROUP && (is_statement || entry.kind == Kind::Keyword);
    let fixed = SNIPPETS.iter().find(|(name, _)| *name == entry.name && has_snippet);
    let snippet = match entry.kind {
        _ if fixed.is_some() => fixed.map(|(_, snippet)| (*snippet).to_owned()),
        Kind::Module | Kind::Function => Some(format!("{}(${{}})", entry.name)),
        _ => None,
    };
    Completion {
        label: entry.name.to_owned(),
        kind: entry.kind,
        detail: entry.signature.to_owned(),
        description: entry.description.to_owned(),
        snippet,
        rank: 5,
    }
}

/// A word that chooses edges.
fn from_edges((word, meaning): &(&str, &str)) -> Completion {
    Completion { description: (*meaning).to_owned(), ..from_name((*word).to_owned()) }
}

/// The name of something in a sketch.
fn from_name(name: String) -> Completion {
    Completion {
        label: name,
        kind: Kind::Variable,
        detail: String::new(),
        description: String::new(),
        snippet: None,
        rank: 0,
    }
}

fn colors(typed: &str) -> Vec<Completion> {
    let mut names: Vec<_> = color_names().iter().filter(|(name, _)| matches(name, typed)).collect();
    names.sort_by_key(|(name, _)| !name.starts_with(&typed.to_lowercase()));
    names
        .into_iter()
        .map(|(name, value)| Completion {
            label: (*name).to_owned(),
            kind: Kind::Color,
            detail: format!("#{value:06x}"),
            description: String::new(),
            snippet: None,
            rank: 0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use scad_eval::MemoryFiles;

    /// Files with the main one at `main.scad`, and the offset of the `|` in it.
    fn workspace(source: &str) -> (MemoryFiles, usize) {
        let mut files = MemoryFiles::default();
        let library = "// Rounded box.\nmodule rounded(size, r = 2) { cube(size); }\nfunction twice(x) = x * 2;";
        files.insert("lib.scad", library.as_bytes().to_vec());
        files.insert("main.scad", source.replacen('|', "", 1).into_bytes());
        (files, source.find('|').unwrap())
    }

    fn labels(source: &str) -> Vec<String> {
        let (files, offset) = workspace(source);
        Language::default().complete(&files, "main.scad", offset, false).items.into_iter().map(|i| i.label).collect()
    }

    #[test]
    fn completes_names_in_scope() {
        assert_eq!(labels("cyl|")[0], "cylinder");
        assert_eq!(labels("use <lib.scad>\nroun|")[0], "rounded");
        assert_eq!(labels("module m(width) { cube(wid|); }")[0], "width");
        assert_eq!(labels("module m(width) {} wid|"), [""; 0]);
        assert_eq!(labels("x = tw|;"), [""; 0]);
        assert_eq!(labels("// cub|"), [""; 0]);
        assert!(labels("x = si|;").contains(&"sin".to_owned()));
        assert!(!labels("si|").contains(&"sin".to_owned()));
    }

    #[test]
    fn completes_parameters_and_colors() {
        assert_eq!(labels("cube(size = 5, |"), ["center"]);
        assert_eq!(labels("include <lib.scad> rounded(5, r|")[0], "r");
        assert_eq!(labels("color(\"steelb|\") cube();")[0], "steelblue");
        assert_eq!(labels("echo(\"steelb|\");"), [""; 0]);
        // The first `|` is where the cursor is.
        assert_eq!(labels("fillet_edges(1, \"%circle and con|\") cube();"), ["convex", "concave"]);
        assert_eq!(labels("chamfer_edges(d = 1, edges = \"(>|\") cube();"), [">X", ">Y", ">Z"]);
    }

    #[test]
    fn completes_inside_sketches() {
        let sketch = |text: &str| format!("sketch() {{ circle(\"hole\", [0, 0], r = 3); {text} }}");
        assert_eq!(labels(&sketch("rad|"))[0], "radius");
        assert_eq!(labels(&sketch("tangent(\"ho|\")")), ["hole", "hole.center"]);
        assert_eq!(labels(&sketch("line(\"ho|\")")), [""; 0]);
        assert_eq!(labels(&sketch("line(\"l\", \"ce|\")")), ["hole.center"]);
        assert!(!labels(&sketch("cu|")).contains(&"cube".to_owned()));
        assert!(!labels("tan|").contains(&"tangent".to_owned()));
        assert_eq!(labels("ske|")[0], "sketch");
        assert_eq!(labels("module sketch() { children(); } sketch() { cub|")[0], "cube");
    }

    #[test]
    fn explains_names() {
        let (files, offset) = workspace("use <lib.scad>\nroun|ded(10);");
        let hover = Language::default().hover(&files, "main.scad", offset).unwrap();
        assert_eq!((hover.signature.as_str(), hover.description.as_str()), ("rounded(size, r = 2)", "Rounded box."));
        assert_eq!(hover.definition.unwrap().path, "lib.scad");
        let (files, offset) = workspace("cir|cle(3); sketch() { circle(\"a\"); }");
        assert_eq!(Language::default().hover(&files, "main.scad", offset).unwrap().signature, "circle(r = 1, d)");
        let (files, offset) = workspace("circle(3); sketch() { cir|cle(\"a\"); }");
        let hover = Language::default().hover(&files, "main.scad", offset).unwrap();
        assert_eq!(hover.signature, "circle(name, center, r, construction = false)");
        let (files, offset) = workspace("cube(cen|ter = true);");
        assert_eq!(Language::default().hover(&files, "main.scad", offset).unwrap().signature, "center = false");
    }

    #[test]
    fn follows_the_active_argument() {
        let active = |source: &str| {
            let (files, offset) = workspace(source);
            Language::default().signature(&files, "main.scad", offset).map(|help| (help.name, help.active))
        };
        assert_eq!(active("cube([1, 2|])"), Some(("cube".into(), Some(0))));
        assert_eq!(active("cylinder(10, 5, |"), Some(("cylinder".into(), Some(2))));
        assert_eq!(active("cylinder(d = |"), Some(("cylinder".into(), Some(5))));
        assert_eq!(active("cube(1); |"), None);
    }
}
