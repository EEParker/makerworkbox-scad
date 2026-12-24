//! `sketch()`: outlines from points, lines, arcs and circles that constraints hold in place.
//!
//! The calls inside a sketch are collected before any of them is looked at, so they can refer to
//! each other in any order, and may come from loops and modules.

use crate::curve::{Curve, cross, distance, orient};
use crate::interpreter::{ArgValue, EvalResult, Interpreter};
use crate::message::{Message, MessageKind};
use crate::modules::{MODULE_NAMES, is_true};
use crate::program::Program;
use crate::value::Value;
use rustc_hash::{FxHashMap, FxHashSet};
use scad_syntax::{Span, Symbol};
use sketch_solver::{
    Along, Constraint, Coordinate, Dependency, Entity, EntityId, EntityKind, ModelError, Orientation, Pair, Sketch,
    Solution, SolveError, SolveOptions, Source, Status,
};
use std::collections::{BTreeMap, BTreeSet};

const MAX_PARAMETERS: usize = 5;

/// The modules that exist only inside `sketch()`, with their parameters.
#[rustfmt::skip]
const SKETCH_MODULES: [(&str, [&str; MAX_PARAMETERS]); 19] = [
    ("point", ["name", "at", "fixed", "", ""]),
    ("line", ["name", "from", "to", "construction", ""]),
    ("arc", ["name", "center", "from", "to", "construction"]),
    ("circle", ["name", "center", "r", "construction", ""]),
    ("fix", ["name", "at", "", "", ""]),
    ("coincident", ["a", "b", "", "", ""]),
    ("on", ["point", "curve", "", "", ""]),
    ("horizontal", ["a", "b", "", "", ""]),
    ("vertical", ["a", "b", "", "", ""]),
    ("parallel", ["a", "b", "", "", ""]),
    ("perpendicular", ["a", "b", "", "", ""]),
    ("tangent", ["a", "b", "", "", ""]),
    ("equal", ["a", "b", "", "", ""]),
    ("midpoint", ["point", "line", "", "", ""]),
    ("symmetric", ["a", "b", "about", "", ""]),
    ("distance", ["a", "b", "value", "", ""]),
    ("angle", ["a", "b", "degrees", "", ""]),
    ("radius", ["name", "value", "", "", ""]),
    ("diameter", ["name", "value", "", "", ""]),
];

/// The time to solve a sketch grows with the cube of this number. With all of them connected it
/// takes about half a second.
const MAX_UNKNOWNS: usize = 300;
/// Far more than a sketch with so many unknowns needs.
const MAX_CALLS: usize = 2000;
/// The solver starts again from other places up to ten times, so this limits how long it tries to
/// solve a contradiction. A higher limit does not find more solutions.
const MAX_ITERATIONS: u32 = 20;
/// Outlines closer to each other than this share of the size of the sketch touch.
const TOUCHING: f64 = 1e-8;
/// Solved sketches that are kept for when they are drawn again.
const MAX_REMEMBERED: usize = 100;
/// Names that a message lists before it only counts them.
const MAX_LISTED: usize = 4;

pub fn sketch_module_names() -> impl Iterator<Item = &'static str> {
    SKETCH_MODULES.iter().map(|(name, _)| *name)
}

pub(crate) fn is_sketch_module(name: &str) -> bool {
    sketch_module_names().any(|known| known == name)
}

/// A call inside a sketch.
#[derive(PartialEq)]
struct Call {
    name: &'static str,
    values: [Value; MAX_PARAMETERS],
    span: Span,
}

/// The sketch that is being evaluated.
#[derive(Default, PartialEq)]
pub(crate) struct Recording {
    calls: Vec<Call>,
    /// Something that does not belong into a sketch was reported already.
    failed: bool,
}

impl Interpreter<'_> {
    /// Takes note of a call inside a sketch.
    pub(crate) fn sketch_call(&mut self, name: Symbol, args: &[ArgValue], span: Span) {
        let name = name.as_str();
        if let Some((_, parameters)) = SKETCH_MODULES.iter().find(|(known, _)| *known == name) {
            let positional = parameters.iter().filter(|parameter| !parameter.is_empty()).count();
            let values = self.bind_builtin(args, *parameters, positional, span);
            let calls = &mut self.sketch.get_or_insert_default().calls;
            // One too many is enough to refuse the sketch.
            if calls.len() <= MAX_CALLS {
                calls.push(Call { name, values, span });
            }
        } else if MODULE_NAMES.contains(&name) {
            let text =
                format!("{name}() does not work inside sketch(), only points, lines, arcs, circles and constraints");
            self.message(MessageKind::Error, text, Some(span));
            self.sketch.get_or_insert_default().failed = true;
        } else {
            self.warn(format!("Ignoring unknown module '{name}'"), span);
        }
    }

    /// The outlines of a sketch. There are none if something is wrong with it.
    pub(crate) fn solve_sketch(&mut self, sketch: Recording, span: Span) -> EvalResult<Vec<Vec<Curve>>> {
        // Parts are often drawn several times.
        if let Some((_, outlines)) = self.solved_sketches.iter().find(|(known, _)| *known == sketch) {
            return Ok(outlines.clone());
        }
        let mut drawing = Drawing::new(&sketch.calls, self.program);
        drawing.read(span);
        let has_errors = |messages: &[Message]| messages.iter().any(|message| message.kind == MessageKind::Error);
        let mut outlines = None;
        if !sketch.failed && !has_errors(&drawing.messages) {
            let options = SolveOptions {
                max_iterations: MAX_ITERATIONS,
                interrupt: Some(self.cancelled),
                ..SolveOptions::default()
            };
            match drawing.model.solve_with(&options) {
                Ok(solution) => outlines = drawing.judge(&solution).and_then(|()| drawing.outlines(&solution)),
                Err(SolveError::Interrupted | SolveError::TooManyUnknowns { .. }) => return self.stop_cancelled(),
            }
        }
        let outlines = outlines.unwrap_or_default();
        let mut messages = drawing.messages;
        if messages.is_empty() && !sketch.failed {
            if self.solved_sketches.len() == MAX_REMEMBERED {
                self.solved_sketches.pop_front();
            }
            self.solved_sketches.push_back((sketch, outlines.clone()));
        }
        // Points were looked at first, then lines, then constraints.
        messages.sort_by_key(|message| message.span.map(|span| (span.file, span.start)));
        for Message { kind, text, span } in messages {
            self.message(kind, text, span);
        }
        Ok(outlines)
    }
}

/// A sketch as the solver sees it, and where its parts come from.
struct Drawing<'a> {
    calls: &'a [Call],
    program: &'a Program,
    model: Sketch,
    /// What the names stand for and the calls that gave them. Nothing if such a call has an error,
    /// which is reported only once.
    names: FxHashMap<&'a str, (Option<EntityId>, usize)>,
    /// What the entities of the model are called and the calls that made them, in the same order.
    entities: Vec<(EntityId, String, usize)>,
    /// The constraints in the order of the calls that made them. The model gets the same order.
    constraints: Vec<(Constraint, usize)>,
    /// For each entity itself, or the first of the points that are joined to it.
    joined: Vec<EntityId>,
    messages: Vec<Message>,
}

/// A line, arc or circle of an outline.
struct Edge {
    entity: EntityId,
    curve: Curve,
    /// Nothing for a circle.
    ends: Option<[EntityId; 2]>,
}

impl<'a> Drawing<'a> {
    fn new(calls: &'a [Call], program: &'a Program) -> Self {
        Self {
            calls,
            program,
            model: Sketch::new(),
            names: FxHashMap::default(),
            entities: Vec::new(),
            constraints: Vec::new(),
            joined: Vec::new(),
            messages: Vec::new(),
        }
    }

    // --- Messages ---

    fn warn(&mut self, text: String, call: usize) {
        self.messages.push(Message { kind: MessageKind::Warning, text, span: Some(self.calls[call].span) });
    }

    /// Reports an error, which leaves the sketch without a result.
    fn error(&mut self, text: String, call: usize) {
        self.messages.push(Message { kind: MessageKind::Error, text, span: Some(self.calls[call].span) });
    }

    fn fail<T>(&mut self, text: String, call: usize) -> Option<T> {
        self.error(text, call);
        None
    }

    fn line_number(&self, call: usize) -> String {
        format!("line {}", self.program.location(self.calls[call].span).1)
    }

    fn label(&self, entity: EntityId) -> &str {
        &self.entities[entity.index()].1
    }

    fn call_of(&self, entity: EntityId) -> usize {
        self.entities[entity.index()].2
    }

    /// A constraint as it is written in the source.
    fn describe(&self, call: usize) -> String {
        let Call { name, values, .. } = &self.calls[call];
        if *name == "point" {
            return format!("the fixed point {}", values[0]);
        }
        let values: Vec<String> = values.iter().filter(|value| !value.is_undef()).map(Value::to_string).collect();
        format!("{name}({})", values.join(", "))
    }

    // --- Reading the calls ---

    /// Builds the model.
    fn read(&mut self, sketch: Span) {
        let calls = self.calls;
        if calls.len() > MAX_CALLS {
            return self.refuse(&format!("more than {MAX_CALLS} calls"), sketch);
        }
        let is_point = |call: &Call| call.name == "point";
        let is_curve = |call: &Call| ["line", "arc", "circle"].contains(&call.name);
        let named = (0..calls.len()).filter(|index| is_point(&calls[*index]) || is_curve(&calls[*index]));
        let named: Vec<_> = named.filter_map(|index| Some((index, self.name(index)?))).collect();
        // Lines refer to points, and constraints to everything.
        let (points, mut waiting): (Vec<_>, Vec<_>) =
            named.into_iter().partition(|(index, _)| is_point(&calls[*index]));
        points.into_iter().for_each(|(index, name)| self.add(index, name));
        while !waiting.is_empty() {
            let missing: FxHashSet<&str> = waiting.iter().map(|(_, name)| *name).collect();
            let refers = |value: &Value| {
                value.str().and_then(|place| place.split('.').next()).is_some_and(|curve| missing.contains(curve))
            };
            let points = |call: &'a Call| match call.name {
                "circle" => &call.values[1..2],
                "line" => &call.values[1..3],
                _ => &call.values[1..4],
            };
            let (later, now): (Vec<_>, Vec<_>) =
                waiting.into_iter().partition(|(index, _)| points(&calls[*index]).iter().any(refers));
            if now.is_empty() {
                let (index, name) = later[0];
                let text = format!(
                    "The ends of \"{name}\" are not known, because lines or arcs refer to each other in a circle"
                );
                return self.error(text, index);
            }
            now.into_iter().for_each(|(index, name)| self.add(index, name));
            waiting = later;
        }
        let count = |entity: &Entity| match entity.kind() {
            EntityKind::Point => 2,
            EntityKind::Circle => 1,
            EntityKind::Line | EntityKind::Arc => 0,
        };
        let unknowns: usize = self.model.entities().iter().map(count).sum();
        if unknowns > MAX_UNKNOWNS {
            let what = format!("{unknowns} coordinates and radii to find. The limit is {MAX_UNKNOWNS}");
            return self.refuse(&what, sketch);
        }
        for (index, _) in calls.iter().enumerate().filter(|(_, call)| !is_point(call) && !is_curve(call)) {
            if let Some(constraint) = self.constraint(index) {
                self.constraints.push((constraint, index));
            }
        }
        // Points that are fixed where they are drawn were found first.
        self.constraints.sort_by_key(|(_, call)| *call);
        self.join();
        for (constraint, call) in std::mem::take(&mut self.constraints) {
            let constraint = self.facing(constraint);
            match self.model.add(constraint.clone()) {
                Ok(_) => self.constraints.push((constraint, call)),
                Err(error) => self.reject(&error, call),
            }
        }
    }

    fn refuse(&mut self, what: &str, sketch: Span) {
        let text = format!("The sketch is too large, with {what}. Divide it into several sketches");
        self.messages.push(Message { kind: MessageKind::Error, text, span: Some(sketch) });
    }

    /// Takes note of the name that a call gives to a point, line, arc or circle.
    fn name(&mut self, index: usize) -> Option<&'a str> {
        let Call { name: module, values, .. } = &self.calls[index];
        let Some(name) = values[0].str() else {
            let text =
                format!("Inside sketch(), {module}() starts with a name in quotes, such as {module}(\"a\", ...)");
            return self.fail(text, index);
        };
        if name.contains('.') {
            return self.fail(format!("The name \"{name}\" must not contain a dot"), index);
        }
        if let Some((_, other)) = self.names.get(name) {
            let text = format!("The name \"{name}\" is already used in {}", self.line_number(*other));
            return self.fail(text, index);
        }
        self.names.insert(name, (None, index));
        Some(name)
    }

    /// Adds the point, line, arc or circle of a call to the model.
    fn add(&mut self, index: usize, name: &'a str) {
        let entity = self.entity(index, name);
        self.names.insert(name, (entity, index));
    }

    fn entity(&mut self, index: usize, name: &str) -> Option<EntityId> {
        let call = &self.calls[index];
        let [_, a, b, c, d] = &call.values;
        let (entity, construction) = match call.name {
            "point" => {
                let Some(at) = coordinates(a) else {
                    return self.fail(format!("point(\"{name}\") needs coordinates such as [10, 20], not {a}"), index);
                };
                let point = self.point(at, name.to_owned(), index)?;
                if is_true(b) {
                    self.constraints.push((Constraint::Fix { entity: point, at: None }, index));
                }
                return Some(point);
            }
            "line" => {
                let from = self.place(a, name, "start", index);
                let to = self.place(b, name, "end", index);
                (self.model.line(from?, to?), c)
            }
            "arc" => {
                let center = self.place(a, name, "center", index);
                let from = self.place(b, name, "start", index);
                let to = self.place(c, name, "end", index);
                (self.model.arc(center?, from?, to?, false), d)
            }
            _ => {
                let center = self.place(a, name, "center", index);
                let radius = if b.is_undef() { None } else { Some(self.size(b, f64::INFINITY, index)?) };
                (self.model.circle(center?, radius), c)
            }
        };
        let entity = entity.map_err(|error| self.reject(&error, index)).ok()?;
        self.entities.push((entity, name.to_owned(), index));
        self.model.set_construction(entity, is_true(construction)).ok()?;
        Some(entity)
    }

    fn point(&mut self, at: [f64; 2], label: String, index: usize) -> Option<EntityId> {
        let point = self.model.point(Some(at)).ok()?;
        self.entities.push((point, label, index));
        Some(point)
    }

    /// An end or the centre of a curve: the name of a point, or the coordinates of a new one.
    fn place(&mut self, value: &Value, curve: &str, role: &str, index: usize) -> Option<EntityId> {
        if let Some(at) = coordinates(value) {
            return self.point(at, format!("{curve}.{role}"), index);
        }
        if value.str().is_none() {
            let module = self.calls[index].name;
            let text =
                format!("{module}(\"{curve}\") needs the {role} as the name of a point or as [x, y], not {value}");
            return self.fail(text, index);
        }
        self.find(value, index)
    }

    /// What a name stands for.
    fn find(&mut self, value: &Value, index: usize) -> Option<EntityId> {
        let Some(name) = value.str() else {
            let module = self.calls[index].name;
            return self.fail(format!("{module}() needs a name in quotes, not {value}"), index);
        };
        if let Some((entity, _)) = self.names.get(name) {
            return *entity;
        }
        let part = name.rsplit_once('.').and_then(|(curve, part)| Some((self.names.get(curve)?.0, part)));
        if let Some((curve, part)) = part {
            let point = match (self.model.entity(curve?)?, part) {
                (Entity::Line { start, .. } | Entity::Arc { start, .. }, "start") => Some(*start),
                (Entity::Line { end, .. } | Entity::Arc { end, .. }, "end") => Some(*end),
                (Entity::Arc { center, .. } | Entity::Circle { center, .. }, "center") => Some(*center),
                _ => None,
            };
            if point.is_some() {
                return point;
            }
        }
        self.fail(format!("There is no \"{name}\" in this sketch"), index)
    }

    fn size(&mut self, value: &Value, below: f64, index: usize) -> Option<f64> {
        let size = value.finite().filter(|size| *size > 0.0 && *size < below);
        if size.is_none() {
            let module = self.calls[index].name;
            let limit = if below.is_finite() { format!(" and below {below}") } else { String::new() };
            return self.fail(format!("{module}() needs a number above 0{limit}, not {value}"), index);
        }
        size
    }

    fn constraint(&mut self, index: usize) -> Option<Constraint> {
        let call = &self.calls[index];
        let values = &call.values;
        let is_single = match call.name {
            "fix" | "radius" | "diameter" => true,
            "horizontal" | "vertical" => values[1].is_undef(),
            _ => false,
        };
        // Everything that is wrong with a call is reported at once.
        let a = self.find(&values[0], index);
        let b = if is_single { a } else { self.find(&values[1], index) };
        let value = match call.name {
            "distance" => self.size(&values[2], f64::INFINITY, index)?,
            "angle" => self.size(&values[2], 180.0, index)?,
            "radius" | "diameter" => self.size(&values[1], f64::INFINITY, index)?,
            _ => 0.0,
        };
        let (a, b) = (a?, b?);
        let pair = if is_single { Pair::Line(a) } else { Pair::Points(a, b) };
        Some(match call.name {
            "fix" => {
                let at = coordinates(&values[1]);
                if at.is_none() && !values[1].is_undef() {
                    return self.fail(format!("fix() needs coordinates such as [10, 20], not {}", values[1]), index);
                }
                Constraint::Fix { entity: a, at }
            }
            "coincident" => Constraint::Coincident(a, b),
            "on" => Constraint::On { point: a, curve: b },
            "horizontal" => Constraint::Horizontal(pair),
            "vertical" => Constraint::Vertical(pair),
            "parallel" => Constraint::Parallel(a, b),
            "perpendicular" => Constraint::Perpendicular(a, b),
            "tangent" => Constraint::Tangent(a, b),
            "equal" => Constraint::Equal(a, b),
            "midpoint" => Constraint::Midpoint { point: a, line: b },
            "symmetric" => Constraint::Symmetric { a, b, about: self.find(&values[2], index)? },
            "distance" => {
                // The solver wants the point before the line.
                let kinds = [a, b].map(|entity| self.model.entity(entity).map(Entity::kind));
                let is_swapped = kinds == [Some(EntityKind::Line), Some(EntityKind::Point)];
                let (a, b) = if is_swapped { (b, a) } else { (a, b) };
                Constraint::Distance { a, b, value, along: Along::Direct }
            }
            "angle" => Constraint::Angle { from: a, to: b, degrees: value },
            "radius" => Constraint::Radius { curve: a, value },
            _ => Constraint::Diameter { curve: a, value },
        })
    }

    /// Explains why the model does not accept a call.
    fn reject(&mut self, error: &ModelError, index: usize) {
        let Call { name: module, values, .. } = &self.calls[index];
        // The arguments of a line, arc or circle come after its name.
        let given = |argument: usize| &values[argument + usize::from(["line", "arc", "circle"].contains(module))];
        let text = match error {
            ModelError::WrongKind { argument, found, expected } => {
                let kinds: Vec<&str> = expected.iter().map(|kind| with_article(*kind)).collect();
                format!(
                    "{module}() needs {} here, but {} is {}",
                    any_of(&kinds),
                    given(*argument),
                    with_article(*found)
                )
            }
            ModelError::SameEntity { argument } => {
                format!("{module}() needs two different things, not {} twice", given(*argument))
            }
            ModelError::NothingToFixAt => {
                format!("Only a point can be fixed at coordinates, but {} is a line", values[0])
            }
            ModelError::UnknownEntity(_) | ModelError::BadValue { .. } => format!("{module}(): {error}"),
        };
        self.error(text, index)
    }

    /// Finds out which points are the same.
    fn join(&mut self) {
        self.joined = self.entities.iter().map(|(entity, ..)| *entity).collect();
        for (constraint, _) in &self.constraints {
            if let Constraint::Coincident(a, b) = constraint {
                let (a, b) = (self.joined[a.index()], self.joined[b.index()]);
                let (first, second) = (a.min(b), a.max(b));
                self.joined.iter_mut().filter(|entity| **entity == second).for_each(|entity| *entity = first);
            }
        }
    }

    /// Gives an angle the sign and direction that the drawing shows. The solver measures from the
    /// direction of one line to that of the other. People mean the corner between them.
    fn facing(&self, constraint: Constraint) -> Constraint {
        let Constraint::Angle { from, to, degrees } = constraint else { return constraint };
        let ends = |line: EntityId| match self.model.entity(line)? {
            Entity::Line { start, end } => Some([*start, *end]),
            _ => None,
        };
        let (Some(a), Some(b)) = (ends(from), ends(to)) else { return constraint };
        let same = |a: EntityId, b: EntityId| self.joined[a.index()] == self.joined[b.index()];
        let corner = [(0, 0), (0, 1), (1, 0), (1, 1)].into_iter().find(|(i, j)| same(a[*i], b[*j]));
        let (i, j) = corner.unwrap_or_default();
        let direction = |line: [EntityId; 2], start: usize| {
            let [p, q] = [line[start], line[1 - start]].map(|point| match self.model.entity(point) {
                Some(Entity::Point { guess: Some(at) }) => *at,
                _ => [0.0; 2],
            });
            [q[0] - p[0], q[1] - p[1]]
        };
        let turn = if cross(direction(a, i), direction(b, j)) < 0.0 { -degrees } else { degrees };
        // One of the lines runs towards the corner and the other away from it.
        Constraint::Angle { from, to, degrees: if i == j { turn } else { turn + 180.0 } }
    }

    // --- Judging the solution ---

    /// Reports what is wrong with a solution. Nothing is returned if it cannot be used.
    fn judge(&mut self, solution: &Solution) -> Option<()> {
        for (call, others) in self.blamed(&solution.conflicts) {
            let text = match self.list(&others) {
                Some(others) => format!("{} contradicts {others}", self.describe(call)),
                None => format!("{} is not possible", self.describe(call)),
            };
            self.error(text, call);
        }
        if !solution.conflicts.is_empty() {
            return None;
        }
        if solution.status == Status::NotConverged {
            let calls = solution.unmet.iter().filter_map(|(source, _)| match source {
                Source::Constraint(constraint) => Some(self.constraints[constraint.index()].1),
                Source::Arc(_) => None,
            });
            let call = calls.max().unwrap_or_default();
            let text = format!(
                "No solution was found in which {} holds. Draw the sketch closer to its final shape, or check its sizes",
                self.describe(call)
            );
            return self.fail(text, call);
        }
        self.jumps(solution)?;
        for (call, others) in self.blamed(&solution.redundant) {
            let text = match self.list(&others) {
                Some(others) => format!("{} repeats something that follows from {others}", self.describe(call)),
                None => format!("{} is always true", self.describe(call)),
            };
            self.warn(text, call);
        }
        self.freedom(solution);
        Some(())
    }

    /// For each set of constraints that do not go together, the last call and the others. The
    /// solver may blame the equation of an arc, which nobody wrote.
    fn blamed(&self, dependencies: &[Dependency]) -> BTreeMap<usize, BTreeSet<usize>> {
        let mut blamed: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for Dependency { source, with } in dependencies {
            let mut arc = 0;
            let calls = with.iter().chain([source]).filter_map(|source| match source {
                Source::Constraint(constraint) => Some(self.constraints[constraint.index()].1),
                Source::Arc(entity) => {
                    arc = self.call_of(*entity);
                    None
                }
            });
            let mut calls: BTreeSet<usize> = calls.collect();
            blamed.entry(calls.pop_last().unwrap_or(arc)).or_default().append(&mut calls);
        }
        blamed
    }

    /// The constraints of some calls with their lines, or nothing if there are none.
    fn list(&self, calls: &BTreeSet<usize>) -> Option<String> {
        let items = calls.iter().map(|call| format!("{} ({})", self.describe(*call), self.line_number(*call)));
        (!calls.is_empty()).then(|| shortened(items.collect()))
    }

    /// Reports a part that is on another side than drawn. What is next to it often is too, so one
    /// is enough.
    fn jumps(&mut self, solution: &Solution) -> Option<()> {
        let is_wrong = |jump: &&Orientation| matches!(jump, Orientation::RadiusSign(_) | Orientation::AngleBranch(_));
        let wrong = solution.flipped.iter().find(is_wrong);
        let Some(jump) = wrong.or(solution.flipped.first()) else { return Some(()) };
        let (what, call) = match jump {
            Orientation::ArcSweep(entity) | Orientation::RadiusSign(entity) => {
                (format!("\"{}\"", self.label(*entity)), self.call_of(*entity))
            }
            Orientation::AngleBranch(constraint) | Orientation::TangentSide(constraint) => {
                let call = self.constraints[constraint.index()].1;
                (self.describe(call), call)
            }
            Orientation::Corner { lines: [a, b], .. } => {
                let text = format!("The corner of \"{}\" and \"{}\"", self.label(*a), self.label(*b));
                (text, self.call_of(*a).max(self.call_of(*b)))
            }
        };
        let text = format!("{what} came out on another side than drawn. Draw the sketch closer to its final shape");
        if wrong.is_some() {
            return self.fail(text, call);
        }
        self.warn(text, call);
        Some(())
    }

    /// Reports what can still move.
    fn freedom(&mut self, solution: &Solution) {
        if solution.dof == 0 {
            return;
        }
        let mut free: BTreeMap<EntityId, [bool; 3]> = BTreeMap::new();
        for coordinate in &solution.free {
            let directions = free.entry(self.joined[coordinate.entity.index()]).or_default();
            directions[match coordinate.coordinate {
                Coordinate::X => 0,
                Coordinate::Y => 1,
                Coordinate::Radius => 2,
            }] = true;
        }
        let describe = |(entity, directions): (&EntityId, &[bool; 3])| {
            let name = self.label(*entity);
            match directions {
                [.., true] => format!("the radius of \"{name}\""),
                [true, false, _] => format!("\"{name}\" (left and right)"),
                [false, true, _] => format!("\"{name}\" (up and down)"),
                _ => format!("\"{name}\""),
            }
        };
        let what = if solution.dof == 1 { "dimension or constraint" } else { "dimensions or constraints" };
        let mut text = format!("The sketch lacks {} {what}. Free to move: ", solution.dof);
        text.push_str(&shortened(free.iter().map(describe).collect()));
        if !self.constraints.iter().any(|(constraint, _)| matches!(constraint, Constraint::Fix { .. })) {
            text.push_str(". Nothing holds the sketch in place, so fix a point first");
        }
        let call = free.keys().next().map_or(0, |entity| self.call_of(*entity));
        self.warn(text, call);
    }

    // --- Outlines ---

    fn outlines(&mut self, solution: &Solution) -> Option<Vec<Vec<Curve>>> {
        let tolerance = TOUCHING * solution.size;
        let edges = self.edges(solution);
        for Edge { entity, curve, ends } in &edges {
            let is_closed = ends.is_some() && distance(curve.from(), curve.to()) <= tolerance;
            if matches!(curve, Curve::Arc { .. }) && is_closed {
                let text = "An arc needs two different ends. Use circle() for a full circle";
                return self.fail(text.into(), self.call_of(*entity));
            }
            let (length, what) = match curve {
                Curve::Line { from, to } => (distance(*from, *to), "length"),
                Curve::Arc { radius, .. } => (*radius, "radius"),
            };
            if length <= tolerance {
                return self.fail(format!("\"{}\" has no {what}", self.label(*entity)), self.call_of(*entity));
            }
        }
        let mut meeting: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
        for (index, edge) in edges.iter().enumerate() {
            edge.ends.iter().flatten().for_each(|end| meeting.entry(*end).or_default().push(index));
        }
        if let Some((point, crowd)) = meeting.iter().find(|(_, edges)| edges.len() > 2) {
            let text = format!(
                "{} lines or arcs meet at \"{}\". Only two can belong to the outline, so give the others construction = true",
                crowd.len(),
                self.label(*point)
            );
            let last = crowd.iter().map(|edge| self.call_of(edges[*edge].entity)).max();
            return self.fail(text, last.unwrap_or_default());
        }
        let open: Vec<_> = meeting.iter().filter(|(_, edges)| edges.len() == 1).collect();
        if let Some((_, first)) = open.first() {
            let names = open.iter().map(|(point, _)| format!("\"{}\"", self.label(**point))).collect();
            let text = format!(
                "The outline is open at {}. Join lines and arcs by a common point or by coincident()",
                shortened(names)
            );
            return self.fail(text, self.call_of(edges[first[0]].entity));
        }
        for (index, edge) in edges.iter().enumerate() {
            for other in &edges[..index] {
                let ends = |edge: &Edge| edge.ends.iter().flatten().copied().collect::<Vec<_>>();
                let shared = ends(edge).into_iter().filter(|end| ends(other).contains(end));
                let joints: Vec<_> = shared.filter_map(|end| solution.point(end)).collect();
                if edge.curve.collides(&other.curve, &joints, tolerance) {
                    let [a, b] = [other, edge].map(|edge| self.label(edge.entity));
                    let text = format!(
                        "\"{a}\" and \"{b}\" touch or cross. Outlines may only meet where their ends are joined"
                    );
                    return self.fail(text, self.call_of(edge.entity).max(self.call_of(other.entity)));
                }
            }
        }
        let mut outlines = follow(&edges, &meeting);
        if outlines.is_empty() && !self.entities.is_empty() {
            self.warn("The sketch has no outline, so nothing is drawn".into(), self.entities[0].2);
        }
        orient(&mut outlines);
        Some(outlines)
    }

    /// The solved lines, arcs and circles that belong to the outline.
    fn edges(&self, solution: &Solution) -> Vec<Edge> {
        // Joined points can differ by a rounding error.
        let at = |point: EntityId| solution.point(self.joined[point.index()]).unwrap_or_default();
        let entities = self.entities.iter().map(|(entity, ..)| *entity);
        let edge = |entity: EntityId| {
            let radius = solution.radius(entity).unwrap_or_default();
            let (curve, ends) = match *self.model.entity(entity)? {
                Entity::Point { .. } => return None,
                Entity::Line { start, end } => (Curve::Line { from: at(start), to: at(end) }, Some([start, end])),
                Entity::Arc { center, start, end, clockwise } => {
                    let curve = Curve::Arc { from: at(start), to: at(end), center: at(center), radius, clockwise };
                    (curve, Some([start, end]))
                }
                Entity::Circle { center, .. } => {
                    let center = at(center);
                    let start = [center[0] + radius, center[1]];
                    (Curve::Arc { from: start, to: start, center, radius, clockwise: false }, None)
                }
            };
            let ends = ends.map(|ends| ends.map(|end| self.joined[end.index()]));
            Some(Edge { entity, curve, ends })
        };
        entities.filter(|entity| !self.model.is_construction(*entity)).filter_map(edge).collect()
    }
}

/// Puts edges that are joined in pairs one after the other.
fn follow(edges: &[Edge], meeting: &BTreeMap<EntityId, Vec<usize>>) -> Vec<Vec<Curve>> {
    let mut is_used = vec![false; edges.len()];
    let mut outlines = Vec::new();
    for first in 0..edges.len() {
        let mut outline = Vec::new();
        let mut next = Some(first);
        let mut end = edges[first].ends.map(|[start, _]| start);
        while let Some(index) = next.filter(|index| !std::mem::replace(&mut is_used[*index], true)) {
            let Edge { curve, ends, .. } = &edges[index];
            let is_forward = ends.is_none_or(|[start, _]| Some(start) == end);
            outline.push(if is_forward { *curve } else { curve.reversed() });
            end = ends.map(|[start, stop]| if is_forward { stop } else { start });
            next = end.and_then(|end| meeting[&end].iter().copied().find(|index| !is_used[*index]));
        }
        if !outline.is_empty() {
            outlines.push(outline);
        }
    }
    outlines
}

fn coordinates(value: &Value) -> Option<[f64; 2]> {
    value.vector::<2>().filter(|point| point.iter().all(|x| x.is_finite()))
}

fn with_article(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Point => "a point",
        EntityKind::Line => "a line",
        EntityKind::Arc => "an arc",
        EntityKind::Circle => "a circle",
    }
}

/// `a, b or c`
fn any_of(items: &[&str]) -> String {
    match items.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// `a, b and c`, or `a, b, c, d and 5 more`.
fn shortened(mut items: Vec<String>) -> String {
    if items.len() > MAX_LISTED + 1 {
        let more = items.len() - MAX_LISTED;
        items.truncate(MAX_LISTED);
        items.push(format!("{more} more"));
    }
    match items.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => items.concat(),
    }
}
