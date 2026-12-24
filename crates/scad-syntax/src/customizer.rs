//! Reads customizer parameters from annotated top-level assignments.

use crate::ast::{Expr, ExprKind, Stmt, StmtKind, UnaryOp};
use crate::{LineIndex, Parsed, Span};

/// A literal that the customizer can edit.
#[derive(Clone, Debug, PartialEq)]
pub enum Literal {
    Bool(bool),
    Number(f64),
    String(String),
    Vector(Vec<f64>),
}

/// The control suggested by the comment after an assignment.
#[derive(Clone, Debug, PartialEq)]
pub enum Widget {
    /// No annotation: the control follows from the value's type.
    Plain,
    Range {
        min: Option<f64>,
        max: f64,
        step: Option<f64>,
    },
    /// Drop-down entries with their labels.
    Options(Vec<(Literal, String)>),
    MaxLength(usize),
    /// Step for a spin box, from a bare number such as `// .5`.
    Step(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    pub name: String,
    pub default: Literal,
    pub description: String,
    pub group: String,
    pub widget: Widget,
    /// The assigned value in the source, for editing in place.
    pub value_span: Span,
}

const DEFAULT_GROUP: &str = "Parameters";

/// Lists the customizer parameters of a file, in source order.
///
/// As in OpenSCAD, only assignments before the first module or function body count, and the
/// `Hidden` group is left out.
pub fn parameters(source: &str, parsed: &Parsed) -> Vec<Parameter> {
    let lines = LineIndex::new(source);
    let comments: Vec<Comment> = parsed.comments.iter().map(|&span| Comment::new(source, span, &lines)).collect();
    let mut found: Vec<Parameter> = Vec::new();
    for stmt in &parsed.stmts {
        let assignment = match &stmt.kind {
            StmtKind::Assign(assignment) => assignment,
            _ if opens_brace(source, stmt) => break,
            _ => continue,
        };
        let Some(default) = literal(&assignment.value) else { continue };
        if assignment.name.is_special() {
            continue;
        }
        let first_line = lines.line(stmt.span.start);
        let last_line = lines.line(stmt.span.end);
        let group = comments
            .iter()
            .take_while(|c| c.span.start < stmt.span.start)
            .filter_map(Comment::group)
            .last()
            .unwrap_or(DEFAULT_GROUP);
        if group.eq_ignore_ascii_case("hidden") {
            continue;
        }
        let description =
            comments.iter().find(|c| !c.block && c.alone && c.line + 1 == first_line).map_or("", |c| c.text).to_owned();
        let annotation = comments.iter().find(|c| !c.block && c.line == last_line && c.span.start >= stmt.span.end);
        let widget = annotation.map_or(Widget::Plain, |c| widget(c.text, &default));
        let parameter = Parameter {
            name: assignment.name.to_string(),
            default,
            description,
            group: group.to_owned(),
            widget,
            value_span: assignment.value.span,
        };
        // A later assignment to the same name wins, as it does in evaluation.
        found.retain(|p| p.name != parameter.name);
        found.push(parameter);
    }
    found
}

fn opens_brace(source: &str, stmt: &Stmt) -> bool {
    source[stmt.span.start as usize..stmt.span.end as usize].contains('{')
}

struct Comment<'a> {
    text: &'a str,
    span: Span,
    line: u32,
    block: bool,
    /// Nothing but whitespace precedes the comment on its line.
    alone: bool,
}

impl<'a> Comment<'a> {
    fn new(source: &'a str, span: Span, lines: &LineIndex) -> Self {
        let raw = &source[span.start as usize..span.end as usize];
        let block = raw.starts_with("/*");
        let text = if block { raw[2..].trim_end_matches("*/") } else { raw.trim_start_matches('/') };
        let line = lines.line(span.start);
        let line_start = lines.line_start(line).unwrap_or(0) as usize;
        let alone = source[line_start..span.start as usize].trim().is_empty();
        Self { text: text.trim(), span, line, block, alone }
    }

    /// The name in a `/* [Group] */` comment.
    fn group(&self) -> Option<&'a str> {
        let inner = self.text.strip_prefix('[')?.strip_suffix(']')?;
        (self.block && !inner.contains(['[', ']', '\n'])).then(|| inner.trim())
    }
}

fn number(expr: &Expr) -> Option<f64> {
    match &expr.kind {
        ExprKind::Number(value) => Some(*value),
        ExprKind::Unary(UnaryOp::Neg, inner) => number(inner).map(|v| -v),
        ExprKind::Unary(UnaryOp::Plus, inner) => number(inner),
        _ => None,
    }
}

fn literal(expr: &Expr) -> Option<Literal> {
    match &expr.kind {
        ExprKind::Bool(value) => Some(Literal::Bool(*value)),
        ExprKind::String(value) => Some(Literal::String(value.to_string())),
        ExprKind::List(items) if !items.is_empty() => {
            items.iter().map(number).collect::<Option<_>>().map(Literal::Vector)
        }
        _ => number(expr).map(Literal::Number),
    }
}

fn widget(annotation: &str, default: &Literal) -> Widget {
    let is_text = matches!(default, Literal::String(_));
    let Some(inner) = annotation.strip_prefix('[').and_then(|rest| rest.split(']').next()) else {
        return match annotation.parse::<f64>() {
            Ok(length) if is_text && length >= 1.0 => Widget::MaxLength(length as usize),
            Ok(step) if !is_text && step > 0.0 => Widget::Step(step),
            _ => Widget::Plain,
        };
    };
    if !inner.contains(',') && !is_text {
        let parts: Option<Vec<f64>> = inner.split(':').map(|part| part.trim().parse().ok()).collect();
        match parts.as_deref() {
            Some([max]) => return Widget::Range { min: None, max: *max, step: None },
            Some([min, max]) => return Widget::Range { min: Some(*min), max: *max, step: None },
            Some([min, step, max]) => return Widget::Range { min: Some(*min), max: *max, step: Some(*step) },
            _ => {}
        }
    }
    let options = inner.split(',').map(str::trim).filter(|entry| !entry.is_empty()).map(|entry| {
        let (value, label) = entry.split_once(':').unwrap_or((entry, entry));
        let unquote = |text: &str| text.trim().trim_matches('"').to_owned();
        let value = unquote(value);
        let literal = match value.parse() {
            Ok(number) if !is_text => Literal::Number(number),
            _ => Literal::String(value),
        };
        (literal, unquote(label))
    });
    Widget::Options(options.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FileId, parse};

    fn read(source: &str) -> Vec<Parameter> {
        parameters(source, &parse(source, FileId(0)))
    }

    #[test]
    fn widgets_groups_and_descriptions() {
        let found = read(
            "// Overall width\nwidth = 10; // [1:0.5:100]\nn = 3; // [8]\n/* [Look] */\nstyle = \"a\"; // [a:Alpha, b:Beta]\n\
             label = \"hi\"; // 20\nsize = [1, -2]; // .5\non = true;\nsum = 1 + 2;\n/* [Hidden] */\nsecret = 1;\n\
             module m() {}\nlate = 1;",
        );
        let names: Vec<_> = found.iter().map(|p| (p.name.as_str(), p.group.as_str())).collect();
        assert_eq!(
            names,
            [
                ("width", "Parameters"),
                ("n", "Parameters"),
                ("style", "Look"),
                ("label", "Look"),
                ("size", "Look"),
                ("on", "Look")
            ]
        );
        assert_eq!(found[0].description, "Overall width");
        assert_eq!(found[0].widget, Widget::Range { min: Some(1.0), max: 100.0, step: Some(0.5) });
        assert_eq!(found[1].widget, Widget::Range { min: None, max: 8.0, step: None });
        assert_eq!(
            found[2].widget,
            Widget::Options(vec![
                (Literal::String("a".into()), "Alpha".into()),
                (Literal::String("b".into()), "Beta".into())
            ])
        );
        assert_eq!(found[3].widget, Widget::MaxLength(20));
        assert_eq!(found[4].widget, Widget::Step(0.5));
        assert_eq!(found[4].default, Literal::Vector(vec![1.0, -2.0]));
    }
}
