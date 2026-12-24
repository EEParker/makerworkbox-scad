use crate::named::NamedValues;
use crate::program::Body;
use crate::value::Value;
use scad_syntax::Symbol;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

/// The children passed to a user-defined module, and the scope they were written in.
pub(crate) struct Children {
    pub body: Arc<Body>,
    pub scope: Rc<Scope>,
}

/// A lexical scope. Special (`$`) variables are not stored here; they live on the interpreter's
/// dynamic stack.
#[derive(Default)]
pub(crate) struct Scope {
    variables: RefCell<NamedValues>,
    pub parent: Option<Rc<Scope>>,
    /// Functions and modules defined in this scope.
    pub body: Option<Arc<Body>>,
    /// Set on file scopes: index of the program unit, for `use` lookups.
    pub unit: Option<usize>,
    /// Set on the scope of a user-defined module call.
    pub children: Option<Rc<Children>>,
    /// A function literal refers to this scope, so it must be cleared to break the cycle.
    pub captured: Cell<bool>,
}

impl Scope {
    pub fn child(parent: &Rc<Scope>) -> Self {
        Self { parent: Some(parent.clone()), ..Self::default() }
    }

    pub fn with_body(parent: Option<Rc<Scope>>, body: Arc<Body>) -> Self {
        Self { parent, body: Some(body), ..Self::default() }
    }

    pub fn set(&self, name: Symbol, value: Value) {
        self.variables.borrow_mut().set(name, value);
    }

    pub fn get_local(&self, name: Symbol) -> Option<Value> {
        self.variables.borrow().get(name).cloned()
    }

    /// A scope with the same parent and a copy of the variables.
    pub fn duplicate(&self) -> Self {
        Self { variables: self.variables.clone(), parent: self.parent.clone(), ..Self::default() }
    }

    pub fn clear(&self) {
        self.variables.take();
    }

    /// This scope and its parents, innermost first.
    pub fn chain(self: &Rc<Self>) -> impl Iterator<Item = &Rc<Scope>> {
        std::iter::successors(Some(self), |scope| scope.parent.as_ref())
    }
}
