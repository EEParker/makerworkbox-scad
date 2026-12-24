//! Finds everything that means the same as a name, in all files of a project.
//!
//! What a name at the top level of a file means depends on the program: a file may use variables of
//! the file that includes it. So every file is also looked at as a part of all others that lead to
//! it.

use crate::definitions::SourceIndex;
use crate::language::Language;
use crate::names::{Callable, Id, Link, Name, Space, Target};
use crate::reference::{Kind, find, is_only_in_sketch};
use rustc_hash::{FxHashMap, FxHashSet};
use scad_eval::{FileSource, parent_path};
use scad_syntax::lexer::{Lexed, Token, lex};
use scad_syntax::{FileId, Severity, Symbol};
use std::sync::Arc;

/// A place where a name is written. Offsets are bytes, the line counts from 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub path: String,
    pub from: usize,
    pub to: usize,
    pub line: u32,
    /// UTF-16 units before the name in its line.
    pub column: usize,
    /// The part of that line around the name, and the byte where the name begins in it.
    pub text: String,
    pub at: usize,
    pub is_definition: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct References {
    pub name: String,
    /// The file that was asked about comes first.
    pub places: Vec<Reference>,
    /// A place that may or may not mean the same.
    unclear: Option<Reference>,
    /// A parameter of a function that is a value.
    is_literal_parameter: bool,
}

/// Something that is defined: a file and an [`Id`] in it, or a `$` variable.
type Meaning = Option<(usize, Id)>;

/// A file with everything it includes, as it is when it runs or when another file uses it.
#[derive(Default)]
struct Unit {
    files: Vec<usize>,
    uses: Vec<usize>,
}

impl Unit {
    fn include(&mut self, file: usize, links: &[Vec<(usize, Link)>]) {
        if self.files.contains(&file) {
            return;
        }
        self.files.push(file);
        for (target, link) in &links[file] {
            if link.is_use {
                self.uses.push(*target);
            } else {
                self.include(*target, links);
            }
        }
    }
}

/// The files of a project and everything they lead to.
struct Workspace {
    files: Vec<Arc<SourceIndex>>,
    /// One for each file.
    units: Vec<Unit>,
    /// The units that each file is a part of.
    units_of: Vec<Vec<usize>>,
    /// Files that no other one includes or uses.
    is_loose: Vec<bool>,
    /// Files with an `include` that is not at the top level, and what it includes.
    nested: Vec<(usize, usize)>,
    /// Whether any file has a `sketch()`, where more names are built in.
    has_sketch: bool,
}

impl Workspace {
    fn new(language: &mut Language, source: &dyn FileSource, paths: impl Iterator<Item = String>) -> Self {
        let mut files: Vec<Arc<SourceIndex>> = Vec::new();
        let mut known: FxHashMap<String, Option<usize>> = FxHashMap::default();
        let mut add = |language: &mut Language, files: &mut Vec<Arc<SourceIndex>>, path: String| {
            *known.entry(path).or_insert_with_key(|path| {
                files.push(language.index(source, path)?);
                Some(files.len() - 1)
            })
        };
        for path in paths {
            add(language, &mut files, path);
        }
        let mut links: Vec<Vec<(usize, Link)>> = Vec::new();
        while let Some(index) = files.get(links.len()).cloned() {
            let follow = |link: &Link| {
                let (path, _) = source.resolve(parent_path(&index.path), &link.path)?;
                Some((add(language, &mut files, path)?, link.clone()))
            };
            links.push(index.names().links.iter().filter_map(follow).collect());
        }
        let mut is_loose = vec![true; files.len()];
        let mut nested = Vec::new();
        let mut units: Vec<Unit> = Vec::new();
        let mut units_of = vec![Vec::new(); files.len()];
        for file in 0..files.len() {
            for (target, link) in links[file].iter().filter(|(target, _)| *target != file) {
                is_loose[*target] = false;
                if link.is_nested {
                    nested.push((file, *target));
                }
            }
            let mut unit = Unit::default();
            unit.include(file, &links);
            unit.files.iter().for_each(|part| units_of[*part].push(file));
            units.push(unit);
        }
        let is_sketch = |name: &Name| {
            name.name.as_str() == "sketch" && matches!(name.target, Target::Global { space: Space::Module, .. })
        };
        let has_sketch = files.iter().any(|file| file.names().names.iter().any(is_sketch));
        Self { files, units, units_of, is_loose, nested, has_sketch }
    }

    /// What the files of a unit define at the top level.
    fn defined(&self, unit: usize, space: Space, name: Symbol) -> impl Iterator<Item = (usize, Id)> {
        let files = self.units[unit].files.iter();
        files.filter_map(move |file| Some((*file, *self.files[*file].names().globals.get(&(space, name))?)))
    }

    fn global(&self, unit: usize, space: Space, name: Symbol) -> Vec<(usize, Id)> {
        let own: Vec<_> = self.defined(unit, space, name).collect();
        // `use` does not bring variables along.
        if !own.is_empty() || space == Space::Variable {
            return own;
        }
        let used = self.units[unit].uses.iter().rev().map(|used| self.defined(*used, space, name).collect());
        used.into_iter().find(|found: &Vec<_>| !found.is_empty()).unwrap_or_default()
    }

    fn call(&self, unit: usize, name: Symbol) -> Vec<(usize, Id)> {
        let holding = |callable: Callable| -> Vec<(usize, Id)> {
            let variables = self.defined(unit, Space::Variable, name);
            variables.filter(|(file, id)| self.files[*file].names().defined[*id].callable == callable).collect()
        };
        let mut found = holding(Callable::Yes);
        if found.is_empty() {
            found = self.global(unit, Space::Function, name);
        }
        if !is_builtin_function(name) {
            found.extend(holding(Callable::Maybe));
        }
        found
    }

    /// Whether a file includes or uses another one, also by way of others.
    fn leads_to(&self, from: usize, to: usize) -> bool {
        let mut reached = vec![from];
        let mut next = 0;
        while let Some(&file) = reached.get(next) {
            next += 1;
            let Unit { files, uses } = &self.units[file];
            let new: Vec<_> = files.iter().chain(uses).filter(|file| !reached.contains(file)).copied().collect();
            reached.extend(new);
        }
        reached.contains(&to)
    }

    /// The definition of a name that nothing in the program of its file defines. A loose file can
    /// be meant for programs that include others too, so it is the only one of the project.
    fn elsewhere(&self, file: usize, space: Space, name: Symbol) -> Option<(usize, Id)> {
        let is_builtin =
            if is_only_in_sketch(name.as_str()) { self.has_sketch } else { !find(name.as_str()).is_empty() };
        if !self.is_loose[file] || is_builtin {
            return None;
        }
        let files = self.files.iter().enumerate();
        let mut found = files.filter_map(|(file, index)| Some((file, *index.names().globals.get(&(space, name))?)));
        found.next().filter(|(other, _)| found.next().is_none() && !self.leads_to(file, *other))
    }

    /// Everything that a name may mean, in all programs that its file is a part of.
    fn meanings(&self, file: usize, name: Symbol, target: &Target) -> FxHashSet<Meaning> {
        let units = self.units_of[file].iter();
        match target {
            Target::Local(id) => FxHashSet::from_iter([Some((file, *id))]),
            Target::Global { space, fallback } => {
                let mut found: FxHashSet<_> =
                    units.flat_map(|unit| self.global(*unit, *space, name)).map(Some).collect();
                if found.is_empty() {
                    let fallback = fallback.map(|id| (file, id));
                    found.extend(fallback.or_else(|| self.elsewhere(file, *space, name)).map(Some));
                }
                found
            }
            Target::Call { holders, local } => {
                let holders = holders.iter().filter(|_| !is_builtin_function(name));
                let mut found: FxHashSet<_> = holders.chain(local).map(|id| Some((file, *id))).collect();
                if local.is_none() {
                    found.extend(units.flat_map(|unit| self.call(*unit, name)).map(Some));
                }
                if found.is_empty() {
                    found.extend(self.elsewhere(file, Space::Function, name).map(Some));
                }
                found
            }
            Target::Argument { callee, target } => {
                let mut found = FxHashSet::default();
                for (file, id) in self.meanings(file, *callee, target).into_iter().flatten() {
                    let parameters = self.files[file].names().defined[id].parameters.iter().flatten();
                    found.extend(parameters.filter(|(known, _)| *known == name).map(|(_, id)| Some((file, *id))));
                }
                found
            }
            Target::Special => FxHashSet::from_iter([None]),
            Target::AnyArgument | Target::Unknown => FxHashSet::default(),
        }
    }

    /// Whether a name is an argument of a function whose parameters are not known.
    fn is_unknown_argument(&self, file: usize, name: &Name) -> bool {
        let has_parameters = |meaning: &Meaning| {
            meaning.is_some_and(|(file, id)| !self.files[file].names().defined[id].parameters.is_empty())
        };
        match &name.target {
            Target::AnyArgument => true,
            Target::Argument { callee, target } => !self.meanings(file, *callee, target).iter().all(has_parameters),
            _ => false,
        }
    }

    /// Whether a file has a local definition of a name that a file which it includes there may see.
    fn seen_by_nested(&self, name: Symbol, places: &[(usize, &Name)]) -> Option<(usize, &Name)> {
        let names = |file: usize| self.files[file].names().names.iter().filter(move |other| other.name == name);
        self.nested.iter().find_map(|(file, included)| {
            let part = &self.units[*included].files;
            let is_local = |name: &Name| name.is_definition && matches!(name.target, Target::Local(_));
            if !names(*file).any(is_local) || !places.iter().any(|(place, _)| place == file || part.contains(place)) {
                return None;
            }
            let is_free = |name: &&Name| {
                !matches!(name.target, Target::Local(_) | Target::Call { local: Some(_), .. } | Target::Argument { .. })
            };
            part.iter().find_map(|part| Some((*part, names(*part).find(is_free)?)))
        })
    }

    /// Everything that can mean the same as a name in the first file. If `joined`, also what can
    /// mean the same as one of these, and so on.
    fn references(&self, name: &Name, joined: bool) -> Result<References, String> {
        let text = name.name.as_str();
        let mut wanted = self.meanings(0, name.name, &name.target);
        if wanted.is_empty() || (name.name.is_special() && !find(text).is_empty()) {
            let is_builtin = match &name.target {
                Target::Argument { callee, .. } => !find(callee.as_str()).is_empty(),
                _ => !find(text).is_empty(),
            };
            let problem = if is_builtin { "is built in" } else { "is not defined in this project" };
            return Err(format!("'{text}' {problem}."));
        }
        let mut places = Vec::new();
        for (index, file) in self.files.iter().enumerate() {
            let same = file.names().names.iter().filter(|other| other.name == name.name);
            places.extend(same.map(|other| ((index, other), self.meanings(index, other.name, &other.target))));
        }
        // A name with several meanings joins them: `x` in a library is the `x` of all its users.
        let mut before = 0;
        while joined && wanted.len() > before {
            before = wanted.len();
            for (_, meanings) in &places {
                if !meanings.is_disjoint(&wanted) {
                    wanted.extend(meanings);
                }
            }
        }
        let (places, others): (Vec<_>, Vec<_>) =
            places.into_iter().partition(|(_, meanings)| !meanings.is_disjoint(&wanted));
        let places: Vec<_> = places.into_iter().map(|(place, _)| place).collect();
        let is_literal = |(file, id): &(usize, Id)| self.files[*file].names().defined[*id].is_literal_parameter;
        let is_literal_parameter = wanted.iter().flatten().any(is_literal);
        let mut others = others.into_iter().map(|(place, _)| place);
        let unclear = others.find(|(file, name)| {
            (is_literal_parameter && self.is_unknown_argument(*file, name))
                || self.may_hold(*file, name, &wanted)
                || self.may_be_drawn(*file, name, &wanted)
        });
        let unclear = unclear.or_else(|| self.seen_by_nested(name.name, &places));
        let unclear = unclear.and_then(|place| self.describe(&[place]).pop());
        Ok(References { name: text.to_owned(), places: self.describe(&places), unclear, is_literal_parameter })
    }

    /// Whether a name of a built-in function calls one of `wanted` if that holds a function.
    fn may_hold(&self, file: usize, name: &Name, wanted: &FxHashSet<Meaning>) -> bool {
        let Target::Call { holders, local } = &name.target else { return false };
        if !is_builtin_function(name.name) {
            return false;
        }
        let units = self.units_of[file].iter().filter(|_| local.is_none());
        let globals = units.flat_map(|unit| self.defined(*unit, Space::Variable, name.name));
        let globals = globals.filter(|(file, id)| self.files[*file].names().defined[*id].callable == Callable::Maybe);
        holders.iter().map(|id| (file, *id)).chain(globals).any(|holder| wanted.contains(&Some(holder)))
    }

    /// Whether a name that only `sketch()` knows may mean one of `wanted`. The call can be meant for
    /// a sketch or for a program with the module of that name.
    fn may_be_drawn(&self, file: usize, name: &Name, wanted: &FxHashSet<Meaning>) -> bool {
        let is_module = matches!(name.target, Target::Global { space: Space::Module, .. });
        let defines =
            |(file, id): &(usize, Id)| self.files[*file].names().globals.get(&(Space::Module, name.name)) == Some(id);
        is_module
            && self.is_loose[file]
            && is_only_in_sketch(name.name.as_str())
            && wanted.iter().flatten().any(defines)
    }

    /// Names with what is around them. They are in the order of each file.
    fn describe(&self, places: &[(usize, &Name)]) -> Vec<Reference> {
        // Longest text to show before and after a name, because generated files can have long lines.
        const BEFORE: usize = 100;
        const AFTER: usize = 200;
        // File, line, and the byte up to which the column is counted.
        let mut counted = (usize::MAX, 0, 0);
        let mut column = 0;
        let describe = |(index, name): &(usize, &Name)| {
            let SourceIndex { path, text, lines, .. } = &*self.files[*index];
            let (from, to, line) = (name.start as usize, name.end as usize, lines.line(name.start));
            let line_start = lines.line_start(line).unwrap_or_default() as usize;
            if (counted.0, counted.1) != (*index, line) {
                counted = (*index, line, line_start);
                column = 0;
            }
            column += text[counted.2..from].encode_utf16().count();
            counted.2 = from;
            let first = text.ceil_char_boundary(from.saturating_sub(BEFORE).max(line_start));
            let after = &text[to..text.floor_char_boundary(to + AFTER)];
            let after = after.split(['\r', '\n']).next().unwrap_or_default();
            Reference {
                path: path.clone(),
                from,
                to,
                line,
                column,
                text: format!("{}{after}", &text[first..to]),
                at: from - first,
                is_definition: name.is_definition,
            }
        };
        places.iter().map(describe).collect()
    }
}

fn is_builtin_function(name: Symbol) -> bool {
    find(name.as_str()).iter().any(|entry| entry.kind == Kind::Function)
}

/// Files with some of them changed.
struct Changed<'a> {
    files: &'a dyn FileSource,
    texts: FxHashMap<String, Arc<[u8]>>,
}

impl FileSource for Changed<'_> {
    fn read(&self, path: &str) -> Option<Arc<[u8]>> {
        self.texts.get(path).cloned().or_else(|| self.files.read(path))
    }

    fn library_paths(&self) -> Vec<String> {
        self.files.library_paths()
    }
}

impl Language {
    /// Everything that means the same as the name at `offset`, in the files of `project` and those
    /// that they include or use. The error is a message for the user.
    pub fn references(
        &mut self,
        files: &dyn FileSource,
        path: &str,
        offset: usize,
        project: &[String],
    ) -> Result<References, String> {
        self.places(files, path, offset, project, true)
    }

    /// Where the name at `offset` is defined.
    pub fn definitions(
        &mut self,
        files: &dyn FileSource,
        path: &str,
        offset: usize,
        project: &[String],
    ) -> Result<References, String> {
        let mut found = self.places(files, path, offset, project, false)?;
        found.places.retain(|place| place.is_definition);
        Ok(found)
    }

    fn places(
        &mut self,
        files: &dyn FileSource,
        path: &str,
        offset: usize,
        project: &[String],
        joined: bool,
    ) -> Result<References, String> {
        let main = self.index(files, path).ok_or_else(|| format!("Can't open file '{path}'"))?;
        let problem = if has_errors(&main) { "Correct the syntax errors first." } else { "There is no name here." };
        let name = main.names().at(offset as u32).ok_or(problem)?;
        let paths = std::iter::once(path).chain(project.iter().map(String::as_str)).map(str::to_owned);
        Workspace::new(self, files, paths).references(name, joined)
    }

    /// The places where the name at `offset` has to be replaced with `new`. This fails when `new`
    /// would then mean something else, or when a file outside of `project` would have to change.
    pub fn rename(
        &mut self,
        files: &dyn FileSource,
        path: &str,
        offset: usize,
        project: &[String],
        new: &str,
    ) -> Result<References, String> {
        let found = self.references(files, path, offset, project)?;
        let old = &found.name;
        check_name(old, new)?;
        if new == old {
            return Ok(found);
        }
        if found.is_literal_parameter && (old == "this" || new == "this") {
            return Err("A parameter called 'this' gets the object that the function belongs to.".into());
        }
        if let Some(Reference { path, line, .. }) = &found.unclear {
            return Err(format!("It is not clear whether '{old}' in line {line} of '{path}' means the same."));
        }
        for path in std::iter::once(path).chain(project.iter().map(String::as_str)) {
            if self.index(files, path).is_some_and(|file| hides(&file, old)) {
                return Err(format!("Correct the syntax errors in '{path}' first, where '{old}' is used."));
            }
        }
        let mut texts = FxHashMap::default();
        let mut moved = found.places.clone();
        for places in moved.chunk_by_mut(|a, b| a.path == b.path) {
            let path = places[0].path.clone();
            if path != main_path(&found) && !project.contains(&path) {
                return Err(format!("'{old}' also occurs in '{path}', which is not part of the project."));
            }
            let data = files.read(&path).unwrap_or_default();
            let source = str::from_utf8(&data).map_err(|_| format!("'{path}' is not UTF-8 text."))?;
            let mut text = String::with_capacity(source.len());
            let mut end = 0;
            for place in places {
                text.push_str(&source[end..place.from]);
                end = place.to;
                place.from = text.len();
                text.push_str(new);
                place.to = text.len();
            }
            text.push_str(&source[end..]);
            texts.insert(path, text.into_bytes().into());
        }
        let Some(first) = moved.first() else { return Ok(found) };
        let after = self.clone().references(&Changed { files, texts }, &first.path, first.from, project);
        let positions = |places: &[Reference]| -> Vec<(String, usize)> {
            places.iter().map(|place| (place.path.clone(), place.from)).collect()
        };
        if after.is_ok_and(|after| after.unclear.is_none() && positions(&after.places) == positions(&moved)) {
            Ok(found)
        } else {
            Err(format!("'{new}' already means something else where '{old}' is used."))
        }
    }
}

fn has_errors(file: &SourceIndex) -> bool {
    file.parsed.diagnostics.iter().any(|diagnostic| diagnostic.severity == Severity::Error)
}

/// Whether a name occurs in a part of the file that could not be parsed.
fn hides(file: &SourceIndex, name: &str) -> bool {
    has_errors(file)
        && lex(&file.text, FileId(0)).tokens.iter().any(|(token, span)| {
            matches!(token, Token::Ident(found) if found == name) && file.names().at(span.start).is_none()
        })
}

fn main_path(found: &References) -> &str {
    found.places.first().map_or("", |place| &place.path)
}

fn check_name(old: &str, new: &str) -> Result<(), String> {
    let Lexed { tokens, comments, .. } = lex(new, FileId(0));
    let is_name = matches!(tokens.as_slice(), [(Token::Ident(name), _), _] if name == new);
    if !is_name || !comments.is_empty() || matches!(new, "include" | "use" | "$") {
        return Err(format!("'{new}' is not a valid name."));
    }
    match (old.starts_with('$'), new.starts_with('$')) {
        (true, false) => Err(format!("'{old}' is a special variable, so its new name has to begin with '$'.")),
        (false, true) => Err("Only special variables have names that begin with '$'.".into()),
        (true, true) if !find(new).is_empty() => Err(format!("'{new}' is built in.")),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scad_eval::MemoryFiles;

    /// Files without the `‹›` around names, and the places of these.
    fn project(sources: &[(&str, &str)]) -> (MemoryFiles, Vec<String>, Vec<(String, usize)>) {
        let mut files = MemoryFiles::default();
        let mut places = Vec::new();
        for (path, marked) in sources {
            let mut text = String::new();
            for part in marked.split('›') {
                let (before, name) = part.split_once('‹').unwrap_or((part, ""));
                text.push_str(before);
                if part.contains('‹') {
                    places.push(((*path).to_owned(), text.len()));
                }
                text.push_str(name);
            }
            files.insert(path, text.into_bytes());
        }
        (files, sources.iter().map(|(path, _)| (*path).to_owned()).collect(), places)
    }

    /// Checks that the marked names are one another's references, whichever of them is asked about.
    #[track_caller]
    fn check(sources: &[(&str, &str)]) {
        let (files, paths, mut expected) = project(sources);
        expected.sort();
        for (path, offset) in &expected {
            let found = Language::default().references(&files, path, *offset, &paths).unwrap();
            let mut places: Vec<_> = found.places.into_iter().map(|place| (place.path, place.from)).collect();
            places.sort();
            assert_eq!(places, expected, "asked about {offset} in {path}");
        }
    }

    fn rename(sources: &[(&str, &str)], new: &str) -> Result<usize, String> {
        let (files, paths, places) = project(sources);
        let (path, offset) = &places[0];
        Language::default().rename(&files, path, *offset, &paths, new).map(|found| found.places.len())
    }

    #[test]
    fn unclear_meanings_are_not_renamed() {
        // The included file would see the new name of the parameter.
        let nested = [
            ("main.scad", "width = 20; module part(‹size›) { include <body.scad>\n } part(5);"),
            ("body.scad", "cube(width);"),
        ];
        assert!(rename(&nested, "width").is_err());
        assert_eq!(rename(&nested, "depth"), Ok(1));
        // A parameter that holds a function comes before the built-in one.
        assert!(rename(&[("a.scad", "function apply(‹len›, xs) = len(xs);")], "callback").is_err());
        let method = "o = object(width = 20, get = function(‹this›) ‹this›.width);";
        assert!(rename(&[("a.scad", method)], "self").is_err());
        assert!(rename(&[("a.scad", "f = function(‹x›) ‹x›;")], "this").is_err());
    }

    #[test]
    fn names_of_sketches_are_unclear_only_where_there_are_sketches() {
        let library = ("lib.scad", "module ‹line›() { square(1); }");
        assert_eq!(rename(&[library, ("extra.scad", "module box() { ‹line›(); }")], "edge"), Ok(2));
        let drawing = ("extra.scad", "sketch() line(\"a\", [0, 0], [1, 1]);");
        assert!(rename(&[library, drawing], "edge").unwrap_err().contains("extra.scad"));
        let using = ("extra.scad", "use <lib.scad>\nsketch() circle(\"a\"); ‹line›();");
        assert_eq!(rename(&[library, using], "edge"), Ok(2));
    }

    #[test]
    fn long_lines_are_cut() {
        let mut files = MemoryFiles::default();
        files.insert("a.scad", format!("/* 😀 */ x = 1; y = [{}];", "x, ".repeat(50_000)).into_bytes());
        let found = Language::default().references(&files, "a.scad", 11, &[]).unwrap();
        assert_eq!(found.places.len(), 50_001);
        assert!(found.places.iter().all(|place| place.text.len() < 400 && place.text[place.at..].starts_with('x')));
        assert_eq!((found.places[0].column, found.places[1].column), (9, 21));
    }

    #[test]
    fn shadowed_variables_are_others() {
        check(&[("a.scad", "‹x› = 1; module m(x) { cube(x); } module n() { y = ‹x›; { x = 2; } } cube(‹x›);")]);
        check(&[("a.scad", "x = 1; module m(‹x›) { cube(‹x›); translate() { x = 3; cube(x); } } m(‹x› = x);")]);
        check(&[("a.scad", "x = 1; module m() { union() { ‹x› = x + 1; cube(‹x›); } cube(x); }")]);
        check(&[("a.scad", "x = 1; y = [for (‹x› = x, z = ‹x›) let(w = ‹x›) (‹x›) + w, x];")]);
        check(&[("a.scad", "x = 1; let(‹x› = x, y = ‹x›) cube(‹x›); cube(x);")]);
        check(&[("a.scad", "i = 9; y = [for (‹i› = 0; ‹i› < 3; ‹i› = ‹i› + 1) ‹i›];")]);
        check(&[("a.scad", "module m(‹a›, b = a) { ‹a› = ‹a› * 2; cube(‹a›); } a = 1; m(1, a);")]);
        check(&[("a.scad", "c = 1; module m(a) { ‹c› = 2; a = ‹c› + a; cube(a); } cube(c);")]);
    }

    #[test]
    fn modules_functions_and_variables_are_separate() {
        check(&[("a.scad", "module ‹a›() cube(a(a)); function a(a) = a; a = 1; ‹a›();")]);
        check(&[("a.scad", "module a() cube(‹a›(a)); function ‹a›(a) = a; a = 1; a();")]);
        check(&[("a.scad", "module a() cube(a(‹a›)); function a(a) = a; ‹a› = 1; a();")]);
        check(&[("a.scad", "‹f› = function(n) n ? ‹f›(n - 1) : 0; x = ‹f›(3);")]);
        check(&[("a.scad", "function map(‹f›, l) = [for (x = l) ‹f›(x)]; y = map(‹f› = function(x) x, l = []);")]);
        check(&[("a.scad", "function f(‹len›, p) = len(p) * ‹len›;")]);
        check(&[("a.scad", "module m() { module ‹p›() cube(); ‹p›(); } module p() sphere(); p();")]);
    }

    #[test]
    fn arguments_are_parameters_of_what_is_called() {
        let library = "module part(‹size›, r) cube(‹size›); function part(size) = size;";
        check(&[
            ("lib.scad", library),
            ("a.scad", "use <lib.scad>\nsize = 1; part(‹size› = size); x = part(size = 2);"),
        ]);
        check(&[("a.scad", "‹g› = function(x) x; y = ‹g›(x = 1);")]);
        check(&[("a.scad", "g = function(‹x›) ‹x›; x = 2; y = g(‹x› = x);")]);
    }

    #[test]
    fn include_shares_variables_and_use_does_not() {
        check(&[
            ("a.scad", "include <lib.scad>\n‹width› = 5; cube(‹width›);"),
            ("lib.scad", "‹width› = 1; module part() cube(‹width›);"),
            ("b.scad", "use <lib.scad>\nwidth = 3; part(); cube(width);"),
        ]);
        check(&[
            ("lib.scad", "module ‹part›() {}"),
            ("a.scad", "use <lib.scad>\n‹part›();"),
            ("b.scad", "include <a.scad>\n‹part›();"),
            ("c.scad", "module part() {} part();"),
        ]);
        // Files that only work together, because another one includes both.
        check(&[
            ("one.scad", "function ‹one›() = 1;"),
            ("two.scad", "function two() = ‹one›();"),
            ("all.scad", "include <one.scad>\ninclude <two.scad>"),
        ]);
    }

    #[test]
    fn loose_files_can_mean_the_only_definition() {
        let library = ("lib.scad", "module ‹part›() {} size = 1;");
        check(&[library, ("extra.scad", "module box() ‹part›();"), ("a.scad", "size = 2; echo(size);")]);
        let names = |source| {
            let (files, paths, places) = project(&[library, ("extra.scad", source), ("b.scad", "size = 2;")]);
            let found = Language::default().references(&files, "extra.scad", places.last().unwrap().1, &paths);
            found.map(|found| found.places.len())
        };
        assert_eq!(names("echo(‹size›);"), Err("'size' is not defined in this project.".into()));
        // `use` does not bring variables along, so this has no meaning at all.
        let (files, paths, places) = project(&[library, ("a.scad", "use <lib.scad>\necho(‹size›);")]);
        assert!(Language::default().references(&files, "a.scad", places[1].1, &paths).is_err());
    }

    #[test]
    fn special_variables_have_no_scope() {
        check(&[
            ("a.scad", "include <lib.scad>\n‹$gap› = 1; part(‹$gap› = 2, $fn = 5);"),
            ("lib.scad", "module part() cube(‹$gap›);"),
        ]);
    }

    #[test]
    fn built_in_and_unknown_names_are_refused() {
        let error = |source| {
            let (files, paths, places) = project(&[("a.scad", source)]);
            Language::default().references(&files, "a.scad", places[0].1, &paths).unwrap_err()
        };
        assert_eq!(error("‹cube›(1);"), "'cube' is built in.");
        assert_eq!(error("x = ‹sin›(1);"), "'sin' is built in.");
        assert_eq!(error("cube(‹size› = 1);"), "'size' is built in.");
        assert_eq!(error("‹$fn› = 20;"), "'$fn' is built in.");
        assert_eq!(error("x = ‹PI›;"), "'PI' is built in.");
        assert_eq!(error("x = ‹nothing›;"), "'nothing' is not defined in this project.");
        assert_eq!(error("x = ‹1›;"), "There is no name here.");
        // A definition of the user replaces the built-in one.
        check(&[("a.scad", "module ‹cube›() sphere(); ‹cube›();")]);
    }

    #[test]
    fn rename_refuses_what_would_change_the_meaning() {
        let conflict = |new: &str| Err(format!("'{new}' already means something else where 'a' is used."));
        let source = "‹a› = 1; b = 2; module m(c) { cube(‹a›); }";
        assert_eq!(rename(&[("a.scad", source)], "b"), conflict("b"));
        assert_eq!(rename(&[("a.scad", source)], "c"), conflict("c"));
        assert_eq!(rename(&[("a.scad", source)], "m"), Ok(2));
        assert_eq!(rename(&[("a.scad", "module ‹a›() {} cube();")], "cube"), conflict("cube"));
        for name in ["2 b", "", "if", "a/**/", "$a", "use"] {
            assert!(rename(&[("a.scad", source)], name).is_err(), "{name}");
        }
        assert!(rename(&[("a.scad", "‹$a› = 1;")], "a").is_err());
        assert!(rename(&[("a.scad", "‹$a› = 1;")], "$fn").is_err());
        assert_eq!(rename(&[("a.scad", "‹$a› = 1;")], "$b"), Ok(1));
    }

    #[test]
    fn calls_can_mean_a_function_or_what_a_parameter_holds() {
        check(&[("a.scad", "function ‹f›(x) = 0; function apply(‹f›) = ‹f›(2); y = apply(‹f› = 1) + ‹f›(1);")]);
        check(&[("a.scad", "function f(x) = 0; function apply(‹f› = 1) = f(2) + ‹f›;")]);
    }

    #[test]
    fn rename_refuses_what_is_not_clear() {
        let unclear = |name: &str, line: u32, path: &str| {
            Err(format!("It is not clear whether '{name}' in line {line} of '{path}' means the same."))
        };
        let alias = "f = function(‹x› = 0) x;\ng = f;\ny = g(x = 7);";
        assert_eq!(rename(&[("a.scad", alias)], "w"), unclear("x", 3, "a.scad"));
        let list = "f = [function(‹x›) x];\ny = f[0](x = 7);";
        assert_eq!(rename(&[("a.scad", list)], "w"), unclear("x", 2, "a.scad"));
        assert_eq!(rename(&[("a.scad", "function f(‹x›) = x;\ng = f;\ny = g(x = 7);")], "w"), Ok(2));

        let body = ("body.scad", "echo(x);");
        let nested = |text| rename(&[("a.scad", text), body], "w");
        assert_eq!(nested("x = 1;\nmodule m(‹x›) {\ninclude <body.scad>\n}"), unclear("x", 1, "body.scad"));
        assert_eq!(nested("‹x› = 1;\nmodule m(x) {\ninclude <body.scad>\n}"), unclear("x", 1, "body.scad"));
        assert_eq!(nested("‹x› = 1;\nmodule m() {\ninclude <body.scad>\n}"), Ok(2));
    }

    #[test]
    fn the_last_use_counts() {
        check(&[
            ("a.scad", "include <imports.scad>\nuse <two.scad>\nx = ‹f›();"),
            ("imports.scad", "use <one.scad>"),
            ("one.scad", "function f() = 1;"),
            ("two.scad", "function ‹f›() = 2;"),
        ]);
    }

    #[test]
    fn rename_refuses_when_a_syntax_error_hides_the_name() {
        let error = |second| rename(&[("a.scad", "‹$gap› = 1;"), ("b.scad", second)], "$b");
        assert_eq!(
            error("cube($gap;"),
            Err("Correct the syntax errors in 'b.scad' first, where '$gap' is used.".into())
        );
        assert_eq!(error("cube(1; cube($gap);"), Ok(2));
        let (files, paths, places) = project(&[("a.scad", "a = 1; b = 1 + ‹a›")]);
        let found = Language::default().references(&files, "a.scad", places[0].1, &paths);
        assert_eq!(found.unwrap_err(), "Correct the syntax errors first.");
    }

    #[test]
    fn rename_leaves_files_outside_of_the_project_alone() {
        let sources = [("a.scad", "include <lib.scad>\n‹part›();"), ("lib.scad", "module ‹part›() {}")];
        let (files, _, places) = project(&sources);
        let error = Language::default().rename(&files, "a.scad", places[0].1, &["a.scad".into()], "b").unwrap_err();
        assert_eq!(error, "'part' also occurs in 'lib.scad', which is not part of the project.");
    }

    #[test]
    fn definitions_are_those_of_the_right_kind() {
        let (files, paths, places) = project(&[("a.scad", "a = 1; module ‹a›(a) {} ‹a›(a);")]);
        let found = Language::default().definitions(&files, "a.scad", places[1].1, &paths).unwrap();
        assert_eq!(found.places.iter().map(|place| place.from).collect::<Vec<_>>(), [places[0].1]);
    }
}
