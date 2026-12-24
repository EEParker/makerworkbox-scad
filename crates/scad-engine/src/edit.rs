//! Changes the source so that the model changes in a wanted way.

use crate::{Engine, Outcome};
use scad_eval::{EdgeChoice, EdgeForm, Node};
use scad_geom::{EdgeGroup, PickedEdge, Point3, effective_root};
use scad_syntax::ast::{Arg, Expr, ExprKind, Instance, Stmt, StmtKind, UnaryOp};
use scad_syntax::lexer::lex;
use scad_syntax::{Span, quote};
use std::ops::Range;

pub(crate) const INDENTATION: &str = "    ";

/// Replaces the bytes from `from` to `to`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub from: usize,
    pub to: usize,
    pub text: String,
}

/// A change of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    /// In the order of the file, without overlaps.
    pub edits: Vec<TextEdit>,
    /// The calls that are new or different, such as `fillet_edges(2, "|Z")`.
    pub calls: Vec<String>,
}

impl Change {
    /// The text of the file with the change.
    pub fn apply(&self, text: &str) -> String {
        let mut changed = text.to_owned();
        for edit in self.edits.iter().rev() {
            changed.replace_range(edit.from..edit.to, &edit.text);
        }
        changed
    }
}

/// A place in the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub path: String,
    pub from: usize,
    pub to: usize,
    /// Counted from 1.
    pub line: u32,
    /// The module that is called there.
    pub name: String,
}

impl Engine {
    /// The calls that made the surface at a point of the result, from the outermost to the innermost.
    /// `normal` points away from the solid.
    pub fn trace(
        &self,
        outcome: &Outcome,
        point: Point3,
        normal: Point3,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Vec<Place> {
        let root = effective_root(&outcome.root);
        let chain = self.renderer.trace(root, point, normal, cancelled);
        let is_marked = !std::ptr::eq(root, &outcome.root);
        let mut places: Vec<Place> = Vec::new();
        for node in is_marked.then_some(root).into_iter().chain(chain.iter().map(|step| step.node)) {
            let Some(file) = outcome.program.file(node.span.file) else { continue };
            let (from, to) = (node.span.start as usize, node.span.end as usize);
            let name = find(&file.parsed.stmts, node.span).map_or("", |(stmts, index)| match &stmts[index].kind {
                StmtKind::Instance(instance) => instance.name.as_str(),
                _ => "",
            });
            let (path, line) = outcome.program.location(node.span);
            let place = Place { path: path.to_owned(), from, to, line, name: name.to_owned() };
            // A loop makes several objects at the same place.
            if places.last() != Some(&place) {
                places.push(place);
            }
        }
        places
    }

    /// The change that rounds or slants edges of the result. The error is a message for the user.
    pub fn blend_edges(
        &self,
        outcome: &Outcome,
        (form, size): (EdgeForm, f64),
        picks: &[PickedEdge],
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Change, String> {
        let root = effective_root(&outcome.root);
        let nodes: Vec<&Node> =
            if std::ptr::eq(root, &outcome.root) { root.children.iter().collect() } else { vec![root] };
        let main = outcome.program.files().next().ok_or("There is no program.")?;
        let place = |index: usize| find(&main.parsed.stmts, nodes[index].span);
        let may_replace = |index: usize| {
            let instance = place(index).and_then(|(stmts, index)| instance(&stmts[index]));
            let arg = instance.and_then(|instance| edges_argument(&instance.args));
            // Names and formulas would be lost.
            arg.is_some_and(|(_, arg)| is_plain(&arg.value) && !has_comments(&main.text[bytes(arg.value.span)]))
        };
        let groups = self.renderer.choose_edges(&nodes, picks, (form, size), &may_replace, cancelled)?;

        let mut edits = Vec::new();
        let mut calls = Vec::new();
        for group in groups {
            let mut places = Vec::new();
            for &index in &group.statements {
                let span = nodes[index].span;
                let (path, line) = outcome.program.location(span);
                if path != main.path {
                    return Err(format!("This edge comes from line {line} of {path}. Open that file to change it."));
                }
                refuse_other(outcome, form.module(), span)?;
                places.push(place(index).ok_or("The code for this edge was not found.")?);
            }
            let call = call(form, size, &group.edges);
            edits.extend(edit(&main.text, &places, &group, &call)?);
            calls.push(call);
        }
        edits.sort_by_key(|edit| (edit.from, edit.to));
        Ok(Change { path: main.path.clone(), edits, calls })
    }
}

pub(crate) fn bytes(span: Span) -> Range<usize> {
    span.start as usize..span.end as usize
}

pub(crate) fn instance(stmt: &Stmt) -> Option<&Instance> {
    if let StmtKind::Instance(instance) = &stmt.kind { Some(instance) } else { None }
}

/// The statement at a place, as an index into the block that it is in.
pub(crate) fn find(stmts: &[Stmt], span: Span) -> Option<(&[Stmt], usize)> {
    let is_call = |stmt: &Stmt| stmt.span == span && instance(stmt).is_some();
    if let Some(index) = stmts.iter().position(is_call) {
        return Some((stmts, index));
    }
    let around = stmts.iter().filter(|stmt| stmt.span.start <= span.start && span.end <= stmt.span.end);
    around.flat_map(inside).find_map(|stmts| find(stmts, span))
}

/// The lists of statements in a statement.
pub(crate) fn inside(stmt: &Stmt) -> Vec<&[Stmt]> {
    match &stmt.kind {
        StmtKind::Block(stmts) => vec![stmts],
        StmtKind::Module(module) => vec![&module.body],
        StmtKind::Instance(instance) => {
            let lists = [Some(&instance.children), instance.otherwise.as_ref()];
            lists.into_iter().flatten().map(|stmts| &stmts[..]).collect()
        }
        _ => Vec::new(),
    }
}

/// Refuses to call a built-in module at a place where the program has another one with this name. That one
/// would be called instead.
pub(crate) fn refuse_other(outcome: &Outcome, name: &str, place: Span) -> Result<(), String> {
    let Some(own) = outcome.program.files().find_map(|file| module(&file.parsed.stmts, name, place)) else {
        return Ok(());
    };
    let (path, line) = outcome.program.location(own);
    Err(format!("Line {line} of {path} has another module {name}(). Rename it first."))
}

/// Where a module is defined that code at `place` calls by this name.
fn module(stmts: &[Stmt], name: &str, place: Span) -> Option<Span> {
    let contains = |span: Span| span.file == place.file && span.start <= place.start && place.end <= span.end;
    stmts.iter().find_map(|stmt| match &stmt.kind {
        StmtKind::Module(own) if own.name.as_str() == name => Some(stmt.span),
        _ if !contains(stmt.span) => None,
        StmtKind::Module(own) => module(&own.body, name, place),
        StmtKind::Block(stmts) => module(stmts, name, place),
        StmtKind::Instance(instance) => {
            let otherwise = instance.otherwise.as_deref().unwrap_or_default();
            module(&instance.children, name, place).or_else(|| module(otherwise, name, place))
        }
        _ => None,
    })
}

/// The argument that says which edges are meant, and its position.
fn edges_argument(args: &[Arg]) -> Option<(usize, &Arg)> {
    let named = args.iter().position(|arg| arg.name.is_some_and(|name| name.as_str() == "edges"));
    let index = named.or_else(|| args.get(1).filter(|arg| arg.name.is_none() && args[0].name.is_none()).map(|_| 1))?;
    Some((index, &args[index]))
}

/// Whether a value is a text or consists of numbers only.
fn is_plain(value: &Expr) -> bool {
    match &value.kind {
        ExprKind::String(_) | ExprKind::Number(_) => true,
        ExprKind::Unary(UnaryOp::Neg, value) => matches!(value.kind, ExprKind::Number(_)),
        ExprKind::List(items) => items.iter().all(is_plain),
        _ => false,
    }
}

pub(crate) fn has_comments(code: &str) -> bool {
    !lex(code, scad_syntax::FileId(0)).comments.is_empty()
}

fn describe(edges: &EdgeChoice) -> Option<String> {
    let point = |[x, y, z]: &Point3| format!("[{x}, {y}, {z}]");
    match edges {
        EdgeChoice::All => None,
        EdgeChoice::Rule { text, .. } => Some(quote(text)),
        EdgeChoice::Nearest(points) => match &points[..] {
            [one] => Some(point(one)),
            _ => Some(format!("[{}]", points.iter().map(point).collect::<Vec<_>>().join(", "))),
        },
    }
}

fn call(form: EdgeForm, size: f64, edges: &EdgeChoice) -> String {
    let edges = describe(edges).map_or(String::new(), |edges| format!(", {edges}"));
    format!("{}({size}{edges})", form.module())
}

/// The spaces and tabs before the first character of a line, if there is nothing else before `at`.
pub(crate) fn indentation(text: &str, at: usize) -> Option<&str> {
    let line = text[..at].rfind('\n').map_or(0, |end| end + 1);
    let before = &text[line..at];
    before.chars().all(|c| c == ' ' || c == '\t').then_some(before)
}

fn edit(text: &str, places: &[(&[Stmt], usize)], group: &EdgeGroup, call: &str) -> Result<Vec<TextEdit>, String> {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let insert = |at: usize, text: String| TextEdit { from: at, to: at, text };
    let (stmts, first) = places[0];
    let start = stmts[first].span.start as usize;
    let indent = indentation(text, start);

    if let [(stmts, index)] = places {
        let instance = instance(&stmts[*index]).ok_or("The code for this edge was not found.")?;
        if group.replaces
            && let Some((position, arg)) = edges_argument(&instance.args)
        {
            let before = |position: usize| bytes(instance.args[position - 1].span).end;
            return Ok(vec![match describe(&group.edges) {
                Some(edges) => {
                    TextEdit { from: bytes(arg.value.span).start, to: bytes(arg.value.span).end, text: edges }
                }
                // Without this argument all edges are meant.
                None if position > 0 && !has_comments(&text[before(position)..bytes(arg.span).end]) => {
                    let before = before(position);
                    TextEdit { from: before, to: bytes(arg.span).end, text: String::new() }
                }
                None => {
                    TextEdit { from: bytes(arg.value.span).start, to: bytes(arg.value.span).end, text: "undef".into() }
                }
            }]);
        }
        // Marks such as # stay in front, so that they apply to the result.
        let at = instance.name_span.start as usize;
        let gap = indent.map_or(" ".into(), |indent| format!("{newline}{indent}"));
        return Ok(vec![insert(at, format!("{call}{gap}"))]);
    }

    if places.iter().any(|(other, _)| !std::ptr::eq(*other, stmts)) {
        return Err("This edge lies between objects in different blocks. Put them into one union() first.".into());
    }
    let mut spans: Vec<Range<usize>> = places.iter().map(|(_, index)| bytes(stmts[*index].span)).collect();
    spans.sort_by_key(|span| span.start);
    let indent = indent.unwrap_or_default();
    let mut indices: Vec<usize> = places.iter().map(|(_, index)| *index).collect();
    indices.sort_unstable();
    if indices.windows(2).all(|pair| pair[1] == pair[0] + 1) {
        let end = spans[spans.len() - 1].end;
        let mut edits = vec![insert(start, format!("{call} {{{newline}{indent}{INDENTATION}"))];
        edits.extend(line_starts(text, start..end).into_iter().map(|at| insert(at, INDENTATION.into())));
        edits.push(insert(end, format!("{newline}{indent}}}")));
        return Ok(edits);
    }
    // Something else is between them, such as the assignment of a variable that is needed elsewhere too.
    // The order of objects has no meaning, so the later ones move up.
    let inner = |span: &Range<usize>| {
        let mut moved = text[span.clone()].to_owned();
        for at in line_starts(text, span.clone()).into_iter().rev() {
            moved.insert_str(at - span.start, INDENTATION);
        }
        format!("{newline}{indent}{INDENTATION}{moved}")
    };
    let block = format!("{call} {{{}{newline}{indent}}}", spans.iter().map(inner).collect::<String>());
    let mut edits = vec![TextEdit { from: start, to: spans[0].end, text: block }];
    for span in &spans[1..] {
        let after = &text[span.end..];
        let rest = after.find('\n').map_or(after.len(), |end| end + 1);
        let is_alone = after[..rest].trim().is_empty();
        let (from, to) = match indentation(text, span.start).filter(|_| is_alone) {
            Some(before) => (span.start - before.len(), span.end + rest),
            None => (span.start, span.end),
        };
        edits.push(TextEdit { from, to, text: String::new() });
    }
    Ok(edits)
}

/// Where lines with text start in a part of the source, except inside of texts and comments.
pub(crate) fn line_starts(text: &str, part: Range<usize>) -> Vec<usize> {
    let lexed = lex(&text[part.clone()], scad_syntax::FileId(0));
    let spans = lexed.tokens.iter().map(|(_, span)| *span).chain(lexed.comments);
    let long: Vec<Range<usize>> =
        spans.map(bytes).filter(|span| text[part.start..][span.clone()].contains('\n')).collect();
    let starts = text[part.clone()].match_indices('\n').map(|(at, _)| at + 1);
    let is_plain = |at: &usize| !long.iter().any(|span| span.start < *at && *at < span.end);
    let has_text = |at: &usize| !text[part.start + at..part.end].starts_with(['\n', '\r']);
    starts.filter(is_plain).filter(has_text).map(|at| part.start + at).collect()
}
