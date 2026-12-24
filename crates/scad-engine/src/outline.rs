//! The calls that made the model, as a tree.

use crate::Outcome;
use crate::edit::{Place, bytes, inside, instance};
use scad_eval::Node;
use scad_geom::effective_root;
use scad_syntax::Span;
use scad_syntax::ast::Stmt;
use std::collections::HashMap;

/// So many characters of the arguments are given.
const ARGUMENTS: usize = 60;

/// A call in the main file, and what it made.
#[derive(Clone, Debug)]
pub struct Call {
    /// The way to its node from the one of the call around it, as in [`crate::Selection::nodes`].
    pub nodes: Vec<usize>,
    pub place: Place,
    /// The arguments as they are written.
    pub arguments: String,
    pub children: Vec<Call>,
}

struct Collector<'a> {
    outcome: &'a Outcome,
    /// The calls of the main file and their arguments by their place.
    written: HashMap<(u32, u32), (Place, String)>,
    left: usize,
    is_complete: bool,
}

impl Outcome {
    /// The calls of the main file. A call that is made more than once is there each time. Those of other files are
    /// left out, but not what the main file puts into them. The second answer is whether that is all of them, as
    /// there are `most` at most.
    pub fn outline(&self, most: usize) -> (Vec<Call>, bool) {
        let mut collector = Collector { outcome: self, written: HashMap::new(), left: most, is_complete: true };
        if let Some(main) = self.program.files().next() {
            collector.read(&main.parsed.stmts, &main.text);
        }
        let root = effective_root(&self.root);
        let mut calls = Vec::new();
        if std::ptr::eq(root, &self.root) {
            collector.inside(root, None, &mut Vec::new(), &mut calls);
        } else {
            collector.add(root, None, &mut Vec::new(), &mut calls);
        }
        (calls, collector.is_complete)
    }
}

impl Collector<'_> {
    fn read(&mut self, stmts: &[Stmt], text: &str) {
        for stmt in stmts {
            if let Some(call) = instance(stmt) {
                let Span { start, end, .. } = stmt.span;
                let (path, line) = self.outcome.program.location(stmt.span);
                let (path, name) = (path.to_owned(), call.name.as_str().to_owned());
                let place = Place { path, from: start as usize, to: end as usize, line, name };
                let arguments = call.args.first().zip(call.args.last());
                let arguments =
                    arguments.map_or("", |(first, last)| &text[bytes(first.span).start..bytes(last.span).end]);
                self.written.insert((start, end), (place, short(arguments)));
            }
            inside(stmt).into_iter().for_each(|stmts| self.read(stmts, text));
        }
    }

    fn inside(&mut self, node: &Node, around: Option<&Place>, way: &mut Vec<usize>, calls: &mut Vec<Call>) {
        for (index, child) in node.children.iter().enumerate() {
            way.push(index);
            self.add(child, around, way, calls);
            way.pop();
        }
    }

    fn add(&mut self, node: &Node, around: Option<&Place>, way: &mut Vec<usize>, calls: &mut Vec<Call>) {
        if !self.is_complete {
            return;
        }
        // The rounds of a loop have the same place as the loop.
        let Some((place, arguments)) = self.written(node).filter(|(place, _)| Some(place) != around) else {
            return self.inside(node, around, way, calls);
        };
        if self.left == 0 {
            self.is_complete = false;
            return;
        }
        self.left -= 1;
        let mut children = Vec::new();
        self.inside(node, Some(&place), &mut Vec::new(), &mut children);
        calls.push(Call { nodes: way.clone(), place, arguments, children });
    }

    fn written(&self, node: &Node) -> Option<(Place, String)> {
        let main = self.outcome.program.files().next()?;
        let is_there = self.outcome.program.location(node.span).0 == main.path;
        is_there.then(|| self.written.get(&(node.span.start, node.span.end)).cloned())?
    }
}

/// Arguments in one line.
fn short(arguments: &str) -> String {
    let mut line = arguments.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((end, _)) = line.char_indices().nth(ARGUMENTS) {
        line.truncate(end);
        line.push('…');
    }
    line
}
