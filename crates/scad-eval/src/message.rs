use crate::Program;
use scad_syntax::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Echo,
    Warning,
    Deprecated,
    Error,
    Trace,
}

/// One line of console output.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub kind: MessageKind,
    pub text: String,
    /// Where the message comes from; `echo` output has no location in the console text.
    pub span: Option<Span>,
}

impl Message {
    /// The console line as OpenSCAD prints it.
    pub fn render(&self, program: &Program) -> String {
        let label = match self.kind {
            MessageKind::Echo => return format!("ECHO: {}", self.text),
            MessageKind::Warning => "WARNING",
            MessageKind::Deprecated => "DEPRECATED",
            MessageKind::Error => "ERROR",
            MessageKind::Trace => "TRACE",
        };
        match self.span {
            Some(span) => {
                let (path, line) = program.location(span);
                format!("{label}: {} in file {path}, line {line}", self.text)
            }
            None => format!("{label}: {}", self.text),
        }
    }
}
