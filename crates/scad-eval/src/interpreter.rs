//! Expression evaluation, scoping and function calls. Module calls are in `modules.rs`.

use crate::builtins::{self, Builtin};
use crate::curve::Curve;
use crate::files::FileSource;
use crate::memo::{Memo, Read};
use crate::message::{Message, MessageKind};
use crate::node::{Fragments, Node, TextParams};
use crate::program::Program;
use crate::scope::Scope;
use crate::sketch::Recording;
use crate::value::{Closure, MAX_RANGE_STEPS, Range, Value, binary};
use scad_syntax::ast::{Arg, BinaryOp, Expr, ExprKind, Lambda, Param, UnaryOp};
use scad_syntax::{Severity, Span, Symbol};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::sync::Arc;

/// How often, in evaluated calls, to ask whether the run was cancelled.
const CANCEL_INTERVAL: u32 = 1024;
/// Tail calls do not use the stack, so runaway recursion has to be counted.
const MAX_TAIL_CALLS: usize = 1_000_000;
/// Lines that describe where an error happened.
const MAX_TRACE: usize = 12;
const MAX_LOOP_ITERATIONS: u32 = 1_000_000;

/// The camera, exposed to programs as `$vpr`, `$vpt`, `$vpd` and `$vpf`.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub rotation: [f64; 3],
    pub translation: [f64; 3],
    pub distance: f64,
    pub field_of_view: f64,
}

impl Default for View {
    fn default() -> Self {
        Self { rotation: [55.0, 0.0, 25.0], translation: [0.0; 3], distance: 140.0, field_of_view: 22.5 }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// `$t`
    pub time: f64,
    /// `$preview`
    pub preview: bool,
    pub view: View,
    /// Deepest nesting of function and module calls. Choose it to fit the thread's stack.
    pub max_depth: usize,
}

impl Default for Options {
    fn default() -> Self {
        // WebAssembly runs on the small stack of the JavaScript thread.
        let max_depth = if cfg!(target_arch = "wasm32") { 1100 } else { 20_000 };
        Self { time: 0.0, preview: true, view: View::default(), max_depth }
    }
}

/// Extents of rendered text, as returned by `textmetrics()`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextMetrics {
    pub position: [f64; 2],
    pub size: [f64; 2],
    pub ascent: f64,
    pub descent: f64,
    pub offset: [f64; 2],
    pub advance: [f64; 2],
}

/// Font properties, as returned by `fontmetrics()`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontMetrics {
    pub nominal_ascent: f64,
    pub nominal_descent: f64,
    pub max_ascent: f64,
    pub max_descent: f64,
    pub interline: f64,
    pub family: String,
    pub style: String,
}

/// Measures text for `textmetrics()` and `fontmetrics()`.
pub trait TextMeasurer {
    fn text_metrics(&self, text: &TextParams) -> TextMetrics;
    fn font_metrics(&self, font: &str, size: f64) -> FontMetrics;
}

pub struct Evaluation {
    /// A group with the top-level objects as children.
    pub root: Node,
    pub messages: Vec<Message>,
    /// A failed assertion or a cancelled run; `root` holds what was built until then.
    pub aborted: bool,
}

/// Runs a program. `cancelled` is polled during evaluation.
pub fn evaluate(
    program: &Program,
    files: &dyn FileSource,
    measurer: &dyn TextMeasurer,
    options: &Options,
    cancelled: &dyn Fn() -> bool,
) -> Evaluation {
    let messages = program.diagnostics.iter().map(|d| Message {
        kind: if d.severity == Severity::Error { MessageKind::Error } else { MessageKind::Warning },
        text: d.message.clone(),
        span: Some(d.span),
    });
    let mut interpreter = Interpreter {
        program,
        files,
        measurer,
        options,
        cancelled,
        messages: messages.collect(),
        specials: Vec::new(),
        module_names: Vec::new(),
        sketch: None,
        solved_sketches: VecDeque::new(),
        unit_scopes: vec![None; program.units.len()],
        reads: Vec::new(),
        reader: None,
        loading: 0,
        memo: Memo::default(),
        impure: 0,
        steps: 0,
        captured: Vec::new(),
        depth: 0,
        trace_left: MAX_TRACE,
        calls: 0,
        random: builtins::Random::unseeded(),
    };
    let mut root = Node::default();
    let has_errors = program.diagnostics.iter().any(|d| d.severity == Severity::Error);
    let aborted = has_errors || interpreter.run(&mut root.children).is_err();
    for scope in interpreter.captured.iter().filter_map(Weak::upgrade) {
        scope.clear();
    }
    Evaluation { root, messages: interpreter.messages, aborted }
}

/// Evaluation stops: an assertion failed, recursion was too deep, or the run was cancelled.
/// The reason is already in the messages.
pub(crate) struct Halt;
pub(crate) type EvalResult<T> = Result<T, Halt>;

/// An evaluated argument.
pub(crate) struct ArgValue {
    pub name: Option<Symbol>,
    pub value: Value,
}

pub(crate) struct Interpreter<'a> {
    pub program: &'a Program,
    pub files: &'a dyn FileSource,
    pub measurer: &'a dyn TextMeasurer,
    pub options: &'a Options,
    pub cancelled: &'a dyn Fn() -> bool,
    messages: Vec<Message>,
    /// `$` variables, innermost last.
    specials: Vec<(Symbol, Value)>,
    /// Names of the user modules being instantiated.
    pub module_names: Vec<Symbol>,
    /// Set while the children of `sketch()` are evaluated.
    pub sketch: Option<Recording>,
    /// Sketches without messages, and their outlines.
    pub solved_sketches: VecDeque<(Recording, Vec<Vec<Curve>>)>,
    unit_scopes: Vec<Option<Rc<Scope>>>,
    /// The special variables that were read from callers since `reader` began.
    reads: Vec<Read>,
    reader: Option<Reader>,
    /// Files whose variables are being evaluated.
    loading: usize,
    pub memo: Memo,
    /// Counts what makes the result of a call depend on more than its arguments and variables.
    pub impure: usize,
    /// Counts evaluated expressions.
    steps: u64,
    captured: Vec<Weak<Scope>>,
    depth: usize,
    /// Trace lines that may still follow the error that ended the run.
    trace_left: usize,
    calls: u32,
    pub random: builtins::Random,
}

/// Something of which the reads of special variables are noted.
#[derive(Clone, Copy)]
struct Reader {
    /// Special variables up to here belong to its callers.
    floor: usize,
    /// Its first item in `reads`.
    start: usize,
}

/// A function body in tail position either produced a value or continues with another call.
enum Tail {
    Value(Value),
    Call { name: Symbol, target: Rc<Closure>, args: Vec<ArgValue>, span: Span },
}

enum Callable {
    User(Rc<Closure>),
    Builtin(&'static str, Builtin),
}

impl Interpreter<'_> {
    fn run(&mut self, nodes: &mut Vec<Node>) -> EvalResult<()> {
        let view = &self.options.view;
        let specials = [
            ("$fn", 0.0.into()),
            ("$fa", 12.0.into()),
            ("$fs", 2.0.into()),
            ("$t", self.options.time.into()),
            ("$preview", self.options.preview.into()),
            ("$vpr", view.rotation.into_iter().collect()),
            ("$vpt", view.translation.into_iter().collect()),
            ("$vpd", view.distance.into()),
            ("$vpf", view.field_of_view.into()),
        ];
        self.specials = specials.into_iter().map(|(name, value)| (Symbol::new(name), value)).collect();
        let scope = self.unit_scope(0)?;
        // Special variables set by the main file stay visible to everything it calls.
        let body = self.program.units[0].body.clone();
        self.instances(&body, &scope, nodes)
    }

    // --- Messages ---

    pub fn message(&mut self, kind: MessageKind, text: impl Into<String>, span: Option<Span>) {
        self.messages.push(Message { kind, text: text.into(), span });
    }

    pub fn warn(&mut self, text: impl Into<String>, span: Span) {
        self.message(MessageKind::Warning, text, Some(span));
    }

    pub fn fail<T>(&mut self, text: impl Into<String>, span: Span) -> EvalResult<T> {
        self.message(MessageKind::Error, text, Some(span));
        Err(Halt)
    }

    /// Adds where an error came from while it travels up.
    pub fn traced<T>(&mut self, result: EvalResult<T>, span: Span, text: impl FnOnce() -> String) -> EvalResult<T> {
        if result.is_err() && self.trace_left > 0 {
            self.trace_left -= 1;
            self.message(MessageKind::Trace, text(), Some(span));
        }
        result
    }

    // --- Special variables ---

    pub fn special(&mut self, name: Symbol) -> Option<Value> {
        let (place, value) = self.find_special(name);
        let value = value.cloned();
        // A variable that is missing now may be set by the next caller.
        if let Some(reader) = self.reader.filter(|reader| place <= reader.floor) {
            self.note(reader, Read { name, place, value: value.clone() });
        }
        value
    }

    /// The position of a special variable, counted from 1, and its value. The position is 0 if it does
    /// not exist.
    pub fn find_special(&self, name: Symbol) -> (usize, Option<&Value>) {
        let place = self.specials.iter().rposition(|(n, _)| *n == name).map_or(0, |index| index + 1);
        (place, place.checked_sub(1).map(|index| &self.specials[index].1))
    }

    fn note(&mut self, reader: Reader, read: Read) {
        if !self.reads[reader.start..].iter().any(|known| known.name == read.name) {
            self.reads.push(read);
        }
    }

    /// Does something and tells which special variables of its callers it read.
    fn reading<T>(&mut self, body: impl FnOnce(&mut Self) -> T) -> (T, Vec<Read>) {
        let start = self.reads.len();
        let outer = self.reader.replace(Reader { floor: self.specials.len(), start });
        let result = body(self);
        self.reader = outer;
        let reads = self.reads.split_off(start);
        if let Some(outer) = outer {
            for read in reads.iter().filter(|read| read.place <= outer.floor) {
                self.note(outer, read.clone());
            }
        }
        (result, reads)
    }

    fn special_number(&mut self, name: &str) -> f64 {
        self.special(Symbol::new(name)).and_then(|value| value.number()).unwrap_or(0.0)
    }

    pub fn fragments(&mut self, span: Span) -> Fragments {
        let mut count = self.special_number("$fn");
        if count < 0.0 {
            self.warn("$fn negative - setting to 0", span);
            count = 0.0;
        }
        let mut limited = |name: &str| {
            let value = self.special_number(name);
            if value >= 0.01 {
                return value;
            }
            self.warn(format!("{name} too small - clamping to 0.010000"), span);
            0.01
        };
        let size = limited("$fs");
        let angle = limited("$fa");
        Fragments { count, angle, size }
    }

    pub fn push_special(&mut self, name: Symbol, value: Value) {
        self.specials.push((name, value));
    }

    /// Runs `body` and then drops the special variables it set.
    pub fn with_specials<T>(&mut self, body: impl FnOnce(&mut Self) -> T) -> T {
        let mark = self.specials.len();
        let result = body(self);
        self.specials.truncate(mark);
        result
    }

    /// Stores a variable in `scope`, or on the dynamic stack if it is special.
    pub fn assign(&mut self, scope: &Scope, name: Symbol, value: Value) {
        if name.is_special() { self.push_special(name, value) } else { scope.set(name, value) }
    }

    // --- Scopes ---

    /// The file scope of a program unit, with its variables evaluated.
    pub fn unit_scope(&mut self, unit: usize) -> EvalResult<Rc<Scope>> {
        if let Some(scope) = &self.unit_scopes[unit] {
            return Ok(scope.clone());
        }
        let body = self.program.units[unit].body.clone();
        let mut scope = Scope::with_body(None, body.clone());
        scope.unit = Some(unit);
        let scope = Rc::new(scope);
        // Registered first, so that files which use each other do not recurse.
        self.unit_scopes[unit] = Some(scope.clone());
        let mark = self.specials.len();
        self.loading += 1;
        let (result, reads) = self.reading(|this| this.assignments(&body, &scope));
        self.loading -= 1;
        if unit != 0 {
            self.specials.truncate(mark);
            // The next caller can have other values.
            if !reads.is_empty() {
                self.unit_scopes[unit] = None;
            }
        }
        result.map(|()| scope)
    }

    pub fn assignments(&mut self, body: &crate::program::Body, scope: &Rc<Scope>) -> EvalResult<()> {
        for assignment in &body.assignments {
            let value = self.eval(&assignment.value, scope);
            let value =
                self.traced(value, assignment.name_span, || format!("assignment to \"{}\"", assignment.name))?;
            self.assign(scope, assignment.name, value);
        }
        Ok(())
    }

    /// Guards one level of recursion.
    pub fn nested<T>(
        &mut self,
        kind: &str,
        name: &str,
        span: Span,
        body: impl FnOnce(&mut Self) -> EvalResult<T>,
    ) -> EvalResult<T> {
        if self.depth >= self.options.max_depth {
            return self.fail(format!("Recursion detected calling {kind} '{name}'"), span);
        }
        self.check_cancelled()?;
        self.depth += 1;
        let result = body(self);
        self.depth -= 1;
        result
    }

    fn check_cancelled(&mut self) -> EvalResult<()> {
        self.calls = self.calls.wrapping_add(1);
        if self.calls.is_multiple_of(CANCEL_INTERVAL) && (self.cancelled)() {
            return self.stop_cancelled();
        }
        Ok(())
    }

    pub fn stop_cancelled<T>(&mut self) -> EvalResult<T> {
        self.message(MessageKind::Error, "Cancelled", None);
        self.trace_left = 0;
        Err(Halt)
    }

    // --- Expressions ---

    fn quiet_variable(&mut self, name: Symbol, scope: &Rc<Scope>) -> Option<Value> {
        // `$children` belongs to the module that the source text is in, unlike other `$` variables.
        if name.is_special() && name.as_str() != "$children" {
            return self.special(name);
        }
        let found = scope.chain().find_map(|scope| scope.get_local(name));
        found.or_else(|| match name.as_str() {
            "PI" => Some(Value::Number(std::f64::consts::PI)),
            "$children" => self.special(name),
            _ => None,
        })
    }

    fn variable(&mut self, name: Symbol, scope: &Rc<Scope>, span: Span) -> Value {
        self.quiet_variable(name, scope).unwrap_or_else(|| {
            self.warn(format!("Ignoring unknown variable \"{name}\""), span);
            Value::Undef
        })
    }

    fn or_warn(&mut self, result: Result<Value, String>, span: Span) -> Value {
        result.unwrap_or_else(|warning| {
            self.warn(warning, span);
            Value::Undef
        })
    }

    pub fn eval(&mut self, expr: &Expr, scope: &Rc<Scope>) -> EvalResult<Value> {
        self.steps += 1;
        Ok(match &expr.kind {
            ExprKind::Undef | ExprKind::Error => Value::Undef,
            ExprKind::Bool(value) => Value::Bool(*value),
            ExprKind::Number(value) => Value::Number(*value),
            ExprKind::String(text) => Value::from(&**text),
            ExprKind::Ident(name) => self.variable(*name, scope, expr.span),
            ExprKind::Unary(op, operand) => {
                let value = self.eval(operand, scope)?;
                let result = match op {
                    UnaryOp::Not => return Ok((!value.truthy()).into()),
                    UnaryOp::Plus => return Ok(value),
                    UnaryOp::Neg => value.negate(),
                    UnaryOp::BitNot => value.bit_not(),
                };
                self.or_warn(result, expr.span)
            }
            ExprKind::Binary(op, left, right) => {
                let left = self.eval(left, scope)?;
                match op {
                    BinaryOp::And if !left.truthy() => return Ok(false.into()),
                    BinaryOp::Or if left.truthy() => return Ok(true.into()),
                    _ => {}
                }
                let right = self.eval(right, scope)?;
                self.or_warn(binary(*op, &left, &right), expr.span)
            }
            ExprKind::Ternary { cond, then, otherwise } => {
                let branch = if self.eval(cond, scope)?.truthy() { then } else { otherwise };
                self.eval(branch, scope)?
            }
            ExprKind::Index(value, index) => {
                let value = self.eval(value, scope)?;
                value.index(&self.eval(index, scope)?)
            }
            ExprKind::Member(value, member) => self.eval(value, scope)?.member(*member),
            ExprKind::Function(lambda) => self.closure(lambda, scope),
            ExprKind::Range { start, step, end } => self.range(expr, start, step.as_deref(), end, scope)?,
            ExprKind::List(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    self.element(item, scope, &mut values)?;
                }
                values.into()
            }
            ExprKind::Call { .. } => match self.call(expr, scope)? {
                Tail::Value(value) => value,
                Tail::Call { name, target, args, span } => self.call_closure(name, target, args, span)?,
            },
            ExprKind::Let { .. } | ExprKind::Assert { .. } | ExprKind::Echo { .. } => {
                let tail = self.with_specials(|this| match this.tail(expr, scope)? {
                    Tail::Call { name, target, args, span } => {
                        this.call_closure(name, target, args, span).map(Tail::Value)
                    }
                    value => Ok(value),
                })?;
                match tail {
                    Tail::Value(value) => value,
                    Tail::Call { .. } => Value::Undef,
                }
            }
            ExprKind::For { .. } | ExprKind::ForC { .. } | ExprKind::If { .. } | ExprKind::Each(_) => {
                let mut values = Vec::new();
                self.element(expr, scope, &mut values)?;
                values.into()
            }
        })
    }

    fn closure(&mut self, lambda: &Arc<Lambda>, scope: &Rc<Scope>) -> Value {
        if !scope.captured.replace(true) {
            self.captured.push(Rc::downgrade(scope));
        }
        Value::Function(Rc::new(Closure { lambda: lambda.clone(), scope: scope.clone() }))
    }

    #[inline(never)]
    fn range(
        &mut self,
        expr: &Expr,
        start: &Expr,
        step: Option<&Expr>,
        end: &Expr,
        scope: &Rc<Scope>,
    ) -> EvalResult<Value> {
        // Computed limits often give an empty range on purpose, so only literal ones are checked.
        let is_literal = [Some(start), step, Some(end)].into_iter().flatten().all(is_number);
        let start = self.eval(start, scope)?;
        let step = step.map_or(Ok(Value::Number(1.0)), |step| self.eval(step, scope))?;
        let end = self.eval(end, scope)?;
        let (Some(start), Some(end)) = (start.number(), end.number()) else {
            self.warn(format!("Unable to convert [{start}:...:{end}] to a range"), expr.span);
            return Ok(Value::Undef);
        };
        let Some(step) = step.number() else {
            self.warn(format!("Unable to convert [...:{step}:...] to a step value"), expr.span);
            return Ok(Value::Undef);
        };
        if is_literal && step > 0.0 && start > end {
            self.warn("begin is greater than the end, but step is positive", expr.span);
        } else if is_literal && step < 0.0 && start < end {
            self.warn("begin is smaller than the end, but step is negative", expr.span);
        }
        Ok(Value::Range(Rc::new(Range { start, step, end })))
    }

    /// Evaluates an expression in tail position, so that tail recursion does not use the stack.
    fn tail(&mut self, expr: &Expr, scope: &Rc<Scope>) -> EvalResult<Tail> {
        match &expr.kind {
            ExprKind::Ternary { cond, then, otherwise } => {
                let branch = if self.eval(cond, scope)?.truthy() { then } else { otherwise };
                self.tail(branch, scope)
            }
            ExprKind::Let { bindings, body } => {
                let scope = self.let_scope(bindings, scope)?;
                self.tail(body, &scope)
            }
            ExprKind::Assert { args, body } => {
                self.assert(args, scope, expr.span)?;
                self.optional_tail(body.as_deref(), scope)
            }
            ExprKind::Echo { args, body } => {
                self.echo(args, scope, expr.span)?;
                self.optional_tail(body.as_deref(), scope)
            }
            ExprKind::Call { .. } => self.call(expr, scope),
            _ => self.eval(expr, scope).map(Tail::Value),
        }
    }

    fn optional_tail(&mut self, body: Option<&Expr>, scope: &Rc<Scope>) -> EvalResult<Tail> {
        match body {
            Some(body) => self.tail(body, scope),
            None => Ok(Tail::Value(Value::Undef)),
        }
    }

    /// Evaluates `let` bindings one after the other in a new scope.
    pub fn let_scope(&mut self, bindings: &[Arg], parent: &Rc<Scope>) -> EvalResult<Rc<Scope>> {
        let scope = Rc::new(Scope::child(parent));
        let mut seen: Vec<Symbol> = Vec::with_capacity(bindings.len());
        for binding in bindings {
            let value = self.eval(&binding.value, &scope)?;
            let Some(name) = binding.name else {
                self.warn(format!("Assignment without variable name {value}"), binding.span);
                continue;
            };
            if seen.contains(&name) {
                self.warn(format!("Ignoring duplicate variable assignment \"{name}\" = {value}"), binding.span);
                continue;
            }
            seen.push(name);
            self.assign(&scope, name, value);
        }
        Ok(scope)
    }

    pub fn assert(&mut self, args: &[Arg], scope: &Rc<Scope>, span: Span) -> EvalResult<()> {
        let values = self.args(args, scope)?;
        let by_name = |name: &str| values.iter().position(|arg| arg.name.is_some_and(|n| n.as_str() == name));
        let mut positional = (0..values.len()).filter(|i| values[*i].name.is_none());
        let condition = by_name("condition").or_else(|| positional.next());
        let message = by_name("message").or_else(|| positional.next());
        if condition.is_some_and(|i| values[i].value.truthy()) {
            return Ok(());
        }
        let expression = condition.map(|i| args[i].value.to_string()).unwrap_or_default();
        let detail = message.map(|i| format!(": {}", values[i].value)).unwrap_or_default();
        self.fail(format!("Assertion '{expression}' failed{detail}"), span)
    }

    /// Text of a list repeats everything inside it. A list that a runaway recursion nests deeper
    /// and deeper would fill the memory with such text.
    pub fn check_printable(&mut self, value: &Value, span: Span) -> EvalResult<()> {
        const MAX_ITEMS: usize = 20_000_000;
        let mut left = MAX_ITEMS;
        if value.fits(self.options.max_depth / 2, &mut left) {
            return Ok(());
        }
        let problem = if left == 0 { "too long" } else { "nested too deeply" };
        self.fail(format!("The list is {problem} to turn it into text"), span)
    }

    pub fn echo(&mut self, args: &[Arg], scope: &Rc<Scope>, span: Span) -> EvalResult<()> {
        let mut text = String::new();
        for (i, arg) in self.args(args, scope)?.into_iter().enumerate() {
            if i > 0 {
                text.push_str(", ");
            }
            if let Some(name) = arg.name {
                text.push_str(name.as_str());
                text.push_str(" = ");
            }
            self.check_printable(&arg.value, span)?;
            text.push_str(&arg.value.to_string());
        }
        self.message(MessageKind::Echo, text, None);
        Ok(())
    }

    // --- List comprehensions ---

    fn element(&mut self, expr: &Expr, scope: &Rc<Scope>, out: &mut Vec<Value>) -> EvalResult<()> {
        match &expr.kind {
            ExprKind::For { bindings, body } => {
                self.for_each(bindings, scope, &mut |this, scope| this.element(body, scope, out))
            }
            ExprKind::ForC { init, cond, update, body } => self.for_c(expr, init, cond, update, body, scope, out),
            ExprKind::If { cond, then, otherwise } => {
                if self.eval(cond, scope)?.truthy() {
                    self.element(then, scope, out)
                } else if let Some(otherwise) = otherwise {
                    self.element(otherwise, scope, out)
                } else {
                    Ok(())
                }
            }
            ExprKind::Let { bindings, body } => self.with_specials(|this| {
                let scope = this.let_scope(bindings, scope)?;
                this.element(body, &scope, out)
            }),
            ExprKind::Each(inner) => {
                let mut values = Vec::new();
                self.element(inner, scope, &mut values)?;
                for value in &values {
                    self.iterate(value, inner.span, &mut |_, item| {
                        out.push(item);
                        Ok(())
                    })?;
                }
                Ok(())
            }
            _ => {
                out.push(self.eval(expr, scope)?);
                Ok(())
            }
        }
    }

    /// Runs `body` for every combination of the bindings, in nested-loop order.
    pub fn for_each(
        &mut self,
        bindings: &[Arg],
        scope: &Rc<Scope>,
        body: &mut dyn FnMut(&mut Self, &Rc<Scope>) -> EvalResult<()>,
    ) -> EvalResult<()> {
        let Some((binding, rest)) = bindings.split_first() else { return body(self, scope) };
        let values = self.eval(&binding.value, scope)?;
        self.iterate(&values, binding.span, &mut |this, item| {
            this.check_cancelled()?;
            this.with_specials(|this| {
                let scope = Rc::new(Scope::child(scope));
                if let Some(name) = binding.name {
                    this.assign(&scope, name, item);
                }
                this.for_each(rest, &scope, body)
            })
        })
    }

    fn iterate(
        &mut self,
        values: &Value,
        span: Span,
        body: &mut dyn FnMut(&mut Self, Value) -> EvalResult<()>,
    ) -> EvalResult<()> {
        match values {
            Value::Undef => Ok(()),
            Value::List(items) => items.iter().try_for_each(|item| body(self, item.clone())),
            Value::String(text) => text.chars().try_for_each(|c| body(self, c.to_string().into())),
            Value::Range(range) => {
                let count = range.count();
                if count >= MAX_RANGE_STEPS {
                    let text = format!("Bad range parameter in for statement: too many elements ({count})");
                    self.warn(text, span);
                    return Ok(());
                }
                range.iter().try_for_each(|number| body(self, number.into()))
            }
            Value::Object(entries) => entries.iter().try_for_each(|(name, _)| body(self, name.as_str().into())),
            other => body(self, other.clone()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn for_c(
        &mut self,
        expr: &Expr,
        init: &[Arg],
        cond: &Expr,
        update: &[Arg],
        body: &Expr,
        parent: &Rc<Scope>,
        out: &mut Vec<Value>,
    ) -> EvalResult<()> {
        self.with_specials(|this| {
            let mut scope = this.let_scope(init, parent)?;
            let mut iterations = 0;
            while this.eval(cond, &scope)?.truthy() {
                this.check_cancelled()?;
                this.element(body, &scope, out)?;
                iterations += 1;
                if iterations >= MAX_LOOP_ITERATIONS {
                    return this.fail("For loop counter exceeded limit", expr.span);
                }
                // Each iteration has its own scope, because function literals may hold on to it.
                let next = Rc::new(scope.duplicate());
                for binding in update {
                    let value = this.eval(&binding.value, &next)?;
                    if let Some(name) = binding.name {
                        this.assign(&next, name, value);
                    }
                }
                scope = next;
            }
            Ok(())
        })
    }

    // --- Calls ---

    pub fn args(&mut self, args: &[Arg], scope: &Rc<Scope>) -> EvalResult<Vec<ArgValue>> {
        args.iter().map(|arg| Ok(ArgValue { name: arg.name, value: self.eval(&arg.value, scope)? })).collect()
    }

    fn call(&mut self, expr: &Expr, scope: &Rc<Scope>) -> EvalResult<Tail> {
        let ExprKind::Call { callee, args } = &expr.kind else { return Ok(Tail::Value(Value::Undef)) };
        // The object that a method is called on.
        let mut receiver = None;
        let callable = if let ExprKind::Ident(name) = callee.kind {
            self.function(name, scope)?
        } else {
            let function = match &callee.kind {
                ExprKind::Member(object, _) | ExprKind::Index(object, _) => {
                    let object = self.eval(object, scope)?;
                    let function = match &callee.kind {
                        ExprKind::Index(_, index) => object.index(&self.eval(index, scope)?),
                        ExprKind::Member(_, member) => object.member(*member),
                        _ => Value::Undef,
                    };
                    receiver = matches!(object, Value::Object(_)).then_some(object);
                    function
                }
                _ => self.eval(callee, scope)?,
            };
            let Value::Function(closure) = function else {
                self.warn(format!("Can't call function on {}", function.type_name()), expr.span);
                return Ok(Tail::Value(Value::Undef));
            };
            Some(Callable::User(closure))
        };
        match callable {
            Some(Callable::User(target)) => {
                let name = match callee.kind {
                    ExprKind::Ident(name) => name,
                    _ => Symbol::new("function"),
                };
                let mut args = self.args(args, scope)?;
                let takes_receiver = target.lambda.params.first().is_some_and(|param| param.name.as_str() == "this");
                if let Some(value) = receiver.filter(|_| takes_receiver) {
                    args.insert(0, ArgValue { name: None, value });
                }
                Ok(Tail::Call { name, target, args, span: expr.span })
            }
            Some(Callable::Builtin("is_undef", _)) if args.len() == 1 => {
                // Asking whether a variable exists must not warn that it does not.
                let value = match args[0].value.kind {
                    ExprKind::Ident(name) => self.quiet_variable(name, scope).unwrap_or_default(),
                    _ => self.eval(&args[0].value, scope)?,
                };
                Ok(Tail::Value(value.is_undef().into()))
            }
            Some(Callable::Builtin(name, builtin)) => {
                let args = self.args(args, scope)?;
                builtin(self, name, &args, expr.span).map(Tail::Value)
            }
            None => {
                self.warn(format!("Ignoring unknown function '{callee}'"), expr.span);
                Ok(Tail::Value(Value::Undef))
            }
        }
    }

    fn function(&mut self, name: Symbol, scope: &Rc<Scope>) -> EvalResult<Option<Callable>> {
        if name.is_special()
            && let Some(Value::Function(closure)) = self.special(name)
        {
            return Ok(Some(Callable::User(closure)));
        }
        let user = |lambda: &Arc<Lambda>, scope: &Rc<Scope>| {
            Some(Callable::User(Rc::new(Closure { lambda: lambda.clone(), scope: scope.clone() })))
        };
        for scope in scope.chain() {
            if let Some(Value::Function(closure)) = scope.get_local(name) {
                return Ok(Some(Callable::User(closure)));
            }
            if let Some(lambda) = scope.body.as_ref().and_then(|body| body.functions.get(&name)) {
                return Ok(user(lambda, scope));
            }
            let program = self.program;
            for &used in scope.unit.map_or(&[][..], |unit| &program.units[unit].uses).iter().rev() {
                if let Some(lambda) = program.units[used].body.functions.get(&name) {
                    let scope = self.unit_scope(used)?;
                    return Ok(user(lambda, &scope));
                }
            }
        }
        Ok(builtins::find(name).map(|(name, builtin)| Callable::Builtin(name, builtin)))
    }

    fn call_closure(
        &mut self,
        name: Symbol,
        target: Rc<Closure>,
        args: Vec<ArgValue>,
        span: Span,
    ) -> EvalResult<Value> {
        let file = target.scope.unit.and_then(|unit| self.unit_scopes[unit].as_ref());
        // While a file is being read, more of its variables become known.
        if self.loading > 0 || !file.is_some_and(|scope| Rc::ptr_eq(scope, &target.scope)) {
            return self.run_closure(name, target, args, span);
        }
        let start = self.steps;
        let Some(call) = self.memo.call(&target, &args) else {
            let result = self.run_closure(name, target.clone(), args, span)?;
            self.memo.learn(&target, self.steps - start);
            return Ok(result);
        };
        if let Some(result) = self.recall(&call) {
            return Ok(result);
        }
        let before = (self.messages.len(), self.impure);
        let (result, reads) = self.reading(|this| this.run_closure(name, target.clone(), args, span));
        let result = result?;
        self.memo.learn(&target, self.steps - start);
        if before == (self.messages.len(), self.impure) {
            self.remember(call, reads, &result);
        }
        Ok(result)
    }

    fn run_closure(
        &mut self,
        mut name: Symbol,
        mut target: Rc<Closure>,
        mut args: Vec<ArgValue>,
        mut span: Span,
    ) -> EvalResult<Value> {
        let (first_name, first_span) = (name, span);
        let mut calls = 0;
        let result = self.nested("function", name.as_str(), span, |this| {
            this.with_specials(|this| {
                loop {
                    let scope = Rc::new(Scope::child(&target.scope));
                    this.bind(&target.lambda.params, args, &target.scope, &scope, span)?;
                    match this.tail(&target.lambda.body, &scope)? {
                        Tail::Value(value) => return Ok(value),
                        Tail::Call { name: next_name, target: next, args: next_args, span: next_span } => {
                            this.check_cancelled()?;
                            (name, target, args, span) = (next_name, next, next_args, next_span);
                            calls += 1;
                            if calls >= MAX_TAIL_CALLS {
                                return this.fail(format!("Recursion detected calling function '{name}'"), span);
                            }
                        }
                    }
                }
            })
        });
        self.traced(result, first_span, || format!("called by '{first_name}'"))
    }

    /// Assigns arguments to the parameters of a user-defined function or module.
    pub fn bind(
        &mut self,
        params: &[Param],
        args: Vec<ArgValue>,
        defining: &Rc<Scope>,
        scope: &Rc<Scope>,
        span: Span,
    ) -> EvalResult<()> {
        let mut values: Vec<Option<Value>> = vec![None; params.len()];
        let mut position = 0;
        let mut too_many = false;
        for ArgValue { name, value } in args {
            let Some(name) = name else {
                // Unnamed arguments fill the next parameter that was not given by name.
                while values.get(position).is_some_and(Option::is_some) {
                    position += 1;
                }
                match values.get_mut(position) {
                    Some(slot) => *slot = Some(value),
                    None => too_many = true,
                }
                position += 1;
                continue;
            };
            if let Some(index) = params.iter().position(|param| param.name == name) {
                if index < position {
                    self.warn(format!("argument \"{name}\" overrides positional argument"), span);
                } else if values[index].is_some() {
                    self.warn(format!("argument \"{name}\" supplied more than once"), span);
                }
                values[index] = Some(value);
            } else if name.is_special() {
                self.push_special(name, value);
            } else {
                self.warn(format!("variable \"{name}\" not specified as parameter"), span);
            }
        }
        if too_many {
            self.warn("Too many unnamed arguments supplied", span);
        }
        for (param, value) in params.iter().zip(values) {
            let value = match (value, &param.default) {
                (Some(value), _) => value,
                (None, Some(default)) => self.eval(default, defining)?,
                (None, None) => Value::Undef,
            };
            self.assign(scope, param.name, value);
        }
        Ok(())
    }
}

fn is_number(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Number(_) => true,
        ExprKind::Unary(_, value) => is_number(value),
        _ => false,
    }
}
