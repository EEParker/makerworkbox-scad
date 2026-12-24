//! Syntax tree. Nodes that outlive parsing (function bodies, module bodies) are behind `Arc`
//! so that evaluation can hold them without borrowing the whole program.

use crate::{Span, Symbol};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Not,
    Neg,
    Plus,
    BitNot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    BitOr,
    BitAnd,
    Shl,
    Shr,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
}

impl BinaryOp {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Or => "||",
            Self::And => "&&",
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::BitOr => "|",
            Self::BitAnd => "&",
            Self::Shl => "<<",
            Self::Shr => ">>",
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "*",
            Self::Div => "/",
            Self::Mod => "%",
            Self::Pow => "^",
        }
    }
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Undef,
    Bool(bool),
    Number(f64),
    String(Arc<str>),
    Ident(Symbol),
    Unary(UnaryOp, Box<Expr>),
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    Ternary {
        cond: Box<Expr>,
        then: Box<Expr>,
        otherwise: Box<Expr>,
    },
    Index(Box<Expr>, Box<Expr>),
    Member(Box<Expr>, Symbol),
    Call {
        callee: Box<Expr>,
        args: Vec<Arg>,
    },
    Function(Arc<Lambda>),
    Let {
        bindings: Vec<Arg>,
        body: Box<Expr>,
    },
    Assert {
        args: Vec<Arg>,
        body: Option<Box<Expr>>,
    },
    Echo {
        args: Vec<Arg>,
        body: Option<Box<Expr>>,
    },
    Range {
        start: Box<Expr>,
        step: Option<Box<Expr>>,
        end: Box<Expr>,
    },
    List(Vec<Expr>),
    /// List comprehension elements; only valid inside [`ExprKind::List`].
    For {
        bindings: Vec<Arg>,
        body: Box<Expr>,
    },
    ForC {
        init: Vec<Arg>,
        cond: Box<Expr>,
        update: Vec<Arg>,
        body: Box<Expr>,
    },
    If {
        cond: Box<Expr>,
        then: Box<Expr>,
        otherwise: Option<Box<Expr>>,
    },
    Each(Box<Expr>),
    /// Placeholder where the source could not be parsed.
    Error,
}

/// An argument in a call, or a binding in `let` and `for`.
#[derive(Clone, Debug)]
pub struct Arg {
    pub name: Option<Symbol>,
    pub value: Expr,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: Symbol,
    pub default: Option<Expr>,
    pub span: Span,
}

/// Parameters and body shared by named functions and function literals.
#[derive(Clone, Debug)]
pub struct Lambda {
    pub params: Vec<Param>,
    pub body: Expr,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Assign(Assignment),
    Function(FunctionDef),
    Module(ModuleDef),
    Instance(Instance),
    /// Bare braces. They do not open a scope in OpenSCAD.
    Block(Vec<Stmt>),
    Include(String),
    Use(String),
}

#[derive(Clone, Debug)]
pub struct Assignment {
    pub name: Symbol,
    pub name_span: Span,
    pub value: Arc<Expr>,
}

#[derive(Clone, Debug)]
pub struct FunctionDef {
    pub name: Symbol,
    pub name_span: Span,
    pub lambda: Arc<Lambda>,
}

#[derive(Clone, Debug)]
pub struct ModuleDef {
    pub name: Symbol,
    pub name_span: Span,
    pub params: Arc<Vec<Param>>,
    pub body: Vec<Stmt>,
}

/// The `!`, `#`, `%` and `*` prefixes of a module instantiation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub root: bool,
    pub highlight: bool,
    pub background: bool,
    pub disable: bool,
}

#[derive(Clone, Debug)]
pub struct Instance {
    pub name: Symbol,
    pub name_span: Span,
    pub args: Arc<Vec<Arg>>,
    pub children: Vec<Stmt>,
    /// The `else` branch; only present when `name` is `if`.
    pub otherwise: Option<Vec<Stmt>>,
    pub modifiers: Modifiers,
}
