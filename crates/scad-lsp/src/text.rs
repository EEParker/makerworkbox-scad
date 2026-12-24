use lsp_types::{Position, Range};
use scad_engine::syntax::LineIndex;

/// A text with its lines. Positions in the protocol are a line and a column that counts UTF-16
/// units, both from 0; everything else here counts bytes.
pub(crate) struct Text {
    pub source: String,
    lines: LineIndex,
}

impl Text {
    pub fn new(source: String) -> Self {
        Self { lines: LineIndex::new(&source), source }
    }

    /// Where a line begins, counted from 0.
    fn start(&self, line: u32) -> usize {
        self.lines.line_start(line.saturating_add(1)).map_or(self.source.len(), |start| start as usize)
    }

    pub fn line(&self, offset: usize) -> u32 {
        self.lines.line(offset as u32) - 1
    }

    /// The text between the start of its line and the offset.
    pub fn before(&self, offset: usize) -> &str {
        &self.source[self.start(self.line(offset))..offset]
    }

    /// The offset of a position. One behind the end of a line is at its end.
    pub fn offset(&self, position: Position) -> usize {
        let start = self.start(position.line);
        let line = self.source[start..].split('\n').next().unwrap_or_default().trim_end_matches('\r');
        let mut left = position.character as usize;
        for (index, c) in line.char_indices() {
            if left < c.len_utf16() {
                return start + index;
            }
            left -= c.len_utf16();
        }
        start + line.len()
    }

    pub fn position(&self, offset: usize) -> Position {
        Position::new(self.line(offset), self.before(offset).encode_utf16().count() as u32)
    }

    pub fn range(&self, from: usize, to: usize) -> Range {
        Range::new(self.position(from), self.position(to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_count_utf16_units() {
        let text = Text::new("a\r\n/* 😀 */ größe = 1;\n".into());
        let offset = text.source.find("größe").unwrap();
        assert_eq!(text.position(offset), Position::new(1, 9));
        assert_eq!(text.offset(Position::new(1, 9)), offset);
        assert_eq!(text.range(offset, offset + "größe".len()).end, Position::new(1, 14));
        // Inside of a character, behind the end of a line, and behind the end of the text.
        assert_eq!(text.offset(Position::new(1, 4)), text.source.find('😀').unwrap());
        assert_eq!(text.offset(Position::new(0, 9)), 1);
        assert_eq!(text.offset(Position::new(7, 0)), text.source.len());
    }
}
