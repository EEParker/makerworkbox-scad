//! Documentation of everything built into the language.

use rustc_hash::FxHashMap;
use serde::Serialize;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Module,
    Function,
    Variable,
    Keyword,
    Parameter,
    Color,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ParameterInfo {
    pub name: String,
    /// The default as source text; empty when there is none.
    pub default: String,
    pub description: String,
}

/// One built-in name.
#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    pub name: &'static str,
    pub kind: Kind,
    pub group: &'static str,
    /// How it is written in a call, such as `cube(size = 1, center = false)`.
    pub signature: &'static str,
    pub description: &'static str,
    pub parameters: Vec<ParameterInfo>,
    pub example: &'static str,
}

/// The group of what exists only inside `sketch()`.
pub(crate) const SKETCH_GROUP: &str = "Inside sketch()";

/// All entries, in reading order.
pub static REFERENCE: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    let mut group = "";
    let mut entries = Vec::new();
    for block in include_str!("reference.txt").split("\n\n").map(str::trim) {
        match block.strip_prefix("# ") {
            Some(title) => group = title,
            None => entries.extend(entry(block, group)),
        }
    }
    entries
});

static BY_NAME: LazyLock<FxHashMap<&'static str, Vec<&'static Entry>>> = LazyLock::new(|| {
    let mut by_name: FxHashMap<_, Vec<_>> = FxHashMap::default();
    for entry in REFERENCE.iter() {
        by_name.entry(entry.name).or_default().push(entry);
    }
    by_name
});

/// The entry for a name, which can mean something else inside a sketch. What exists only there is
/// found elsewhere too, because modules can add to the sketch that calls them.
pub(crate) fn find_in(name: &str, in_sketch: bool) -> Option<&'static Entry> {
    let entries = find(name);
    let fitting = entries.iter().find(|entry| (entry.group == SKETCH_GROUP) == in_sketch);
    fitting.or(entries.first()).copied()
}

/// Whether a name is built in only inside `sketch()`.
pub(crate) fn is_only_in_sketch(name: &str) -> bool {
    let entries = find(name);
    !entries.is_empty() && entries.iter().all(|entry| entry.group == SKETCH_GROUP)
}

/// The entries for a name. `echo`, `let`, `import` and `circle` have more than one use.
pub fn find(name: &str) -> &'static [&'static Entry] {
    BY_NAME.get(name).map_or(&[], Vec::as_slice)
}

fn entry(block: &'static str, group: &'static str) -> Option<Entry> {
    let mut lines = block.lines();
    let (kind, signature) = lines.next()?.split_once(' ')?;
    let kind = match kind {
        "module" => Kind::Module,
        "function" => Kind::Function,
        "variable" => Kind::Variable,
        _ => Kind::Keyword,
    };
    let description = lines.next()?;
    let (name, arguments) = signature.split_once('(').unwrap_or((signature, ""));
    let mut parameters: Vec<ParameterInfo> = split_arguments(arguments.strip_suffix(')').unwrap_or(arguments))
        .into_iter()
        .map(|argument| {
            let (name, default) = argument.split_once('=').unwrap_or((argument, ""));
            ParameterInfo {
                name: name.trim().to_owned(),
                default: default.trim().to_owned(),
                description: String::new(),
            }
        })
        .collect();
    let mut example = "";
    for line in lines {
        let (key, text) = line.split_once(": ")?;
        if key == "example" {
            example = text;
        } else if let Some(parameter) = parameters.iter_mut().find(|parameter| parameter.name == key) {
            text.clone_into(&mut parameter.description);
        }
    }
    Some(Entry { name, kind, group, signature, description, parameters, example })
}

/// Splits at commas that are not inside brackets.
fn split_arguments(text: &str) -> Vec<&str> {
    let mut depth = 0;
    let parts = text.split(|c| {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            _ => {}
        }
        c == ',' && depth == 0
    });
    parts.map(str::trim).filter(|part| !part.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_every_builtin() {
        let missing = |names: &[&'static str], kind: Kind| -> Vec<&str> {
            names.iter().copied().filter(|name| !find(name).iter().any(|entry| entry.kind == kind)).collect()
        };
        assert_eq!(missing(scad_eval::MODULE_NAMES, Kind::Module), [""; 0]);
        assert_eq!(missing(&scad_eval::FUNCTION_NAMES, Kind::Function), [""; 0]);
        let in_sketch = |name: &&str| find_in(name, true).is_some_and(|entry| entry.group == SKETCH_GROUP);
        assert!(scad_eval::sketch_module_names().all(|name| in_sketch(&name)));
    }

    #[test]
    fn entries_are_complete_and_examples_parse() {
        for entry in REFERENCE.iter() {
            let parsed = scad_syntax::parse(entry.example, scad_syntax::FileId(0));
            assert!(
                !entry.example.is_empty() && parsed.diagnostics.is_empty(),
                "{}: {:?}",
                entry.name,
                parsed.diagnostics
            );
        }
        let cube = find("cube")[0];
        assert_eq!(cube.parameters[1].default, "false");
        assert_eq!(find("import")[0].parameters[5].default, "[0, 0]");
    }
}
