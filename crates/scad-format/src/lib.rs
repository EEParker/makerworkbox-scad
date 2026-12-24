//! Formats OpenSCAD source.
//!
//! Only white space between tokens and comments changes, so the result is a list of [`Edit`]s that
//! an editor can apply without moving its cursor away from a token. Line breaks inside expressions
//! stay where the author put them.

mod items;
mod layout;
mod tables;

use items::items;
use scad_syntax::customizer::{Parameter, parameters};
use scad_syntax::lexer::{Token, lex};
use scad_syntax::{FileId, LineIndex, Severity, Span, parse};
use std::fmt;

/// Replaces the text between two byte offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub from: usize,
    pub to: usize,
    pub text: String,
}

/// Why a file is not formatted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Counts from 1.
    pub line: u32,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// The changes that format `source`, in order. Source with syntax errors is not formatted.
pub fn format(source: &str) -> Result<Vec<Edit>, Problem> {
    let problem = |message: String, span: Span| Problem { line: LineIndex::new(source).line(span.start), message };
    let diagnostics = parse(source, FileId(0)).diagnostics;
    if let Some(error) = diagnostics.into_iter().find(|diagnostic| diagnostic.severity == Severity::Error) {
        return Err(problem(error.message, error.span));
    }
    let items = items(source);
    let newline = if source.split('\n').next().is_some_and(|line| line.ends_with('\r')) { "\r\n" } else { "\n" };
    let mut edits = Vec::new();
    let mut end = 0;
    let starts = items.iter().map(|item| item.start).chain([source.len()]);
    for (index, (gap, start)) in layout::gaps(source, &items).into_iter().zip(starts).enumerate() {
        let text = if newline == "\n" { gap } else { gap.replace('\n', newline) };
        if source[end..start] != text {
            edits.push(Edit { from: end, to: start, text });
        }
        end = items.get(index).map_or(start, |item| start + item.text.len());
    }
    let result = apply(source, &edits);
    match difference(source, &result).or_else(|| changed_control(source, &result)) {
        None => Ok(edits),
        Some(span) => Err(problem("This can't be formatted without changing its meaning".into(), span)),
    }
}

/// `source` after the changes.
pub fn apply(source: &str, edits: &[Edit]) -> String {
    let mut result = String::with_capacity(source.len());
    let mut end = 0;
    for edit in edits {
        result.push_str(&source[end..edit.from]);
        result.push_str(&edit.text);
        end = edit.to;
    }
    result.push_str(&source[end..]);
    result
}

/// The first parameter of the customizer that is not the same in `after`.
fn changed_control(before: &str, after: &str) -> Option<Span> {
    let controls = |source: &str| parameters(source, &parse(source, FileId(0)));
    let (before, mut after) = (controls(before), controls(after).into_iter());
    let is_changed = |old: &Parameter| {
        let moved = after.next().map(|new| Parameter { value_span: old.value_span, ..new });
        moved.as_ref() != Some(old)
    };
    before.into_iter().find(is_changed).map(|old| old.value_span)
}

/// The first token or comment of `before` that is not the same in `after`.
fn difference(before: &str, after: &str) -> Option<Span> {
    let contents = |source: &str| -> Vec<(Option<Token>, String, Span)> {
        let lexed = lex(source, FileId(0));
        let comments = lexed.comments.into_iter().map(|span| {
            let text = source[span.start as usize..span.end as usize].trim_end();
            (None, text.to_owned(), span)
        });
        let tokens = lexed.tokens.into_iter().map(|(token, span)| (Some(token), String::new(), span));
        let mut contents: Vec<_> = tokens.chain(comments).collect();
        contents.sort_by_key(|(_, _, span)| span.start);
        contents
    };
    let (before, after) = (contents(before), contents(after));
    let same = before.iter().zip(&after).take_while(|(a, b)| (&a.0, &a.1) == (&b.0, &b.1)).count();
    if same == before.len() && same == after.len() {
        return None;
    }
    before.get(same).or(before.last()).map(|(_, _, span)| *span)
}
