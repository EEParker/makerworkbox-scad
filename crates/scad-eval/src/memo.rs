//! Remembers what expensive functions return.
//!
//! Libraries such as BOSL2 calculate the same things for every copy of a part. A function gives the
//! same result again if its arguments and the `$` variables that it reads are the same, and if it
//! neither prints anything nor asks for random numbers. Only functions of files count, because the
//! variables around them never change once the file is read.

use crate::interpreter::{ArgValue, Interpreter};
use crate::value::{Closure, Value};
use rustc_hash::{FxHashMap, FxHasher};
use scad_syntax::Symbol;
use scad_syntax::ast::Lambda;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

/// Functions that evaluate fewer expressions than this are called again.
const MIN_STEPS: u64 = 200;
/// Everything that is remembered has at most this many numbers and other items.
const MAX_ITEMS: usize = 4_000_000;
/// Bytes of a text that count as one item.
const ITEM_SIZE: usize = 16;
/// After this many calls it is known whether a function gets the same arguments again.
const TRIAL: u32 = 64;
/// One repeated call among so many is worth the effort.
const MIN_SHARE: u32 = 16;

/// A `$` variable that a function or a file reads from its caller, and its value there.
#[derive(Clone)]
pub(crate) struct Read {
    pub name: Symbol,
    /// Its position among all of them, counted from 1, or 0 if it does not exist.
    pub place: usize,
    pub value: Option<Value>,
}

#[derive(Default)]
struct Experience {
    /// Expressions that a call evaluates, on average.
    steps: u64,
    stored: u32,
    repeated: u32,
}

struct Entry {
    args: Vec<(Option<Symbol>, Value)>,
    reads: Vec<Read>,
    result: Value,
}

#[derive(Default)]
pub(crate) struct Memo {
    experience: FxHashMap<*const Lambda, Experience>,
    entries: FxHashMap<Key, Vec<Entry>>,
    items: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    lambda: *const Lambda,
    /// The file whose variables the function sees. Several files can include the same function.
    unit: usize,
    args: u64,
}

/// A call whose result may be remembered.
pub(crate) struct Call {
    key: Key,
    args: Vec<(Option<Symbol>, Value)>,
    budget: usize,
}

impl Memo {
    /// Prepares a call, if the function is worth it and the arguments can be compared quickly.
    pub fn call(&self, target: &Closure, args: &[ArgValue]) -> Option<Call> {
        let lambda = Arc::as_ptr(&target.lambda);
        let unit = target.scope.unit?;
        let Experience { steps, stored, repeated } = self.experience.get(&lambda)?;
        if *steps < MIN_STEPS || (*stored >= TRIAL && repeated * MIN_SHARE < *stored) {
            return None;
        }
        let budget = *steps as usize;
        let mut left = budget;
        let mut hasher = FxHasher::default();
        for ArgValue { name, value } in args {
            name.hash(&mut hasher);
            digest(value, &mut hasher, &mut left)?;
        }
        let args = args.iter().map(|arg| (arg.name, arg.value.clone())).collect();
        Some(Call { key: Key { lambda, unit, args: hasher.finish() }, args, budget })
    }

    /// Learns how much work a call was.
    pub fn learn(&mut self, target: &Closure, steps: u64) {
        let experience = self.experience.entry(Arc::as_ptr(&target.lambda)).or_default();
        experience.steps = if experience.steps == 0 { steps } else { (experience.steps * 3 + steps) / 4 };
    }

    fn store(&mut self, Call { key, args, budget }: Call, reads: Vec<Read>, result: &Value) {
        let mut left = budget;
        let mut hasher = FxHasher::default();
        let values = reads.iter().filter_map(|read| read.value.as_ref()).chain([result]);
        for value in values {
            if digest(value, &mut hasher, &mut left).is_none() {
                return;
            }
        }
        if self.items > MAX_ITEMS {
            self.entries.clear();
            self.items = 0;
        }
        self.items += 2 * budget - left;
        self.experience.entry(key.lambda).or_default().stored += 1;
        self.entries.entry(key).or_default().push(Entry { args, reads, result: result.clone() });
    }
}

impl Interpreter<'_> {
    /// The result of an earlier call that was the same.
    pub fn recall(&mut self, call: &Call) -> Option<Value> {
        let entries = self.memo.entries.get(&call.key)?;
        let is_same = |entry: &&Entry| {
            entry.args.len() == call.args.len()
                && entry.args.iter().zip(&call.args).all(|(a, b)| a.0 == b.0 && is_identical(&a.1, &b.1))
                && entry.reads.iter().all(|read| match (&read.value, self.find_special(read.name).1) {
                    (Some(before), Some(now)) => is_identical(before, now),
                    (None, None) => true,
                    _ => false,
                })
        };
        let entry = entries.iter().find(is_same)?;
        let result = entry.result.clone();
        let names: Vec<Symbol> = entry.reads.iter().map(|read| read.name).collect();
        // Whatever contains this call depends on the same variables.
        for name in names {
            self.special(name);
        }
        self.memo.experience.entry(call.key.lambda).or_default().repeated += 1;
        Some(result)
    }

    pub fn remember(&mut self, call: Call, reads: Vec<Read>, result: &Value) {
        self.memo.store(call, reads, result);
    }
}

/// Adds a value to a hash. Nothing if it has too many items, or a function, which can depend on
/// variables that change.
fn digest(value: &Value, hasher: &mut FxHasher, left: &mut usize) -> Option<()> {
    *left = left.checked_sub(1)?;
    std::mem::discriminant(value).hash(hasher);
    match value {
        Value::Undef => {}
        Value::Bool(value) => value.hash(hasher),
        Value::Number(value) => value.to_bits().hash(hasher),
        Value::String(text) => {
            *left = left.checked_sub(text.len() / ITEM_SIZE)?;
            text.hash(hasher);
        }
        Value::List(items) => {
            items.len().hash(hasher);
            for item in items.iter() {
                digest(item, hasher, left)?;
            }
        }
        Value::Range(range) => [range.start, range.step, range.end].map(f64::to_bits).hash(hasher),
        Value::Function(_) | Value::Object(_) => return None,
    }
    Some(())
}

/// Whether nothing can tell two values apart.
fn is_identical(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Undef, Value::Undef) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Number(a), Value::Number(b)) => a.to_bits() == b.to_bits(),
        (Value::String(a), Value::String(b)) => a == b,
        (Value::List(a), Value::List(b)) => {
            Rc::ptr_eq(a, b) || a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| is_identical(a, b))
        }
        (Value::Range(a), Value::Range(b)) => {
            [a.start, a.step, a.end].map(f64::to_bits) == [b.start, b.step, b.end].map(f64::to_bits)
        }
        _ => false,
    }
}
