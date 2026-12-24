use crate::named::NamedValues;
use crate::scope::Scope;
use scad_syntax::ast::{BinaryOp, Lambda};
use scad_syntax::{Symbol, format_number};
use std::cmp::Ordering;
use std::fmt::{self, Display, Formatter};
use std::rc::Rc;
use std::sync::Arc;

/// Iterating a range with more steps than this is refused.
pub(crate) const MAX_RANGE_STEPS: u32 = 1_000_000;

#[derive(Clone, Default)]
pub(crate) enum Value {
    #[default]
    Undef,
    Bool(bool),
    Number(f64),
    String(Rc<str>),
    List(Rc<Vec<Value>>),
    Range(Rc<Range>),
    Function(Rc<Closure>),
    Object(Rc<NamedValues>),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Range {
    pub start: f64,
    pub step: f64,
    pub end: f64,
}

pub(crate) struct Closure {
    pub lambda: Arc<Lambda>,
    pub scope: Rc<Scope>,
}

impl Range {
    pub fn count(&self) -> u32 {
        if self.start.is_nan() || self.step.is_nan() || self.end.is_nan() {
            return 0;
        }
        if self.step == 0.0 {
            return if self.start == self.end { 0 } else { u32::MAX };
        }
        if (self.step < 0.0 && self.start < self.end) || (self.step > 0.0 && self.start > self.end) {
            return 0;
        }
        let steps = ((self.end - self.start) / self.step).next_up();
        if steps >= f64::from(u32::MAX) { u32::MAX } else { steps as u32 + 1 }
    }

    /// What ranges are compared by. The exact end does not matter, and all empty ranges are equal.
    fn rank(&self) -> [f64; 4] {
        match self.count() {
            0 => [0.0; 4],
            count => [1.0, self.start, self.step, f64::from(count)],
        }
    }

    pub fn iter(self) -> impl Iterator<Item = f64> {
        (0..self.count()).map(move |i| if i == 0 { self.start } else { self.start + f64::from(i) * self.step })
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::String(value.into())
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Self::String(value.into())
    }
}

impl From<Vec<Value>> for Value {
    fn from(items: Vec<Value>) -> Self {
        Self::List(Rc::new(items))
    }
}

impl FromIterator<f64> for Value {
    fn from_iter<T: IntoIterator<Item = f64>>(iter: T) -> Self {
        iter.into_iter().map(Value::Number).collect::<Vec<_>>().into()
    }
}

impl Value {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Undef => "undefined",
            Self::Bool(_) => "bool",
            Self::Number(_) => "number",
            Self::String(_) => "string",
            Self::List(_) => "vector",
            Self::Range(_) => "range",
            Self::Function(_) => "function",
            Self::Object(_) => "object",
        }
    }

    pub fn is_undef(&self) -> bool {
        matches!(self, Self::Undef)
    }

    pub fn truthy(&self) -> bool {
        match self {
            Self::Undef => false,
            Self::Bool(value) => *value,
            Self::Number(value) => *value != 0.0,
            Self::String(text) => !text.is_empty(),
            Self::List(items) => !items.is_empty(),
            Self::Object(entries) => entries.len() > 0,
            Self::Range(_) | Self::Function(_) => true,
        }
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            _ => None,
        }
    }

    /// Whether the text of this value would nest at most `levels` deep and have at most `items`
    /// items, which are counted down. Parts that are shared count each time.
    pub fn fits(&self, levels: usize, items: &mut usize) -> bool {
        let Some(left) = items.checked_sub(1) else { return false };
        *items = left;
        match self {
            Self::List(list) => levels > 0 && list.iter().all(|item| item.fits(levels - 1, items)),
            Self::Object(entries) => levels > 0 && entries.iter().all(|(_, item)| item.fits(levels - 1, items)),
            _ => true,
        }
    }

    pub fn finite(&self) -> Option<f64> {
        self.number().filter(|value| value.is_finite())
    }

    pub fn list(&self) -> Option<&[Value]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }

    /// Exactly `N` numbers in a list.
    pub fn vector<const N: usize>(&self) -> Option<[f64; N]> {
        let items: &[Value; N] = self.list()?.try_into().ok()?;
        let mut numbers = [0.0; N];
        for (slot, item) in numbers.iter_mut().zip(items) {
            *slot = item.number()?;
        }
        Some(numbers)
    }

    /// Two or three numbers; a missing third takes `default_z`.
    pub fn vector3(&self, default_z: f64) -> Option<[f64; 3]> {
        self.vector::<3>().or_else(|| self.vector::<2>().map(|[x, y]| [x, y, default_z]))
    }

    fn numbers(&self) -> Option<Vec<f64>> {
        self.list()?.iter().map(Value::number).collect()
    }

    /// The text `str()` produces; strings inside lists stay quoted.
    pub fn to_text(&self) -> String {
        match self {
            Self::String(text) => text.to_string(),
            other => other.to_string(),
        }
    }

    pub fn index(&self, index: &Value) -> Value {
        if let (Self::Object(entries), Self::String(key)) = (self, index) {
            return entries.get(Symbol::new(key)).cloned().unwrap_or_default();
        }
        let Some(position) = index.finite().filter(|i| *i > -1.0).map(|i| i as usize) else { return Self::Undef };
        match self {
            Self::List(items) => items.get(position).cloned().unwrap_or_default(),
            Self::String(text) => {
                let found = if text.is_ascii() {
                    text.get(position..=position).map(Value::from)
                } else {
                    text.chars().nth(position).map(|c| Value::from(c.to_string()))
                };
                found.unwrap_or_default()
            }
            Self::Range(range) => match position {
                0 => range.start.into(),
                1 => range.step.into(),
                2 => range.end.into(),
                _ => Self::Undef,
            },
            _ => Self::Undef,
        }
    }

    pub fn member(&self, name: Symbol) -> Value {
        match (self, name.as_str()) {
            (Self::Object(entries), _) => entries.get(name).cloned().unwrap_or_default(),
            (Self::List(items), "x") => items.first().cloned().unwrap_or_default(),
            (Self::List(items), "y") => items.get(1).cloned().unwrap_or_default(),
            (Self::List(items), "z") => items.get(2).cloned().unwrap_or_default(),
            (Self::Range(range), "begin") => range.start.into(),
            (Self::Range(range), "step") => range.step.into(),
            (Self::Range(range), "end") => range.end.into(),
            _ => Self::Undef,
        }
    }

    pub fn negate(&self) -> Result<Value, String> {
        match self {
            Self::Number(value) => Ok((-value).into()),
            Self::List(items) => {
                Ok(items.iter().map(|item| item.negate().unwrap_or_default()).collect::<Vec<_>>().into())
            }
            other => Err(format!("undefined operation (-{})", other.type_name())),
        }
    }

    pub fn bit_not(&self) -> Result<Value, String> {
        match self {
            Self::Number(value) => Ok((!to_bits(*value) as f64).into()),
            other => Err(format!("undefined operation (~{})", other.type_name())),
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Undef, Self::Undef) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Number(a), Self::Number(b)) => a == b,
            (Self::String(a), Self::String(b)) => a == b,
            (Self::List(a), Self::List(b)) => a == b,
            (Self::Range(a), Self::Range(b)) => a.rank() == b.rank(),
            (Self::Function(a), Self::Function(b)) => Rc::ptr_eq(a, b),
            (Self::Object(a), Self::Object(b)) => a == b,
            _ => false,
        }
    }
}

impl Display for Value {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Undef => f.write_str("undef"),
            Self::Bool(value) => write!(f, "{value}"),
            Self::Number(value) => f.write_str(&format_number(*value)),
            Self::String(text) => write!(f, "\"{text}\""),
            Self::List(items) => {
                f.write_str("[")?;
                for (i, item) in items.iter().enumerate() {
                    write!(f, "{}{item}", if i > 0 { ", " } else { "" })?;
                }
                f.write_str("]")
            }
            Self::Range(range) => {
                let [start, step, end] = [range.start, range.step, range.end].map(format_number);
                write!(f, "[{start} : {step} : {end}]")
            }
            Self::Function(closure) => write!(f, "{}", closure.lambda),
            Self::Object(entries) => {
                f.write_str("{ ")?;
                for (name, value) in entries.iter() {
                    write!(f, "{name} = {value}; ")?;
                }
                f.write_str("}")
            }
        }
    }
}

/// Bit operations work on the value truncated to a signed 64-bit integer.
fn to_bits(value: f64) -> i64 {
    value as i64
}

fn order(left: &Value, right: &Value) -> Option<Ordering> {
    match (left, right) {
        (Value::Bool(a), Value::Bool(b)) => Some(a.cmp(b)),
        (Value::Number(a), Value::Number(b)) => a.partial_cmp(b),
        (Value::String(a), Value::String(b)) => Some(a.cmp(b)),
        (Value::List(a), Value::List(b)) => {
            for (a, b) in a.iter().zip(b.iter()) {
                match order(a, b)? {
                    Ordering::Equal => {}
                    unequal => return Some(unequal),
                }
            }
            Some(a.len().cmp(&b.len()))
        }
        (Value::Range(a), Value::Range(b)) => a.rank().partial_cmp(&b.rank()),
        _ => None,
    }
}

fn comparable(left: &Value, right: &Value) -> bool {
    use Value::{Bool, List, Number, Range, String};
    matches!(
        (left, right),
        (Bool(_), Bool(_))
            | (Number(_), Number(_))
            | (String(_), String(_))
            | (List(_), List(_))
            | (Range(_), Range(_))
    )
}

fn elementwise(left: &[Value], right: &[Value], op: BinaryOp) -> Value {
    let items = left.iter().zip(right).map(|(a, b)| binary(op, a, b).unwrap_or_default());
    items.collect::<Vec<_>>().into()
}

fn dot(left: &[f64], right: &[f64]) -> f64 {
    left.iter().zip(right).map(|(a, b)| a * b).sum()
}

fn matrix(items: &[Value]) -> Option<Vec<Vec<f64>>> {
    let rows: Vec<Vec<f64>> = items.iter().map(Value::numbers).collect::<Option<_>>()?;
    rows.windows(2).all(|pair| pair[0].len() == pair[1].len()).then_some(rows)
}

fn vector_times_matrix(vector: &[f64], rows: &[Vec<f64>]) -> Vec<f64> {
    let columns = rows.first().map_or(0, Vec::len);
    (0..columns).map(|c| vector.iter().zip(rows).map(|(v, row)| v * row[c]).sum()).collect()
}

fn multiply_lists(left: &[Value], right: &[Value]) -> Result<Value, String> {
    let undefined = || "undefined operation (vector * vector)".to_owned();
    let (Some(first_left), Some(first_right)) = (left.first(), right.first()) else {
        return Err("Multiplication is undefined on empty vectors".into());
    };
    let numeric = |items: &[Value]| items.iter().map(Value::number).collect::<Option<Vec<f64>>>();
    match (first_left, first_right) {
        (Value::Number(_), Value::Number(_)) => {
            if left.len() != right.len() {
                let (l, r) = (left.len(), right.len());
                return Err(format!("vector*vector requires matching lengths ({l} != {r})"));
            }
            let (a, b) = numeric(left).zip(numeric(right)).ok_or_else(undefined)?;
            Ok(dot(&a, &b).into())
        }
        (Value::List(row), Value::Number(_)) => {
            if row.len() != right.len() {
                let (columns, length) = (row.len(), right.len());
                return Err(format!(
                    "matrix*vector requires matrix column count to match vector length ({columns} != {length})"
                ));
            }
            let (rows, vector) = matrix(left).zip(numeric(right)).ok_or_else(undefined)?;
            Ok(rows.iter().map(|row| dot(row, &vector)).collect())
        }
        (Value::Number(_), Value::List(_)) => {
            if left.len() != right.len() {
                let (length, rows) = (left.len(), right.len());
                return Err(format!(
                    "vector*matrix requires vector length to match matrix row count ({length} != {rows})"
                ));
            }
            let (vector, rows) = numeric(left).zip(matrix(right)).ok_or_else(undefined)?;
            Ok(vector_times_matrix(&vector, &rows).into_iter().collect())
        }
        (Value::List(row), Value::List(_)) => {
            if row.len() != right.len() {
                let (columns, rows) = (row.len(), right.len());
                return Err(format!(
                    "matrix*matrix requires left operand column count to match right operand row count ({columns} != {rows})"
                ));
            }
            let (a, b) = matrix(left).zip(matrix(right)).ok_or_else(undefined)?;
            Ok(a.iter().map(|row| vector_times_matrix(row, &b).into_iter().collect()).collect::<Vec<Value>>().into())
        }
        _ => Err(undefined()),
    }
}

/// Applies a binary operator. `&&` and `||` are handled by the interpreter because they
/// short-circuit. The error is the warning text; the result is then `undef`.
pub(crate) fn binary(op: BinaryOp, left: &Value, right: &Value) -> Result<Value, String> {
    use Value::{List, Number};
    let compare =
        |accept: fn(Ordering) -> bool| comparable(left, right).then(|| order(left, right).is_some_and(accept).into());
    let bits = |apply: fn(i64, i64) -> i64| {
        let (a, b) = left.number().zip(right.number())?;
        Some(Value::from(apply(to_bits(a), to_bits(b)) as f64))
    };
    let result = match (op, left, right) {
        (BinaryOp::Or, ..) => Some((left.truthy() || right.truthy()).into()),
        (BinaryOp::And, ..) => Some((left.truthy() && right.truthy()).into()),
        (BinaryOp::Eq, ..) => Some((left == right).into()),
        (BinaryOp::Ne, ..) => Some((left != right).into()),
        (BinaryOp::Lt, ..) => compare(Ordering::is_lt),
        (BinaryOp::Le, ..) => compare(Ordering::is_le),
        (BinaryOp::Gt, ..) => compare(Ordering::is_gt),
        (BinaryOp::Ge, ..) => compare(Ordering::is_ge),
        (BinaryOp::BitOr, ..) => bits(|a, b| a | b),
        (BinaryOp::BitAnd, ..) => bits(|a, b| a & b),
        (BinaryOp::Shl | BinaryOp::Shr, Number(_), Number(count)) if to_bits(*count) < 0 => {
            return Err("negative shift".into());
        }
        (BinaryOp::Shl | BinaryOp::Shr, Number(_), Number(count)) if to_bits(*count) >= 64 => {
            return Err("shift too large".into());
        }
        (BinaryOp::Shl, ..) => bits(|a, b| a << b),
        (BinaryOp::Shr, ..) => bits(|a, b| a >> b),
        (BinaryOp::Add, Number(a), Number(b)) => Some((a + b).into()),
        (BinaryOp::Sub, Number(a), Number(b)) => Some((a - b).into()),
        (BinaryOp::Mul, Number(a), Number(b)) => Some((a * b).into()),
        (BinaryOp::Div, Number(a), Number(b)) => Some((a / b).into()),
        (BinaryOp::Mod, Number(a), Number(b)) => Some((a % b).into()),
        (BinaryOp::Pow, Number(a), Number(b)) => Some(libm::pow(*a, *b).into()),
        (BinaryOp::Add | BinaryOp::Sub, List(a), List(b)) => Some(elementwise(a, b, op)),
        (BinaryOp::Mul, List(a), List(b)) => return multiply_lists(a, b),
        (BinaryOp::Mul | BinaryOp::Div, List(items), Number(_)) => {
            Some(items.iter().map(|item| binary(op, item, right).unwrap_or_default()).collect::<Vec<_>>().into())
        }
        (BinaryOp::Mul | BinaryOp::Div, Number(_), List(items)) => {
            Some(items.iter().map(|item| binary(op, left, item).unwrap_or_default()).collect::<Vec<_>>().into())
        }
        _ => None,
    };
    result.ok_or_else(|| format!("undefined operation ({} {} {})", left.type_name(), op.as_str(), right.type_name()))
}
