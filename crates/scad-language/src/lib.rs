//! Editor support for OpenSCAD source.
//!
//! [`Language`] answers questions about one position in a file: what could be typed there, what a
//! name means, where it is defined and used, and which argument is being written. Offsets are bytes.

mod context;
mod definitions;
mod language;
mod names;
mod outline;
pub mod reference;
mod references;

pub use definitions::Definition;
pub use language::{Completion, CompletionList, Hover, Language, SignatureHelp};
pub use outline::{Fold, OutlineItem, folds, outline};
pub use reference::{Entry, Kind, ParameterInfo, REFERENCE};
pub use references::{Reference, References};
