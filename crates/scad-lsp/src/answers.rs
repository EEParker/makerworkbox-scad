//! One function for each request.

use crate::documents::path_of;
use crate::text::Text;
use crate::{Answer, Server};
use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionList, CompletionParams, CompletionTextEdit, CompletionTriggerKind,
    Diagnostic, DiagnosticSeverity, DocumentFormattingParams, DocumentSymbol, DocumentSymbolParams, Documentation,
    FoldingRange, FoldingRangeParams, GotoDefinitionParams, Hover, HoverContents, HoverParams, InsertTextFormat,
    Location, MarkupContent, MarkupKind, ParameterInformation, ParameterLabel, PrepareRenameResponse,
    PublishDiagnosticsParams, ReferenceParams, RenameParams, SignatureHelp, SignatureHelpParams, SignatureInformation,
    SymbolKind, TextDocumentPositionParams, TextEdit,
};
use scad_engine::syntax::{FileId, Severity, parse};
use scad_language::{Completion, Kind, OutlineItem, ParameterInfo, References};
use serde::Serialize;
use serde_json::{Map, Value, json};

/// As many as [`scad_language::Language::complete`] returns at most.
const MANY_COMPLETIONS: usize = 200;

fn answer(result: impl Serialize) -> Answer {
    serde_json::to_value(result).map_err(|error| error.to_string())
}

impl Server {
    fn place(&self, params: &TextDocumentPositionParams) -> Result<(String, Text, usize), String> {
        let path = path_of(&params.text_document.uri);
        let text = self.documents.text(&path)?;
        let offset = text.offset(params.position);
        Ok((path, text, offset))
    }

    /// Syntax errors, files that are missing, and variables that are assigned twice.
    pub fn problems(&mut self, path: &str) -> PublishDiagnosticsParams {
        let mut diagnostics = Vec::new();
        if let Ok(text) = self.documents.text(path) {
            let program = self.session.load(path, &self.documents.files, &[]);
            let own = program.diagnostics.iter().filter(|diagnostic| program.location(diagnostic.span).0 == path);
            diagnostics.extend(own.map(|diagnostic| Diagnostic {
                range: text.range(diagnostic.span.start as usize, diagnostic.span.end as usize),
                severity: Some(match diagnostic.severity {
                    Severity::Error => DiagnosticSeverity::ERROR,
                    Severity::Warning => DiagnosticSeverity::WARNING,
                }),
                source: Some("makerworkbox-scad".into()),
                message: diagnostic.message.clone(),
                ..Default::default()
            }));
        }
        PublishDiagnosticsParams::new(self.documents.uri(path), diagnostics, self.documents.version(path))
    }

    pub fn completion(&mut self, params: CompletionParams) -> Answer {
        let (path, text, offset) = self.place(&params.text_document_position)?;
        let by_character =
            params.context.is_some_and(|context| context.trigger_kind == CompletionTriggerKind::TRIGGER_CHARACTER);
        let found = self.language.complete(&self.documents.files, &path, offset, !by_character);
        let range = text.range(found.from, found.to);
        let is_incomplete = found.items.len() >= MANY_COMPLETIONS;
        let item = |(index, completion): (usize, Completion)| {
            let snippet = completion.snippet.filter(|_| self.has_snippets).map(|snippet| numbered(&snippet));
            CompletionItem {
                kind: Some(match completion.kind {
                    Kind::Module => CompletionItemKind::MODULE,
                    Kind::Function => CompletionItemKind::FUNCTION,
                    Kind::Variable => CompletionItemKind::VARIABLE,
                    Kind::Keyword => CompletionItemKind::KEYWORD,
                    Kind::Parameter => CompletionItemKind::PROPERTY,
                    Kind::Color => CompletionItemKind::COLOR,
                }),
                detail: Some(completion.detail).filter(|detail| !detail.is_empty()),
                documentation: Some(completion.description).filter(|text| !text.is_empty()).map(Documentation::String),
                sort_text: Some(format!("{index:04}")),
                insert_text_format: snippet.is_some().then_some(InsertTextFormat::SNIPPET),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                    range,
                    new_text: snippet.unwrap_or_else(|| completion.label.clone()),
                })),
                label: completion.label,
                ..Default::default()
            }
        };
        answer(CompletionList { is_incomplete, items: found.items.into_iter().enumerate().map(item).collect() })
    }

    pub fn hover(&mut self, params: HoverParams) -> Answer {
        let (path, text, offset) = self.place(&params.text_document_position_params)?;
        let Some(found) = self.language.hover(&self.documents.files, &path, offset) else { return Ok(Value::Null) };
        let mut parts = vec![format!("```openscad\n{}\n```", found.signature), found.description];
        let parameters = found.parameters.iter().filter(|parameter| !parameter.description.is_empty());
        let lines: Vec<String> = parameters.map(|p| format!("- `{}`: {}", p.name, p.description)).collect();
        parts.push(lines.join("\n"));
        if !found.example.is_empty() {
            parts.push(format!("```openscad\n{}\n```", found.example));
        }
        parts.retain(|part| !part.is_empty());
        let value = parts.join("\n\n");
        answer(Hover {
            contents: HoverContents::Markup(MarkupContent { kind: MarkupKind::Markdown, value }),
            range: Some(text.range(found.from, found.to)),
        })
    }

    pub fn signature(&mut self, params: SignatureHelpParams) -> Answer {
        let (path, _, offset) = self.place(&params.text_document_position_params)?;
        let Some(found) = self.language.signature(&self.documents.files, &path, offset) else { return Ok(Value::Null) };
        let units = |text: &str| text.encode_utf16().count() as u32;
        let mut label = format!("{}(", found.name);
        let mut parameters = Vec::new();
        for (index, ParameterInfo { name, default, description }) in found.parameters.iter().enumerate() {
            label.push_str(if index > 0 { ", " } else { "" });
            let start = units(&label);
            let parameter = if default.is_empty() { name.clone() } else { format!("{name} = {default}") };
            label.push_str(&parameter);
            parameters.push(ParameterInformation {
                label: if self.has_label_offsets {
                    ParameterLabel::LabelOffsets([start, units(&label)])
                } else {
                    ParameterLabel::Simple(parameter)
                },
                documentation: (!description.is_empty()).then(|| Documentation::String(description.clone())),
            });
        }
        label.push(')');
        // An index behind the last parameter marks none.
        let active = found.active.unwrap_or(parameters.len()) as u32;
        answer(SignatureHelp {
            signatures: vec![SignatureInformation {
                label,
                documentation: Some(Documentation::String(found.description)),
                parameters: Some(parameters),
                active_parameter: Some(active),
            }],
            active_signature: Some(0),
            active_parameter: Some(active),
        })
    }

    pub fn definition(&mut self, params: GotoDefinitionParams) -> Answer {
        let (path, _, offset) = self.place(&params.text_document_position_params)?;
        let project = self.documents.project(&path)?;
        // Built-in names have no definition, which is not an error.
        let Ok(found) = self.language.definitions(&self.documents.files, &path, offset, &project) else {
            return Ok(Value::Null);
        };
        answer(self.locations(&found)?)
    }

    pub fn references(&mut self, params: ReferenceParams) -> Answer {
        let (path, _, offset) = self.place(&params.text_document_position)?;
        let project = self.documents.project(&path)?;
        let mut found = self.language.references(&self.documents.files, &path, offset, &project)?;
        found.places.retain(|place| params.context.include_declaration || !place.is_definition);
        answer(self.locations(&found)?)
    }

    fn locations(&self, found: &References) -> Result<Vec<Location>, String> {
        let mut locations = Vec::new();
        for places in found.places.chunk_by(|a, b| a.path == b.path) {
            let path = &places[0].path;
            let (uri, text) = (self.documents.uri(path), self.documents.text(path)?);
            locations.extend(places.iter().map(|place| Location::new(uri.clone(), text.range(place.from, place.to))));
        }
        Ok(locations)
    }

    pub fn prepare_rename(&mut self, params: TextDocumentPositionParams) -> Answer {
        let (path, text, offset) = self.place(&params)?;
        let project = self.documents.project(&path)?;
        let found = self.language.references(&self.documents.files, &path, offset, &project)?;
        let here = found.places.iter().find(|place| place.path == path && (place.from..=place.to).contains(&offset));
        answer(here.map(|place| PrepareRenameResponse::RangeWithPlaceholder {
            range: text.range(place.from, place.to),
            placeholder: found.name.clone(),
        }))
    }

    pub fn rename(&mut self, params: RenameParams) -> Answer {
        let (path, _, offset) = self.place(&params.text_document_position)?;
        let project = self.documents.project(&path)?;
        let new = &params.new_name;
        let found = self.language.rename(&self.documents.files, &path, offset, &project, new)?;
        let mut changes: Map<String, Value> = Map::new();
        for location in self.locations(&found)? {
            let edits = changes.entry(location.uri.as_str()).or_insert_with(|| json!([]));
            edits
                .as_array_mut()
                .into_iter()
                .for_each(|edits| edits.push(json!(TextEdit::new(location.range, new.clone()))));
        }
        Ok(json!({ "changes": changes }))
    }

    pub fn symbols(&mut self, params: DocumentSymbolParams) -> Answer {
        let text = self.documents.text(&path_of(&params.text_document.uri))?;
        let items = scad_language::outline(&parse(&text.source, FileId(0)));
        answer(nested(&text, &mut items.into_iter().peekable(), 0))
    }

    pub fn folding(&mut self, params: FoldingRangeParams) -> Answer {
        let text = self.documents.text(&path_of(&params.text_document.uri))?;
        let range = |fold: scad_language::Fold| {
            // A closing bracket that begins a line stays visible.
            let closes = text.before(fold.to).trim().is_empty();
            let end = text.line(fold.to) - u32::from(closes);
            let start = text.line(fold.from);
            (start < end).then(|| FoldingRange { start_line: start, end_line: end, ..Default::default() })
        };
        answer(scad_language::folds(&text.source).into_iter().filter_map(range).collect::<Vec<_>>())
    }

    pub fn formatting(&mut self, params: DocumentFormattingParams) -> Answer {
        let text = self.documents.text(&path_of(&params.text_document.uri))?;
        let edits = scad_format::format(&text.source).map_err(|problem| format!("Can't format this, {problem}"))?;
        let edits = edits.into_iter().map(|edit| TextEdit::new(text.range(edit.from, edit.to), edit.text));
        answer(edits.collect::<Vec<_>>())
    }
}

/// The items from `depth` on, with those inside of them as their children.
fn nested(
    text: &Text,
    items: &mut std::iter::Peekable<impl Iterator<Item = OutlineItem>>,
    depth: usize,
) -> Vec<DocumentSymbol> {
    let mut symbols = Vec::new();
    while let Some(item) = items.next_if(|item| item.depth >= depth) {
        #[allow(deprecated, reason = "the field has no other way to be left out")]
        symbols.push(DocumentSymbol {
            kind: match item.kind {
                Kind::Module => SymbolKind::MODULE,
                Kind::Function => SymbolKind::FUNCTION,
                _ => SymbolKind::VARIABLE,
            },
            range: text.range(item.from, item.to),
            selection_range: text.range(item.name_span.start as usize, item.name_span.end as usize),
            children: Some(nested(text, items, item.depth + 1)),
            name: item.name,
            detail: None,
            tags: None,
            deprecated: None,
        });
    }
    symbols
}

/// Writes a snippet as the protocol wants it, where the fields have numbers.
fn numbered(snippet: &str) -> String {
    let escaped = |text: &str| text.replace('\\', "\\\\").replace('$', "\\$").replace('}', "\\}");
    let mut parts = snippet.split("${");
    let mut result = escaped(parts.next().unwrap_or_default());
    for (index, part) in parts.enumerate() {
        let (field, rest) = part.split_once('}').unwrap_or((part, ""));
        let number = index + 1;
        if field.is_empty() {
            result.push_str(&format!("${{{number}}}"));
        } else {
            result.push_str(&format!("${{{number}:{}}}", escaped(field)));
        }
        result.push_str(&escaped(rest));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_have_numbered_fields() {
        assert_eq!(numbered("cube([${10}, ${}]${});"), "cube([${1:10}, ${2}]${3});");
        assert_eq!(numbered("$fn = ${}"), "\\$fn = ${1}");
        assert_eq!(numbered("union() {\n\t${}\n}"), "union() {\n\t${1}\n\\}");
    }
}
