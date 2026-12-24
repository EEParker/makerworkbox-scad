use crate::ast::*;
use crate::lexer::{Lexed, Token, lex};
use crate::{Diagnostic, FileId, Span, Symbol};
use std::sync::Arc;

/// Deepest nesting accepted, so that hostile input cannot overflow the stack.
const MAX_DEPTH: usize = 500;

/// The result of parsing one file. `diagnostics` is empty when the source is valid.
#[derive(Clone, Debug)]
pub struct Parsed {
    pub stmts: Vec<Stmt>,
    pub comments: Vec<Span>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn parse(source: &str, file: FileId) -> Parsed {
    let Lexed { tokens, comments, diagnostics } = lex(source, file);
    let mut parser = Parser { tokens, pos: 0, depth: 0, diagnostics };
    let mut stmts = Vec::new();
    while !parser.at_end() {
        parser.stmt_or_recover(&mut stmts);
        if parser.at("}") {
            parser.unexpected("a statement");
            parser.advance();
        }
    }
    Parsed { stmts, comments, diagnostics: parser.diagnostics }
}

/// The error has already been reported; callers only need to unwind to a recovery point.
struct Reported;
type Result<T> = std::result::Result<T, Reported>;

struct Parser {
    tokens: Vec<(Token, Span)>,
    pos: usize,
    depth: usize,
    diagnostics: Vec<Diagnostic>,
}

fn binary_op(token: &Token) -> Option<(BinaryOp, u8)> {
    let Token::Punct(text) = token else { return None };
    Some(match *text {
        "||" => (BinaryOp::Or, 1),
        "&&" => (BinaryOp::And, 2),
        "==" => (BinaryOp::Eq, 3),
        "!=" => (BinaryOp::Ne, 3),
        "<" => (BinaryOp::Lt, 4),
        "<=" => (BinaryOp::Le, 4),
        ">" => (BinaryOp::Gt, 4),
        ">=" => (BinaryOp::Ge, 4),
        "|" => (BinaryOp::BitOr, 5),
        "&" => (BinaryOp::BitAnd, 6),
        "<<" => (BinaryOp::Shl, 7),
        ">>" => (BinaryOp::Shr, 7),
        "+" => (BinaryOp::Add, 8),
        "-" => (BinaryOp::Sub, 8),
        "*" => (BinaryOp::Mul, 9),
        "/" => (BinaryOp::Div, 9),
        "%" => (BinaryOp::Mod, 9),
        _ => return None,
    })
}

fn describe(token: &Token) -> String {
    match token {
        Token::Eof => "end of file".into(),
        Token::Punct(text) => format!("'{text}'"),
        Token::Ident(name) => format!("'{name}'"),
        Token::Number(value) => format!("number {value}"),
        Token::String(_) => "string".into(),
        Token::Include(_) => "'include'".into(),
        Token::Use(_) => "'use'".into(),
        keyword => format!("'{}'", format!("{keyword:?}").to_lowercase()),
    }
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos].0
    }

    fn peek_next(&self) -> &Token {
        &self.tokens[(self.pos + 1).min(self.tokens.len() - 1)].0
    }

    fn span(&self) -> Span {
        self.tokens[self.pos].1
    }

    fn previous_span(&self) -> Span {
        self.tokens[self.pos.saturating_sub(1)].1
    }

    fn at_end(&self) -> bool {
        *self.peek() == Token::Eof
    }

    fn advance(&mut self) -> Token {
        let token = self.peek().clone();
        if !self.at_end() {
            self.pos += 1;
        }
        token
    }

    fn at(&self, text: &str) -> bool {
        matches!(self.peek(), Token::Punct(p) if *p == text)
    }

    fn eat(&mut self, text: &str) -> bool {
        let found = self.at(text);
        if found {
            self.advance();
        }
        found
    }

    fn unexpected(&mut self, expected: &str) -> Reported {
        let message = format!("Syntax error: expected {expected}, found {}", describe(self.peek()));
        // At the end of the file, point at the last token instead of an empty range.
        let span = if self.at_end() { self.previous_span() } else { self.span() };
        self.diagnostics.push(Diagnostic::error(message, span));
        Reported
    }

    fn expect(&mut self, text: &str) -> Result<()> {
        if self.eat(text) { Ok(()) } else { Err(self.unexpected(&format!("'{text}'"))) }
    }

    fn ident(&mut self, expected: &str) -> Result<(Symbol, Span)> {
        let span = self.span();
        match self.peek() {
            Token::Ident(name) => {
                let symbol = Symbol::new(name);
                self.advance();
                Ok((symbol, span))
            }
            _ => Err(self.unexpected(expected)),
        }
    }

    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth >= MAX_DEPTH {
            self.diagnostics.push(Diagnostic::error("Code is nested too deeply", self.span()));
            return Err(Reported);
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    // --- Statements ---

    fn stmt_or_recover(&mut self, out: &mut Vec<Stmt>) {
        let start = self.pos;
        if self.stmt(out).is_err() {
            self.recover();
            if self.pos == start {
                self.advance();
            }
        }
    }

    /// Skips to just after the next `;`, or to a `}` that closes the current block.
    fn recover(&mut self) {
        let mut open = 0usize;
        while !self.at_end() {
            if open == 0 && self.at("}") {
                return;
            }
            match self.advance() {
                Token::Punct(";") if open == 0 => return,
                Token::Punct("{") => open += 1,
                Token::Punct("}") => {
                    open -= 1;
                    if open == 0 {
                        return;
                    }
                }
                _ => {}
            }
        }
    }

    fn stmt(&mut self, out: &mut Vec<Stmt>) -> Result<()> {
        let start = self.span();
        let kind = match self.peek().clone() {
            Token::Punct(";") => {
                self.advance();
                return Ok(());
            }
            Token::Punct("{") => StmtKind::Block(self.nested(Self::block)?),
            Token::Include(path) => {
                self.advance();
                StmtKind::Include(path)
            }
            Token::Use(path) => {
                self.advance();
                StmtKind::Use(path)
            }
            Token::Module => self.module_def()?,
            Token::Function => self.function_def()?,
            Token::Ident(_) if *self.peek_next() == Token::Punct("=") => self.assignment()?,
            _ => StmtKind::Instance(self.nested(Self::instance)?),
        };
        out.push(Stmt { kind, span: start.to(self.previous_span()) });
        Ok(())
    }

    fn block(&mut self) -> Result<Vec<Stmt>> {
        self.expect("{")?;
        let mut stmts = Vec::new();
        while !self.at("}") {
            if self.at_end() {
                return Err(self.unexpected("'}'"));
            }
            self.stmt_or_recover(&mut stmts);
        }
        self.advance();
        Ok(stmts)
    }

    fn assignment(&mut self) -> Result<StmtKind> {
        let (name, name_span) = self.ident("a name")?;
        self.expect("=")?;
        let value = Arc::new(self.expr()?);
        self.expect(";")?;
        Ok(StmtKind::Assign(Assignment { name, name_span, value }))
    }

    fn function_def(&mut self) -> Result<StmtKind> {
        self.advance();
        let (name, name_span) = self.ident("a function name")?;
        let params = self.params()?;
        self.expect("=")?;
        let body = self.expr()?;
        self.expect(";")?;
        Ok(StmtKind::Function(FunctionDef { name, name_span, lambda: Arc::new(Lambda { params, body }) }))
    }

    fn module_def(&mut self) -> Result<StmtKind> {
        self.advance();
        let (name, name_span) = self.ident("a module name")?;
        let params = Arc::new(self.params()?);
        let mut body = Vec::new();
        self.nested(|p| p.stmt(&mut body))?;
        // `module m() { ... }`: the braces are the module's own scope.
        let body = match <[Stmt; 1]>::try_from(body) {
            Ok([Stmt { kind: StmtKind::Block(stmts), .. }]) => stmts,
            Ok([stmt]) => vec![stmt],
            Err(stmts) => stmts,
        };
        Ok(StmtKind::Module(ModuleDef { name, name_span, params, body }))
    }

    fn instance(&mut self) -> Result<Instance> {
        let mut modifiers = Modifiers::default();
        loop {
            let flag = match self.peek() {
                Token::Punct("!") => &mut modifiers.root,
                Token::Punct("#") => &mut modifiers.highlight,
                Token::Punct("%") => &mut modifiers.background,
                Token::Punct("*") => &mut modifiers.disable,
                _ => break,
            };
            *flag = true;
            self.advance();
        }
        let name_span = self.span();
        let name = match self.peek() {
            Token::Ident(name) => name.as_str(),
            Token::If => "if",
            Token::For => "for",
            Token::Let => "let",
            Token::Assert => "assert",
            Token::Echo => "echo",
            Token::Each => "each",
            _ => return Err(self.unexpected("a statement")),
        };
        let name = Symbol::new(name);
        let is_if = *self.peek() == Token::If;
        self.advance();
        let args = Arc::new(self.args("(", ")")?);
        let children = self.children()?;
        let otherwise = if is_if && *self.peek() == Token::Else {
            self.advance();
            Some(self.children()?)
        } else {
            None
        };
        Ok(Instance { name, name_span, args, children, otherwise, modifiers })
    }

    fn children(&mut self) -> Result<Vec<Stmt>> {
        if self.eat(";") {
            return Ok(Vec::new());
        }
        if self.at("{") {
            return self.nested(Self::block);
        }
        let start = self.span();
        let instance = self.nested(Self::instance)?;
        Ok(vec![Stmt { kind: StmtKind::Instance(instance), span: start.to(self.previous_span()) }])
    }

    // --- Parameters and arguments ---

    fn params(&mut self) -> Result<Vec<Param>> {
        self.expect("(")?;
        let mut params = Vec::new();
        while !self.eat(")") {
            let (name, span) = self.ident("a parameter name or ')'")?;
            let default = if self.eat("=") { Some(self.expr()?) } else { None };
            params.push(Param { name, default, span: span.to(self.previous_span()) });
            self.separator(")")?;
        }
        Ok(params)
    }

    /// Requires a comma unless `close` follows.
    fn separator(&mut self, close: &str) -> Result<()> {
        if self.at(close) || self.eat(",") { Ok(()) } else { Err(self.unexpected(&format!("',' or '{close}'"))) }
    }

    fn args(&mut self, open: &str, close: &str) -> Result<Vec<Arg>> {
        self.expect(open)?;
        let args = self.arg_list(close)?;
        self.expect(close)?;
        Ok(args)
    }

    fn arg_list(&mut self, close: &str) -> Result<Vec<Arg>> {
        let mut args = Vec::new();
        while !self.at(close) {
            args.push(self.arg()?);
            self.separator(close)?;
        }
        Ok(args)
    }

    fn arg(&mut self) -> Result<Arg> {
        let start = self.span();
        let name = if *self.peek_next() == Token::Punct("=") && matches!(self.peek(), Token::Ident(_)) {
            let (name, _) = self.ident("a name")?;
            self.advance();
            Some(name)
        } else {
            None
        };
        let value = self.expr()?;
        Ok(Arg { name, value, span: start.to(self.previous_span()) })
    }

    // --- Expressions ---

    fn finish(&self, start: Span, kind: ExprKind) -> Expr {
        Expr { kind, span: start.to(self.previous_span()) }
    }

    fn boxed(&mut self) -> Result<Box<Expr>> {
        self.expr().map(Box::new)
    }

    fn expr(&mut self) -> Result<Expr> {
        self.nested(Self::expr_inner)
    }

    fn expr_inner(&mut self) -> Result<Expr> {
        let start = self.span();
        let kind = match self.peek() {
            Token::Function => {
                self.advance();
                let params = self.params()?;
                let body = self.expr()?;
                ExprKind::Function(Arc::new(Lambda { params, body }))
            }
            Token::Let => {
                self.advance();
                ExprKind::Let { bindings: self.args("(", ")")?, body: self.boxed()? }
            }
            Token::Assert => {
                self.advance();
                ExprKind::Assert { args: self.args("(", ")")?, body: self.optional_body()? }
            }
            Token::Echo => {
                self.advance();
                ExprKind::Echo { args: self.args("(", ")")?, body: self.optional_body()? }
            }
            _ => return self.ternary(),
        };
        Ok(self.finish(start, kind))
    }

    /// `assert(...)` and `echo(...)` may stand alone, in which case they evaluate to `undef`.
    fn optional_body(&mut self) -> Result<Option<Box<Expr>>> {
        let ends = matches!(self.peek(), Token::Punct(";" | "," | ")" | "]" | ":" | "}") | Token::Eof | Token::Else);
        if ends { Ok(None) } else { self.boxed().map(Some) }
    }

    fn ternary(&mut self) -> Result<Expr> {
        let start = self.span();
        let cond = self.binary(1)?;
        if !self.eat("?") {
            return Ok(cond);
        }
        let then = self.boxed()?;
        self.expect(":")?;
        let otherwise = self.boxed()?;
        Ok(self.finish(start, ExprKind::Ternary { cond: Box::new(cond), then, otherwise }))
    }

    fn binary(&mut self, min_precedence: u8) -> Result<Expr> {
        let start = self.span();
        let mut left = self.unary()?;
        while let Some((op, precedence)) = binary_op(self.peek()).filter(|(_, p)| *p >= min_precedence) {
            self.advance();
            let right = self.binary(precedence + 1)?;
            left = self.finish(start, ExprKind::Binary(op, Box::new(left), Box::new(right)));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr> {
        let start = self.span();
        let op = match self.peek() {
            Token::Punct("!") => UnaryOp::Not,
            Token::Punct("-") => UnaryOp::Neg,
            Token::Punct("+") => UnaryOp::Plus,
            Token::Punct("~") => UnaryOp::BitNot,
            _ => return self.power(),
        };
        self.advance();
        let operand = self.nested(Self::unary)?;
        Ok(self.finish(start, ExprKind::Unary(op, Box::new(operand))))
    }

    /// `^` binds tighter than a leading minus and is right associative.
    fn power(&mut self) -> Result<Expr> {
        let start = self.span();
        let base = self.postfix()?;
        if !self.eat("^") {
            return Ok(base);
        }
        let exponent = self.nested(Self::unary)?;
        Ok(self.finish(start, ExprKind::Binary(BinaryOp::Pow, Box::new(base), Box::new(exponent))))
    }

    fn postfix(&mut self) -> Result<Expr> {
        let start = self.span();
        let mut expr = self.primary()?;
        loop {
            let kind = if self.at("(") {
                ExprKind::Call { callee: Box::new(expr), args: self.args("(", ")")? }
            } else if self.eat("[") {
                let index = self.boxed()?;
                self.expect("]")?;
                ExprKind::Index(Box::new(expr), index)
            } else if self.eat(".") {
                let (member, _) = self.ident("a member name")?;
                ExprKind::Member(Box::new(expr), member)
            } else {
                return Ok(expr);
            };
            expr = self.finish(start, kind);
        }
    }

    fn primary(&mut self) -> Result<Expr> {
        let start = self.span();
        let kind = match self.peek().clone() {
            Token::Undef => ExprKind::Undef,
            Token::True => ExprKind::Bool(true),
            Token::False => ExprKind::Bool(false),
            Token::Number(value) => ExprKind::Number(value),
            Token::String(text) => ExprKind::String(text.into()),
            Token::Ident(name) => ExprKind::Ident(Symbol::new(&name)),
            Token::Punct("(") => {
                self.advance();
                let inner = self.expr()?;
                self.expect(")")?;
                return Ok(Expr { span: start.to(self.previous_span()), ..inner });
            }
            Token::Punct("[") => {
                self.advance();
                let kind = self.list_or_range()?;
                return Ok(self.finish(start, kind));
            }
            _ => return Err(self.unexpected("an expression")),
        };
        self.advance();
        Ok(self.finish(start, kind))
    }

    fn list_or_range(&mut self) -> Result<ExprKind> {
        if self.eat("]") {
            return Ok(ExprKind::List(Vec::new()));
        }
        let first = self.element()?;
        if self.eat(":") {
            let second = self.boxed()?;
            let third = if self.eat(":") { Some(self.boxed()?) } else { None };
            self.expect("]")?;
            let start = Box::new(first);
            return Ok(match third {
                Some(end) => ExprKind::Range { start, step: Some(second), end },
                None => ExprKind::Range { start, step: None, end: second },
            });
        }
        let mut items = vec![first];
        while self.eat(",") {
            if self.at("]") {
                break;
            }
            items.push(self.element()?);
        }
        self.expect("]")?;
        Ok(ExprKind::List(items))
    }

    /// A list element: an expression or a comprehension.
    fn element(&mut self) -> Result<Expr> {
        self.nested(Self::element_inner)
    }

    fn element_inner(&mut self) -> Result<Expr> {
        let start = self.span();
        let kind = match self.peek() {
            Token::Each => {
                self.advance();
                ExprKind::Each(Box::new(self.element()?))
            }
            Token::For => {
                self.advance();
                self.for_element()?
            }
            Token::If => {
                self.advance();
                self.expect("(")?;
                let cond = self.boxed()?;
                self.expect(")")?;
                let then = Box::new(self.element()?);
                let otherwise = if *self.peek() == Token::Else {
                    self.advance();
                    Some(Box::new(self.element()?))
                } else {
                    None
                };
                ExprKind::If { cond, then, otherwise }
            }
            Token::Let => {
                self.advance();
                ExprKind::Let { bindings: self.args("(", ")")?, body: Box::new(self.element()?) }
            }
            Token::Punct("(") => return self.parenthesised_element(),
            _ => return self.expr(),
        };
        Ok(self.finish(start, kind))
    }

    /// Comprehensions may be wrapped in parentheses: `[ (for (i = a) i) ]`.
    fn parenthesised_element(&mut self) -> Result<Expr> {
        let mut inner = self.pos;
        while matches!(self.tokens[inner].0, Token::Punct("(")) {
            inner += 1;
        }
        let comprehension = matches!(self.tokens[inner].0, Token::Each | Token::For | Token::If);
        if !comprehension {
            return self.expr();
        }
        self.advance();
        let element = self.element()?;
        self.expect(")")?;
        Ok(element)
    }

    fn for_element(&mut self) -> Result<ExprKind> {
        self.expect("(")?;
        let mut init = Vec::new();
        while !self.at(")") && !self.at(";") {
            init.push(self.arg()?);
            if !self.eat(",") {
                break;
            }
        }
        if !self.eat(";") {
            self.expect(")")?;
            return Ok(ExprKind::For { bindings: init, body: Box::new(self.element()?) });
        }
        let cond = self.boxed()?;
        self.expect(";")?;
        let update = self.arg_list(")")?;
        self.expect(")")?;
        Ok(ExprKind::ForC { init, cond, update, body: Box::new(self.element()?) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(source: &str) -> Vec<Stmt> {
        let parsed = parse(source, FileId(0));
        assert!(parsed.diagnostics.is_empty(), "{source}: {:?}", parsed.diagnostics);
        parsed.stmts
    }

    fn value(source: &str) -> ExprKind {
        match &parse_ok(&format!("x = {source};"))[0].kind {
            StmtKind::Assign(assignment) => assignment.value.kind.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn precedence() {
        assert!(matches!(value("-2 ^ 2"), ExprKind::Unary(UnaryOp::Neg, _)));
        let ExprKind::Binary(BinaryOp::Pow, _, right) = value("2 ^ 3 ^ 2") else { panic!() };
        assert!(matches!(right.kind, ExprKind::Binary(BinaryOp::Pow, ..)));
        assert!(matches!(value("1 + 2 * 3 < 4 && true"), ExprKind::Binary(BinaryOp::And, ..)));
        assert!(matches!(value("a ? b : c ? d : e"), ExprKind::Ternary { .. }));
    }

    #[test]
    fn comprehensions() {
        value("[for (i = [0:2:10], j = [1, 2]) if (i > j) let (k = i * j) each [k, i] else j]");
        value("[for (i = 0, s = 1; i < 5; i = i + 1, s = s * i) s]");
        value("[(for (a = b) a), (1 + 2) * 3, each (c),]");
        value("[let (a = 1) a : 5]");
    }

    #[test]
    fn statements() {
        let stmts = parse_ok(
            "include <a.scad> use <b.scad>\n module m(a, b = 2,) { if (a) cube(); else { sphere(); } }\n\
             function f(x) = assert(x > 0) echo(x) x; #!translate([1,2,3]) m(1); for (i = [0:3]) let (j = i) m(j); {}",
        );
        assert_eq!(stmts.len(), 7);
    }

    #[test]
    fn recovers_at_the_next_statement() {
        let parsed = parse("cube(; \n sphere(1); module m() { x = ; cube(2); } cylinder();", FileId(0));
        assert_eq!(parsed.diagnostics.len(), 2, "{:?}", parsed.diagnostics);
        assert_eq!(parsed.stmts.len(), 3);
    }

    #[test]
    fn hostile_nesting_is_reported() {
        let source = format!("x = {}1{};", "(".repeat(100_000), ")".repeat(100_000));
        assert!(!parse(&source, FileId(0)).diagnostics.is_empty());
        assert!(!parse(&"{".repeat(100_000), FileId(0)).diagnostics.is_empty());
    }
}
