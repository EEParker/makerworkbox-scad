use scad_syntax::lexer::{Lexed, Token, lex};
use scad_syntax::{FileId, Span};

/// What surrounds a position in the source, read from the tokens. This also works while the
/// source is incomplete.
pub(crate) struct Context {
    lexed: Lexed,
    pub offset: u32,
}

/// The call whose arguments surround a position.
#[derive(Debug, PartialEq)]
pub(crate) struct Call {
    pub callee: String,
    /// Commas before the position.
    pub position: usize,
    /// Name of the argument being written, if it is named.
    pub current: Option<String>,
    /// Names already given in this call.
    pub names: Vec<String>,
}

impl Context {
    pub fn new(text: &str, offset: usize) -> Self {
        Self { lexed: lex(text, FileId(0)), offset: offset as u32 }
    }

    pub fn in_comment(&self) -> bool {
        self.lexed.comments.iter().any(|span| span.start < self.offset && self.offset <= span.end)
    }

    /// Position in the token list of the last token that starts before the offset.
    fn before(&self) -> Option<usize> {
        self.lexed.tokens.partition_point(|(_, span)| span.start < self.offset).checked_sub(1)
    }

    /// The text literal around the offset.
    pub fn string(&self) -> Option<(&str, Span)> {
        match &self.lexed.tokens[self.before()?] {
            (Token::String(text), span) if self.offset < span.end || span.end == span.start + 1 => Some((text, *span)),
            _ => None,
        }
    }

    /// The name that contains or touches the offset, and whether `=` follows it.
    pub fn name(&self) -> Option<(&str, Span, bool)> {
        let start = self.lexed.tokens.partition_point(|(_, span)| span.end < self.offset);
        let around = self.lexed.tokens[start..].iter().take_while(|(_, span)| span.start <= self.offset);
        for (index, (token, span)) in around.enumerate() {
            let name = match token {
                Token::Ident(name) => name.as_str(),
                Token::Let => "let",
                Token::Echo => "echo",
                Token::Assert => "assert",
                Token::For => "for",
                Token::If => "if",
                Token::Else => "else",
                Token::Module => "module",
                Token::Function => "function",
                Token::Each => "each",
                Token::True => "true",
                Token::False => "false",
                Token::Undef => "undef",
                Token::Include(_) if self.offset < span.start + 8 => "include",
                Token::Use(_) if self.offset < span.start + 4 => "use",
                _ => continue,
            };
            let next = self.lexed.tokens.get(start + index + 1);
            return Some((name, *span, matches!(next, Some((Token::Punct("="), _)))));
        }
        None
    }

    /// Whether a new name is being defined here, where suggestions would only be in the way.
    pub fn is_definition(&self) -> bool {
        let Some(mut index) = self.before() else { return false };
        if matches!(&self.lexed.tokens[index], (Token::Ident(_), span) if span.end >= self.offset) {
            match index.checked_sub(1) {
                Some(previous) => index = previous,
                None => return false,
            }
        }
        matches!(self.lexed.tokens[index].0, Token::Module | Token::Function)
    }

    /// The names of the points, lines, arcs and circles in the braces of the `sketch()` around the
    /// offset, and of the points that belong to them. Nothing outside of a sketch.
    pub fn sketch_names(&self) -> Option<Vec<String>> {
        let tokens = &self.lexed.tokens;
        let is = |index: usize, text: &str| matches!(tokens[index].0, Token::Punct(punct) if punct == text);
        // The position before the bracket that belongs to the one at `index`.
        let before_pair = |index: usize, open: &str, close: &str| {
            let mut depth = 0;
            (0..=index).rev().find_map(|index| {
                depth += i32::from(is(index, close)) - i32::from(is(index, open));
                (depth == 0).then(|| index.checked_sub(1))?
            })
        };
        let mut index = self.before()?;
        let start = loop {
            if is(index, "}") && tokens[index].1.end <= self.offset {
                index = before_pair(index, "{", "}")?;
                continue;
            }
            let previous = index.checked_sub(1)?;
            if is(index, "{") && is(previous, ")") {
                let callee = before_pair(previous, "(", ")").map(|callee| &tokens[callee].0);
                if matches!(callee, Some(Token::Ident(name)) if name == "sketch") {
                    break index;
                }
            }
            index = previous;
        };
        let mut depth = 0;
        let is_inside = |index: &usize| {
            depth += i32::from(is(*index, "{")) - i32::from(is(*index, "}"));
            depth > 0
        };
        let mut names = Vec::new();
        for index in (start..tokens.len()).take_while(is_inside) {
            let (kind, name) = match &tokens[index..] {
                [(Token::Ident(kind), _), (Token::Punct("("), _), (Token::String(name), _), ..] => (kind, name),
                [
                    (Token::Ident(kind), _),
                    (Token::Punct("("), _),
                    (Token::Ident(parameter), _),
                    (Token::Punct("="), _),
                    (Token::String(name), _),
                    ..,
                ] if parameter == "name" => (kind, name),
                _ => continue,
            };
            let parts: &[&str] = match kind.as_str() {
                "point" => &[],
                "line" => &[".start", ".end"],
                "arc" => &[".center", ".start", ".end"],
                "circle" => &[".center"],
                _ => continue,
            };
            names.push(name.to_string());
            names.extend(parts.iter().map(|part| format!("{name}{part}")));
        }
        Some(names)
    }

    pub fn call(&self) -> Option<Call> {
        let mut index = self.before()?;
        if self.lexed.tokens[index].1.end > self.offset && matches!(self.lexed.tokens[index].0, Token::Punct(_)) {
            index = index.checked_sub(1)?;
        }
        let mut call = Call { callee: String::new(), position: 0, current: None, names: Vec::new() };
        let mut depth = 0;
        loop {
            match &self.lexed.tokens[index].0 {
                Token::Punct(")" | "]" | "}") => depth += 1,
                Token::Punct("(") if depth == 0 => {
                    let callee = match &self.lexed.tokens[index.checked_sub(1)?].0 {
                        Token::Ident(name) => name.as_str(),
                        Token::Echo => "echo",
                        Token::Assert => "assert",
                        Token::For => "for",
                        Token::Let => "let",
                        Token::If => "if",
                        _ => return None,
                    };
                    // The parameter list of a definition is not a call.
                    let defines =
                        index >= 2 && matches!(self.lexed.tokens[index - 2].0, Token::Module | Token::Function);
                    call.callee = callee.to_owned();
                    call.names.reverse();
                    return (!defines).then_some(call);
                }
                Token::Punct("{" | ";") if depth == 0 => return None,
                Token::Punct("(" | "[" | "{") => {
                    // Inside a list that is an argument, the call around it still counts.
                    if depth == 0 {
                        call.names.clear();
                        call.position = 0;
                        call.current = None;
                    }
                    depth = (depth - 1).max(0);
                }
                Token::Punct(",") if depth == 0 => call.position += 1,
                Token::Punct("=") if depth == 0 => {
                    if let Some((Token::Ident(name), _)) = index.checked_sub(1).map(|i| &self.lexed.tokens[i]) {
                        if call.position == 0 && call.current.is_none() {
                            call.current = Some(name.clone());
                        }
                        call.names.push(name.clone());
                    }
                }
                _ => {}
            }
            index = index.checked_sub(1)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The context at the `|` in the source.
    fn at(source: &str) -> Context {
        let offset = source.find('|').unwrap();
        Context::new(&source.replacen('|', "", 1), offset)
    }

    #[test]
    fn finds_the_call_around_a_position() {
        let call = at("translate([1,2]) cube(size = [1, 2|, 3], center = true").call().unwrap();
        assert_eq!((call.callee.as_str(), call.position, call.current.as_deref()), ("cube", 0, Some("size")));
        let call = at("cylinder(h = 10, 5, |").call().unwrap();
        assert_eq!((call.position, call.current, call.names), (2, None, vec!["h".to_owned()]));
        assert_eq!(at("cube(1); |").call(), None);
        assert_eq!(at("module part(a, |) {}").call(), None);
    }

    #[test]
    fn finds_the_names_in_a_sketch() {
        let source = |inside: &str| {
            format!(
                "cube(1); sketch() {{ point(\"a\", [0, 0]); if (true) {{ line(\"b\", \"a\", [1, 1]); }} {inside} arc(name = \"c\"); }} circle(\"d\");"
            )
        };
        let names =
            Some(["a", "b", "b.start", "b.end", "c", "c.center", "c.start", "c.end"].map(String::from).to_vec());
        assert_eq!(at(&source("fix(\"|\");")).sketch_names(), names);
        assert_eq!(at(&source("for (i = [1, 2]) { |}")).sketch_names(), names);
        assert_eq!(at("sketch() { point(\"a\", [0, 0]); } |").sketch_names(), None);
        assert_eq!(at("sketch() { poi|").sketch_names(), Some(Vec::new()));
        assert_eq!(at("module m() { point(\"a\", |").sketch_names(), None);
    }

    #[test]
    fn recognises_comments_strings_and_names() {
        assert!(at("// cu|").in_comment());
        assert!(at("cube(); /* a | b */").in_comment());
        assert_eq!(at("color(\"re|d\")").string().unwrap().0, "red");
        assert_eq!(at("a = wid|th;").name().unwrap().0, "width");
        assert!(at("cube(si|ze = 3)").name().unwrap().2);
        assert!(at("module na|").is_definition());
        assert!(!at("na|").is_definition());
    }
}
