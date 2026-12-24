use crate::reference::Kind;
use scad_syntax::ast::{Stmt, StmtKind};
use scad_syntax::lexer::{Lexed, Token, lex};
use scad_syntax::{FileId, LineIndex, Parsed, Span};
use serde::Serialize;

/// A definition in a file, for a list of its contents.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OutlineItem {
    pub name: String,
    pub kind: Kind,
    /// How deep the definition is nested in others.
    pub depth: usize,
    pub from: usize,
    pub to: usize,
    #[serde(skip)]
    pub name_span: Span,
}

pub fn outline(parsed: &Parsed) -> Vec<OutlineItem> {
    let mut items = Vec::new();
    collect(&parsed.stmts, 0, &mut items);
    items
}

fn collect(stmts: &[Stmt], depth: usize, items: &mut Vec<OutlineItem>) {
    for stmt in stmts {
        let (name, name_span, kind) = match &stmt.kind {
            StmtKind::Module(def) => (def.name, def.name_span, Kind::Module),
            StmtKind::Function(def) => (def.name, def.name_span, Kind::Function),
            StmtKind::Assign(def) if depth == 0 => (def.name, def.name_span, Kind::Variable),
            StmtKind::Block(stmts) => {
                collect(stmts, depth, items);
                continue;
            }
            _ => continue,
        };
        let (from, to) = (stmt.span.start as usize, stmt.span.end as usize);
        items.push(OutlineItem { name: name.to_string(), kind, depth, from, to, name_span });
        if let StmtKind::Module(def) = &stmt.kind {
            collect(&def.body, depth + 1, items);
        }
    }
}

/// A part of the text that can be collapsed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Fold {
    pub from: usize,
    pub to: usize,
}

/// Blocks, lists and comments over several lines, and `// REGION` to `// ENDREGION`.
pub fn folds(source: &str) -> Vec<Fold> {
    let Lexed { tokens, comments, .. } = lex(source, FileId(0));
    let lines = LineIndex::new(source);
    let mut folds = Vec::new();
    let mut add = |from: u32, to: u32| {
        if lines.line(from) < lines.line(to) {
            folds.push(Fold { from: from as usize, to: to as usize });
        }
    };
    let mut open = Vec::new();
    for (token, span) in &tokens {
        match token {
            Token::Punct("{" | "[" | "(") => open.push(span.end),
            Token::Punct("}" | "]" | ")") => {
                if let Some(start) = open.pop() {
                    add(start, span.start);
                }
            }
            _ => {}
        }
    }
    let mut regions = Vec::new();
    for span in comments {
        let text = &source[span.start as usize..span.end as usize];
        if text.starts_with("/*") {
            add(span.start + 2, span.end.saturating_sub(2));
            continue;
        }
        let word = text.trim_start_matches('/').split_whitespace().next().unwrap_or_default();
        if word.eq_ignore_ascii_case("region") || word.eq_ignore_ascii_case("#region") {
            regions.push(span.end);
        } else if (word.eq_ignore_ascii_case("endregion") || word.eq_ignore_ascii_case("#endregion"))
            && let Some(start) = regions.pop()
        {
            add(start, span.end);
        }
    }
    folds.sort_by_key(|fold| (fold.from, fold.to));
    folds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_definitions_and_folds() {
        let source =
            "a = 1;\nmodule m() {\n  function f(x) = x;\n  cube(1);\n}\n// REGION parts\nb = 2;\n// ENDREGION\n";
        let parsed = scad_syntax::parse(source, FileId(0));
        let names: Vec<_> = outline(&parsed).into_iter().map(|item| (item.name, item.depth)).collect();
        assert_eq!(names, [("a".into(), 0), ("m".into(), 0), ("f".into(), 1), ("b".into(), 0)]);
        let folded: Vec<_> = folds(source).iter().map(|fold| source[fold.from..fold.to].trim()).collect();
        assert_eq!(folded, ["function f(x) = x;\n  cube(1);", "b = 2;\n// ENDREGION"]);
    }
}
