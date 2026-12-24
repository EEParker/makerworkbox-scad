//! What each name in a file refers to, as far as the file alone tells.

use rustc_hash::FxHashMap;
use scad_syntax::ast::{Arg, Expr, ExprKind, Lambda, Param, Stmt, StmtKind};
use scad_syntax::lexer::{Token, lex};
use scad_syntax::{FileId, Parsed, Span, Symbol};

/// Modules, functions and variables can share a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Space {
    Module,
    Function,
    Variable,
}

/// Identifies something that a file defines. All definitions of one name in one scope share it.
pub(crate) type Id = usize;

/// What a name refers to.
#[derive(Clone, Debug)]
pub(crate) enum Target {
    Local(Id),
    /// Something at the top level of this file, or of another one. If there is nothing, `fallback`,
    /// which has no value yet.
    Global {
        space: Space,
        fallback: Option<Id>,
    },
    /// A function that is called: `local`, or else one at the top level. Instead, the variables
    /// `holders` may hold one.
    Call {
        holders: Vec<Id>,
        local: Option<Id>,
    },
    /// The name of an argument, which is a parameter of what is called.
    Argument {
        callee: Symbol,
        target: Box<Target>,
    },
    /// The name of an argument of something that has no name.
    AnyArgument,
    /// A `$` variable. These belong to no scope.
    Special,
    Unknown,
}

#[derive(Clone, Debug)]
pub(crate) struct Name {
    pub name: Symbol,
    pub start: u32,
    pub end: u32,
    pub is_definition: bool,
    pub target: Target,
}

/// Whether a variable holds a function.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Callable {
    #[default]
    No,
    Maybe,
    Yes,
}

#[derive(Debug, Default)]
pub(crate) struct Defined {
    pub callable: Callable,
    /// The parameters of each module or function with this name.
    pub parameters: Vec<Vec<(Symbol, Id)>>,
    /// Belongs to a `function` that is a value, which can be called by any name.
    pub is_literal_parameter: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Link {
    pub path: String,
    pub is_use: bool,
    /// An `include` that is not at the top level, so that its text sees local names.
    pub is_nested: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Names {
    /// In the order of the source.
    pub names: Vec<Name>,
    pub defined: Vec<Defined>,
    pub globals: FxHashMap<(Space, Symbol), Id>,
    /// In the order of the source.
    pub links: Vec<Link>,
}

impl Names {
    pub fn new(text: &str, parsed: &Parsed) -> Self {
        let tokens = lex(text, FileId(0)).tokens.into_iter();
        let idents = tokens.filter(|(token, _)| matches!(token, Token::Ident(_))).map(|(_, span)| span.start);
        let mut walker = Walker { found: Names::default(), scopes: Vec::new(), idents: idents.collect() };
        walker.block(&parsed.stmts, &[]);
        walker.found.names.sort_by_key(|name| name.start);
        walker.found
    }

    /// The name that contains or touches the offset.
    pub fn at(&self, offset: u32) -> Option<&Name> {
        let end = self.names.partition_point(|name| name.start <= offset);
        self.names[..end].last().filter(|name| offset <= name.end)
    }
}

struct Variable {
    id: Id,
    /// Parameters have a value before anything is assigned.
    is_parameter: bool,
    /// Values are assigned in this order, so that an earlier one does not see a later variable.
    order: usize,
}

impl Variable {
    fn has_value(&self, scope: &Scope) -> bool {
        self.is_parameter || self.order < scope.limit
    }
}

/// The first scope is that of the file.
struct Scope {
    variables: FxHashMap<Symbol, Variable>,
    functions: FxHashMap<Symbol, Id>,
    modules: FxHashMap<Symbol, Id>,
    /// How many assignments there are.
    assigned: usize,
    /// Variables with this order or a later one have no value yet.
    limit: usize,
}

struct Walker {
    found: Names,
    scopes: Vec<Scope>,
    /// Where identifiers begin.
    idents: Vec<u32>,
}

impl Walker {
    fn scoped(&mut self, body: impl FnOnce(&mut Self)) {
        let (variables, functions, modules) = Default::default();
        self.scopes.push(Scope { variables, functions, modules, assigned: 0, limit: usize::MAX });
        body(self);
        self.scopes.pop();
    }

    fn scope(&mut self) -> &mut Scope {
        self.scopes.last_mut().expect("everything is in the scope of the file")
    }

    fn name(&mut self, name: Symbol, start: u32, is_definition: bool, target: Target) {
        let target = if name.is_special() { Target::Special } else { target };
        let end = start + name.as_str().len() as u32;
        self.found.names.push(Name { name, start, end, is_definition, target });
    }

    /// Adds a definition to the innermost scope.
    fn define(&mut self, space: Space, name: Symbol, start: u32, callable: Callable) -> Id {
        let is_global = self.scopes.len() == 1;
        let next = self.found.defined.len();
        let scope = self.scope();
        let id = match space {
            Space::Module => *scope.modules.entry(name).or_insert(next),
            Space::Function => *scope.functions.entry(name).or_insert(next),
            Space::Variable => {
                let order = scope.assigned;
                scope.assigned += 1;
                let new = Variable { id: next, is_parameter: false, order };
                let variable = scope.variables.entry(name).or_insert(new);
                variable.order = variable.order.min(order);
                variable.id
            }
        };
        if id == next {
            self.found.defined.push(Defined::default());
        }
        let defined = &mut self.found.defined[id];
        defined.callable = defined.callable.max(callable);
        if is_global {
            self.found.globals.insert((space, name), id);
        }
        let target = if is_global { Target::Global { space, fallback: None } } else { Target::Local(id) };
        self.name(name, start, true, target);
        id
    }

    fn variable(&self, name: Symbol) -> Target {
        let mut fallback = None;
        for scope in self.scopes[1..].iter().rev() {
            if let Some(variable) = scope.variables.get(&name) {
                if variable.has_value(scope) {
                    return Target::Local(variable.id);
                }
                fallback = fallback.or(Some(variable.id));
            }
        }
        Target::Global { space: Space::Variable, fallback }
    }

    fn function(&self, name: Symbol) -> Target {
        let mut holders = Vec::new();
        for scope in self.scopes[1..].iter().rev() {
            if let Some(variable) = scope.variables.get(&name) {
                match self.found.defined[variable.id].callable {
                    Callable::Yes if variable.has_value(scope) => {
                        return Target::Call { holders, local: Some(variable.id) };
                    }
                    Callable::No => {}
                    _ => holders.push(variable.id),
                }
            }
            if let Some(id) = scope.functions.get(&name) {
                return Target::Call { holders, local: Some(*id) };
            }
        }
        Target::Call { holders, local: None }
    }

    fn module(&self, name: Symbol) -> Target {
        let found = self.scopes[1..].iter().rev().find_map(|scope| scope.modules.get(&name));
        found.map_or(Target::Global { space: Space::Module, fallback: None }, |id| Target::Local(*id))
    }

    // --- Statements ---

    /// Statements in a scope of their own, which `params` belong to as well.
    fn block(&mut self, stmts: &[Stmt], params: &[Param]) -> Vec<(Symbol, Id)> {
        let mut parameters = Vec::new();
        self.scoped(|this| {
            parameters = this.parameters(params);
            this.declare(stmts);
            this.statements(stmts);
        });
        parameters
    }

    fn declare(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::Assign(assignment) => {
                    let callable = callable(Some(&assignment.value));
                    self.define(Space::Variable, assignment.name, assignment.name_span.start, callable);
                }
                StmtKind::Function(def) => {
                    self.define(Space::Function, def.name, def.name_span.start, Callable::Yes);
                }
                StmtKind::Module(def) => {
                    self.define(Space::Module, def.name, def.name_span.start, Callable::Yes);
                }
                StmtKind::Block(stmts) => self.declare(stmts),
                _ => {}
            }
        }
    }

    fn statements(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::Assign(assignment) => self.value(assignment.name, &assignment.value),
                StmtKind::Function(def) => {
                    let id = self.scope().functions[&def.name];
                    let parameters = self.lambda(&def.lambda);
                    self.found.defined[id].parameters.push(parameters);
                }
                StmtKind::Module(def) => {
                    let id = self.scope().modules[&def.name];
                    self.defaults(&def.params);
                    let parameters = self.block(&def.body, &def.params);
                    self.found.defined[id].parameters.push(parameters);
                }
                StmtKind::Instance(instance) => {
                    let branches = |this: &mut Self| {
                        this.block(&instance.children, &[]);
                        this.block(instance.otherwise.as_deref().unwrap_or_default(), &[]);
                    };
                    match instance.name.as_str() {
                        "for" | "intersection_for" | "let" => self.bindings(&instance.args, &[], branches),
                        "if" | "echo" | "assert" => {
                            self.arguments(&instance.args, None);
                            branches(self);
                        }
                        _ => {
                            let target = self.module(instance.name);
                            self.name(instance.name, instance.name_span.start, false, target.clone());
                            self.arguments(&instance.args, Some((instance.name, target)));
                            branches(self);
                        }
                    }
                }
                StmtKind::Block(stmts) => self.statements(stmts),
                StmtKind::Include(path) => {
                    let is_nested = self.scopes.len() > 1;
                    self.found.links.push(Link { path: path.clone(), is_use: false, is_nested });
                }
                StmtKind::Use(path) => {
                    self.found.links.push(Link { path: path.clone(), is_use: true, is_nested: false });
                }
            }
        }
    }

    /// The value of a variable that is defined in the innermost scope.
    fn value(&mut self, name: Symbol, value: &Expr) {
        let scope = self.scope();
        let Variable { id, order, .. } = scope.variables[&name];
        let limit = std::mem::replace(&mut scope.limit, order);
        if let ExprKind::Function(lambda) = &value.kind {
            let parameters = self.literal(lambda);
            self.found.defined[id].parameters.push(parameters);
        } else {
            self.expr(value);
        }
        self.scope().limit = limit;
    }

    // --- Parameters and arguments ---

    fn parameters(&mut self, params: &[Param]) -> Vec<(Symbol, Id)> {
        let define = |param: &Param| {
            let callable = callable(param.default.as_ref());
            (param.name, self.define(Space::Variable, param.name, param.span.start, callable))
        };
        let parameters = params.iter().map(define).collect();
        for variable in self.scope().variables.values_mut() {
            (variable.is_parameter, variable.order) = (true, usize::MAX);
        }
        parameters
    }

    /// Default values belong to the scope around the definition.
    fn defaults(&mut self, params: &[Param]) {
        params.iter().filter_map(|param| param.default.as_ref()).for_each(|default| self.expr(default));
    }

    fn lambda(&mut self, lambda: &Lambda) -> Vec<(Symbol, Id)> {
        self.defaults(&lambda.params);
        // The body runs later, when all variables around it have their values.
        let limits: Vec<usize> =
            self.scopes.iter_mut().map(|scope| std::mem::replace(&mut scope.limit, usize::MAX)).collect();
        let mut parameters = Vec::new();
        self.scoped(|this| {
            parameters = this.parameters(&lambda.params);
            this.expr(&lambda.body);
        });
        self.scopes.iter_mut().zip(limits).for_each(|(scope, limit)| scope.limit = limit);
        parameters
    }

    /// A function that is a value.
    fn literal(&mut self, lambda: &Lambda) -> Vec<(Symbol, Id)> {
        let parameters = self.lambda(lambda);
        parameters.iter().for_each(|(_, id)| self.found.defined[*id].is_literal_parameter = true);
        parameters
    }

    fn arguments(&mut self, args: &[Arg], callee: Option<(Symbol, Target)>) {
        for arg in args {
            if let Some(name) = arg.name {
                let target = match &callee {
                    Some((callee, target)) => Target::Argument { callee: *callee, target: Box::new(target.clone()) },
                    None => Target::Unknown,
                };
                self.name(name, arg.span.start, false, target);
            }
            self.expr(&arg.value);
        }
    }

    /// `let`, `for` and their relatives. `updates` are those of a `for` with three parts.
    fn bindings(&mut self, bindings: &[Arg], updates: &[Arg], body: impl FnOnce(&mut Self)) {
        self.scoped(|this| {
            for binding in bindings.iter().chain(updates) {
                if let Some(name) = binding.name {
                    this.define(Space::Variable, name, binding.span.start, callable(Some(&binding.value)));
                }
            }
            for binding in bindings {
                match binding.name {
                    Some(name) => this.value(name, &binding.value),
                    None => this.expr(&binding.value),
                }
            }
            updates.iter().for_each(|update| this.expr(&update.value));
            body(this);
        });
    }

    // --- Expressions ---

    /// Where the name begins that `span` consists of, apart from parentheses around it.
    fn ident(&self, span: Span) -> u32 {
        let index = self.idents.partition_point(|start| *start < span.start);
        self.idents.get(index).copied().unwrap_or(span.start)
    }

    fn expr(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Ident(name) => self.name(*name, self.ident(expr.span), false, self.variable(*name)),
            ExprKind::Function(lambda) => {
                self.literal(lambda);
            }
            ExprKind::Call { callee, args } => {
                if let ExprKind::Ident(name) = callee.kind {
                    let target = self.function(name);
                    self.name(name, self.ident(callee.span), false, target.clone());
                    self.arguments(args, Some((name, target)));
                } else {
                    self.expr(callee);
                    for arg in args {
                        arg.name.iter().for_each(|name| self.name(*name, arg.span.start, false, Target::AnyArgument));
                        self.expr(&arg.value);
                    }
                }
            }
            ExprKind::Let { bindings, body } | ExprKind::For { bindings, body } => {
                self.bindings(bindings, &[], |this| this.expr(body));
            }
            ExprKind::ForC { init, cond, update, body } => self.bindings(init, update, |this| {
                this.expr(cond);
                this.expr(body);
            }),
            ExprKind::Assert { args, body } | ExprKind::Echo { args, body } => {
                self.arguments(args, None);
                body.iter().for_each(|body| self.expr(body));
            }
            ExprKind::Unary(_, a) | ExprKind::Member(a, _) | ExprKind::Each(a) => self.expr(a),
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Ternary { cond, then, otherwise } => {
                [cond, then, otherwise].into_iter().for_each(|e| self.expr(e));
            }
            ExprKind::If { cond, then, otherwise } => {
                [Some(cond), Some(then), otherwise.as_ref()].into_iter().flatten().for_each(|e| self.expr(e));
            }
            ExprKind::Range { start, step, end } => {
                [Some(start), step.as_ref(), Some(end)].into_iter().flatten().for_each(|e| self.expr(e));
            }
            ExprKind::List(items) => items.iter().for_each(|item| self.expr(item)),
            ExprKind::Undef | ExprKind::Bool(_) | ExprKind::Number(_) | ExprKind::String(_) | ExprKind::Error => {}
        }
    }
}

/// Whether a variable with this value holds a function.
fn callable(value: Option<&Expr>) -> Callable {
    match value.map(|value| &value.kind) {
        Some(ExprKind::Function(_)) => Callable::Yes,
        Some(
            ExprKind::Bool(_)
            | ExprKind::Number(_)
            | ExprKind::String(_)
            | ExprKind::List(_)
            | ExprKind::Range { .. }
            | ExprKind::Unary(..)
            | ExprKind::Binary(..),
        ) => Callable::No,
        _ => Callable::Maybe,
    }
}
