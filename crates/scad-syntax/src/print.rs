//! Prints expressions the way OpenSCAD shows function literals in `echo` and `str`.

use crate::ast::{Arg, Expr, ExprKind, Lambda, Param, UnaryOp};
use std::fmt::{self, Display, Formatter, Write};

/// Formats a number with six significant digits, as OpenSCAD does in `echo` and `str`.
pub fn format_number(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if value == 0.0 {
        return "0".into();
    }
    let scientific = format!("{:.5e}", value.abs());
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let digits = digits.trim_end_matches('0');
    let mut text = String::from(if value < 0.0 { "-" } else { "" });
    let point = exponent + 1;
    if !(-5..=5).contains(&exponent) {
        text.push_str(&digits[..1]);
        if digits.len() > 1 {
            text.push('.');
            text.push_str(&digits[1..]);
        }
        let _ = write!(text, "e{exponent:+}");
    } else if point <= 0 {
        text.push_str("0.");
        text.extend(std::iter::repeat_n('0', point.unsigned_abs() as usize));
        text.push_str(digits);
    } else if digits.len() <= point as usize {
        text.push_str(digits);
        text.extend(std::iter::repeat_n('0', point as usize - digits.len()));
    } else {
        text.push_str(&digits[..point as usize]);
        text.push('.');
        text.push_str(&digits[point as usize..]);
    }
    text
}

fn list<T: Display>(f: &mut Formatter<'_>, items: &[T]) -> fmt::Result {
    for (i, item) in items.iter().enumerate() {
        write!(f, "{}{item}", if i > 0 { ", " } else { "" })?;
    }
    Ok(())
}

struct Args<'a>(&'a [Arg]);

impl Display for Args<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        list(f, self.0)
    }
}

impl Display for Arg {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if let Some(name) = self.name {
            write!(f, "{name} = ")?;
        }
        write!(f, "{}", self.value)
    }
}

impl Display for Param {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.name)?;
        match &self.default {
            Some(default) => write!(f, " = {default}"),
            None => Ok(()),
        }
    }
}

impl Display for Lambda {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("function(")?;
        list(f, &self.params)?;
        write!(f, ") {}", self.body)
    }
}

impl Display for Expr {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match &self.kind {
            ExprKind::Undef => f.write_str("undef"),
            ExprKind::Bool(value) => write!(f, "{value}"),
            ExprKind::Number(value) => f.write_str(&format_number(*value)),
            ExprKind::String(text) => write!(f, "\"{text}\""),
            ExprKind::Ident(name) => write!(f, "{name}"),
            ExprKind::Unary(op, operand) => {
                let symbol = match op {
                    UnaryOp::Not => "!",
                    UnaryOp::Neg => "-",
                    UnaryOp::Plus => "+",
                    UnaryOp::BitNot => "~",
                };
                write!(f, "{symbol}{operand}")
            }
            ExprKind::Binary(op, left, right) => write!(f, "({left} {} {right})", op.as_str()),
            ExprKind::Ternary { cond, then, otherwise } => write!(f, "({cond} ? {then} : {otherwise})"),
            ExprKind::Index(value, index) => write!(f, "{value}[{index}]"),
            ExprKind::Member(value, member) => write!(f, "{value}.{member}"),
            ExprKind::Call { callee, args } => match callee.kind {
                ExprKind::Ident(name) => write!(f, "{name}({})", Args(args)),
                _ => write!(f, "({callee})({})", Args(args)),
            },
            ExprKind::Function(lambda) => write!(f, "{lambda}"),
            ExprKind::Let { bindings, body } => write!(f, "let({}) {body}", Args(bindings)),
            ExprKind::Assert { args, body } => {
                write!(f, "assert({})", Args(args))?;
                body.iter().try_for_each(|body| write!(f, " {body}"))
            }
            ExprKind::Echo { args, body } => {
                write!(f, "echo({})", Args(args))?;
                body.iter().try_for_each(|body| write!(f, " {body}"))
            }
            ExprKind::Range { start, step, end } => match step {
                Some(step) => write!(f, "[{start} : {step} : {end}]"),
                None => write!(f, "[{start} : {end}]"),
            },
            ExprKind::List(items) => {
                f.write_str("[")?;
                list(f, items)?;
                f.write_str("]")
            }
            ExprKind::For { bindings, body } => write!(f, "for({}) ({body})", Args(bindings)),
            ExprKind::ForC { init, cond, update, body } => {
                write!(f, "for({};{cond};{}) {body}", Args(init), Args(update))
            }
            ExprKind::If { cond, then, otherwise } => {
                write!(f, "if({cond}) ({then})")?;
                otherwise.iter().try_for_each(|other| write!(f, " else ({other})"))
            }
            ExprKind::Each(inner) => write!(f, "each ({inner})"),
            ExprKind::Error => f.write_str("<error>"),
        }
    }
}

/// A string literal with the given contents.
pub fn quote(text: &str) -> String {
    let mut result = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            c => result.push(c),
        }
    }
    result.push('"');
    result
}

#[cfg(test)]
mod tests {
    use super::format_number;

    #[test]
    fn numbers_match_openscad() {
        let cases = [
            (1.0 / 3.0, "0.333333"),
            (1e6, "1e+6"),
            (1_234_567.0, "1.23457e+6"),
            (1e-5, "0.00001"),
            (1e-6, "1e-6"),
            (123_456.7, "123457"),
            (999_999.5, "1e+6"),
            (0.000_123_456_789, "0.000123457"),
            (12_345.678, "12345.7"),
            (-1.5e-9, "-1.5e-9"),
            (100_000.0, "100000"),
            (0.1 + 0.2, "0.3"),
            (-0.0, "0"),
            (f64::NEG_INFINITY, "-inf"),
        ];
        for (value, expected) in cases {
            assert_eq!(format_number(value), expected);
        }
    }
}
