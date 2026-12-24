use serde_json::Value;

/// Converts between byte offsets in UTF-8 text and the UTF-16 offsets of JavaScript.
pub(crate) struct Positions {
    /// For each character longer than a byte: the byte offset after it, and how many more bytes
    /// than UTF-16 units the text has up to there.
    wide: Vec<(usize, usize)>,
}

impl Positions {
    pub fn new(text: &str) -> Self {
        let mut surplus = 0;
        let wide = text.char_indices().filter(|(_, c)| !c.is_ascii()).map(|(start, c)| {
            surplus += c.len_utf8() - c.len_utf16();
            (start + c.len_utf8(), surplus)
        });
        Self { wide: wide.collect() }
    }

    pub fn utf16(&self, byte: usize) -> usize {
        let passed = self.wide.partition_point(|(end, _)| *end <= byte);
        byte - passed.checked_sub(1).map_or(0, |i| self.wide[i].1)
    }

    pub fn byte(&self, utf16: usize) -> usize {
        let passed = self.wide.partition_point(|(end, surplus)| end - surplus <= utf16);
        utf16 + passed.checked_sub(1).map_or(0, |i| self.wide[i].1)
    }

    /// Converts every `from` and `to` in a reply.
    pub fn to_utf16(&self, json: &mut Value) {
        if self.wide.is_empty() {
            return;
        }
        match json {
            Value::Array(items) => items.iter_mut().for_each(|item| self.to_utf16(item)),
            Value::Object(entries) => {
                for (key, value) in entries {
                    match value.as_u64().filter(|_| matches!(key.as_str(), "from" | "to")) {
                        Some(byte) => *value = self.utf16(byte as usize).into(),
                        None => self.to_utf16(value),
                    }
                }
            }
            _ => {}
        }
    }
}
