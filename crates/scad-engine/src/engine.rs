#[cfg(not(target_arch = "wasm32"))]
use crate::installed_fonts::InstalledFonts;
use scad_eval::{FileSource, Message, MessageKind, Node, Options, Program, Session, evaluate};
use scad_geom::{Fonts, Rendered, Renderer};

/// Stack for evaluation, which recurses once per nested call in the source.
#[cfg(not(target_arch = "wasm32"))]
const STACK_SIZE: usize = 1 << 30;

/// What to run.
pub struct Job<'a> {
    pub path: &'a str,
    pub files: &'a (dyn FileSource + Sync),
    /// Values for top-level variables, as source text.
    pub overrides: &'a [(String, String)],
    pub options: Options,
    /// Polled while running; return `true` to stop.
    pub cancelled: &'a (dyn Fn() -> bool + Sync),
}

pub struct Outcome {
    pub program: Program,
    pub root: Node,
    pub rendered: Rendered,
    /// Console output in the order it was produced.
    pub messages: Vec<Message>,
    /// The run stopped early because of a failed assertion or because it was cancelled.
    pub aborted: bool,
}

/// One line of console output with its position in the source.
#[derive(Clone, Debug, PartialEq)]
pub struct LogLine {
    pub kind: MessageKind,
    /// The line as OpenSCAD prints it.
    pub text: String,
    /// The file and line (counted from 1) that the message is about.
    pub location: Option<(String, u32)>,
}

impl Outcome {
    pub fn log(&self) -> impl Iterator<Item = LogLine> {
        self.messages.iter().map(|message| LogLine {
            kind: message.kind,
            text: message.render(&self.program),
            location: message.span.map(|span| {
                let (path, line) = self.program.location(span);
                (path.to_owned(), line)
            }),
        })
    }

    pub fn has_errors(&self) -> bool {
        self.messages.iter().any(|message| message.kind == MessageKind::Error)
    }
}

/// Whether a file extension or the name of a format stands for STEP, which [`Engine::step`] writes.
pub fn is_step(format: &str) -> bool {
    ["step", "stp"].iter().any(|name| name.eq_ignore_ascii_case(format))
}

/// Runs programs. Keeping one engine makes later runs faster, because unchanged files and
/// unchanged geometry are reused.
pub struct Engine {
    session: Session,
    pub(crate) renderer: Renderer,
    #[cfg(not(target_arch = "wasm32"))]
    installed_fonts: InstalledFonts,
}

impl Default for Engine {
    fn default() -> Self {
        #[allow(unused_mut)]
        let mut fonts = Fonts::default();
        #[cfg(feature = "fonts")]
        for data in EMBEDDED_FONTS {
            fonts.add(*data);
        }
        Self {
            session: Session::default(),
            renderer: Renderer::new(fonts),
            #[cfg(not(target_arch = "wasm32"))]
            installed_fonts: InstalledFonts::default(),
        }
    }
}

impl Engine {
    pub fn fonts(&self) -> &Fonts {
        self.renderer.fonts()
    }

    pub fn fonts_mut(&mut self) -> &mut Fonts {
        self.renderer.fonts_mut()
    }

    /// Runs the source without computing geometry.
    pub fn evaluate(&mut self, job: &Job) -> Outcome {
        with_deep_stack(|| self.run(job, false, &[]))
    }

    /// Runs the source and computes its geometry.
    pub fn render(&mut self, job: &Job) -> Outcome {
        with_deep_stack(|| self.run(job, true, &[]))
    }

    /// Render a view with selected operations omitted. Paths are relative to the effective root.
    pub fn render_visible(&mut self, job: &Job, hidden: &[Vec<usize>]) -> Outcome {
        with_deep_stack(|| self.run(job, true, hidden))
    }

    /// Writes the solid of a run as a STEP file with exact surfaces. Messages about what is flat in
    /// it are added to those of the run. The error is a message for the user, also when only the exact
    /// form of the model has one.
    pub fn step(&self, outcome: &mut Outcome, cancelled: &(dyn Fn() -> bool + Sync)) -> Result<Vec<u8>, String> {
        let step = with_deep_stack(|| self.renderer.step(&outcome.root, cancelled))?;
        for message in step.messages {
            if outcome.messages.contains(&message) {
                continue;
            }
            if message.kind == MessageKind::Error {
                return Err(message.render(&outcome.program));
            }
            outcome.messages.push(message);
        }
        Ok(step.text.into_bytes())
    }

    fn run(&mut self, job: &Job, geometry: bool, hidden: &[Vec<usize>]) -> Outcome {
        #[allow(unused_mut)]
        let mut outcome = self.run_once(job, geometry, hidden);
        #[cfg(not(target_arch = "wasm32"))]
        if self.installed_fonts.add_missing(&mut self.renderer) && !(job.cancelled)() {
            outcome = self.run_once(job, geometry, hidden);
        }
        outcome
    }

    fn run_once(&mut self, job: &Job, geometry: bool, hidden: &[Vec<usize>]) -> Outcome {
        let program = self.session.load(job.path, job.files, job.overrides);
        let mut evaluation = evaluate(&program, job.files, self.renderer.fonts(), &job.options, job.cancelled);
        if !hidden.is_empty() {
            hide_operations(&mut evaluation.root, hidden);
        }
        let mut messages = evaluation.messages;
        let mut rendered = Rendered::default();
        // A failed assertion still shows what was built before it.
        let cancelled = (job.cancelled)();
        if geometry && !cancelled {
            rendered = self.renderer.render(&evaluation.root, job.cancelled);
            messages.append(&mut rendered.messages);
        }
        let aborted = evaluation.aborted || cancelled || rendered.cancelled;
        Outcome { program, root: evaluation.root, rendered, messages, aborted }
    }
}

/// Keep sibling indices and the hidden row's source span. An empty Flow is absent
/// even inside an intersection or a difference.
fn hide_operations(root: &mut Node, hidden: &[Vec<usize>]) {
    fn marked(node: &mut Node) -> Option<&mut Node> {
        if node.modifiers.root { Some(node) } else { node.children.iter_mut().find_map(marked) }
    }
    let root = if std::ptr::eq(scad_geom::effective_root(root), root) { root } else { marked(root).unwrap() };
    for path in hidden {
        if let Some(node) = path.iter().try_fold(&mut *root, |node, &i| node.children.get_mut(i)) {
            node.kind = scad_eval::NodeKind::Flow;
            node.children.clear();
        }
    }
}

/// Deeply recursive programs need more stack than the calling thread may have.
#[cfg(not(target_arch = "wasm32"))]
fn with_deep_stack<T: Send>(action: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().name("scad-engine".into()).stack_size(STACK_SIZE);
        let handle = thread.spawn_scoped(scope, action).expect("the system can start a thread");
        handle.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

#[cfg(target_arch = "wasm32")]
fn with_deep_stack<T>(action: impl FnOnce() -> T) -> T {
    action()
}

#[cfg(feature = "fonts")]
const EMBEDDED_FONTS: &[&[u8]] = &[
    include_bytes!("../fonts/LiberationSans-Regular.ttf"),
    include_bytes!("../fonts/LiberationSans-Bold.ttf"),
    include_bytes!("../fonts/LiberationSans-Italic.ttf"),
    include_bytes!("../fonts/LiberationSans-BoldItalic.ttf"),
    include_bytes!("../fonts/LiberationMono-Regular.ttf"),
    include_bytes!("../fonts/LiberationMono-Bold.ttf"),
    include_bytes!("../fonts/LiberationMono-Italic.ttf"),
    include_bytes!("../fonts/LiberationMono-BoldItalic.ttf"),
    include_bytes!("../fonts/LiberationSerif-Regular.ttf"),
    include_bytes!("../fonts/LiberationSerif-Bold.ttf"),
    include_bytes!("../fonts/LiberationSerif-Italic.ttf"),
    include_bytes!("../fonts/LiberationSerif-BoldItalic.ttf"),
];
