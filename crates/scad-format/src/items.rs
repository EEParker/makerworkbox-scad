use scad_syntax::FileId;
use scad_syntax::lexer::{Token, lex};

/// What a token or comment is to the layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    LineComment,
    BlockComment,
    Keyword,
    /// The `<file>` of `include` and `use`.
    Path,
    /// A name or a literal.
    Word,
    /// `(` or `[`
    Open,
    /// `)` or `]`
    Close,
    BraceOpen,
    BraceClose,
    /// A sign, `!`, or the modifier of a module.
    Prefix,
    /// An operator with spaces around it, which includes `=` and both parts of `? :`.
    Infix,
    /// The `:` of a range.
    Colon,
    Dot,
    Comma,
    Semicolon,
}

/// A token or a comment.
#[derive(Clone, Debug)]
pub(crate) struct Item<'a> {
    pub role: Role,
    pub text: &'a str,
    pub start: usize,
    /// Line breaks in the source since the item before.
    pub breaks: usize,
    /// Whether a space separates this from the item before when they are on one line.
    pub space: bool,
}

impl Item<'_> {
    pub fn is_comment(&self) -> bool {
        matches!(self.role, Role::LineComment | Role::BlockComment)
    }

    pub fn end(&self) -> usize {
        self.start + self.text.len()
    }

    pub fn is(&self, text: &str) -> bool {
        self.text == text
    }
}

pub(crate) fn items(source: &str) -> Vec<Item<'_>> {
    let lexed = lex(source, FileId(0));
    let mut parts: Vec<(usize, usize, Option<Token>)> = Vec::new();
    parts.extend(lexed.comments.iter().map(|span| (span.start as usize, span.end as usize, None)));
    let tokens = lexed.tokens.into_iter().filter(|(token, _)| *token != Token::Eof);
    parts.extend(tokens.map(|(token, span)| (span.start as usize, span.end as usize, Some(token))));
    parts.sort_by_key(|(start, ..)| *start);

    let mut items = Items { source, items: Vec::with_capacity(parts.len()), state: State::default() };
    for (start, end, token) in parts {
        match token {
            Some(token @ (Token::Include(_) | Token::Use(_))) => {
                let path = start + source[start..end].find('<').unwrap_or_default();
                items.push(start, source[start..path].trim_end(), Some(&token));
                items.items.push(Item {
                    role: Role::Path,
                    text: &source[path..end],
                    start: path,
                    breaks: 0,
                    space: true,
                });
            }
            Some(token) => items.push(start, &source[start..end], Some(&token)),
            None => items.push(start, source[start..end].trim_end(), None),
        }
    }
    items.items
}

struct Items<'a> {
    source: &'a str,
    items: Vec<Item<'a>>,
    state: State,
}

/// What the tokens so far say about the meaning of the next one.
#[derive(Default)]
struct State {
    brackets: Vec<Bracket>,
    /// `?` without their `:`, outside brackets.
    questions: usize,
    /// After the `=` of a statement.
    expression: bool,
    /// Whether the last token ends an operand, so that an operator, call or index may follow.
    operand: bool,
}

struct Bracket {
    questions: usize,
    /// Whether the closing bracket ends an operand. It does not in `let(a = 1) -a`.
    operand: bool,
}

impl<'a> Items<'a> {
    fn push(&mut self, start: usize, text: &'a str, token: Option<&Token>) {
        let end = self.items.last().map_or(0, Item::end);
        let breaks = self.source[end..start].matches('\n').count();
        let after_operand = self.state.operand;
        let role = match token {
            Some(token) => {
                let before = self.items.iter().rev().find(|item| !item.is_comment());
                self.state.role(token, before)
            }
            None if text.starts_with("//") => Role::LineComment,
            None => Role::BlockComment,
        };
        let mut item = Item { role, text, start, breaks, space: false };
        item.space = self.items.last().is_some_and(|before| needs_space(before, after_operand, &item));
        self.items.push(item);
    }
}

impl State {
    fn role(&mut self, token: &Token, before: Option<&Item>) -> Role {
        let after_operand = std::mem::replace(&mut self.operand, false);
        let is_statement = self.brackets.is_empty() && !self.expression;
        let Token::Punct(text) = token else {
            let is_keyword = matches!(
                token,
                Token::Module | Token::Function | Token::If | Token::Else | Token::Let | Token::Assert | Token::Echo
            ) || matches!(token, Token::For | Token::Each | Token::Include(_) | Token::Use(_));
            self.operand = !is_keyword;
            return if is_keyword { Role::Keyword } else { Role::Word };
        };
        let questions = self.brackets.last_mut().map_or(&mut self.questions, |bracket| &mut bracket.questions);
        match *text {
            "(" | "[" => {
                let operand = !before.is_some_and(|before| before.role == Role::Keyword) || *text == "[";
                self.brackets.push(Bracket { questions: 0, operand });
                Role::Open
            }
            ")" | "]" => {
                self.operand = self.brackets.pop().is_none_or(|bracket| bracket.operand);
                Role::Close
            }
            "{" => Role::BraceOpen,
            "}" => Role::BraceClose,
            ";" => {
                if self.brackets.is_empty() {
                    self.expression = false;
                }
                Role::Semicolon
            }
            "," => Role::Comma,
            "." => Role::Dot,
            "?" => {
                *questions += 1;
                Role::Infix
            }
            ":" if *questions == 0 => Role::Colon,
            ":" => {
                *questions -= 1;
                Role::Infix
            }
            "=" => {
                self.expression |= self.brackets.is_empty();
                Role::Infix
            }
            "!" | "#" | "~" => Role::Prefix,
            "-" | "+" if !after_operand => Role::Prefix,
            "*" | "%" if is_statement => Role::Prefix,
            _ => Role::Infix,
        }
    }
}

fn needs_space(before: &Item, after_operand: bool, item: &Item) -> bool {
    match (before.role, item.role) {
        (_, Role::LineComment) => true,
        (_, Role::Comma | Role::Semicolon | Role::Close) | (Role::Open, _) | (Role::BraceOpen, Role::BraceClose) => {
            false
        }
        (Role::BlockComment, _) | (_, Role::BlockComment) => true,
        (Role::Prefix, _) => false,
        // Without the space, the dot and the digits would become one number.
        (Role::Dot, _) => item.text.starts_with(|c: char| c.is_ascii_digit()),
        (_, Role::Dot) => before.text.bytes().all(|c| c.is_ascii_digit()),
        (Role::Colon, _) | (_, Role::Colon) => false,
        (Role::Keyword, Role::Open) if item.is("(") => !matches!(before.text, "let" | "assert" | "echo" | "function"),
        (_, Role::Open) => !after_operand,
        _ => true,
    }
}
