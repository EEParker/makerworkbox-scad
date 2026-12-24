use crate::items::{Item, Role};
use crate::tables;

const INDENT: usize = 4;

/// The white space before each item and after the last one.
pub(crate) fn gaps(source: &str, items: &[Item]) -> Vec<String> {
    let mut layout = Layout {
        items,
        padding: tables::padding(source, items),
        aligned: aligned_lists(items),
        annotated: annotated(items),
        gaps: Vec::with_capacity(items.len() + 1),
        frames: vec![Frame::new(0, 0, Some(Statement::default()))],
        column: 0,
        line: 0,
        begun: None,
        trailing: false,
        comments: Vec::new(),
    };
    for index in 0..items.len() {
        layout.place(index);
    }
    layout.gaps.push(if items.is_empty() { "" } else { "\n" }.into());
    if source.starts_with('\u{feff}') {
        layout.gaps[0].insert(0, '\u{feff}');
    }
    layout.align_comments(source);
    layout.gaps
}

/// Marks the items on lines that end in a `//` comment, up to it.
fn annotated(items: &[Item]) -> Vec<bool> {
    let mut annotated = vec![false; items.len()];
    let mut follows = false;
    for (index, item) in items.iter().enumerate().rev() {
        follows |= item.role == Role::LineComment;
        annotated[index] = follows;
        follows &= item.breaks == 0;
    }
    annotated
}

/// Marks each `[` whose elements line up below the first one, which is on the line of the bracket.
fn aligned_lists(items: &[Item]) -> Vec<bool> {
    let mut aligned = vec![false; items.len()];
    let mut open: Vec<(usize, bool)> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if item.breaks > 0 {
            // Only the first line break inside a bracket counts, and only if it is not in another one.
            let innermost = open.len().saturating_sub(1);
            for (depth, (bracket, decided)) in open.iter_mut().enumerate().filter(|(_, (_, decided))| !decided) {
                *decided = true;
                let first = &items[*bracket + 1];
                let is_list = items[*bracket].is("[") && first.role != Role::Keyword;
                aligned[*bracket] =
                    depth == innermost && is_list && first.breaks == 0 && first.role != Role::LineComment;
            }
        }
        match item.role {
            Role::Open => open.push((index, false)),
            Role::Close => {
                open.pop();
            }
            _ => {}
        }
    }
    aligned
}

/// A block or a bracket that is open. All positions are columns.
struct Frame {
    /// Where the closing bracket goes when it begins a line.
    base: usize,
    /// Where the statements or elements begin.
    content: usize,
    /// Where the current line begins, or the line that led into the brackets that it closes.
    line: usize,
    /// The statement in progress if this is a block.
    statement: Option<Statement>,
    /// The current element begins on the line of the opening bracket.
    on_first_line: bool,
    /// The `? :` around the current position, outermost first.
    choices: Vec<Choice>,
}

impl Frame {
    fn new(base: usize, content: usize, statement: Option<Statement>) -> Self {
        Self { base, content, line: base, statement, on_first_line: false, choices: Vec::new() }
    }

    /// Where a `?` begins a line, or the condition of the next choice, if this is inside of one.
    fn condition(&self) -> Option<usize> {
        let choice = self.choices.last()?;
        Some(choice.line.unwrap_or(if choice.is_else { choice.column } else { choice.column + INDENT }))
    }

    /// Follows the parts of `? :`. `column` is where the line begins if the item begins one.
    fn choose(&mut self, item: &Item, column: Option<usize>, otherwise: usize) {
        match item.role {
            Role::Comma | Role::Semicolon => self.choices.clear(),
            Role::Infix if item.is("?") => {
                let column = column.or(self.condition()).unwrap_or(otherwise);
                self.choices.push(Choice { column, is_else: false, leads: false, line: None });
            }
            Role::Infix if item.is(":") => {
                self.choices.truncate(open_choice(&self.choices).map_or(0, |index| index + 1));
                if let Some(choice) = self.choices.last_mut() {
                    *choice = Choice { is_else: true, leads: column.is_some(), line: None, ..*choice };
                }
            }
            _ => {
                if let (Some(choice), Some(_)) = (self.choices.last_mut(), column) {
                    choice.line = column;
                }
            }
        }
    }
}

/// A `? :` whose end has not been reached.
#[derive(Clone, Copy)]
struct Choice {
    /// Where its `?` and `:` go when they begin a line.
    column: usize,
    /// After the `:`.
    is_else: bool,
    /// The `:` begins a line.
    leads: bool,
    /// Where the last line inside the current part begins.
    line: Option<usize>,
}

/// The choice that the next `:` belongs to.
fn open_choice(choices: &[Choice]) -> Option<usize> {
    choices.iter().rposition(|choice| !choice.is_else)
}

#[derive(Default)]
struct Statement {
    active: bool,
    /// After the `=` of an assignment or function.
    expression: bool,
    /// The next line goes one level deeper: the first one of a chain of modules, or what a
    /// condition, a loop or a definition applies to.
    deeper: bool,
    /// The part in progress is such a condition, loop or definition.
    control: bool,
    /// Where the lines of each `if` begin that may still get an `else`.
    ifs: Vec<usize>,
}

struct TrailingComment {
    index: usize,
    line: usize,
    column: usize,
}

struct Layout<'a> {
    items: &'a [Item<'a>],
    padding: Vec<usize>,
    aligned: Vec<bool>,
    annotated: Vec<bool>,
    gaps: Vec<String>,
    frames: Vec<Frame>,
    /// Position in the result.
    column: usize,
    line: usize,
    /// Where the current line begins, until a token takes it.
    begun: Option<usize>,
    /// The comments since the last token are on its line.
    trailing: bool,
    comments: Vec<TrailingComment>,
}

impl Layout<'_> {
    fn frame(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("the file is a frame that never closes")
    }

    fn token_from(&self, index: usize) -> Option<&Item<'_>> {
        self.items[index..].iter().find(|item| !item.is_comment())
    }

    fn token_before(&self, index: usize) -> Option<&Item<'_>> {
        self.items[..index].iter().rev().find(|item| !item.is_comment())
    }

    fn place(&mut self, index: usize) {
        let item = &self.items[index];
        let gap = if index == 0 {
            self.begun = Some(0);
            String::new()
        } else if self.breaks_before(index) {
            let column = self.indentation(index);
            let before = &self.items[index - 1];
            let opens = matches!(before.role, Role::Open | Role::BraceOpen);
            let blank = item.breaks > 1 && !opens && !matches!(item.role, Role::Close | Role::BraceClose);
            self.line += if blank { 2 } else { 1 };
            self.column = column;
            self.begun = Some(column);
            format!("{}{}", if blank { "\n\n" } else { "\n" }, " ".repeat(column))
        } else {
            let gap = usize::from(item.space) + self.padding[index];
            if item.role == Role::LineComment {
                self.comments.push(TrailingComment { index, line: self.line, column: self.column });
            }
            self.column += gap;
            " ".repeat(gap)
        };
        if item.is_comment() {
            self.trailing &= self.begun.is_none();
        } else {
            self.token(index);
            self.begun = None;
            self.trailing = true;
        }
        self.gaps.push(gap);
        self.line += item.text.matches('\n').count();
        self.column = match item.text.rsplit_once('\n') {
            Some((_, last)) => last.chars().count(),
            None => self.column + item.text.chars().count(),
        };
        if item.role == Role::Open {
            self.open(index);
        }
    }

    fn breaks_before(&mut self, index: usize) -> bool {
        let (before, item) = (&self.items[index - 1], &self.items[index]);
        let kept = item.breaks > 0;
        let trailing = self.trailing;
        let statement = self.frame().statement.as_ref();
        let between_statements = statement.is_some_and(|statement| !statement.active);
        // The customizer reads such a comment for all assignments of its line.
        let belongs_together = self.frames.len() == 1 && self.annotated[index];
        match item.role {
            _ if before.role == Role::LineComment => true,
            Role::Path => false,
            Role::Semicolon if !before.is_comment() => false,
            Role::BraceClose => before.role != Role::BraceOpen,
            Role::BraceOpen if !between_statements && !before.is_comment() => false,
            Role::Keyword if item.is("else") && before.role == Role::BraceClose => false,
            Role::LineComment | Role::BlockComment => kept,
            _ => kept || (between_statements && trailing && !belongs_together),
        }
    }

    /// The column for an item that begins a line.
    fn indentation(&mut self, index: usize) -> usize {
        let role = self.items[index].role;
        let frame = self.frames.last().expect("the file is a frame that never closes");
        if matches!(role, Role::Close | Role::BraceClose) {
            return frame.base;
        }
        let Some(next) = self.token_from(index) else { return frame.content };
        if matches!(next.role, Role::Comma | Role::Close | Role::BraceClose) {
            return frame.content;
        }
        let choice = match next.text {
            "?" => frame.condition(),
            ":" => open_choice(&frame.choices).map(|index| frame.choices[index].column),
            _ => frame.choices.last().map(|choice| {
                let deeper = !choice.is_else || choice.leads;
                choice.column + if deeper { INDENT } else { 0 }
            }),
        };
        choice.unwrap_or_else(|| self.continuation(index, next))
    }

    /// The column for a line that begins with `next` outside of any `? :`.
    fn continuation(&self, index: usize, next: &Item) -> usize {
        let frame = self.frames.last().expect("the file is a frame that never closes");
        let Some(statement) = &frame.statement else {
            let before = self.token_before(index).map(|item| item.role);
            let begins = matches!(before, Some(Role::Open | Role::Comma | Role::Semicolon));
            return frame.content + if begins || frame.on_first_line { 0 } else { INDENT };
        };
        if !statement.active {
            frame.content
        } else if next.is("else") {
            statement.ifs.last().copied().unwrap_or(frame.content)
        } else if next.role == Role::BraceOpen {
            frame.line
        } else if statement.expression {
            frame.content + INDENT
        } else {
            frame.line + if statement.deeper { INDENT } else { 0 }
        }
    }

    fn token(&mut self, index: usize) {
        let items = self.items;
        let item = &items[index];
        let before = self.token_before(index).map(|item| (item.role, item.is("module")));
        let begun = self.begun;
        match item.role {
            Role::Close => {
                self.frames.pop();
                return;
            }
            Role::BraceClose => {
                self.frames.pop();
                self.end_statement(index);
                return;
            }
            Role::Semicolon if self.frame().statement.is_some() => {
                self.frame().choices.clear();
                self.end_statement(index);
                return;
            }
            _ => {}
        }
        let otherwise = self.continuation(index, item);
        let frame = self.frame();
        if let Some(column) = begun {
            frame.line = column;
        }
        frame.choose(item, begun, otherwise);
        let Some(statement) = &mut frame.statement else {
            frame.on_first_line &= begun.is_none() || !matches!(before, Some((Role::Comma | Role::Semicolon, _)));
            return;
        };
        if !statement.active {
            *statement = Statement { active: true, deeper: true, ..Statement::default() };
        } else if begun.is_some() && !statement.control {
            // The rest of a chain stays below its second line.
            statement.deeper = false;
        }
        match item.role {
            Role::Infix if item.is("=") => statement.expression = true,
            Role::Keyword | Role::Word if !statement.expression => {
                let is_module_name = matches!(before, Some((_, true)));
                if matches!(item.text, "if" | "else" | "for" | "let" | "intersection_for" | "module") {
                    (statement.control, statement.deeper) = (true, true);
                } else if statement.control && !is_module_name {
                    (statement.control, statement.deeper) = (false, true);
                }
                if item.is("if") {
                    statement.ifs.push(frame.line);
                } else if item.is("else") {
                    statement.ifs.pop();
                }
            }
            Role::Path => self.end_statement(index),
            Role::BraceOpen => {
                let base = frame.line;
                self.frames.push(Frame::new(base, base + INDENT, Some(Statement::default())));
            }
            _ => {}
        }
    }

    fn end_statement(&mut self, index: usize) {
        let has_else = self.token_from(index + 1).is_some_and(|item| item.is("else"));
        if let Some(statement) = &mut self.frame().statement {
            statement.active = has_else;
        }
    }

    fn open(&mut self, index: usize) {
        let base = self.frame().line;
        let mut frame = Frame::new(base, base + INDENT, None);
        if self.aligned[index] {
            frame.content = self.column;
            frame.line = self.column;
        } else {
            frame.on_first_line = self.items.get(index + 1).is_some_and(|item| item.breaks == 0);
        }
        self.frames.push(frame);
    }

    /// Lines up comments at the ends of lines that are lined up in the source.
    fn align_comments(&mut self, source: &str) {
        let column = |comment: &TrailingComment| {
            let before = &source[..self.items[comment.index].start];
            before.chars().rev().take_while(|c| *c != '\n').count()
        };
        let together = |a: &TrailingComment, b: &TrailingComment| a.line + 1 == b.line && column(a) == column(b);
        for group in self.comments.chunk_by(together) {
            let end = group.iter().map(|comment| comment.column).max().unwrap_or_default();
            for comment in group {
                self.gaps[comment.index] = " ".repeat(end + 1 - comment.column);
            }
        }
    }
}
