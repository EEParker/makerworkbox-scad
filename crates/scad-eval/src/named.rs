use crate::value::Value;
use rustc_hash::FxHashMap;
use scad_syntax::Symbol;

/// Larger collections get a hash index.
const INDEX_THRESHOLD: usize = 12;

/// Values by name, in the order they were added: the variables of a scope or the entries of an
/// object.
#[derive(Clone, Default)]
pub(crate) struct NamedValues {
    entries: Vec<(Symbol, Value)>,
    index: Option<FxHashMap<Symbol, usize>>,
}

impl NamedValues {
    fn position(&self, name: Symbol) -> Option<usize> {
        match &self.index {
            Some(index) => index.get(&name).copied(),
            None => self.entries.iter().position(|(n, _)| *n == name),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = (Symbol, &Value)> {
        self.entries.iter().map(|(name, value)| (*name, value))
    }

    pub fn get(&self, name: Symbol) -> Option<&Value> {
        self.position(name).map(|position| &self.entries[position].1)
    }

    pub fn set(&mut self, name: Symbol, value: Value) {
        if let Some(position) = self.position(name) {
            self.entries[position].1 = value;
            return;
        }
        self.entries.push((name, value));
        if let Some(index) = &mut self.index {
            index.insert(name, self.entries.len() - 1);
        } else if self.entries.len() > INDEX_THRESHOLD {
            self.index = Some(self.entries.iter().enumerate().map(|(i, (n, _))| (*n, i)).collect());
        }
    }

    pub fn remove(&mut self, name: Symbol) {
        let Some(position) = self.position(name) else { return };
        self.entries.remove(position);
        if let Some(index) = &mut self.index {
            index.remove(&name);
            index.values_mut().filter(|other| **other > position).for_each(|other| *other -= 1);
        }
    }
}

impl PartialEq for NamedValues {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

impl FromIterator<(Symbol, Value)> for NamedValues {
    fn from_iter<I: IntoIterator<Item = (Symbol, Value)>>(entries: I) -> Self {
        let mut result = Self::default();
        entries.into_iter().for_each(|(name, value)| result.set(name, value));
        result
    }
}
