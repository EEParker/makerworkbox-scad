//! Moves and sizes parts of the model by changing the numbers in the source.

use crate::edit::{Change, Place, TextEdit, bytes, find, has_comments, instance, refuse_other};
use crate::{Engine, Outcome};
use scad_eval::{IDENTITY, Matrix, Node, NodeKind};
use scad_geom::{Bounds, Point3, Step, effective_root, sub, transform_point};
use scad_syntax::ast::{Arg, Expr, ExprKind, Instance, UnaryOp};
use scad_syntax::lexer::{Token, lex};
use scad_syntax::{FileId, Span};
use std::iter;
use std::ops::Range;

/// The calls that made a place on the model. The outermost comes first.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    /// Where to find them again: the place of each node among the children of the one before.
    pub nodes: Vec<usize>,
    pub parts: Vec<Part>,
}

/// A call, and what can be changed about the object that it makes.
#[derive(Clone, Debug)]
pub struct Part {
    pub place: Place,
    /// How many of [`Selection::nodes`] lead to it.
    pub depth: usize,
    /// The corners of a box around the object.
    pub corners: Vec<Point3>,
    /// Along X, Y and Z. There are none if the call is in another file than the main one.
    pub moves: Vec<Handle>,
    /// For rotate and scale, sizes contains angles or factors instead of lengths.
    pub transform: Option<&'static str>,
    pub sizes: Vec<Handle>,
    /// Dimensions that follow the leading resize dimension during a proportional drag.
    pub automatic: Vec<&'static str>,
    /// Sizes that are formulas, with their code.
    pub computed: Vec<(&'static str, String)>,
    /// The statement that moves, which can be around this one.
    moved: Option<Moved>,
    /// The radius of a cylinder at the bottom and at the top.
    ends: [f64; 2],
}

#[derive(Clone, Copy, Debug)]
struct Moved {
    span: Span,
    depth: usize,
}

impl Part {
    /// Depth where a newly inserted translation wraps this part.
    pub fn translation_depth(&self) -> Option<usize> {
        self.moved.map(|moved| moved.depth)
    }
}

/// A number that can be changed by dragging.
#[derive(Clone, Debug)]
pub struct Handle {
    pub name: &'static str,
    pub value: f64,
    pub at: Point3,
    /// Displacement per unit, or the oriented normal of a rotation ring.
    pub along: Point3,
    slot: Slot,
}

/// Where a number is written.
#[derive(Clone, Debug, PartialEq)]
enum Slot {
    /// Instead of what is there.
    Number(Range<usize>),
    /// As one more number of a list.
    Item(usize),
    /// Together with others in a list.
    List { place: Range<usize>, axis: usize, before: &'static str, after: &'static str },
    /// As a new argument.
    Argument { at: usize, name: &'static str, is_last: bool },
}

const AXES: [&str; 3] = ["X", "Y", "Z"];
const MOVE: &str = "translate(";

impl Engine {
    /// The calls that made the surface at a point of the result, and what can be changed about them.
    /// `normal` points away from the solid.
    pub fn select(
        &self,
        outcome: &Outcome,
        point: Point3,
        normal: Point3,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Selection {
        let chain = self.renderer.trace(effective_root(&outcome.root), point, normal, cancelled);
        self.selection(outcome, chain, cancelled)
    }

    /// The same for nodes that are known. The answer is empty if they do not exist.
    pub fn select_again(&self, outcome: &Outcome, nodes: &[usize], cancelled: &(dyn Fn() -> bool + Sync)) -> Selection {
        match self.renderer.follow(effective_root(&outcome.root), nodes, cancelled) {
            Some(chain) => self.selection(outcome, chain, cancelled),
            None => Selection::default(),
        }
    }

    /// The change that gives handles of a part other numbers. The error is a message for the user.
    ///
    /// The change can add a call around the part. The second answer is what `nodes` are after it.
    pub fn adjust(
        &self,
        outcome: &Outcome,
        selection: &Selection,
        depth: usize,
        values: &[(String, f64)],
    ) -> Result<(Change, Vec<usize>), String> {
        let part = selection.parts.iter().find(|part| part.depth == depth);
        let part = part.ok_or("This part is no longer in the code. Select it again.")?;
        let main = outcome.program.files().next().ok_or("There is no program.")?;
        let handles: Vec<&Handle> = part.moves.iter().chain(&part.sizes).collect();
        if let Some((name, _)) = values.iter().find(|(name, _)| handles.iter().all(|handle| handle.name != name)) {
            return Err(format!("{name} can't be changed here."));
        }
        let number = |handle: &Handle| {
            let value = values.iter().rev().find(|(name, _)| name == handle.name);
            value.map_or(handle.value, |(_, value)| tidy(*value))
        };
        for handle in part.sizes.iter().filter(|handle| number(handle) != handle.value) {
            let (name, value) = (handle.name, number(handle));
            if let Some(kind @ ("rotate" | "scale")) = part.transform {
                if !value.is_finite() || (kind == "scale" && value == 0.0) {
                    return Err(format!("Invalid {kind} value for {name}."));
                }
                continue;
            }
            // One end of a cone can be a point.
            let other = [("Bottom ", "Top "), ("Top ", "Bottom ")]
                .into_iter()
                .find(|(own, _)| name.starts_with(own))
                .map(|(_, other)| other);
            let may_be_point = other.is_some_and(|other| {
                let handle = part.sizes.iter().find(|handle| handle.name.starts_with(other));
                handle.map_or(part.ends[usize::from(other == "Top ")], number) > 0.0
            });
            if !(value.is_finite() && (value > 0.0 || value == 0.0 && may_be_point)) {
                return Err(format!("{name} has to be above 0."));
            }
        }
        if part.moves.iter().any(|handle| !number(handle).is_finite()) {
            return Err("The position has to be a number.".into());
        }

        let mut edits: Vec<TextEdit> = Vec::new();
        for handle in handles.iter().filter(|handle| number(handle) != handle.value) {
            let value = number(handle);
            let edit = |place: &Range<usize>, text: String| TextEdit { from: place.start, to: place.end, text };
            let edit = match &handle.slot {
                Slot::Number(place) => edit(place, value.to_string()),
                Slot::Item(at) => edit(&(*at..*at), format!(", {value}")),
                Slot::Argument { at, name, is_last } => {
                    let text = format!("{name} = {value}{}", if *is_last { "" } else { ", " });
                    match edits.last_mut() {
                        Some(other) if *is_last && (other.from, other.to) == (*at, *at) => {
                            other.text = format!("{}, {text}", other.text);
                            continue;
                        }
                        _ => edit(&(*at..*at), text),
                    }
                }
                Slot::List { place, before, after, .. } => {
                    let mut list = [0.0; 3];
                    for other in &handles {
                        if let Slot::List { place: same, axis, .. } = &other.slot
                            && same == place
                        {
                            list[*axis] = number(other);
                        }
                    }
                    let [x, y, z] = list;
                    edit(place, format!("{before}[{x}, {y}, {z}]{after}"))
                }
            };
            if !edits.contains(&edit) {
                edits.push(edit);
            }
        }
        // New arguments at the same place keep their order.
        edits.sort_by_key(|edit| (edit.from, edit.to));

        let mut nodes = selection.nodes.clone();
        let mut calls = Vec::new();
        let moved = part.moved.filter(|_| edits.iter().any(|edit| edit.text.starts_with(MOVE)));
        if let Some(Moved { span, depth }) = moved {
            refuse_other(outcome, "translate", span)?;
            // The new call takes the place of the statement, which becomes its only child.
            nodes.insert(depth, 0);
        }
        let own = part.place.from..part.place.to;
        let spans = part.moved.map(|moved| bytes(moved.span)).into_iter().chain(iter::once(own));
        let mut heads: Vec<Range<usize>> = spans.filter_map(|span| head(&main.text, span)).collect();
        heads.dedup();
        for edit in edits.iter().filter(|edit| edit.text.starts_with(MOVE)) {
            calls.push(edit.text.trim_end().to_owned());
        }
        for head in heads {
            let inside = |edit: &&TextEdit| head.start < edit.from && edit.to <= head.end;
            let inside = edits.iter().filter(inside).map(|edit| TextEdit {
                from: edit.from - head.start,
                to: edit.to - head.start,
                text: edit.text.clone(),
            });
            let change = Change { path: String::new(), edits: inside.collect(), calls: Vec::new() };
            if !change.edits.is_empty() {
                calls.push(change.apply(&main.text[head]));
            }
        }
        Ok((Change { path: main.path.clone(), edits, calls }, nodes))
    }

    fn selection(&self, outcome: &Outcome, chain: Vec<Step>, cancelled: &(dyn Fn() -> bool + Sync)) -> Selection {
        let nodes = chain.iter().map(|step| step.index).collect();
        let root = effective_root(&outcome.root);
        // The whole program is no statement, but one that is marked with `!` is.
        let marked = (!std::ptr::eq(root, &outcome.root)).then_some(Step { node: root, index: 0, frame: IDENTITY });
        let before = usize::from(marked.is_some());
        let chain: Vec<Step> = marked.into_iter().chain(chain).collect();
        let mut parts: Vec<Part> = Vec::new();
        for at in 0..chain.len() {
            // A loop makes several objects at the same place.
            if at == 0 || chain[at].node.span != chain[at - 1].node.span {
                parts.extend(self.part(outcome, (&chain, before), at, cancelled));
            }
        }
        Selection { nodes, parts }
    }

    fn part(
        &self,
        outcome: &Outcome,
        (chain, before): (&[Step], usize),
        at: usize,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Part> {
        let Step { node, frame, .. } = chain[at];
        let file = outcome.program.file(node.span.file)?;
        let call = |step: &Step| {
            let (stmts, index) = find(&file.parsed.stmts, step.node.span)?;
            instance(&stmts[index])
        };
        let instance = call(&chain[at])?;
        let (path, line) = outcome.program.location(node.span);
        let Range { start: from, end: to } = bytes(node.span);
        let place = Place { path: path.to_owned(), from, to, line, name: instance.name.as_str().to_owned() };
        let bounds = self.renderer.bounds(node, cancelled)?;
        let corners = corners(&bounds).map(|corner| transform_point(&frame, corner)).to_vec();
        let mut part = Part {
            place,
            depth: at + 1 - before,
            corners,
            moves: Vec::new(),
            transform: None,
            sizes: Vec::new(),
            automatic: Vec::new(),
            computed: Vec::new(),
            moved: None,
            ends: match node.kind {
                NodeKind::Cylinder { radius1, radius2, .. } => [radius1, radius2],
                _ => [0.0; 2],
            },
        };
        if outcome.program.files().next()?.path != path {
            return Some(part);
        }
        let shape = Shape { text: &file.text, instance, end: to, frame, bounds };
        if let NodeKind::Resize { size, auto, .. } = &node.kind {
            part.transform = Some("resize");
            shape.resize(&mut part, auto.map(|enabled| enabled && size.iter().any(|v| *v > 0.)));
            return Some(part);
        }
        if let NodeKind::Transform(matrix) = &node.kind {
            match instance.name.as_str() {
                "rotate" => part.transform = Some("rotate"),
                "scale" => part.transform = Some("scale"),
                _ => {}
            }
            if let Some(kind) = part.transform {
                shape.transform(kind, matrix, &mut part);
                return Some(part);
            }
        }
        if chain[..at].iter().any(|step| matches!(step.node.kind, NodeKind::Resize { .. })) {
            // That gives the object its size, whatever it is here.
            part.computed.push(("Size", "resize()".into()));
        } else {
            shape.sizes(node, &mut part);
        }

        // Calls around this one that only place it. A move belongs to the outermost `translate()` of
        // them, or in front of all of them.
        let is_around = |outer: usize, inner: usize| {
            let kind = &chain[outer].node.kind;
            let places = matches!(
                kind,
                NodeKind::Transform(_) | NodeKind::Color(_) | NodeKind::Render { .. } | NodeKind::EdgeBlend(_)
            );
            let child = chain[inner].node.span;
            places
                && chain[outer].node.span.file == child.file
                && call(&chain[outer]).is_some_and(|call| call.children.len() == 1 && call.children[0].span == child)
        };
        let first = (0..at).rev().take_while(|&outer| is_around(outer, outer + 1)).last().unwrap_or(at);
        let is_move = |step: &Step| {
            matches!(step.node.kind, NodeKind::Transform(_))
                && call(step).is_some_and(|call| call.name.as_str() == "translate")
        };
        let target = (first..=at).find(|&index| is_move(&chain[index])).unwrap_or(first);
        // The place that the numbers of the object count from, unless that is far from it.
        let own = if let NodeKind::Transform(matrix) = &node.kind { *matrix } else { IDENTITY };
        let origin = transform_point(&frame, transform_point(&own, [0.0; 3]));
        let around = Bounds::of(part.corners.iter().copied())?;
        let is_near = (0..3).all(|axis| {
            let margin = around.size()[axis] * 0.1;
            (around.min[axis] - margin..=around.max[axis] + margin).contains(&origin[axis])
        });
        let middle = [0, 1, 2].map(|axis| (around.min[axis] + around.max[axis]) / 2.0);

        let Step { node, frame, .. } = chain[target];
        let call = call(&chain[target])?;
        let shape = Shape { text: &file.text, instance: call, end: bytes(node.span).end, frame, bounds };
        part.moves = shape.moves(is_move(&chain[target]), if is_near { origin } else { middle });
        part.moved = Some(Moved { span: node.span, depth: target + 1 - before });
        Some(part)
    }
}

/// A call and the object that it makes.
struct Shape<'a> {
    text: &'a str,
    instance: &'a Instance,
    /// Where the statement ends.
    end: usize,
    frame: Matrix,
    bounds: Bounds,
}

/// An argument that a call can have.
enum Given<'a> {
    Once(&'a Arg),
    Never,
    /// The same argument more than once. Only one of them counts.
    Often,
}

impl Shape<'_> {
    /// The argument with one of these names. Without a name, the place counts.
    fn argument(&self, positional: &[&str], name: &str) -> Given<'_> {
        let unnamed = self.instance.args.iter().filter(|arg| arg.name.is_none());
        let unnamed = positional.iter().zip(unnamed).filter(|(place, _)| **place == name).map(|(_, arg)| arg);
        let named = self.instance.args.iter().filter(|arg| arg.name.is_some_and(|own| own.as_str() == name));
        let mut found = unnamed.chain(named);
        match (found.next(), found.next()) {
            (None, _) => Given::Never,
            (Some(arg), None) => Given::Once(arg),
            _ => Given::Often,
        }
    }

    fn code(&self, value: &Expr) -> String {
        self.text[bytes(value.span)].to_owned()
    }

    /// The number that an expression is. Formulas stay as they are, and so do comments.
    fn plain(&self, value: &Expr) -> Option<f64> {
        number(value).filter(|_| !has_comments(&self.text[bytes(value.span)]))
    }

    /// Where a new argument can be written: in front of the others.
    fn new_argument(&self) -> Option<usize> {
        let head = head(self.text, bytes(self.instance.name_span).start..self.end)?;
        let tokens = lex(&self.text[head.clone()], FileId(0)).tokens;
        let (_, open) = tokens.into_iter().find(|(token, _)| *token == Token::Punct("("))?;
        Some(head.start + bytes(open).end)
    }

    fn handle(&self, name: &'static str, value: f64, at: Point3, along: Point3, slot: Slot) -> Handle {
        let start = transform_point(&self.frame, at);
        let end = transform_point(&self.frame, [0, 1, 2].map(|axis| at[axis] + along[axis]));
        Handle { name, value, at: start, along: sub(end, start), slot }
    }

    /// Adds a handle for a single number, or its code if that is a formula. `names` are what it is called
    /// for the user and in the code.
    fn number(
        &self,
        part: &mut Part,
        positional: &[&str],
        names: [&'static str; 2],
        (value, at, along): (f64, Point3, Point3),
    ) {
        let [label, name] = names;
        let slot = match self.argument(positional, name) {
            Given::Once(arg) if self.plain(&arg.value).is_some() => Slot::Number(bytes(arg.value.span)),
            Given::Once(arg) => return part.computed.push((label, self.code(&arg.value))),
            Given::Often => return,
            Given::Never => match self.new_argument() {
                Some(at) => Slot::Argument { at, name, is_last: self.instance.args.is_empty() },
                None => return,
            },
        };
        part.sizes.push(self.handle(label, value, at, along, slot));
    }

    fn sizes(&self, node: &Node, part: &mut Part) {
        let share = |center: bool| if center { 0.5 } else { 1.0 };
        let [middle_x, middle_y, _] = [0, 1, 2].map(|axis| (self.bounds.min[axis] + self.bounds.max[axis]) / 2.0);
        match &node.kind {
            NodeKind::Cube { size, center } => {
                let [low, share] = if *center { [-0.5, 0.5] } else { [0.0, 1.0] };
                let labels = ["Width", "Depth", "Height"];
                let handle = |axis: usize, slot: Slot| {
                    let mut at = size.map(|size| size * (low + 0.5));
                    at[axis] = size[axis] * (low + 1.0);
                    let along = [0, 1, 2].map(|other| if other == axis { share } else { 0.0 });
                    self.handle(labels[axis], size[axis], at, along, slot)
                };
                let list = |place: Range<usize>, after: &'static str| {
                    [0, 1, 2].map(|axis| Slot::List { place: place.clone(), axis, before: "", after })
                };
                let slots = match self.argument(&["size", "center"], "size") {
                    Given::Often => return,
                    Given::Never => {
                        let Some(at) = self.new_argument() else { return };
                        list(at..at, if self.instance.args.is_empty() { "" } else { ", " })
                    }
                    Given::Once(arg) => match &arg.value.kind {
                        ExprKind::List(items) if items.len() == 3 && items.iter().all(is_single) => {
                            for (axis, item) in items.iter().enumerate() {
                                match self.plain(item) {
                                    Some(_) => part.sizes.push(handle(axis, Slot::Number(bytes(item.span)))),
                                    None => part.computed.push((labels[axis], self.code(item))),
                                }
                            }
                            return;
                        }
                        _ if self.plain(&arg.value).is_some() => list(bytes(arg.value.span), ""),
                        _ => return part.computed.push(("Size", self.code(&arg.value))),
                    },
                };
                part.sizes.extend(slots.into_iter().enumerate().map(|(axis, slot)| handle(axis, slot)));
            }
            NodeKind::Cylinder { height, radius1, radius2, center, .. } => {
                let positional = ["h", "r1", "r2", "center"];
                let bottom = if *center { -height / 2.0 } else { 0.0 };
                let top = bottom + height;
                let along = [0.0, 0.0, share(*center)];
                self.number(part, &positional, ["Height", "h"], (*height, [0.0, 0.0, top], along));
                let has = |name: &str| !matches!(self.argument(&positional, name), Given::Never);
                let [both, low, high] = [["r", "d"], ["r1", "d1"], ["r2", "d2"]].map(|names| names.map(has));
                let mut round =
                    |labels: [&'static str; 2], names: [&'static str; 2], given: [bool; 2], r: f64, z: f64| {
                        let [_, is_diameter] = given;
                        let index = usize::from(is_diameter);
                        let value = if is_diameter { r * 2.0 } else { r };
                        let along = [if is_diameter { 0.5 } else { 1.0 }, 0.0, 0.0];
                        self.number(part, &positional, [labels[index], names[index]], (value, [r, 0.0, z], along));
                    };
                if low == [false; 2] && high == [false; 2] {
                    round(["Radius", "Diameter"], ["r", "d"], both, *radius1, (bottom + top) / 2.0);
                } else if both == [false; 2] {
                    round(["Bottom radius", "Bottom diameter"], ["r1", "d1"], low, *radius1, bottom);
                    round(["Top radius", "Top diameter"], ["r2", "d2"], high, *radius2, top);
                }
            }
            NodeKind::Sphere { radius, .. } => {
                let is_diameter = !matches!(self.argument(&["r"], "d"), Given::Never);
                let names = if is_diameter { ["Diameter", "d"] } else { ["Radius", "r"] };
                let (value, share) = if is_diameter { (radius * 2.0, 0.5) } else { (*radius, 1.0) };
                self.number(part, &["r"], names, (value, [*radius, 0.0, 0.0], [share, 0.0, 0.0]));
            }
            NodeKind::LinearExtrude(extrude) if extrude.direction.is_none() => {
                let positional = ["height", "v"];
                if !matches!(self.argument(&positional, "v"), Given::Never) {
                    return;
                }
                let is_short = matches!(self.argument(&positional, "height"), Given::Never)
                    && !matches!(self.argument(&positional, "h"), Given::Never);
                let at = [middle_x, middle_y, self.bounds.max[2]];
                let along = [0.0, 0.0, share(extrude.center)];
                let name = if is_short { "h" } else { "height" };
                self.number(part, &positional, ["Height", name], (extrude.height, at, along));
            }
            _ => {}
        }
    }

    fn far(&self) -> Point3 {
        [0, 1, 2].map(|i| {
            let (a, b) = (self.bounds.min[i], self.bounds.max[i]);
            if a.abs() > b.abs() { a } else { b }
        })
    }

    fn resize(&self, part: &mut Part, auto: [bool; 3]) {
        let Given::Once(arg) = self.argument(&["newsize", "auto", "convexity"], "newsize") else { return };
        let ExprKind::List(items) = &arg.value.kind else {
            part.computed.push(("Size", self.code(&arg.value)));
            return;
        };
        if !items.iter().all(is_single) {
            return;
        }
        for (axis, item) in items.iter().take(3).enumerate() {
            let name = ["Width", "Depth", "Height"][axis];
            let Some(requested) = self.plain(item) else {
                part.computed.push((name, self.code(item)));
                continue;
            };
            // A zero leaves this dimension implicit. Show its rendered length until edited.
            let value = if requested > 0.0 { requested } else { self.bounds.size()[axis] };
            if value <= 0.0 {
                continue;
            }
            let mut at = [0, 1, 2].map(|i| (self.bounds.max[i] + self.bounds.min[i]) / 2.0);
            if requested <= 0. && auto[axis] {
                part.automatic.push(name);
            }
            at[axis] = self.far()[axis];
            let mut along = [0.; 3];
            along[axis] = at[axis] / value;
            part.sizes.push(self.handle(name, value, at, along, Slot::Number(bytes(item.span))));
        }
    }

    fn transform(&self, kind: &str, matrix: &Matrix, part: &mut Part) {
        let rotate = kind == "rotate";
        let arg = if rotate { self.argument(&["a", "v"], "a") } else { self.argument(&["v"], "v") };
        let Given::Once(arg) = arg else { return };
        let min_length = if rotate { 1 } else { 2 };
        let list = match &arg.value.kind {
            ExprKind::List(items) if (min_length..=3).contains(&items.len()) && items.iter().all(is_single) => {
                Some(items.as_slice())
            }
            ExprKind::List(_) => return,
            _ => None,
        };
        let items = list.unwrap_or(std::slice::from_ref(&arg.value));
        let far = self.far();
        for (i, item) in items.iter().enumerate() {
            let mut name = if list.is_some() {
                AXES[i]
            } else if rotate {
                "Z"
            } else {
                "Factor"
            };
            let Some(value) = self.plain(item) else {
                part.computed.push((if list.is_none() && rotate { "Angle" } else { name }, self.code(item)));
                continue;
            };
            let slot = Slot::Number(bytes(item.span));
            if !rotate {
                if value == 0.0 {
                    continue;
                }
                let mut at = far;
                let mut along = far.map(|v| v / value);
                if list.is_some() {
                    for j in 0..3 {
                        if j != i {
                            at[j] = (self.bounds.min[j] + self.bounds.max[j]) / 2.0;
                            along[j] = 0.0;
                        }
                    }
                }
                part.sizes.push(self.handle(name, value, at, along, slot));
                continue;
            }
            // Euler angles act in X, Y, Z order. Only the later rotations turn each axis.
            let axis = match (list, i) {
                (Some(_), 0) => [0, 1, 2].map(|j| matrix[j][0]),
                (Some(_), 1) => {
                    if let Some(x) = self.plain(&items[0]) {
                        // Undo X to recover the Y axis even when Z is computed.
                        let (s, c) = x.to_radians().sin_cos();
                        [0, 1, 2].map(|j| matrix[j][1] * c - matrix[j][2] * s)
                    } else if let Some(z) = items.get(2) {
                        let Some(z) = self.plain(z) else {
                            part.computed.push(("Axis", self.code(z)));
                            continue;
                        };
                        let (s, c) = z.to_radians().sin_cos();
                        [-s, c, 0.0]
                    } else {
                        [0., 1., 0.]
                    }
                }
                (None, _) => match self.argument(&["a", "v"], "v") {
                    Given::Never => [0., 0., 1.],
                    Given::Often => continue,
                    Given::Once(v) => {
                        let Some(axis) = literal_axis(&v.value) else {
                            part.computed.push(("Axis", self.code(&v.value)));
                            continue;
                        };
                        name = "Angle";
                        axis
                    }
                },
                _ => [0., 0., 1.],
            };
            part.sizes.push(self.ring(name, value, axis, slot));
        }
    }

    fn ring(&self, name: &'static str, value: f64, axis: Point3, slot: Slot) -> Handle {
        // Transform the oriented plane normal by the cofactor matrix, including reflections.
        let col = |i: usize| [0, 1, 2].map(|j| self.frame[j][i]);
        let normals = [0, 1, 2].map(|i| scad_geom::cross(col((i + 1) % 3), col((i + 2) % 3)));
        let along = [0, 1, 2].map(|j| [0, 1, 2].iter().map(|&i| axis[i] * normals[i][j]).sum());
        Handle { name, value, at: transform_point(&self.frame, [0.; 3]), along, slot }
    }

    /// Handles that change the vector of a `translate()`, or that put a new one in front.
    fn moves(&self, is_move: bool, at: Point3) -> Vec<Handle> {
        let start = bytes(self.instance.name_span).start;
        let argument = if is_move { self.argument(&["v"], "v") } else { Given::Never };
        let items = match argument {
            Given::Once(Arg { value: Expr { kind: ExprKind::List(items), .. }, .. })
                if [2, 3].contains(&items.len()) && items.iter().all(is_single) =>
            {
                &items[..]
            }
            _ => &[],
        };
        // A new call moves along the axes that this one has.
        let new = |axis: usize| (0.0, Slot::List { place: start..start, axis, before: MOVE, after: ") " });
        let handle = |axis: usize| {
            let (value, slot) = match (items.get(axis), items.last()) {
                (Some(item), _) => match self.plain(item) {
                    Some(value) => (value, Slot::Number(bytes(item.span))),
                    None => new(axis),
                },
                (None, Some(last)) => (0.0, Slot::Item(bytes(last.span).end)),
                (None, None) => new(axis),
            };
            let along = [0, 1, 2].map(|other| if other == axis { 1.0 } else { 0.0 });
            Handle { at, ..self.handle(AXES[axis], value, [0.0; 3], along, slot) }
        };
        (0..3).map(handle).collect()
    }
}

fn literal_axis(expr: &Expr) -> Option<Point3> {
    let ExprKind::List(coords) = &expr.kind else { return None };
    let axis = match coords.as_slice() {
        [x, y] => [number(x)?, number(y)?, 0.],
        [x, y, z] => [number(x)?, number(y)?, number(z)?],
        _ => return None,
    };
    (axis != [0.; 3]).then_some(axis)
}

/// Whether an item of a list gives exactly one value, unlike `each` and `for`.
fn is_single(item: &Expr) -> bool {
    use ExprKind::{Assert, Each, Echo, For, ForC, If, Let};
    let kind = &item.kind;
    !matches!(kind, Each(_) | For { .. } | ForC { .. } | If { .. } | Let { .. } | Assert { .. } | Echo { .. })
}

/// The number that an expression is, if it is not a formula.
fn number(expr: &Expr) -> Option<f64> {
    match &expr.kind {
        ExprKind::Number(value) => Some(*value),
        ExprKind::Unary(UnaryOp::Neg, inner) => match inner.kind {
            ExprKind::Number(value) => Some(-value),
            _ => None,
        },
        _ => None,
    }
}

/// Dragging gives numbers like 5.300000000000001.
pub(crate) fn tidy(value: f64) -> f64 {
    let rounded = (value * 1e6).round() / 1e6;
    if rounded.is_finite() { rounded + 0.0 } else { value }
}

/// The name and the arguments of the call that starts in this part of the source.
fn head(text: &str, part: Range<usize>) -> Option<Range<usize>> {
    let tokens = lex(&text[part.clone()], FileId(0)).tokens;
    let name = tokens.iter().find(|(token, _)| matches!(token, Token::Ident(_)))?;
    let mut depth = 0;
    for (token, span) in &tokens {
        match token {
            Token::Punct("(") => depth += 1,
            Token::Punct(")") => depth -= 1,
            _ => continue,
        }
        if depth == 0 {
            let head = part.start + bytes(name.1).start..part.start + bytes(*span).end;
            return (head.start < head.end).then_some(head);
        }
    }
    None
}

fn corners(bounds: &Bounds) -> [Point3; 8] {
    [0, 1, 2, 3, 4, 5, 6, 7]
        .map(|corner| [0, 1, 2].map(|axis| if corner >> axis & 1 == 1 { bounds.max[axis] } else { bounds.min[axis] }))
}
