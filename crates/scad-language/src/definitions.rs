use crate::names::Names;
use crate::reference::{Kind, ParameterInfo};
use scad_syntax::ast::{Arg, Expr, ExprKind, Param, Stmt, StmtKind};
use scad_syntax::{LineIndex, Parsed, Span};
use serde::Serialize;
use std::sync::OnceLock;

/// A module, function or variable defined in a source file.
#[derive(Clone, Debug, Serialize)]
pub struct Definition {
    pub name: String,
    pub kind: Kind,
    pub signature: String,
    /// The comment above the definition.
    pub description: String,
    pub parameters: Vec<ParameterInfo>,
    pub path: String,
    /// Byte offset of the name and its one-based line.
    pub offset: u32,
    pub line: u32,
}

/// A parsed file with the names it defines at the top level.
pub(crate) struct SourceIndex {
    pub path: String,
    pub text: String,
    pub parsed: Parsed,
    pub lines: LineIndex,
    pub definitions: Vec<Definition>,
    names: OnceLock<Names>,
}

/// Statements with those in plain blocks, which belong to the scope around the block.
fn flattened(stmts: &[Stmt]) -> Box<dyn Iterator<Item = &Stmt> + '_> {
    Box::new(stmts.iter().flat_map(|stmt| match &stmt.kind {
        StmtKind::Block(stmts) => flattened(stmts),
        _ => Box::new(std::iter::once(stmt)),
    }))
}

impl SourceIndex {
    pub fn new(path: &str, text: &str) -> Self {
        let mut index = Self {
            path: path.to_owned(),
            text: text.to_owned(),
            parsed: scad_syntax::parse(text, scad_syntax::FileId(0)),
            lines: LineIndex::new(text),
            definitions: Vec::new(),
            names: OnceLock::new(),
        };
        index.definitions = flattened(&index.parsed.stmts).filter_map(|stmt| index.define(stmt)).collect();
        index
    }

    /// What each name in the file refers to.
    pub fn names(&self) -> &Names {
        self.names.get_or_init(|| Names::new(&self.text, &self.parsed))
    }

    /// Paths this file refers to.
    pub fn links(&self) -> impl Iterator<Item = &str> {
        flattened(&self.parsed.stmts).filter_map(|stmt| match &stmt.kind {
            StmtKind::Include(path) | StmtKind::Use(path) => Some(path.as_str()),
            _ => None,
        })
    }

    fn definition(&self, name: &str, kind: Kind, span: Span, start: u32, params: &[Param]) -> Definition {
        let parameters: Vec<ParameterInfo> = params.iter().map(parameter).collect();
        let signature = match kind {
            Kind::Variable | Kind::Parameter => name.to_owned(),
            _ => format!("{name}({})", parameters.iter().map(describe).collect::<Vec<_>>().join(", ")),
        };
        Definition {
            name: name.to_owned(),
            kind,
            signature,
            description: self.comment_above(start),
            parameters,
            path: self.path.clone(),
            offset: span.start,
            line: self.lines.line(span.start),
        }
    }

    fn define(&self, stmt: &Stmt) -> Option<Definition> {
        let start = stmt.span.start;
        Some(match &stmt.kind {
            StmtKind::Module(def) => {
                self.definition(def.name.as_str(), Kind::Module, def.name_span, start, &def.params)
            }
            StmtKind::Function(def) => {
                self.definition(def.name.as_str(), Kind::Function, def.name_span, start, &def.lambda.params)
            }
            StmtKind::Assign(assignment) => {
                let name = assignment.name.as_str();
                match &assignment.value.kind {
                    ExprKind::Function(lambda) => {
                        self.definition(name, Kind::Function, assignment.name_span, start, &lambda.params)
                    }
                    _ => {
                        let mut definition = self.definition(name, Kind::Variable, assignment.name_span, start, &[]);
                        let value = assignment.value.to_string();
                        if value.len() <= 60 {
                            definition.signature = format!("{name} = {value}");
                        }
                        definition
                    }
                }
            }
            _ => return None,
        })
    }

    /// The text of the comments that end directly above `start`.
    fn comment_above(&self, start: u32) -> String {
        let mut line = self.lines.line(start);
        let mut parts: Vec<String> = Vec::new();
        let end = self.parsed.comments.partition_point(|comment| comment.end <= start);
        for comment in self.parsed.comments[..end].iter().rev() {
            let begins_line = self
                .lines
                .line_start(self.lines.line(comment.start))
                .is_some_and(|line_start| self.text[line_start as usize..comment.start as usize].trim().is_empty());
            if !begins_line || self.lines.line(comment.end) + 1 != line {
                break;
            }
            line = self.lines.line(comment.start);
            let text = &self.text[comment.start as usize..comment.end as usize];
            let text = match text.strip_prefix("/*") {
                Some(block) => block.trim_end_matches("*/"),
                None => text.trim_start_matches('/'),
            };
            let clean = |line: &str| line.trim().trim_start_matches('*').trim().to_owned();
            parts.push(text.lines().map(clean).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n"));
        }
        parts.reverse();
        parts.join("\n")
    }

    /// Names visible at `offset` that belong to the modules, functions and loops around it,
    /// innermost last.
    pub fn locals(&self, offset: u32) -> Vec<Definition> {
        let mut found = Vec::new();
        self.scan(&self.parsed.stmts, offset, false, &mut found);
        found
    }

    fn scan(&self, stmts: &[Stmt], offset: u32, nested: bool, out: &mut Vec<Definition>) {
        if nested {
            out.extend(stmts.iter().filter_map(|stmt| self.define(stmt)));
        }
        let Some(stmt) = stmts.iter().find(|stmt| (stmt.span.start..=stmt.span.end).contains(&offset)) else { return };
        match &stmt.kind {
            StmtKind::Module(def) => {
                self.parameters(&def.params, out);
                self.scan(&def.body, offset, true, out);
            }
            StmtKind::Function(def) => {
                self.parameters(&def.lambda.params, out);
                self.scan_expr(&def.lambda.body, offset, out);
            }
            StmtKind::Assign(assignment) => self.scan_expr(&assignment.value, offset, out),
            StmtKind::Instance(instance) => {
                if matches!(instance.name.as_str(), "for" | "intersection_for" | "let") {
                    self.bindings(&instance.args, out);
                }
                instance.args.iter().for_each(|arg| self.scan_expr(&arg.value, offset, out));
                self.scan(&instance.children, offset, true, out);
                self.scan(instance.otherwise.as_deref().unwrap_or_default(), offset, true, out);
            }
            StmtKind::Block(stmts) => self.scan(stmts, offset, true, out),
            StmtKind::Include(_) | StmtKind::Use(_) => {}
        }
    }

    fn scan_expr(&self, expr: &Expr, offset: u32, out: &mut Vec<Definition>) {
        if !(expr.span.start..=expr.span.end).contains(&offset) {
            return;
        }
        let args = |args: &[Arg], out: &mut Vec<Definition>| {
            args.iter().for_each(|arg| self.scan_expr(&arg.value, offset, out));
        };
        match &expr.kind {
            ExprKind::Function(lambda) => {
                self.parameters(&lambda.params, out);
                self.scan_expr(&lambda.body, offset, out);
            }
            ExprKind::Let { bindings, body } | ExprKind::For { bindings, body } => {
                self.bindings(bindings, out);
                args(bindings, out);
                self.scan_expr(body, offset, out);
            }
            ExprKind::ForC { init, cond, update, body } => {
                self.bindings(init, out);
                args(init, out);
                args(update, out);
                self.scan_expr(cond, offset, out);
                self.scan_expr(body, offset, out);
            }
            ExprKind::Unary(_, a) | ExprKind::Member(a, _) | ExprKind::Each(a) => self.scan_expr(a, offset, out),
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
                self.scan_expr(a, offset, out);
                self.scan_expr(b, offset, out);
            }
            ExprKind::Ternary { cond, then, otherwise } => {
                [cond, then, otherwise].into_iter().for_each(|e| self.scan_expr(e, offset, out));
            }
            ExprKind::If { cond, then, otherwise } => {
                [Some(cond), Some(then), otherwise.as_ref()]
                    .into_iter()
                    .flatten()
                    .for_each(|e| self.scan_expr(e, offset, out));
            }
            ExprKind::Call { callee, args: values } => {
                self.scan_expr(callee, offset, out);
                args(values, out);
            }
            ExprKind::Assert { args: values, body } | ExprKind::Echo { args: values, body } => {
                args(values, out);
                body.iter().for_each(|body| self.scan_expr(body, offset, out));
            }
            ExprKind::Range { start, step, end } => {
                [Some(start), step.as_ref(), Some(end)]
                    .into_iter()
                    .flatten()
                    .for_each(|e| self.scan_expr(e, offset, out));
            }
            ExprKind::List(items) => items.iter().for_each(|item| self.scan_expr(item, offset, out)),
            _ => {}
        }
    }

    fn local(&self, name: &str, span: Span) -> Definition {
        Definition { description: String::new(), ..self.definition(name, Kind::Parameter, span, span.start, &[]) }
    }

    fn parameters(&self, params: &[Param], out: &mut Vec<Definition>) {
        out.extend(params.iter().map(|param| Definition {
            signature: describe(&parameter(param)),
            ..self.local(param.name.as_str(), param.span)
        }));
    }

    fn bindings(&self, bindings: &[Arg], out: &mut Vec<Definition>) {
        out.extend(bindings.iter().filter_map(|arg| arg.name.map(|name| self.local(name.as_str(), arg.span))));
    }
}

fn parameter(param: &Param) -> ParameterInfo {
    ParameterInfo {
        name: param.name.to_string(),
        default: param.default.as_ref().map(Expr::to_string).unwrap_or_default(),
        description: String::new(),
    }
}

fn describe(parameter: &ParameterInfo) -> String {
    if parameter.default.is_empty() {
        parameter.name.clone()
    } else {
        format!("{} = {}", parameter.name, parameter.default)
    }
}
