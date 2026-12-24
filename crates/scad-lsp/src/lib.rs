//! A server for the Language Server Protocol on standard input and output.
//!
//! It keeps the text of open files and reads all others from disk when they are needed.

mod answers;
mod documents;
mod text;

use documents::Documents;
use lsp_server::{Connection, ErrorCode, Message, Notification, Request, RequestId, Response};
use lsp_types::notification::{self, Notification as _};
use lsp_types::request::{self, Request as _};
use lsp_types::{
    CompletionOptions, HoverProviderCapability, InitializeParams, InitializeResult, OneOf, PositionEncodingKind,
    PublishDiagnosticsParams, RenameOptions, SaveOptions, ServerCapabilities, ServerInfo, SignatureHelpOptions,
    TextDocumentSyncCapability, TextDocumentSyncKind, TextDocumentSyncOptions, TextDocumentSyncSaveOptions,
};
use scad_eval::Session;
use scad_language::Language;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::BTreeSet;
use std::time::Duration;

/// Time without a message after a change before the file is checked.
const PAUSE: Duration = Duration::from_millis(80);

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// Serves until the client ends the connection.
pub fn serve() -> Result<(), Error> {
    let (connection, threads) = Connection::stdio();
    let (id, params) = connection.initialize_start()?;
    let params: InitializeParams = serde_json::from_value(params)?;
    let server_info = ServerInfo { name: "makerworkbox-scad".into(), version: Some(env!("CARGO_PKG_VERSION").into()) };
    let result = InitializeResult { capabilities: capabilities(), server_info: Some(server_info) };
    connection.initialize_finish(id, serde_json::to_value(result)?)?;
    let mut server = Server {
        documents: Documents::new(&params),
        language: Language::default(),
        session: Session::default(),
        has_snippets: has_snippets(&params),
        has_label_offsets: has_label_offsets(&params),
        unchecked: BTreeSet::new(),
    };
    server.run(&connection)?;
    drop(connection);
    threads.join()?;
    Ok(())
}

fn has_snippets(params: &InitializeParams) -> bool {
    let completion = params.capabilities.text_document.as_ref().and_then(|text| text.completion.as_ref());
    completion.and_then(|completion| completion.completion_item.as_ref()?.snippet_support).unwrap_or(false)
}

fn has_label_offsets(params: &InitializeParams) -> bool {
    let help = params.capabilities.text_document.as_ref().and_then(|text| text.signature_help.as_ref());
    let information = help.and_then(|help| help.signature_information.as_ref()?.parameter_information.as_ref());
    information.and_then(|information| information.label_offset_support).unwrap_or(false)
}

fn capabilities() -> ServerCapabilities {
    let characters = |text: &str| Some(text.chars().map(String::from).collect());
    ServerCapabilities {
        position_encoding: Some(PositionEncodingKind::UTF16),
        text_document_sync: Some(TextDocumentSyncCapability::Options(TextDocumentSyncOptions {
            open_close: Some(true),
            change: Some(TextDocumentSyncKind::FULL),
            save: Some(TextDocumentSyncSaveOptions::SaveOptions(SaveOptions::default())),
            ..Default::default()
        })),
        completion_provider: Some(CompletionOptions { trigger_characters: characters("(,\"$"), ..Default::default() }),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        signature_help_provider: Some(SignatureHelpOptions {
            trigger_characters: characters("(,="),
            ..Default::default()
        }),
        definition_provider: Some(OneOf::Left(true)),
        references_provider: Some(OneOf::Left(true)),
        rename_provider: Some(OneOf::Right(RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: Default::default(),
        })),
        document_symbol_provider: Some(OneOf::Left(true)),
        folding_range_provider: Some(true.into()),
        document_formatting_provider: Some(OneOf::Left(true)),
        ..Default::default()
    }
}

struct Server {
    documents: Documents,
    language: Language,
    /// Loads programs to find what is wrong with them.
    session: Session,
    /// The client can insert completions with places to fill in.
    has_snippets: bool,
    /// The client knows parameters by their position in the signature, not only by their text.
    has_label_offsets: bool,
    /// Paths of open files whose problems have to be determined again.
    unchecked: BTreeSet<String>,
}

type Answer = Result<Value, String>;

impl Server {
    fn run(&mut self, connection: &Connection) -> Result<(), Error> {
        loop {
            let message = if self.unchecked.is_empty() {
                connection.receiver.recv().map_err(|_| "The client closed the connection without 'exit'.")?
            } else {
                match connection.receiver.recv_timeout(PAUSE) {
                    Ok(message) => message,
                    Err(_) => {
                        for path in std::mem::take(&mut self.unchecked) {
                            publish(connection, self.problems(&path))?;
                        }
                        continue;
                    }
                }
            };
            match message {
                Message::Request(request) => {
                    if connection.handle_shutdown(&request)? {
                        return Ok(());
                    }
                    connection.sender.send(self.request(request).into())?;
                }
                Message::Notification(notification) if notification.method == notification::Exit::METHOD => {
                    return Err("The client sent 'exit' without 'shutdown'.".into());
                }
                Message::Notification(notification) => self.notification(connection, notification)?,
                Message::Response(_) => {}
            }
        }
    }

    fn request(&mut self, request: Request) -> Response {
        let Request { id, method, params } = request;
        match method.as_str() {
            request::Completion::METHOD => reply(id, params, |params| self.completion(params)),
            request::HoverRequest::METHOD => reply(id, params, |params| self.hover(params)),
            request::SignatureHelpRequest::METHOD => reply(id, params, |params| self.signature(params)),
            request::GotoDefinition::METHOD => reply(id, params, |params| self.definition(params)),
            request::References::METHOD => reply(id, params, |params| self.references(params)),
            request::PrepareRenameRequest::METHOD => reply(id, params, |params| self.prepare_rename(params)),
            request::Rename::METHOD => reply(id, params, |params| self.rename(params)),
            request::DocumentSymbolRequest::METHOD => reply(id, params, |params| self.symbols(params)),
            request::FoldingRangeRequest::METHOD => reply(id, params, |params| self.folding(params)),
            request::Formatting::METHOD => reply(id, params, |params| self.formatting(params)),
            _ => Response::new_err(id, ErrorCode::MethodNotFound as i32, format!("'{method}' is not supported.")),
        }
    }

    fn notification(&mut self, connection: &Connection, notification: Notification) -> Result<(), Error> {
        let Notification { method, params } = notification;
        match method.as_str() {
            notification::DidOpenTextDocument::METHOD => {
                let params: lsp_types::DidOpenTextDocumentParams = serde_json::from_value(params)?;
                self.unchecked.insert(self.documents.open(params.text_document));
            }
            notification::DidChangeTextDocument::METHOD => {
                let mut params: lsp_types::DidChangeTextDocumentParams = serde_json::from_value(params)?;
                // Every change contains the whole text, so only the last one counts.
                if let Some(change) = params.content_changes.pop() {
                    self.unchecked.insert(self.documents.change(&params.text_document, change.text));
                }
            }
            // A file that was missing may be there now.
            notification::DidSaveTextDocument::METHOD => self.unchecked.extend(self.documents.open_paths()),
            notification::DidCloseTextDocument::METHOD => {
                let params: lsp_types::DidCloseTextDocumentParams = serde_json::from_value(params)?;
                self.unchecked.remove(&self.documents.close(&params.text_document.uri));
                publish(connection, PublishDiagnosticsParams::new(params.text_document.uri, Vec::new(), None))?;
            }
            _ => {}
        }
        Ok(())
    }
}

fn publish(connection: &Connection, params: PublishDiagnosticsParams) -> Result<(), Error> {
    let method = notification::PublishDiagnostics::METHOD.to_owned();
    Ok(connection.sender.send(Notification::new(method, params).into())?)
}

fn reply<P: DeserializeOwned>(id: RequestId, params: Value, answer: impl FnOnce(P) -> Answer) -> Response {
    match serde_json::from_value(params) {
        Ok(params) => match answer(params) {
            Ok(result) => Response::new_ok(id, result),
            Err(message) => Response::new_err(id, ErrorCode::RequestFailed as i32, message),
        },
        Err(error) => Response::new_err(id, ErrorCode::InvalidParams as i32, error.to_string()),
    }
}
