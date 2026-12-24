//! Built-in functions.

use crate::dxf;
use crate::interpreter::{ArgValue, EvalResult, Interpreter};
use crate::message::MessageKind;
use crate::named::NamedValues;
use crate::node::{Fragments, TextParams};
use crate::trig::{acos_degrees, asin_degrees, atan_degrees, atan2_degrees, cos_degrees, sin_degrees, tan_degrees};
use crate::value::{MAX_RANGE_STEPS, Value};
use rustc_hash::FxHashMap;
use scad_syntax::{Span, Symbol};
use std::rc::Rc;
use std::sync::LazyLock;

pub(crate) type Builtin = fn(&mut Interpreter, &'static str, &[ArgValue], Span) -> EvalResult<Value>;

/// The language level reported by `version()`.
const VERSION: [f64; 3] = [2026.0, 6.0, 4.0];

#[rustfmt::skip]
const FUNCTIONS: &[(&str, Builtin)] = &[
    ("abs", math), ("acos", math), ("asin", math), ("atan", math), ("ceil", math), ("cos", math), ("exp", math),
    ("floor", math), ("ln", math), ("log", log), ("round", math), ("sign", math), ("sin", math), ("sqrt", math),
    ("tan", math), ("atan2", math2), ("pow", math2), ("min", extremum), ("max", extremum), ("norm", norm),
    ("cross", cross), ("rands", rands), ("len", len), ("str", str), ("chr", chr), ("ord", ord), ("concat", concat),
    ("lookup", lookup), ("search", search), ("version", version), ("version_num", version),
    ("parent_module", parent_module), ("is_undef", is_type), ("is_bool", is_type), ("is_num", is_type),
    ("is_string", is_type), ("is_list", is_type), ("is_function", is_type), ("is_object", is_type),
    ("import", import), ("dxf_dim", dxf::dimension), ("dxf_cross", dxf::cross), ("object", object), ("has_key", has_key), ("textmetrics", textmetrics), ("fontmetrics", fontmetrics),
];

/// Every built-in function, for the editor's completion list.
pub static FUNCTION_NAMES: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| FUNCTIONS.iter().map(|(name, _)| *name).collect());

static BY_NAME: LazyLock<FxHashMap<Symbol, (&'static str, Builtin)>> =
    LazyLock::new(|| FUNCTIONS.iter().map(|entry| (Symbol::new(entry.0), *entry)).collect());

pub(crate) fn find(name: Symbol) -> Option<(&'static str, Builtin)> {
    BY_NAME.get(&name).copied()
}

fn bad_count(it: &mut Interpreter, name: &str, expected: &str, args: &[ArgValue], span: Span) {
    let found = args.len();
    it.warn(format!("{name}() number of parameters does not match: expected {expected}, found {found}"), span);
}

fn bad_type(it: &mut Interpreter, name: &str, place: &str, expected: &str, value: &Value, span: Span) {
    let found = value.type_name();
    it.warn(
        format!("{name}() parameter could not be converted: {place}: expected {expected}, found {found} ({value})"),
        span,
    );
}

/// Exactly `N` arguments, or a warning.
fn exactly<'a, const N: usize>(
    it: &mut Interpreter,
    name: &str,
    args: &'a [ArgValue],
    span: Span,
) -> Option<[&'a Value; N]> {
    let values: Vec<&Value> = args.iter().map(|arg| &arg.value).collect();
    let found = <[&Value; N]>::try_from(values).ok();
    if found.is_none() {
        bad_count(it, name, &N.to_string(), args, span);
    }
    found
}

fn number(it: &mut Interpreter, name: &str, index: usize, value: &Value, span: Span) -> Option<f64> {
    let number = value.number();
    if number.is_none() {
        bad_type(it, name, &format!("argument {index}"), "number", value, span);
    }
    number
}

fn list<'a>(it: &mut Interpreter, name: &str, index: usize, value: &'a Value, span: Span) -> Option<&'a [Value]> {
    let items = value.list();
    if items.is_none() {
        bad_type(it, name, &format!("argument {index}"), "vector", value, span);
    }
    items
}

fn math(it: &mut Interpreter, name: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let x = exactly::<1>(it, name, args, span).and_then(|[value]| number(it, name, 0, value, span));
    let Some(x) = x else { return Ok(Value::Undef) };
    let result = match name {
        "abs" => x.abs(),
        "acos" => acos_degrees(x),
        "asin" => asin_degrees(x),
        "atan" => atan_degrees(x),
        "ceil" => x.ceil(),
        "cos" => cos_degrees(x),
        "exp" => libm::exp(x),
        "floor" => x.floor(),
        "ln" => libm::log(x),
        "log" => libm::log10(x),
        "round" => x.round(),
        "sign" if x == 0.0 || x.is_nan() => 0.0,
        "sign" => x.signum(),
        "sin" => sin_degrees(x),
        "sqrt" => x.sqrt(),
        _ => tan_degrees(x),
    };
    Ok(result.into())
}

fn math2(it: &mut Interpreter, name: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let Some([a, b]) = exactly::<2>(it, name, args, span) else { return Ok(Value::Undef) };
    let Some(a) = number(it, name, 0, a, span) else { return Ok(Value::Undef) };
    let Some(b) = number(it, name, 1, b, span) else { return Ok(Value::Undef) };
    Ok(if name == "pow" { libm::pow(a, b) } else { atan2_degrees(a, b) }.into())
}

/// `log(x)` is the decimal logarithm and `log(base, x)` takes a base.
fn log(it: &mut Interpreter, name: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    if args.len() == 1 {
        return math(it, name, args, span);
    }
    let Some([base, x]) = exactly::<2>(it, name, args, span) else { return Ok(Value::Undef) };
    let Some(base) = number(it, name, 0, base, span) else { return Ok(Value::Undef) };
    let Some(x) = number(it, name, 1, x, span) else { return Ok(Value::Undef) };
    let result = match base {
        2.0 => x.log2(),
        10.0 => libm::log10(x),
        _ => libm::log(x) / libm::log(base),
    };
    Ok(result.into())
}

fn extremum(it: &mut Interpreter, name: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let single = match args {
        [] => {
            bad_count(it, name, "at least 1", args, span);
            return Ok(Value::Undef);
        }
        [arg] => arg.value.list(),
        _ => None,
    };
    if single.is_some_and(<[Value]>::is_empty) {
        let text = "number of parameters does not match: expected at least 1 vector element, found 0";
        it.warn(format!("{name}() {text}"), span);
        return Ok(Value::Undef);
    }
    let place = if single.is_some() { "vector element" } else { "argument" };
    let values: Vec<&Value> = match single {
        Some(items) => items.iter().collect(),
        None => args.iter().map(|arg| &arg.value).collect(),
    };
    let mut best: Option<f64> = None;
    for (index, value) in values.into_iter().enumerate() {
        let Some(x) = value.number() else {
            bad_type(it, name, &format!("{place} {index}"), "number", value, span);
            return Ok(Value::Undef);
        };
        let better = best.is_none_or(|best| if name == "min" { x < best } else { x > best });
        if better {
            best = Some(x);
        }
    }
    Ok(best.map(Value::Number).unwrap_or_default())
}

fn norm(it: &mut Interpreter, name: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let Some([value]) = exactly::<1>(it, name, args, span) else { return Ok(Value::Undef) };
    let Some(items) = list(it, name, 0, value, span) else { return Ok(Value::Undef) };
    let sum: Option<f64> = items.iter().map(|item| item.number().map(|x| x * x)).sum();
    if sum.is_none() {
        it.warn("Incorrect arguments to norm()", span);
    }
    Ok(sum.map(|sum| sum.sqrt().into()).unwrap_or_default())
}

fn cross(it: &mut Interpreter, name: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let Some([a, b]) = exactly::<2>(it, name, args, span) else { return Ok(Value::Undef) };
    if list(it, name, 0, a, span).is_none() || list(it, name, 1, b, span).is_none() {
        return Ok(Value::Undef);
    }
    if let (Some([ax, ay]), Some([bx, by])) = (a.vector(), b.vector()) {
        return Ok((ax * by - ay * bx).into());
    }
    if let (Some([ax, ay, az]), Some([bx, by, bz])) = (a.vector(), b.vector()) {
        return Ok([ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx].into_iter().collect());
    }
    it.warn("Invalid vector size of parameter for cross()", span);
    Ok(Value::Undef)
}

/// The Mersenne Twister, so that seeded `rands()` gives the same numbers as OpenSCAD.
pub(crate) struct Random {
    state: [u32; 624],
    index: usize,
}

impl Random {
    /// Used by `rands()` without a seed. The sequence is the same on every run, which keeps
    /// renders reproducible.
    pub fn unseeded() -> Self {
        Self::new(5489)
    }

    fn new(seed: u32) -> Self {
        let mut state = [seed; 624];
        for i in 1..state.len() {
            let previous = state[i - 1];
            state[i] = 1_812_433_253u32.wrapping_mul(previous ^ (previous >> 30)).wrapping_add(i as u32);
        }
        Self { state, index: 624 }
    }

    fn next(&mut self) -> u32 {
        if self.index == 624 {
            for i in 0..624 {
                let y = (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % 624] & 0x7fff_ffff);
                let twist = if y & 1 == 1 { 0x9908_b0df } else { 0 };
                self.state[i] = self.state[(i + 397) % 624] ^ (y >> 1) ^ twist;
            }
            self.index = 0;
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }

    /// A number from 0 up to but not including 1.
    fn unit(&mut self) -> f64 {
        let low = f64::from(self.next());
        let high = f64::from(self.next());
        ((low + high * 4_294_967_296.0) / 18_446_744_073_709_551_616.0).min(1.0f64.next_down())
    }
}

fn rands(it: &mut Interpreter, name: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    if args.len() != 3 && args.len() != 4 {
        bad_count(it, name, "3 or 4", args, span);
        return Ok(Value::Undef);
    }
    let mut numbers = [0.0; 4];
    for (index, (slot, arg)) in numbers.iter_mut().zip(args).enumerate() {
        let Some(value) = number(it, name, index, &arg.value, span) else { return Ok(Value::Undef) };
        *slot = value;
    }
    let [a, b, count, seed] = numbers;
    if a.is_nan() || b.is_nan() || !count.is_finite() || count > f64::from(MAX_RANGE_STEPS) * 10.0 {
        it.warn("rands() range min, max and count must be finite", span);
        return Ok(Value::Undef);
    }
    let [a, b] = [("min", a), ("max", b)].map(|(which, limit)| {
        if limit.is_finite() {
            return limit;
        }
        let limit = (f64::MAX / 2.0).copysign(limit);
        it.warn(format!("rands() range {which} cannot be infinite"), span);
        it.warn(format!("resetting to {limit:.6}"), span);
        limit
    });
    let (min, max) = (a.min(b), a.max(b));
    it.impure += 1;
    if args.len() == 4 {
        it.random = Random::new(seed_from(seed));
    }
    let count = count.max(0.0) as usize;
    Ok((0..count).map(|_| if min == max { min } else { min + (max - min) * it.random.unit() }).collect())
}

/// The remainder of a number divided by 2^31 - 1, which also tells fractions apart.
fn seed_from(value: f64) -> u32 {
    const BITS: i32 = 31;
    const MODULUS: u32 = (1 << BITS) - 1;
    const INFINITE: u32 = 314_159;
    if value.is_nan() {
        return 0;
    }
    let mut remainder = INFINITE;
    if value.is_finite() {
        let bits = value.abs().to_bits();
        let fraction = bits & ((1 << 52) - 1);
        let (mantissa, exponent) = match (bits >> 52) as i32 {
            0 => (fraction, -1074),
            exponent => (fraction | 1 << 52, exponent - 1075),
        };
        // Multiplying by a power of two rotates the bits of a remainder.
        let factor = 1u64 << exponent.rem_euclid(BITS);
        remainder = (mantissa % u64::from(MODULUS) * factor % u64::from(MODULUS)) as u32;
    }
    if value < 0.0 { remainder.wrapping_neg() } else { remainder }
}

fn len(it: &mut Interpreter, name: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let Some([value]) = exactly::<1>(it, name, args, span) else { return Ok(Value::Undef) };
    Ok(match value {
        Value::List(items) => (items.len() as f64).into(),
        Value::String(text) => (text.chars().count() as f64).into(),
        Value::Object(entries) => (entries.len() as f64).into(),
        other => {
            bad_type(it, name, "argument 0", "string", other, span);
            Value::Undef
        }
    })
}

fn str(it: &mut Interpreter, _: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    args.iter().try_for_each(|arg| it.check_printable(&arg.value, span))?;
    Ok(args.iter().map(|arg| arg.value.to_text()).collect::<String>().into())
}

fn chr(_: &mut Interpreter, _: &'static str, args: &[ArgValue], _: Span) -> EvalResult<Value> {
    fn append(value: &Value, out: &mut String) {
        match value {
            Value::Number(code) if *code >= 1.0 => out.extend(char::from_u32(*code as u32)),
            Value::List(items) => items.iter().for_each(|item| append(item, out)),
            Value::Range(range) if range.count() < MAX_RANGE_STEPS => {
                range.iter().for_each(|code| append(&code.into(), out));
            }
            _ => {}
        }
    }
    let mut text = String::new();
    args.iter().for_each(|arg| append(&arg.value, &mut text));
    Ok(text.into())
}

fn ord(it: &mut Interpreter, name: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let Some([value]) = exactly::<1>(it, name, args, span) else { return Ok(Value::Undef) };
    let Some(text) = value.str() else {
        bad_type(it, name, "argument 0", "string", value, span);
        return Ok(Value::Undef);
    };
    Ok(text.chars().next().map(|c| f64::from(u32::from(c)).into()).unwrap_or_default())
}

fn concat(_: &mut Interpreter, _: &'static str, args: &[ArgValue], _: Span) -> EvalResult<Value> {
    let mut items = Vec::new();
    for arg in args {
        match &arg.value {
            Value::List(list) => items.extend(list.iter().cloned()),
            other => items.push(other.clone()),
        }
    }
    Ok(items.into())
}

fn lookup(it: &mut Interpreter, name: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let Some([key, table]) = exactly::<2>(it, name, args, span) else { return Ok(Value::Undef) };
    let Some(key) = number(it, name, 0, key, span) else { return Ok(Value::Undef) };
    let Some(table) = list(it, name, 1, table, span) else { return Ok(Value::Undef) };
    let mut below: Option<[f64; 2]> = None;
    let mut above: Option<[f64; 2]> = None;
    for entry in table.iter().filter_map(Value::vector::<2>) {
        if entry[0] <= key && below.is_none_or(|best| entry[0] > best[0]) {
            below = Some(entry);
        }
        if entry[0] >= key && above.is_none_or(|best| entry[0] < best[0]) {
            above = Some(entry);
        }
    }
    Ok(match (below, above) {
        (Some([x0, y0]), Some([x1, y1])) if x1 > x0 => {
            let f = (key - x0) / (x1 - x0);
            (y1 * f + y0 * (1.0 - f)).into()
        }
        (Some([_, y]), _) | (None, Some([_, y])) => y.into(),
        (None, None) => Value::Undef,
    })
}

/// The rows whose text in `column` starts with each character of `text`. The error is the index of
/// a row without that column.
fn search_initials(text: &str, rows: &[Value], limit: usize, column: usize) -> Result<Vec<Vec<Value>>, usize> {
    let limit = if limit == 0 { usize::MAX } else { limit };
    let rows_for = |wanted: char| {
        let mut found = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            let cell = row.list().and_then(|row| row.get(column)).ok_or(index)?;
            if matches!(cell, Value::String(cell) if cell.starts_with(wanted)) {
                found.push(Value::Number(index as f64));
                // Rows after the last match are not looked at, valid or not.
                if found.len() == limit {
                    break;
                }
            }
        }
        Ok(found)
    };
    text.chars().map(rows_for).collect()
}

fn search(it: &mut Interpreter, _: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    if args.len() < 2 {
        it.warn("search() number of parameters does not match: expected at least 2", span);
        return Ok(Value::Undef);
    }
    let table = &args[1].value;
    let option = |index: usize, default| args.get(index).and_then(|arg| arg.value.number()).unwrap_or(default) as usize;
    let (limit, column) = (option(2, 1.0), option(3, 0.0));
    let matches = |wanted: &Value| -> Vec<Value> {
        let hit = |entry: &Value| {
            (column == 0 && entry == wanted) || entry.list().is_some_and(|row| row.get(column) == Some(wanted))
        };
        let found = table.list().unwrap_or_default().iter().enumerate().filter(|(_, entry)| hit(entry));
        found.map(|(i, _)| Value::Number(i as f64)).take(if limit == 0 { usize::MAX } else { limit }).collect()
    };
    // With a limit of one, matches are returned directly instead of as lists.
    let collect = |per_item: Vec<Vec<Value>>, keep_empty: bool| -> Value {
        if limit != 1 {
            return per_item.into_iter().map(Value::from).collect::<Vec<_>>().into();
        }
        let items = per_item.into_iter().filter_map(|mut found| match found.pop() {
            Some(index) => Some(index),
            None => keep_empty.then(|| Vec::new().into()),
        });
        items.collect::<Vec<_>>().into()
    };
    Ok(match &args[0].value {
        wanted @ Value::Number(_) => matches(wanted).into(),
        Value::String(text) => {
            if let Value::List(rows) = table {
                return Ok(match search_initials(text, rows, limit, column) {
                    Ok(found) => collect(found, false),
                    Err(index) => {
                        let (needed, entry) = (column + 1, &rows[index]);
                        it.warn(format!("Invalid entry in search vector at index {index}, required number of values in the entry: {needed}. Invalid entry: {entry}"), span);
                        Vec::new().into()
                    }
                });
            }
            let found = text.chars().map(|c| match table {
                Value::String(haystack) => {
                    let positions = haystack.chars().enumerate().filter(|(_, h)| *h == c);
                    let limit = if limit == 0 { usize::MAX } else { limit };
                    positions.map(|(i, _)| Value::Number(i as f64)).take(limit).collect()
                }
                _ => Vec::new(),
            });
            collect(found.collect(), false)
        }
        Value::List(items) => collect(items.iter().map(matches).collect(), true),
        _ => Value::Undef,
    })
}

fn version(_: &mut Interpreter, name: &'static str, _: &[ArgValue], _: Span) -> EvalResult<Value> {
    let [year, month, day] = VERSION;
    Ok(if name == "version" { VERSION.into_iter().collect() } else { (year * 10_000.0 + month * 100.0 + day).into() })
}

fn parent_module(it: &mut Interpreter, _: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let level = args.first().map_or(Some(1.0), |arg| arg.value.number());
    let Some(level) = level.filter(|level| *level >= 0.0) else { return Ok(Value::Undef) };
    it.impure += 1;
    let count = it.module_names.len();
    if level as usize >= count {
        it.warn(format!("Parent module index ({level}) greater than the number of modules on the stack"), span);
        return Ok(Value::Undef);
    }
    Ok(it.module_names[count - 1 - level as usize].as_str().into())
}

fn is_type(it: &mut Interpreter, name: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let Some([value]) = exactly::<1>(it, name, args, span) else { return Ok(Value::Undef) };
    Ok(match name {
        "is_undef" => value.is_undef(),
        "is_bool" => matches!(value, Value::Bool(_)),
        "is_num" => value.number().is_some_and(|x| !x.is_nan()),
        "is_string" => matches!(value, Value::String(_)),
        "is_list" => matches!(value, Value::List(_)),
        "is_function" => matches!(value, Value::Function(_)),
        _ => matches!(value, Value::Object(_)),
    }
    .into())
}

fn object(it: &mut Interpreter, _: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    const RULE: &str =
        "In an unnamed list, entries must be [key,value] to set or [key] to delete. The key must be <string>.";
    let mut entries = NamedValues::default();
    for (index, arg) in args.iter().enumerate() {
        let place = format!("object(Argument {index}");
        match (arg.name, &arg.value) {
            (Some(name), value) => entries.set(name, value.clone()),
            (None, Value::Object(other)) => other.iter().for_each(|(name, value)| entries.set(name, value.clone())),
            (None, Value::List(pairs)) => {
                for (element, pair) in pairs.iter().enumerate() {
                    let problem = match pair.list() {
                        Some([Value::String(key)]) => {
                            entries.remove(Symbol::new(key));
                            continue;
                        }
                        Some([Value::String(key), value]) => {
                            entries.set(Symbol::new(key), value.clone());
                            continue;
                        }
                        Some([key] | [key, _]) => {
                            format!("The key of the entry is not <string> but <{}>.", key.type_name())
                        }
                        Some(items) => {
                            format!("Entry length is {}, must be 1 [key] or 2 [key,value].", items.len())
                        }
                        None => format!("Entry type is not a list, it is <{}>.", pair.type_name()),
                    };
                    it.warn(format!("{place} [Element {element}]) {problem} {RULE}"), span);
                    return Ok(Value::Undef);
                }
            }
            (None, other) => {
                let found = other.type_name();
                let text = format!("An unnamed argument must be either <object> or <list>, it is <{found}>.");
                it.warn(format!("{place} <{found}>) {text}"), span);
                return Ok(Value::Undef);
            }
        }
    }
    Ok(Value::Object(entries.into()))
}

/// `import("data.json")` as an expression.
fn import(it: &mut Interpreter, _: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let [file] = it.bind_builtin(args, ["file"], 1, span);
    let name = file.str().unwrap_or_default();
    let Some((_, data)) = it.files.resolve(it.program.folder(span), name) else {
        it.warn(format!("Can't open import file '{name}'."), span);
        return Ok(Value::Undef);
    };
    match serde_json::from_slice(&data) {
        Ok(json) => Ok(from_json(json)),
        Err(error) => {
            it.warn(format!("Can't read '{name}' as JSON: {error}"), span);
            Ok(Value::Undef)
        }
    }
}

fn from_json(json: serde_json::Value) -> Value {
    use serde_json::Value as Json;
    match json {
        Json::Null => Value::Undef,
        Json::Bool(value) => value.into(),
        Json::Number(value) => value.as_f64().map(Value::Number).unwrap_or_default(),
        Json::String(text) => text.into(),
        Json::Array(items) => items.into_iter().map(from_json).collect::<Vec<_>>().into(),
        Json::Object(entries) => {
            let entries = entries.into_iter().map(|(name, value)| (Symbol::new(&name), from_json(value)));
            Value::Object(Rc::new(entries.collect()))
        }
    }
}

fn has_key(it: &mut Interpreter, name: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let Some([object, key]) = exactly::<2>(it, name, args, span) else { return Ok(Value::Undef) };
    Ok(match (object, key.str()) {
        (Value::Object(entries), Some(key)) => entries.get(Symbol::new(key)).is_some().into(),
        _ => Value::Undef,
    })
}

fn make_object(entries: Vec<(&str, Value)>) -> Value {
    Value::Object(entries.into_iter().map(|(name, value)| (Symbol::new(name), value)).collect::<NamedValues>().into())
}

fn textmetrics(it: &mut Interpreter, _: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let text = text_params(it, args, span);
    let metrics = it.measurer.text_metrics(&text);
    let pair = |values: [f64; 2]| values.into_iter().collect::<Value>();
    Ok(make_object(vec![
        ("position", pair(metrics.position)),
        ("size", pair(metrics.size)),
        ("ascent", metrics.ascent.into()),
        ("descent", metrics.descent.into()),
        ("offset", pair(metrics.offset)),
        ("advance", pair(metrics.advance)),
    ]))
}

fn fontmetrics(it: &mut Interpreter, _: &'static str, args: &[ArgValue], span: Span) -> EvalResult<Value> {
    let [size, font] = it.bind_builtin(args, ["size", "font"], 2, span);
    let metrics = it.measurer.font_metrics(font.str().unwrap_or(""), size.finite().unwrap_or(10.0));
    Ok(make_object(vec![
        (
            "nominal",
            make_object(vec![("ascent", metrics.nominal_ascent.into()), ("descent", metrics.nominal_descent.into())]),
        ),
        ("max", make_object(vec![("ascent", metrics.max_ascent.into()), ("descent", metrics.max_descent.into())])),
        ("interline", metrics.interline.into()),
        ("font", make_object(vec![("family", metrics.family.into()), ("style", metrics.style.into())])),
    ]))
}

/// Guesses the ISO 15924 script from the first letter.
fn guess_script(text: &str) -> &'static str {
    let Some(c) = text.chars().find(|c| c.is_alphabetic()) else { return if text.is_empty() { "" } else { "Latn" } };
    match u32::from(c) {
        0x0370..=0x03ff => "Grek",
        0x0400..=0x052f => "Cyrl",
        0x0590..=0x05ff => "Hebr",
        0x0600..=0x06ff => "Arab",
        0x0900..=0x097f => "Deva",
        0x3040..=0x309f => "Hira",
        0x30a0..=0x30ff => "Kana",
        0x4e00..=0x9fff => "Hani",
        0xac00..=0xd7af => "Hang",
        _ => "Latn",
    }
}

/// Reads the parameters shared by `text()` and `textmetrics()`.
pub(crate) fn text_params(it: &mut Interpreter, args: &[ArgValue], span: Span) -> TextParams {
    let fragments: Fragments = it.fragments(span);
    let names = ["text", "size", "font", "direction", "language", "script", "halign", "valign", "spacing"];
    let [text, size, font, direction, language, script, halign, valign, spacing] =
        it.bind_builtin(args, names, 3, span);
    let mut string = |name: &str, value: Value, default: &str| match value {
        Value::String(text) => text.to_string(),
        Value::Undef => default.to_owned(),
        other => {
            let found = other.type_name();
            let text = format!("text(..., {name}={other}) Invalid type: expected string, found {found}");
            it.message(MessageKind::Warning, text, Some(span));
            default.to_owned()
        }
    };
    let text = string("text", text, "");
    let script = string("script", script, "");
    let script = match script.chars().next() {
        Some(first) => first.to_uppercase().chain(script.chars().skip(1).flat_map(char::to_lowercase)).collect(),
        None => guess_script(&text).to_owned(),
    };
    TextParams {
        size: size.finite().unwrap_or(10.0),
        font: string("font", font, ""),
        spacing: spacing.finite().unwrap_or(1.0),
        direction: string("direction", direction, "ltr"),
        language: string("language", language, "en"),
        halign: string("halign", halign, "default"),
        valign: string("valign", valign, "default"),
        text,
        script,
        fragments,
    }
}
