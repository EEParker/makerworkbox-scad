//! Converts source text to tokens. Comments are returned separately for the customizer and hover docs.

use crate::{Diagnostic, FileId, Span};
use unicode_ident::{is_xid_continue, is_xid_start};

#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Ident(String),
    Number(f64),
    String(String),
    Include(String),
    Use(String),
    Module,
    Function,
    If,
    Else,
    Let,
    Assert,
    Echo,
    For,
    Each,
    True,
    False,
    Undef,
    /// Operators and punctuation.
    Punct(&'static str),
    Eof,
}

/// Longest first, so that `<=` wins over `<`.
const PUNCTUATION: &[&str] = &[
    "<=", ">=", "==", "!=", "&&", "||", "<<", ">>", "+", "-", "*", "/", "%", "^", "<", ">", "!", "?", ":", "=", ",",
    ";", ".", "[", "]", "(", ")", "{", "}", "#", "&", "|", "~",
];

pub const KEYWORDS: &[&str] =
    &["module", "function", "if", "else", "let", "assert", "echo", "for", "each", "true", "false", "undef"];

pub struct Lexed {
    pub tokens: Vec<(Token, Span)>,
    /// Spans of comments, including their delimiters.
    pub comments: Vec<Span>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn lex(source: &str, file: FileId) -> Lexed {
    let mut lexer = Lexer { source, file, pos: 0, tokens: Vec::new(), comments: Vec::new(), diagnostics: Vec::new() };
    lexer.run();
    Lexed { tokens: lexer.tokens, comments: lexer.comments, diagnostics: lexer.diagnostics }
}

struct Lexer<'a> {
    source: &'a str,
    file: FileId,
    pos: usize,
    tokens: Vec<(Token, Span)>,
    comments: Vec<Span>,
    diagnostics: Vec<Diagnostic>,
}

impl Lexer<'_> {
    fn rest(&self) -> &str {
        &self.source[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn span_from(&self, start: usize) -> Span {
        Span::new(self.file, start, self.pos)
    }

    fn error(&mut self, message: impl Into<String>, start: usize) {
        self.diagnostics.push(Diagnostic::error(message, self.span_from(start)));
    }

    fn run(&mut self) {
        while let Some(c) = self.peek() {
            let start = self.pos;
            if c.is_whitespace() || c == '\u{feff}' {
                self.pos += c.len_utf8();
            } else if self.rest().starts_with("//") {
                self.pos += self.rest().find('\n').unwrap_or(self.rest().len());
                self.comments.push(self.span_from(start));
            } else if self.rest().starts_with("/*") {
                self.block_comment(start);
            } else if let Some(token) = self.token(c, start) {
                let span = self.span_from(start);
                self.tokens.push((token, span));
            }
        }
        let end = self.source.len();
        self.tokens.push((Token::Eof, Span::new(self.file, end, end)));
    }

    fn block_comment(&mut self, start: usize) {
        match self.rest()[2..].find("*/") {
            Some(length) => self.pos += length + 4,
            None => {
                self.pos = self.source.len();
                self.error("Unterminated comment", start);
            }
        }
        self.comments.push(self.span_from(start));
    }

    fn token(&mut self, c: char, start: usize) -> Option<Token> {
        if c == '"' {
            return Some(self.string(start));
        }
        if c.is_ascii_digit() || (c == '.' && self.rest()[1..].starts_with(|d: char| d.is_ascii_digit())) {
            return Some(self.number_or_ident(start));
        }
        if c == '$' || c == '_' || is_xid_start(c) {
            return Some(self.word());
        }
        if let Some(text) = PUNCTUATION.iter().find(|p| self.rest().starts_with(**p)) {
            self.pos += text.len();
            return Some(Token::Punct(text));
        }
        self.pos += c.len_utf8();
        self.error(format!("Unexpected character '{c}'"), start);
        None
    }

    fn word_length(&self) -> usize {
        let dollar = usize::from(self.rest().starts_with('$'));
        let tail = &self.rest()[dollar..];
        dollar + tail.find(|c: char| !is_xid_continue(c)).unwrap_or(tail.len())
    }

    fn word(&mut self) -> Token {
        let length = self.word_length();
        let text = self.rest()[..length].to_owned();
        self.pos += length;
        match text.as_str() {
            "include" => self.path().map_or(Token::Ident(text), Token::Include),
            "use" => self.path().map_or(Token::Ident(text), Token::Use),
            "module" => Token::Module,
            "function" => Token::Function,
            "if" => Token::If,
            "else" => Token::Else,
            "let" => Token::Let,
            "assert" => Token::Assert,
            "echo" => Token::Echo,
            "for" => Token::For,
            "each" => Token::Each,
            "true" => Token::True,
            "false" => Token::False,
            "undef" => Token::Undef,
            _ => Token::Ident(text),
        }
    }

    /// The `<path>` after `include` or `use`.
    fn path(&mut self) -> Option<String> {
        let rest = self.rest();
        let open = rest.trim_start_matches([' ', '\t', '\r', '\n']);
        let body = open.strip_prefix('<')?;
        let length = body.find('>')?;
        // An unfinished path must not swallow the code after it.
        if body[..length].contains('\n') && body[..length].contains([';', '(', '{', '=']) {
            return None;
        }
        // Only the last line counts if there are several.
        let path = body[..length].trim_end().lines().last().unwrap_or_default().to_owned();
        self.pos += rest.len() - body.len() + length + 1;
        Some(path)
    }

    /// Numbers, plus legacy identifiers that start with a digit such as `2D_shape`.
    fn number_or_ident(&mut self, start: usize) -> Token {
        let bytes = self.rest().as_bytes();
        if bytes.starts_with(b"0x") || bytes.starts_with(b"0X") {
            let digits = bytes[2..].iter().take_while(|b| b.is_ascii_hexdigit()).count();
            if digits > 0 && digits + 2 == self.word_length() {
                let text = &self.rest()[2..2 + digits];
                let value = text.chars().fold(0.0, |acc, c| acc * 16.0 + f64::from(c.to_digit(16).unwrap_or(0)));
                self.pos += digits + 2;
                return Token::Number(value);
            }
        }
        let count_digits =
            |from: usize| bytes[from.min(bytes.len())..].iter().take_while(|b| b.is_ascii_digit()).count();
        let mut length = count_digits(0);
        if bytes.get(length) == Some(&b'.') {
            length += 1 + count_digits(length + 1);
        }
        if matches!(bytes.get(length), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(bytes.get(length + 1), Some(b'+' | b'-')));
            let digits = count_digits(length + 1 + sign);
            if digits > 0 {
                length += 1 + sign + digits;
            }
        }
        if self.word_length() > length {
            return self.word();
        }
        let text = &self.rest()[..length];
        let value = text.parse().unwrap_or(f64::NAN);
        self.pos += length;
        if value.is_nan() {
            self.error("Invalid number", start);
        }
        Token::Number(value)
    }

    fn string(&mut self, start: usize) -> Token {
        self.pos += 1;
        let mut text = String::new();
        loop {
            let Some(c) = self.peek() else {
                self.error("Unterminated string", start);
                break;
            };
            self.pos += c.len_utf8();
            match c {
                '"' => break,
                '\\' => self.escape(&mut text),
                // As in OpenSCAD, a line break in a string is not part of it.
                '\n' => {}
                '\r' if self.peek() == Some('\n') => {}
                _ => text.push(c),
            }
        }
        Token::String(text)
    }

    fn escape(&mut self, text: &mut String) {
        let start = self.pos - 1;
        let Some(c) = self.peek() else { return };
        self.pos += c.len_utf8();
        let digits = match c {
            'n' => return text.push('\n'),
            't' => return text.push('\t'),
            'r' => return text.push('\r'),
            '\\' => return text.push('\\'),
            '"' => return text.push('"'),
            'x' => 2,
            'u' => 4,
            'U' => 6,
            // A backslash at the end of a line joins it with the next one.
            '\n' => return,
            '\r' if self.rest().starts_with('\n') => {
                self.pos += 1;
                return;
            }
            _ => 0,
        };
        let code =
            self.rest().get(..digits).filter(|hex| !hex.is_empty()).and_then(|hex| u32::from_str_radix(hex, 16).ok());
        match code.and_then(char::from_u32).filter(|_| digits != 2 || code < Some(0x80)) {
            Some(decoded) => {
                // OpenSCAD maps \x00 to a space because its strings cannot hold NUL.
                text.push(if decoded == '\0' { ' ' } else { decoded });
                self.pos += digits;
            }
            None => {
                text.push(c);
                self.diagnostics.push(Diagnostic::warning("Undefined escape sequence", self.span_from(start)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(source: &str) -> Vec<Token> {
        let lexed = lex(source, FileId(0));
        assert!(lexed.diagnostics.is_empty(), "{:?}", lexed.diagnostics);
        lexed.tokens.into_iter().map(|(token, _)| token).take_while(|t| *t != Token::Eof).collect()
    }

    #[test]
    fn numbers_and_digit_identifiers() {
        assert_eq!(
            tokens("1 .5 2. 1e3 0x1F 2D 3e"),
            [
                Token::Number(1.0),
                Token::Number(0.5),
                Token::Number(2.0),
                Token::Number(1000.0),
                Token::Number(31.0),
                Token::Ident("2D".into()),
                Token::Ident("3e".into()),
            ]
        );
    }

    #[test]
    fn include_is_only_a_keyword_before_a_path() {
        assert_eq!(tokens("include <a/b.scad>"), [Token::Include("a/b.scad".into())]);
        assert_eq!(tokens("use=1")[0], Token::Ident("use".into()));
    }

    #[test]
    fn string_escapes() {
        assert_eq!(tokens(r#""a\"\n\x41\u00e9""#), [Token::String("a\"\nA\u{e9}".into())]);
    }

    #[test]
    fn comments_and_multibyte_text_keep_offsets() {
        let lexed = lex("/* é */ // x\nfoo", FileId(0));
        assert_eq!((lexed.tokens[0].1.start, lexed.tokens[0].1.end), (14, 17));
    }
}
