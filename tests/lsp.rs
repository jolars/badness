//! Run the language server through an in-process LSP connection.

// URI keys are stable because the tests never take mutable views of them.
#![allow(clippy::mutable_key_type)]

#[path = "lsp/config.rs"]
mod config;

use std::time::Duration;

use badness_dev::formatter::{FormatStyle, format_with_style};
use lsp_server::{Connection, Message, Notification, Request, RequestId, Response, ResponseError};

trait ResponseExt {
    fn result(&self) -> Option<serde_json::Value>;
    fn error(&self) -> Option<ResponseError>;
}

impl ResponseExt for Response {
    fn result(&self) -> Option<serde_json::Value> {
        self.response_result.as_ref().ok().cloned()
    }

    fn error(&self) -> Option<ResponseError> {
        self.response_result.as_ref().err().cloned()
    }
}
use lsp_types::{
    ApplyWorkspaceEditParams, ClientCapabilities, CodeActionContext, CodeActionKind,
    CodeActionOrCommand, CodeActionParams, CodeActionProviderCapability, CompletionItem,
    CompletionItemKind, CompletionParams, CompletionResponse, DiagnosticClientCapabilities,
    DiagnosticWorkspaceClientCapabilities, DidChangeTextDocumentParams,
    DidChangeWatchedFilesClientCapabilities, DidChangeWatchedFilesParams,
    DidCloseTextDocumentParams, DidOpenTextDocumentParams, DocumentDiagnosticParams,
    DocumentDiagnosticReport, DocumentDiagnosticReportResult, DocumentFormattingParams,
    DocumentHighlight, DocumentHighlightKind, DocumentHighlightParams, DocumentLink,
    DocumentLinkOptions, DocumentLinkParams, DocumentOnTypeFormattingOptions,
    DocumentOnTypeFormattingParams, DocumentRangeFormattingParams, DocumentSymbol,
    DocumentSymbolParams, DocumentSymbolResponse, ExecuteCommandParams, FileChangeType, FileEvent,
    FoldingRange, FoldingRangeKind, FoldingRangeParams, FoldingRangeProviderCapability,
    FormattingOptions, GeneralClientCapabilities, GotoDefinitionParams, GotoDefinitionResponse,
    Hover, HoverContents, HoverParams, HoverProviderCapability, InitializeParams, InitializeResult,
    InitializedParams, InsertTextFormat, Location, NumberOrString, OneOf, PartialResultParams,
    Position, PositionEncodingKind, PrepareRenameResponse, PublishDiagnosticsParams, Range,
    ReferenceContext, ReferenceParams, RegistrationParams, RenameOptions, RenameParams,
    SelectionRange, SelectionRangeParams, SelectionRangeProviderCapability, SignatureHelp,
    SignatureHelpParams, SymbolKind, TextDocumentClientCapabilities,
    TextDocumentContentChangeEvent, TextDocumentIdentifier, TextDocumentItem,
    TextDocumentPositionParams, TextEdit, Uri, VersionedTextDocumentIdentifier,
    WorkDoneProgressParams, WorkspaceClientCapabilities, WorkspaceEdit, WorkspaceSymbolParams,
    WorkspaceSymbolResponse,
};

/// Build a file URI with a leading slash before the drive letter on Windows,
/// where raw paths use backslashes and a colon.
fn path_to_file_uri(path: &std::path::Path) -> Uri {
    let mut s = path.display().to_string().replace('\\', "/");
    if !s.starts_with('/') {
        s.insert(0, '/');
    }
    format!("file://{s}")
        .parse()
        .expect("path should form a valid file:// URI")
}

fn recv(client: &Connection) -> Message {
    client
        .receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("timed out waiting for a server message")
}

fn recv_response(client: &Connection) -> Response {
    match recv(client) {
        Message::Response(resp) => resp,
        other => panic!("expected a response, got {other:?}"),
    }
}

fn recv_diagnostics(client: &Connection) -> PublishDiagnosticsParams {
    match recv(client) {
        Message::Notification(not) if not.method == "textDocument/publishDiagnostics" => {
            serde_json::from_value(not.params).expect("valid PublishDiagnosticsParams")
        }
        other => panic!("expected publishDiagnostics, got {other:?}"),
    }
}

fn send_request(client: &Connection, id: i32, method: &str, params: serde_json::Value) {
    client
        .sender
        .send(Message::Request(Request {
            id: RequestId::from(id),
            method: method.to_owned(),
            params,
        }))
        .unwrap();
}

fn send_notification(client: &Connection, method: &str, params: serde_json::Value) {
    client
        .sender
        .send(Message::Notification(Notification {
            method: method.to_owned(),
            params,
        }))
        .unwrap();
}

fn start_server(
    init_options: Option<serde_json::Value>,
) -> (Connection, std::thread::JoinHandle<()>) {
    start_server_with_capabilities(init_options, ClientCapabilities::default())
}

fn start_server_with_capabilities(
    init_options: Option<serde_json::Value>,
    capabilities: ClientCapabilities,
) -> (Connection, std::thread::JoinHandle<()>) {
    let (server, client) = Connection::memory();
    let server_thread = std::thread::spawn(move || badness_dev::lsp::serve(server).unwrap());

    let params = InitializeParams {
        initialization_options: init_options,
        capabilities,
        ..Default::default()
    };
    send_request(
        &client,
        1,
        "initialize",
        serde_json::to_value(params).unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(1));
    let init: InitializeResult = serde_json::from_value(resp.result().unwrap()).unwrap();
    assert_server_capabilities(&init);
    assert!(
        init.capabilities.diagnostic_provider.is_none(),
        "diagnosticProvider is gated on client pull support, which this client lacks"
    );
    assert_eq!(
        init.capabilities.position_encoding,
        Some(PositionEncodingKind::UTF16),
        "a client offering no positionEncodings gets the mandatory UTF-16 default"
    );
    send_notification(
        &client,
        "initialized",
        serde_json::to_value(InitializedParams {}).unwrap(),
    );
    (client, server_thread)
}

/// Every capability the server advertises to *every* client, asserted in one
/// place so each handshake helper checks the same list. Client-dependent
/// capabilities (`diagnosticProvider`, `positionEncoding`) stay with their
/// helper.
fn assert_server_capabilities(init: &InitializeResult) {
    assert!(
        init.capabilities.document_formatting_provider.is_some(),
        "server must advertise documentFormattingProvider"
    );
    assert!(
        init.capabilities
            .document_range_formatting_provider
            .is_some(),
        "server must advertise documentRangeFormattingProvider"
    );
    assert!(
        matches!(
            init.capabilities.document_on_type_formatting_provider,
            Some(DocumentOnTypeFormattingOptions { ref first_trigger_character, .. })
                if first_trigger_character == "}"
        ),
        "server must advertise documentOnTypeFormattingProvider triggered by `}}`"
    );
    assert!(
        matches!(
            init.capabilities.document_symbol_provider,
            Some(OneOf::Left(true))
        ),
        "server must advertise documentSymbolProvider"
    );
    assert!(
        matches!(
            init.capabilities.workspace_symbol_provider,
            Some(OneOf::Left(true))
        ),
        "server must advertise workspaceSymbolProvider"
    );
    assert!(
        init.capabilities.completion_provider.is_some(),
        "server must advertise completionProvider"
    );
    assert_eq!(
        init.capabilities
            .completion_provider
            .as_ref()
            .and_then(|options| options.completion_item.as_ref())
            .and_then(|item| item.label_details_support),
        Some(true),
    );
    assert!(
        matches!(
            init.capabilities.definition_provider,
            Some(OneOf::Left(true))
        ),
        "server must advertise definitionProvider"
    );
    assert!(
        matches!(
            init.capabilities.references_provider,
            Some(OneOf::Left(true))
        ),
        "server must advertise referencesProvider"
    );
    assert!(
        matches!(
            init.capabilities.rename_provider,
            Some(OneOf::Right(RenameOptions {
                prepare_provider: Some(true),
                ..
            }))
        ),
        "server must advertise renameProvider with prepare support"
    );
    assert!(
        matches!(
            init.capabilities.folding_range_provider,
            Some(FoldingRangeProviderCapability::Simple(true))
        ),
        "server must advertise foldingRangeProvider"
    );
    assert!(
        matches!(
            init.capabilities.selection_range_provider,
            Some(SelectionRangeProviderCapability::Simple(true))
        ),
        "server must advertise selectionRangeProvider"
    );
    assert!(
        matches!(
            init.capabilities.document_link_provider,
            Some(DocumentLinkOptions {
                resolve_provider: Some(false),
                ..
            })
        ),
        "server must advertise documentLinkProvider"
    );
    assert!(
        matches!(
            init.capabilities.hover_provider,
            Some(HoverProviderCapability::Simple(true))
        ),
        "server must advertise hoverProvider"
    );
    assert!(
        init.capabilities
            .signature_help_provider
            .as_ref()
            .and_then(|opts| opts.trigger_characters.as_deref())
            == Some(&["{".to_owned(), "[".to_owned()][..]),
        "server must advertise signatureHelpProvider triggered by `{{` and `[`"
    );
    assert!(
        matches!(
            init.capabilities.code_action_provider,
            Some(CodeActionProviderCapability::Simple(true))
        ),
        "server must advertise codeActionProvider"
    );
    assert!(
        init.capabilities
            .execute_command_provider
            .as_ref()
            .is_some_and(|opts| {
                opts.commands
                    .contains(&"badness.changeEnvironment".to_owned())
                    && opts
                        .commands
                        .contains(&"texlab.changeEnvironment".to_owned())
            }),
        "server must advertise the changeEnvironment execute-commands"
    );
    assert!(init.capabilities.text_document_sync.is_some());
    assert_eq!(
        init.capabilities
            .experimental
            .as_ref()
            .and_then(|caps| caps.get("textDocumentForwardSearch")),
        Some(&serde_json::Value::Bool(true)),
        "server must advertise the forwardSearch experimental capability"
    );
}

/// Spawn an in-process server and handshake as a **pull-capable** client (advertises
/// `textDocument/diagnostic` and `workspace.diagnostic.refreshSupport`). Such a
/// client is served diagnostics pull-only -- the server suppresses `publishDiagnostics`.
fn start_server_pull() -> (Connection, std::thread::JoinHandle<()>) {
    let (server, client) = Connection::memory();
    let server_thread = std::thread::spawn(move || badness_dev::lsp::serve(server).unwrap());

    let params = InitializeParams {
        capabilities: ClientCapabilities {
            text_document: Some(TextDocumentClientCapabilities {
                diagnostic: Some(DiagnosticClientCapabilities::default()),
                ..Default::default()
            }),
            workspace: Some(WorkspaceClientCapabilities {
                diagnostic: Some(DiagnosticWorkspaceClientCapabilities {
                    refresh_support: Some(true),
                }),
                ..Default::default()
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    send_request(
        &client,
        1,
        "initialize",
        serde_json::to_value(params).unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(1));
    let init: InitializeResult = serde_json::from_value(resp.result().unwrap()).unwrap();
    assert_server_capabilities(&init);
    assert!(
        init.capabilities.diagnostic_provider.is_some(),
        "server must advertise diagnosticProvider (pull diagnostics)"
    );
    send_notification(
        &client,
        "initialized",
        serde_json::to_value(InitializedParams {}).unwrap(),
    );
    (client, server_thread)
}

fn pull_diagnostic(client: &Connection, id: i32, uri: &Uri, previous_result_id: Option<String>) {
    send_request(
        client,
        id,
        "textDocument/diagnostic",
        serde_json::to_value(DocumentDiagnosticParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            identifier: None,
            previous_result_id,
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })
        .unwrap(),
    );
}

/// Receive the response to a pull request `id`, parsed as a report. Asserts that **no
/// `publishDiagnostics` push** arrives first (pull and push are mutually exclusive);
/// tolerates and acks any server-initiated request (e.g. `workspace/diagnostic/refresh`).
fn recv_document_diagnostic_report(client: &Connection, id: i32) -> DocumentDiagnosticReport {
    loop {
        match recv(client) {
            Message::Response(resp) => {
                assert_eq!(resp.id, RequestId::from(id));
                let result: DocumentDiagnosticReportResult =
                    serde_json::from_value(resp.result().unwrap()).unwrap();
                match result {
                    DocumentDiagnosticReportResult::Report(report) => return report,
                    DocumentDiagnosticReportResult::Partial(_) => {
                        panic!("server returned a partial report; none was requested")
                    }
                }
            }
            Message::Notification(not) if not.method == "textDocument/publishDiagnostics" => {
                panic!("pull-mode client must not receive a publishDiagnostics push")
            }
            Message::Notification(_) => continue,
            Message::Request(req) => {
                client
                    .sender
                    .send(Message::Response(Response::new_ok(
                        req.id,
                        serde_json::Value::Null,
                    )))
                    .unwrap();
            }
        }
    }
}

fn report_items(report: &DocumentDiagnosticReport) -> Option<&[lsp_types::Diagnostic]> {
    match report {
        DocumentDiagnosticReport::Full(full) => Some(&full.full_document_diagnostic_report.items),
        DocumentDiagnosticReport::Unchanged(_) => None,
    }
}

fn report_result_id(report: &DocumentDiagnosticReport) -> Option<String> {
    match report {
        DocumentDiagnosticReport::Full(full) => {
            full.full_document_diagnostic_report.result_id.clone()
        }
        DocumentDiagnosticReport::Unchanged(unchanged) => Some(
            unchanged
                .unchanged_document_diagnostic_report
                .result_id
                .clone(),
        ),
    }
}

fn did_open(client: &Connection, uri: &Uri, version: i32, text: &str) {
    send_notification(
        client,
        "textDocument/didOpen",
        serde_json::to_value(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: uri.clone(),
                language_id: "latex".to_owned(),
                version,
                text: text.to_owned(),
            },
        })
        .unwrap(),
    );
}

fn shutdown(client: &Connection, server_thread: std::thread::JoinHandle<()>) {
    send_request(client, 99, "shutdown", serde_json::Value::Null);
    // A project re-lint can send diagnostics or a refresh request before shutdown completes.
    let resp = loop {
        match recv(client) {
            Message::Response(resp) => break resp,
            Message::Notification(_) => continue,
            Message::Request(req) if req.method == "workspace/diagnostic/refresh" => {
                client
                    .sender
                    .send(Message::Response(Response::new_ok(
                        req.id,
                        serde_json::Value::Null,
                    )))
                    .unwrap();
            }
            other => panic!("expected the shutdown response, got {other:?}"),
        }
    };
    assert_eq!(resp.id, RequestId::from(99));
    send_notification(client, "exit", serde_json::Value::Null);
    server_thread.join().expect("server thread panicked");
}

#[test]
fn lsp_formatting_and_diagnostics_transcript() {
    let (client, server_thread) = start_server(None);

    let uri: Uri = "file:///test.tex".parse().unwrap();

    let broken = "\\begin{itemize}\n\\item a\n";
    did_open(&client, &uri, 1, broken);
    let diags = recv_diagnostics(&client);
    assert_eq!(diags.uri, uri);
    assert!(
        !diags.diagnostics.is_empty(),
        "an unclosed environment must produce at least one diagnostic"
    );

    let messy = "\\section{Hi}   \n\n\n\ntext.  ";
    send_notification(
        &client,
        "textDocument/didChange",
        serde_json::to_value(DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier {
                uri: uri.clone(),
                version: 2,
            },
            content_changes: vec![TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: messy.to_owned(),
            }],
        })
        .unwrap(),
    );
    let diags = recv_diagnostics(&client);
    assert!(
        diags.diagnostics.is_empty(),
        "a valid document must clear diagnostics, got {:?}",
        diags.diagnostics
    );

    send_request(
        &client,
        2,
        "textDocument/formatting",
        serde_json::to_value(DocumentFormattingParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    let edits: Vec<TextEdit> = serde_json::from_value(resp.result().unwrap()).unwrap();
    assert_eq!(edits.len(), 1, "expected one whole-document edit");
    let expected = format_with_style(
        messy,
        FormatStyle::default()
            .with_line_width(80)
            .with_indent_width(2),
    )
    .unwrap();
    assert_eq!(edits[0].new_text, expected);

    shutdown(&client, server_thread);
}

#[test]
fn lsp_range_formatting_formats_only_the_selected_block() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///range.tex".parse().unwrap();

    // Leave both paragraphs unformatted so the test can detect changes outside
    // the requested range.
    let doc = "first    paragraph.\n\nsecond    paragraph.\n";
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty(), "clean doc → no diagnostics");

    // A *partial* selection inside the first paragraph: it must clamp out to the
    // whole block.
    let select_first = Range {
        start: Position::new(0, 2),
        end: Position::new(0, 5),
    };
    let range_params = |range: Range| {
        serde_json::to_value(DocumentRangeFormattingParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            range,
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        })
        .unwrap()
    };

    send_request(
        &client,
        2,
        "textDocument/rangeFormatting",
        range_params(select_first),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    let edits: Vec<TextEdit> = serde_json::from_value(resp.result().unwrap()).unwrap();
    let formatted = apply_edits(doc, &edits);
    assert_eq!(
        formatted, "first paragraph.\n\nsecond    paragraph.\n",
        "only the selected block is formatted; the second paragraph is untouched"
    );

    send_notification(
        &client,
        "textDocument/didChange",
        serde_json::to_value(DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier {
                uri: uri.clone(),
                version: 2,
            },
            content_changes: vec![TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: formatted.clone(),
            }],
        })
        .unwrap(),
    );
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty());

    send_request(
        &client,
        3,
        "textDocument/rangeFormatting",
        range_params(select_first),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(3));
    let edits: Vec<TextEdit> = serde_json::from_value(resp.result().unwrap()).unwrap();
    assert!(
        edits.is_empty(),
        "an already-formatted selection yields no edits, got {edits:?}"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_range_formatting_inside_document_leaves_sibling_environment_unchanged() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///range_document.tex".parse().unwrap();

    let doc = concat!(
        "\\begin{document}\n\n",
        "\\begin{frame}{Title}\n",
        "\\begin{description}\n",
        "\\item[Item]\n",
        "  Text    Text\n",
        "\\end{description}\n",
        "\\end{frame}\n\n",
        "Selected    paragraph.\n\n",
        "\\end{document}\n",
    );
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty(), "clean doc → no diagnostics");

    send_request(
        &client,
        2,
        "textDocument/rangeFormatting",
        serde_json::to_value(DocumentRangeFormattingParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            range: Range {
                start: Position::new(9, 2),
                end: Position::new(9, 10),
            },
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    let edits: Vec<TextEdit> = serde_json::from_value(resp.result().unwrap()).unwrap();
    let formatted = apply_edits(doc, &edits);
    assert_eq!(
        formatted,
        doc.replace("Selected    paragraph.", "Selected paragraph."),
        "formatting a document-body paragraph must not reformat its sibling frame"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_range_formatting_inside_document_without_preamble_blank_line() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///range_document_preamble.tex".parse().unwrap();
    let doc = concat!(
        "\\documentclass{article}\n",
        "\\usepackage{amsmath}\n",
        "\\begin{document}\n",
        "Some   text.\n\n",
        "\\begin{align}\n",
        "a &=   b\n",
        "\\end{align}\n\n",
        "More   text.\n",
        "\\end{document}\n",
    );
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty(), "clean doc → no diagnostics");

    let format_range = |id, range| {
        let params = serde_json::to_value(DocumentRangeFormattingParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            range,
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        })
        .unwrap();
        send_request(&client, id, "textDocument/rangeFormatting", params);
        let resp = recv_response(&client);
        assert_eq!(resp.id, RequestId::from(id));
        resp.result().unwrap()
    };

    let align = format_range(
        2,
        Range {
            start: Position::new(5, 0),
            end: Position::new(7, 11),
        },
    );
    let edits: Vec<TextEdit> = serde_json::from_value(align).unwrap();
    assert_eq!(
        edits,
        [TextEdit {
            range: Range {
                start: Position::new(6, 0),
                end: Position::new(7, 0),
            },
            new_text: "  a & = b\n".to_owned(),
        }]
    );

    let paragraph = format_range(
        3,
        Range {
            start: Position::new(3, 0),
            end: Position::new(3, 12),
        },
    );
    let edits: Vec<TextEdit> = serde_json::from_value(paragraph).unwrap();
    assert_eq!(
        apply_edits(doc, &edits),
        doc.replace("Some   text.", "Some text."),
    );

    let blank = format_range(
        4,
        Range {
            start: Position::new(4, 0),
            end: Position::new(4, 0),
        },
    );
    assert!(blank.is_null());

    shutdown(&client, server_thread);
}

#[test]
fn lsp_range_formatting_reindents_multiline_environment() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///range_env.tex".parse().unwrap();

    let doc = "\\begin{itemize}\n\\item one\n\\item two\n\\end{itemize}\n\nsecond    paragraph.\n";
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty(), "clean doc → no diagnostics");

    // Cursor inside the environment body (line 1). It clamps out to the whole
    // environment block.
    send_request(
        &client,
        2,
        "textDocument/rangeFormatting",
        serde_json::to_value(DocumentRangeFormattingParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            range: Range {
                start: Position::new(1, 3),
                end: Position::new(1, 3),
            },
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    let edits: Vec<TextEdit> = serde_json::from_value(resp.result().unwrap()).unwrap();
    let formatted = apply_edits(doc, &edits);
    assert_eq!(
        formatted,
        "\\begin{itemize}\n  \\item one\n  \\item two\n\\end{itemize}\n\nsecond    paragraph.\n",
        "the environment body is reindented; the trailing paragraph is untouched"
    );

    shutdown(&client, server_thread);
}

/// Build `textDocument/onTypeFormatting` params for a `}` typed at `position`
/// (the cursor sits just past the brace).
fn on_type_params(uri: &Uri, position: Position) -> serde_json::Value {
    serde_json::to_value(DocumentOnTypeFormattingParams {
        text_document_position: TextDocumentPositionParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            position,
        },
        ch: "}".to_owned(),
        options: FormattingOptions {
            tab_size: 2,
            insert_spaces: true,
            ..Default::default()
        },
    })
    .unwrap()
}

#[test]
fn lsp_on_type_formatting_reindents_on_environment_close() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///ontype_env.tex".parse().unwrap();

    let doc = "\\begin{itemize}\n\\item one\n\\item two\n\\end{itemize}\n\nsecond    paragraph.\n";
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty(), "clean doc → no diagnostics");

    // The user just typed the `}` closing `\end{itemize}` on line 3 (13 columns:
    // `\end{itemize}`), so the cursor is at column 13.
    send_request(
        &client,
        2,
        "textDocument/onTypeFormatting",
        on_type_params(&uri, Position::new(3, 13)),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    let edits: Vec<TextEdit> = serde_json::from_value(resp.result().unwrap()).unwrap();
    let formatted = apply_edits(doc, &edits);
    assert_eq!(
        formatted,
        "\\begin{itemize}\n  \\item one\n  \\item two\n\\end{itemize}\n\nsecond    paragraph.\n",
        "closing `\\end{{itemize}}` reindents the environment; the paragraph is untouched"
    );

    send_notification(
        &client,
        "textDocument/didChange",
        serde_json::to_value(DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier {
                uri: uri.clone(),
                version: 2,
            },
            content_changes: vec![TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: formatted.clone(),
            }],
        })
        .unwrap(),
    );
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty());

    send_request(
        &client,
        3,
        "textDocument/onTypeFormatting",
        on_type_params(&uri, Position::new(3, 13)),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(3));
    let edits: Vec<TextEdit> = serde_json::from_value(resp.result().unwrap()).unwrap();
    assert!(
        edits.is_empty(),
        "an already-reindented environment yields no edits, got {edits:?}"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_on_type_formatting_ignores_inline_group_close() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///ontype_inline.tex".parse().unwrap();

    // An inline `\textbf{x}` inside a paragraph with messy spacing. Closing its
    // single-line group must NOT trigger a reformat (no prose reflow on `}`).
    let doc = "a    \\textbf{x} and    more.\n";
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty(), "clean doc → no diagnostics");

    // `a    \textbf{x}`: `a`(0) + 4 spaces + `\textbf`(5-11) + `{`(12) + `x`(13)
    // + `}`(14), so the cursor just past the `}` is at column 15.
    send_request(
        &client,
        2,
        "textDocument/onTypeFormatting",
        on_type_params(&uri, Position::new(0, 15)),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    let edits: Vec<TextEdit> = serde_json::from_value(resp.result().unwrap()).unwrap();
    assert!(
        edits.is_empty(),
        "closing an inline single-line group yields no edits, got {edits:?}"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_on_type_formatting_refuses_when_buffer_has_parse_errors() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///ontype_broken.tex".parse().unwrap();

    // A multi-line environment (whose `\end{itemize}` close would normally fire)
    // followed by a stray `\end{extra}` that makes the buffer fail to parse
    // cleanly. On-type formatting must refuse: no edits.
    let doc = "\\begin{itemize}\n\\item one\n\\end{itemize}\n\\end{extra}\n";
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert!(
        !diags.diagnostics.is_empty(),
        "the stray `\\end` must produce a parse diagnostic"
    );

    send_request(
        &client,
        2,
        "textDocument/onTypeFormatting",
        on_type_params(&uri, Position::new(2, 13)),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    // A refusal serializes to JSON `null`; either that or an empty array means
    // "no change".
    let edits: Option<Vec<TextEdit>> = serde_json::from_value(resp.result().unwrap()).unwrap();
    assert!(
        edits.unwrap_or_default().is_empty(),
        "a buffer with parse errors yields no on-type edits"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_document_symbol_outline() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///outline.tex".parse().unwrap();

    let doc = "\\section{Intro}\n\
        \\begin{figure}\n\
        \\label{fig:one}\n\
        \\end{figure}\n\
        \\begin{theorem}\n\
        x\n\
        \\end{theorem}\n\
        \\begin{frame}[plain]{Summary}\n\
        \\label{frame:summary}\n\
        \\end{frame}\n";
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty(), "clean doc → no diagnostics");

    send_request(
        &client,
        2,
        "textDocument/documentSymbol",
        serde_json::to_value(DocumentSymbolParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    let response: DocumentSymbolResponse =
        serde_json::from_value(resp.result().unwrap()).expect("a documentSymbol response");
    let DocumentSymbolResponse::Nested(symbols) = response else {
        panic!("expected a nested documentSymbol response");
    };

    assert_eq!(symbols.len(), 1);
    let section = &symbols[0];
    assert_eq!(section.name, "Intro");
    assert_eq!(section.kind, SymbolKind::MODULE);
    let children = section.children.as_deref().unwrap_or_default();
    let names: Vec<&str> = children.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["figure", "theorem", "Summary"]);

    let figure = &children[0];
    assert_eq!(figure.kind, SymbolKind::OBJECT);
    let figure_kids: &[DocumentSymbol] = figure.children.as_deref().unwrap_or_default();
    assert_eq!(figure_kids.len(), 1);
    assert_eq!(figure_kids[0].name, "fig:one");
    assert_eq!(figure_kids[0].kind, SymbolKind::CONSTANT);

    assert_eq!(children[1].kind, SymbolKind::CLASS);
    assert_eq!(children[2].kind, SymbolKind::CLASS);
    assert_eq!(
        children[2].children.as_deref().unwrap_or_default()[0].name,
        "frame:summary"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_document_symbol_numbers_from_aux() {
    // A compiled project: the sibling `.aux` prefixes section names with their toc
    // numbers and attaches label/float numbers as `detail`.
    let dir = tempfile::tempdir().expect("temp dir");
    let doc = "\\documentclass{article}\n\
        \\begin{document}\n\
        \\section{Intro}\n\
        \\label{sec:intro}\n\
        \\begin{figure}\n\
        \\label{fig:one}\n\
        \\end{figure}\n\
        \\section{Methods}\n\
        \\end{document}\n";
    let main_path = dir.path().join("main.tex");
    std::fs::write(&main_path, doc).unwrap();
    std::fs::write(
        dir.path().join("main.aux"),
        "\\@writefile{toc}{\\contentsline {section}{\\numberline {1}Intro}{1}{section.1}}\n\
         \\newlabel{sec:intro}{{1}{1}{Intro}{section.1}{}}\n\
         \\newlabel{fig:one}{{3}{2}{}{figure.3}{}}\n\
         \\@writefile{toc}{\\contentsline {section}{\\numberline {2}Methods}{2}{section.2}}\n",
    )
    .unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    send_request(
        &client,
        2,
        "textDocument/documentSymbol",
        serde_json::to_value(DocumentSymbolParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    let response: DocumentSymbolResponse =
        serde_json::from_value(resp.result().unwrap()).expect("a documentSymbol response");
    let DocumentSymbolResponse::Nested(symbols) = response else {
        panic!("expected a nested documentSymbol response");
    };

    let names: Vec<&str> = symbols.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["1 Intro", "2 Methods"]);

    let intro_kids = symbols[0].children.as_deref().unwrap_or_default();
    let label = intro_kids
        .iter()
        .find(|c| c.name == "sec:intro")
        .expect("label leaf");
    assert_eq!(label.detail.as_deref(), Some("1"));

    let figure = intro_kids
        .iter()
        .find(|c| c.name == "figure")
        .expect("figure symbol");
    assert_eq!(figure.detail.as_deref(), Some("3"), "via its child label");
    let figure_kids = figure.children.as_deref().unwrap_or_default();
    assert_eq!(figure_kids[0].detail.as_deref(), Some("3"));

    shutdown(&client, server_thread);
}

#[test]
fn lsp_document_symbol_dtx_documented_macros() {
    let (client, server_thread) = start_server(None);
    // A `.dtx` is parsed in docstrip mode, so the leading-`%` ltxdoc lines become
    // real `macro`/`\DescribeMacro` constructs surfaced as document symbols.
    let uri: Uri = "file:///pkg.dtx".parse().unwrap();

    let doc = "\\section{Implementation}\n\
        % \\DescribeMacro{\\foo}\n\
        % \\begin{macro}{\\bar}\n\
        %    \\begin{macrocode}\n\
        \\def\\bar{b}\n\
        %    \\end{macrocode}\n\
        % \\end{macro}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    send_request(
        &client,
        2,
        "textDocument/documentSymbol",
        serde_json::to_value(DocumentSymbolParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    let response: DocumentSymbolResponse =
        serde_json::from_value(resp.result().unwrap()).expect("a documentSymbol response");
    let DocumentSymbolResponse::Nested(symbols) = response else {
        panic!("expected a nested documentSymbol response");
    };

    assert_eq!(symbols.len(), 1);
    let section = &symbols[0];
    assert_eq!(section.name, "Implementation");
    assert_eq!(section.kind, SymbolKind::MODULE);
    let children = section.children.as_deref().unwrap_or_default();
    let names: Vec<&str> = children.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["\\foo", "\\bar"]);
    assert!(children.iter().all(|c| c.kind == SymbolKind::FUNCTION));

    shutdown(&client, server_thread);
}

#[test]
fn lsp_folding_ranges() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///fold.tex".parse().unwrap();

    // line 0: \section{Intro}
    //      1-3: a comment block
    //      4-6: a multi-line environment
    let doc = "\\section{Intro}\n\
        % a\n\
        % b\n\
        % c\n\
        \\begin{itemize}\n\
        \\item x\n\
        \\end{itemize}\n";
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty(), "clean doc → no diagnostics");

    send_request(
        &client,
        2,
        "textDocument/foldingRange",
        serde_json::to_value(FoldingRangeParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    let ranges: Vec<FoldingRange> =
        serde_json::from_value(resp.result().unwrap()).expect("a foldingRange response");

    let triples: Vec<(u32, u32, Option<FoldingRangeKind>)> = ranges
        .iter()
        .map(|r| (r.start_line, r.end_line, r.kind.clone()))
        .collect();
    assert!(
        triples.contains(&(0, 6, None)),
        "section fold, got {triples:?}"
    );
    assert!(
        triples.contains(&(1, 3, Some(FoldingRangeKind::Comment))),
        "comment fold, got {triples:?}"
    );
    assert!(
        triples.contains(&(4, 6, None)),
        "itemize fold, got {triples:?}"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_selection_ranges() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///sel.tex".parse().unwrap();

    // \section{Intro}\n -- cursor on the 'n' of Intro (line 0, char 10).
    let doc = "\\section{Intro}\n";
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty(), "clean doc -> no diagnostics");

    send_request(
        &client,
        2,
        "textDocument/selectionRange",
        serde_json::to_value(SelectionRangeParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            positions: vec![Position::new(0, 10)],
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    let ranges: Vec<SelectionRange> =
        serde_json::from_value(resp.result().unwrap()).expect("a selectionRange response");

    assert_eq!(ranges.len(), 1, "one chain per position, got {ranges:?}");

    let mut flat: Vec<Range> = Vec::new();
    let mut cur = Some(Box::new(ranges[0].clone()));
    while let Some(node) = cur {
        flat.push(node.range);
        cur = node.parent;
    }
    let pairs: Vec<((u32, u32), (u32, u32))> = flat
        .iter()
        .map(|r| {
            (
                (r.start.line, r.start.character),
                (r.end.line, r.end.character),
            )
        })
        .collect();
    assert_eq!(
        pairs[0],
        ((0, 9), (0, 14)),
        "innermost is the title word, got {pairs:?}"
    );
    assert!(
        pairs.contains(&((0, 8), (0, 15))),
        "the {{Intro}} group is a level, got {pairs:?}"
    );
    assert!(
        pairs.contains(&((0, 0), (0, 15))),
        "the \\section command is a level, got {pairs:?}"
    );
    assert_eq!(
        *pairs.last().unwrap(),
        ((0, 0), (1, 0)),
        "outermost is the whole document, got {pairs:?}"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_document_links() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("part.tex"), "").unwrap();
    std::fs::write(dir.path().join("mypkg.sty"), "").unwrap();
    std::fs::write(dir.path().join("refs.bib"), "").unwrap();
    std::fs::write(dir.path().join("fig.png"), "").unwrap();
    // Disable the installed-tree (TEXMF) fallback so this test stays hermetic: it
    // asserts the *local-only* contract, and a machine with TeX installed would
    // otherwise resolve the system `amsmath` and add a fifth link.
    let main_path = dir.path().join("main.tex");
    let main = "\\input{part}\n\
        \\usepackage{mypkg}\n\
        \\usepackage{amsmath}\n\
        \\addbibresource{refs.bib}\n\
        \\includegraphics{fig}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) =
        start_server(Some(serde_json::json!({ "texmf": { "enabled": false } })));
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    let _ = recv_diagnostics(&client);

    send_request(
        &client,
        2,
        "textDocument/documentLink",
        serde_json::to_value(DocumentLinkParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })
        .unwrap(),
    );
    // A freshly-seeded project re-lints, so drain any stray diagnostics first.
    let resp = loop {
        match recv(&client) {
            Message::Response(resp) => break resp,
            Message::Notification(_) => continue,
            other => panic!("expected a response, got {other:?}"),
        }
    };
    assert_eq!(resp.id, RequestId::from(2));
    let links: Vec<DocumentLink> =
        serde_json::from_value(resp.result().unwrap()).expect("a documentLink response");

    let targets: Vec<Uri> = links.iter().filter_map(|l| l.target.clone()).collect();
    assert_eq!(links.len(), 4, "got {targets:?}");
    assert!(targets.contains(&path_to_file_uri(&dir.path().join("part.tex"))));
    assert!(targets.contains(&path_to_file_uri(&dir.path().join("mypkg.sty"))));
    assert!(targets.contains(&path_to_file_uri(&dir.path().join("refs.bib"))));
    assert!(targets.contains(&path_to_file_uri(&dir.path().join("fig.png"))));

    // The `\input{part}` link underlines just the `part` argument (line 0).
    let part_link = links
        .iter()
        .find(|l| l.target == Some(path_to_file_uri(&dir.path().join("part.tex"))))
        .unwrap();
    assert_eq!(part_link.range.start, Position::new(0, 7));
    assert_eq!(part_link.range.end, Position::new(0, 11));

    shutdown(&client, server_thread);
}

#[test]
fn lsp_bib_document_links() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///refs.bib".parse().unwrap();
    let doc = "@article{k,\n\
        \x20 doi = {10.1000/xyz},\n\
        \x20 url = {https://example.com/a},\n\
        \x20 title = {Not a link},\n\
        }\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    send_request(
        &client,
        2,
        "textDocument/documentLink",
        serde_json::to_value(DocumentLinkParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = loop {
        match recv(&client) {
            Message::Response(resp) => break resp,
            Message::Notification(_) => continue,
            other => panic!("expected a response, got {other:?}"),
        }
    };
    assert_eq!(resp.id, RequestId::from(2));
    let links: Vec<DocumentLink> =
        serde_json::from_value(resp.result().unwrap()).expect("a documentLink response");

    let targets: Vec<String> = links
        .iter()
        .filter_map(|l| l.target.as_ref().map(|u| u.to_string()))
        .collect();
    assert_eq!(links.len(), 2, "got {targets:?}");
    assert!(targets.contains(&"https://doi.org/10.1000/xyz".to_owned()));
    assert!(targets.contains(&"https://example.com/a".to_owned()));

    let doi_link = links
        .iter()
        .find(|l| {
            l.target.as_ref().map(|u| u.to_string())
                == Some("https://doi.org/10.1000/xyz".to_owned())
        })
        .unwrap();
    assert_eq!(doi_link.range.start, Position::new(1, 9));
    assert_eq!(doi_link.range.end, Position::new(1, 20));

    shutdown(&client, server_thread);
}

#[test]
fn lsp_code_action_quickfix() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///ca.tex".parse().unwrap();

    let doc = "\\bf hi\n";
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert!(
        diags.diagnostics.iter().any(|d| d.message.contains("\\bf")),
        "deprecated-command should flag \\bf, got {:?}",
        diags.diagnostics
    );

    // A range over the `\bf` control word (line 0, chars 0..3).
    let on_bf = Range {
        start: Position::new(0, 0),
        end: Position::new(0, 3),
    };
    send_request(
        &client,
        2,
        "textDocument/codeAction",
        serde_json::to_value(CodeActionParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            range: on_bf,
            context: CodeActionContext::default(),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    let actions: Vec<CodeActionOrCommand> =
        serde_json::from_value(resp.result().unwrap()).expect("a codeAction response");
    let CodeActionOrCommand::CodeAction(action) = actions
        .iter()
        .find(|a| matches!(a, CodeActionOrCommand::CodeAction(a) if a.title.contains("bfseries")))
        .expect("a `\\bf` → `\\bfseries` quick-fix")
    else {
        unreachable!()
    };
    let edits = action
        .edit
        .as_ref()
        .and_then(|e| e.changes.as_ref())
        .and_then(|c| c.get(&uri))
        .expect("a single-file edit on the document");
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].new_text, "\\bfseries");
    assert_eq!(edits[0].range.start, Position::new(0, 0));
    assert_eq!(edits[0].range.end, Position::new(0, 3));

    let off_bf = Range {
        start: Position::new(0, 5),
        end: Position::new(0, 5),
    };
    send_request(
        &client,
        3,
        "textDocument/codeAction",
        serde_json::to_value(CodeActionParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            range: off_bf,
            context: CodeActionContext::default(),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(3));
    let actions: Vec<CodeActionOrCommand> =
        serde_json::from_value(resp.result().unwrap()).expect("a codeAction response");
    assert!(
        actions.is_empty(),
        "a range off the command yields no quick-fix, got {actions:?}"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_code_action_inlines_input() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let target = dir.path().join("oracle-numerics.tex");
    std::fs::write(&main, "\\input{oracle-numerics}\n").unwrap();
    std::fs::write(&target, "disk contents\n").unwrap();
    let uri: Uri = path_to_file_uri(&main);
    let target_uri: Uri = path_to_file_uri(&target);
    let (client, server_thread) = start_server(None);
    did_open(&client, &uri, 1, "\\input{oracle-numerics}\n");
    let _ = recv_diagnostics(&client);
    for (id, kind) in [
        (2, CodeActionKind::REFACTOR),
        (3, CodeActionKind::REFACTOR_INLINE),
        (4, CodeActionKind::QUICKFIX),
    ] {
        if id == 3 {
            did_open(&client, &target_uri, 1, "unsaved α\n");
            let _ = recv_diagnostics(&client);
        }
        send_request(
            &client,
            id,
            "textDocument/codeAction",
            serde_json::to_value(CodeActionParams {
                text_document: TextDocumentIdentifier { uri: uri.clone() },
                range: Range::new(Position::new(0, 3), Position::new(0, 3)),
                context: CodeActionContext {
                    only: Some(vec![kind]),
                    ..Default::default()
                },
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            })
            .unwrap(),
        );
        let resp = loop {
            match recv(&client) {
                Message::Response(response) => break response,
                Message::Notification(notification)
                    if notification.method == "textDocument/publishDiagnostics" => {}
                other => panic!("expected a code-action response, got {other:?}"),
            }
        };
        let actions: Vec<CodeActionOrCommand> =
            serde_json::from_value(resp.result().unwrap()).unwrap();
        let action = actions.iter().find_map(|action| match action {
            CodeActionOrCommand::CodeAction(action) if action.title == "Inline input file" => {
                Some(action)
            }
            _ => None,
        });
        if id != 4 {
            let action = action.expect("inline refactoring");
            assert_eq!(action.kind, Some(CodeActionKind::REFACTOR_INLINE));
            let changes = action.edit.as_ref().unwrap().changes.as_ref().unwrap();
            assert_eq!(changes.len(), 1);
            assert_eq!(
                changes[&uri],
                vec![lsp_types::TextEdit {
                    range: Range::new(Position::new(0, 0), Position::new(0, 23)),
                    new_text: if id == 2 {
                        "disk contents\n"
                    } else {
                        "unsaved α\n"
                    }
                    .to_string(),
                }]
            );
        } else {
            assert!(action.is_none());
        }
    }
    shutdown(&client, server_thread);
}

#[test]
fn lsp_code_action_adds_a_table_column() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///table.tex".parse().unwrap();
    let doc = "\\begin{tabular}{cc}\n  a & b \\\\\n\\end{tabular}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    let params = |only| CodeActionParams {
        text_document: TextDocumentIdentifier { uri: uri.clone() },
        range: Range::new(Position::new(1, 3), Position::new(1, 3)),
        context: CodeActionContext {
            only,
            ..Default::default()
        },
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    };
    send_request(
        &client,
        2,
        "textDocument/codeAction",
        serde_json::to_value(params(Some(vec![CodeActionKind::REFACTOR]))).unwrap(),
    );
    let resp = recv_response(&client);
    let actions: Vec<CodeActionOrCommand> =
        serde_json::from_value(resp.result().unwrap()).expect("a codeAction response");
    let CodeActionOrCommand::CodeAction(action) = actions
        .iter()
        .find(|action| {
            matches!(action, CodeActionOrCommand::CodeAction(action) if action.title == "Add column at end")
        })
        .expect("the table refactoring")
    else {
        unreachable!()
    };
    assert_eq!(action.kind, Some(CodeActionKind::REFACTOR_REWRITE));
    let edits = action
        .edit
        .as_ref()
        .and_then(|edit| edit.changes.as_ref())
        .and_then(|changes| changes.get(&uri))
        .expect("single-file table edits");
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[0].new_text, "c");
    assert_eq!(edits[1].new_text, " &");

    send_request(
        &client,
        3,
        "textDocument/codeAction",
        serde_json::to_value(params(Some(vec![CodeActionKind::QUICKFIX]))).unwrap(),
    );
    let resp = recv_response(&client);
    let actions: Vec<CodeActionOrCommand> =
        serde_json::from_value(resp.result().unwrap()).expect("a codeAction response");
    assert!(
        actions.iter().all(|action| !matches!(
            action,
            CodeActionOrCommand::CodeAction(action) if action.title == "Add column at end"
        )),
        "a quick-fix-only request must exclude refactorings"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_code_action_sorts_bibliography_entries() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///refs.bib".parse().unwrap();
    did_open(&client, &uri, 1, "@misc{b}\r\n\r\n@misc{a}\r\n");
    let _ = recv_diagnostics(&client);

    let request_actions = |id, kind| {
        let cursor = Position::new(1, 0);
        let params = CodeActionParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            range: Range::new(cursor, cursor),
            context: CodeActionContext {
                only: Some(vec![kind]),
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        send_request(
            &client,
            id,
            "textDocument/codeAction",
            serde_json::to_value(params).unwrap(),
        );
        serde_json::from_value::<Vec<CodeActionOrCommand>>(recv_response(&client).result().unwrap())
            .expect("a codeAction response")
    };

    let actions = request_actions(2, CodeActionKind::REFACTOR);
    let [CodeActionOrCommand::CodeAction(action)] = actions.as_slice() else {
        panic!("expected one bibliography refactoring, got {actions:?}");
    };
    assert_eq!(action.title, "Sort bibliography entries by key");
    assert_eq!(action.kind, Some(CodeActionKind::REFACTOR_REWRITE));
    assert_eq!(
        action.edit,
        Some(WorkspaceEdit::new(std::collections::HashMap::from([(
            uri.clone(),
            vec![
                TextEdit {
                    range: Range::new(Position::new(0, 0), Position::new(0, 8)),
                    new_text: "@misc{a}".into(),
                },
                TextEdit {
                    range: Range::new(Position::new(2, 0), Position::new(2, 8)),
                    new_text: "@misc{b}".into(),
                },
            ],
        )])))
    );
    assert!(request_actions(3, CodeActionKind::REFACTOR_INLINE).is_empty());

    send_notification(
        &client,
        "textDocument/didChange",
        serde_json::to_value(DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier {
                uri: uri.clone(),
                version: 2,
            },
            content_changes: vec![TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: "@misc{b}\n@misc{a}\n@misc{unterminated".into(),
            }],
        })
        .unwrap(),
    );
    assert!(!recv_diagnostics(&client).diagnostics.is_empty());
    assert!(request_actions(4, CodeActionKind::REFACTOR).is_empty());

    shutdown(&client, server_thread);
}

#[test]
fn lsp_bib_diagnostics_formatting_and_symbols() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///refs.bib".parse().unwrap();

    let doc = "@article{k, title={A}}\n@misc{k, title={B}}\n";
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert_eq!(diags.uri, uri);
    assert!(
        diags.diagnostics.iter().any(|d| d.code
            == Some(lsp_types::NumberOrString::String(
                "duplicate-key".to_owned()
            ))),
        "a duplicate cite key must produce a duplicate-key diagnostic, got {:?}",
        diags.diagnostics
    );

    send_request(
        &client,
        2,
        "textDocument/formatting",
        serde_json::to_value(DocumentFormattingParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    let edits: Vec<TextEdit> = serde_json::from_value(resp.result().unwrap()).unwrap();
    assert_eq!(edits.len(), 1, "expected one whole-document edit");
    let expected = badness_dev::bib::format_with_style(
        doc,
        FormatStyle::default()
            .with_line_width(80)
            .with_indent_width(2),
    )
    .unwrap();
    assert_eq!(edits[0].new_text, expected);

    send_request(
        &client,
        3,
        "textDocument/documentSymbol",
        serde_json::to_value(DocumentSymbolParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(3));
    let DocumentSymbolResponse::Nested(symbols) =
        serde_json::from_value(resp.result().unwrap()).expect("a documentSymbol response")
    else {
        panic!("expected a nested documentSymbol response");
    };
    assert_eq!(symbols.len(), 2, "two entries → two flat symbols");
    assert!(symbols.iter().all(|s| s.name == "k"));
    assert!(symbols.iter().all(|s| s.kind == SymbolKind::CONSTANT));
    assert!(symbols.iter().all(|s| s.children.is_none()));
    let details: Vec<&str> = symbols
        .iter()
        .map(|s| s.detail.as_deref().unwrap_or_default())
        .collect();
    assert_eq!(details, vec!["article", "misc"]);

    shutdown(&client, server_thread);
}

#[test]
fn incremental_did_change_splices_buffer() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///inc.tex".parse().unwrap();

    did_open(&client, &uri, 1, "\\section{Hi}\nworld\n");
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty());

    // Ranged change: replace "world" (line 1, cols 0..5) with an unclosed
    // environment. It must surface as a diagnostic -- proving the splice landed in
    // the buffer the parser sees, not the original clean text.
    send_notification(
        &client,
        "textDocument/didChange",
        serde_json::to_value(DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier {
                uri: uri.clone(),
                version: 2,
            },
            content_changes: vec![TextDocumentContentChangeEvent {
                range: Some(Range {
                    start: Position::new(1, 0),
                    end: Position::new(1, 5),
                }),
                range_length: None,
                text: "\\begin{itemize}".to_owned(),
            }],
        })
        .unwrap(),
    );
    let diags = recv_diagnostics(&client);
    assert!(
        !diags.diagnostics.is_empty(),
        "the spliced unclosed environment must produce a diagnostic"
    );

    send_request(
        &client,
        2,
        "textDocument/formatting",
        serde_json::to_value(DocumentFormattingParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    // The buffer now has a parse error (unclosed group), so the formatter refuses:
    // a `null` result. This still proves the splice took effect (the original
    // clean buffer would have formatted).
    assert!(
        resp.result().is_none() || resp.result() == Some(serde_json::Value::Null),
        "formatter must refuse the now-broken spliced buffer, got {:?}",
        resp.result()
    );

    shutdown(&client, server_thread);
}

/// Each range uses the text produced by the preceding change. Resolving
/// all ranges against the original buffer would misapply later edits.
#[test]
fn incremental_did_change_folds_a_multi_change_batch() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///batch.tex".parse().unwrap();

    // Deliberately messy (a doubled inter-word space), so the formatter always has
    // an edit to return and the assertion below can never pass vacuously.
    did_open(&client, &uri, 1, "\\section{Hi}\nab  c\n");
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty());

    // Insert "XYZ" after "a", then replace "b" -- the second range counts columns in
    // "aXYZb", so a server folding both against the original text would land on the
    // "Z" instead.
    send_notification(
        &client,
        "textDocument/didChange",
        serde_json::to_value(DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier {
                uri: uri.clone(),
                version: 2,
            },
            content_changes: vec![
                TextDocumentContentChangeEvent {
                    range: Some(Range {
                        start: Position::new(1, 1),
                        end: Position::new(1, 1),
                    }),
                    range_length: None,
                    text: "XYZ".to_owned(),
                },
                TextDocumentContentChangeEvent {
                    range: Some(Range {
                        start: Position::new(1, 4),
                        end: Position::new(1, 5),
                    }),
                    range_length: None,
                    text: "Q".to_owned(),
                },
            ],
        })
        .unwrap(),
    );
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty());

    send_request(
        &client,
        2,
        "textDocument/formatting",
        serde_json::to_value(DocumentFormattingParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(2));
    let edits: Vec<TextEdit> = serde_json::from_value(resp.result().unwrap()).unwrap();
    assert_eq!(edits.len(), 1, "expected one whole-document edit");
    let expected = format_with_style(
        "\\section{Hi}\naXYZQ  c\n",
        FormatStyle::default()
            .with_line_width(80)
            .with_indent_width(2),
    )
    .unwrap();
    assert_eq!(edits[0].new_text, expected);

    shutdown(&client, server_thread);
}

/// One ranged content change: `(start line, start column, end line, end column,
/// replacement)`, with columns in the negotiated encoding's units.
type RangedChange<'a> = (u32, u32, u32, u32, &'a str);

/// Send a `didChange` carrying `changes`, each expressed against the text its
/// predecessors produced.
fn did_change_ranged(client: &Connection, uri: &Uri, v: i32, changes: &[RangedChange<'_>]) {
    send_notification(
        client,
        "textDocument/didChange",
        serde_json::to_value(DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier {
                uri: uri.clone(),
                version: v,
            },
            content_changes: changes
                .iter()
                .map(|&(sl, sc, el, ec, text)| TextDocumentContentChangeEvent {
                    range: Some(Range {
                        start: Position::new(sl, sc),
                        end: Position::new(el, ec),
                    }),
                    range_length: None,
                    text: text.to_owned(),
                })
                .collect(),
        })
        .unwrap(),
    );
}

fn one_formatting_edit(client: &Connection, uri: &Uri, id: i32) -> TextEdit {
    send_request(
        client,
        id,
        "textDocument/formatting",
        serde_json::to_value(DocumentFormattingParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(client);
    assert_eq!(resp.id, RequestId::from(id));
    let edits: Vec<TextEdit> = serde_json::from_value(resp.result().unwrap()).unwrap();
    assert_eq!(edits.len(), 1, "expected one whole-document edit");
    edits.into_iter().next().unwrap()
}

fn formatted(text: &str) -> String {
    format_with_style(
        text,
        FormatStyle::default()
            .with_line_width(80)
            .with_indent_width(2),
    )
    .unwrap()
}

/// The second change targets a line the first created. Both that splice and
/// the formatting reply depend on byte offsets from the patched CRLF table.
#[test]
fn incremental_did_change_patches_a_crlf_document() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///crlf.tex".parse().unwrap();

    // Deliberately messy (a doubled inter-word space) so the formatter always has
    // an edit to return and the assertion can never pass vacuously.
    did_open(&client, &uri, 1, "\\section{Hi}\r\nab  c\r\n");
    assert!(recv_diagnostics(&client).diagnostics.is_empty());

    did_change_ranged(
        &client,
        &uri,
        2,
        &[
            // Split "ab  c" after "ab", adding a CRLF-terminated line.
            (1, 2, 1, 2, "\r\nX"),
            // Line 2 is "X  c", which exists only because of the change above.
            (2, 0, 2, 1, "Y"),
        ],
    );
    assert!(recv_diagnostics(&client).diagnostics.is_empty());

    let edit = one_formatting_edit(&client, &uri, 2);
    let expected = "\\section{Hi}\r\nab\r\nY  c\r\n";
    assert_eq!(edit.new_text, formatted(expected));
    // Four lines: the terminators survived as pairs. A patch that split one would
    // report a fifth.
    assert_eq!(edit.range.start, Position::new(0, 0));
    assert_eq!(edit.range.end, Position::new(3, 0));

    shutdown(&client, server_thread);
}

/// Editing beside an astral character updates UTF-16 columns as well as
/// line boundaries.
#[test]
fn incremental_did_change_patches_a_document_with_wide_chars() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///wide.tex".parse().unwrap();

    did_open(&client, &uri, 1, "\\section{Hi}\na𝕏b  c\n");
    assert!(recv_diagnostics(&client).diagnostics.is_empty());

    did_change_ranged(
        &client,
        &uri,
        2,
        &[
            // After `a𝕏`: one UTF-16 unit for the `a`, two for the astral char.
            (1, 3, 1, 3, "\nnew"),
            (2, 0, 2, 3, "NEW"),
        ],
    );
    assert!(recv_diagnostics(&client).diagnostics.is_empty());

    let edit = one_formatting_edit(&client, &uri, 2);
    assert_eq!(edit.new_text, formatted("\\section{Hi}\na𝕏\nNEWb  c\n"));
    assert_eq!(edit.range.end, Position::new(3, 0));

    shutdown(&client, server_thread);
}

#[test]
fn indent_width_from_initialization_options_overrides_tab_size() {
    let (client, server_thread) = start_server(Some(serde_json::json!({ "indentWidth": 3 })));
    let uri: Uri = "untitled:indent.tex".parse().unwrap();
    let doc = "\\begin{quote}\nText.\n\\end{quote}\n";
    did_open(&client, &uri, 1, doc);
    assert!(recv_diagnostics(&client).diagnostics.is_empty());

    // The request sends a tab size of 2.
    let edit = one_formatting_edit(&client, &uri, 2);
    assert_eq!(edit.new_text, "\\begin{quote}\n   Text.\n\\end{quote}\n");

    shutdown(&client, server_thread);
}

#[test]
fn line_width_from_initialization_options() {
    // A narrow line width must reflow a long paragraph the default-80 width would
    // leave on one line.
    let (client, server_thread) = start_server(Some(serde_json::json!({ "lineWidth": 20 })));
    let uri: Uri = "file:///wrap.tex".parse().unwrap();

    let para = "alpha beta gamma delta epsilon zeta eta theta\n";
    did_open(&client, &uri, 1, para);
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty());

    send_request(
        &client,
        2,
        "textDocument/formatting",
        serde_json::to_value(DocumentFormattingParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            // No tab_size override, so the editor settings drive the style.
            options: FormattingOptions {
                tab_size: 0,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    let edits: Vec<TextEdit> = serde_json::from_value(resp.result().unwrap()).unwrap();
    assert_eq!(edits.len(), 1, "the narrow width must reflow the paragraph");
    let expected = format_with_style(para, FormatStyle::default().with_line_width(20)).unwrap();
    assert_eq!(edits[0].new_text, expected);
    // Sanity: the configured width actually changed the output vs. the default.
    let default_out = format_with_style(para, FormatStyle::default()).unwrap();
    assert_ne!(
        expected, default_out,
        "the test paragraph must format differently at width 20 vs 80"
    );

    shutdown(&client, server_thread);
}

#[test]
fn formatting_honors_prose_wrap_and_its_line_width() {
    for (width, expected) in [
        (20, "Alpha beta gamma\ndelta epsilon.\nNext sentence.\n"),
        (0, "Alpha beta gamma delta epsilon.\nNext sentence.\n"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("badness.toml"),
            format!("[format]\nline-width = 80\n[format.prose]\nwrap = \"semantic-wrap\"\nline-width = {width}\n"),
        )
        .unwrap();
        let uri = path_to_file_uri(&dir.path().join("main.tex"));
        let (client, server_thread) = start_server(None);
        did_open(
            &client,
            &uri,
            1,
            "Alpha beta gamma delta epsilon. Next sentence.\n",
        );
        assert!(recv_diagnostics(&client).diagnostics.is_empty());
        assert_eq!(one_formatting_edit(&client, &uri, 2).new_text, expected);
        shutdown(&client, server_thread);
    }
}

#[test]
fn skip_environments_preserves_editor_layout_and_label_navigation() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("badness.toml"),
        "[format]\nskip-environments = ['align']\n[lint]\nselect = ['undefined-ref']\n",
    )
    .unwrap();
    let path = dir.path().join("main.tex");
    let uri = path_to_file_uri(&path);
    let protected =
        "\\begin{align}\n  a &=b     \\label{eq:kept} \\\\\n c  &=\\ref{missing}\n\\end{align}";
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{amsmath}}\n\\begin{{document}}\n{protected}\n\nSee     \\ref{{eq:kept}}.\n\\end{{document}}\n"
    );
    std::fs::write(path, &doc).unwrap();
    let (client, thread) = start_server(None);
    did_open(&client, &uri, 1, &doc);
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.iter().any(|diag| {
        diag.code == Some(NumberOrString::String("undefined-ref".to_owned()))
            && diag.range.start.line == 5
    }));

    let edit = one_formatting_edit(&client, &uri, 2);
    assert!(edit.new_text.contains(protected), "{}", edit.new_text);
    assert!(edit.new_text.contains("See \\ref{eq:kept}."));

    let range = Range::new(Position::new(4, 2), Position::new(4, 3));
    send_request(
        &client,
        3,
        "textDocument/rangeFormatting",
        serde_json::to_value(DocumentRangeFormattingParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            range,
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        })
        .unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(3));
    assert_eq!(resp.result().unwrap(), serde_json::json!([]));

    send_request(
        &client,
        4,
        "textDocument/onTypeFormatting",
        on_type_params(&uri, Position::new(6, 11)),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(4));
    assert_eq!(resp.result().unwrap(), serde_json::json!([]));

    let locations = definition(&client, 5, &uri, Position::new(8, 14));
    assert_eq!(locations.len(), 1);
    assert_eq!(locations[0].uri, uri);
    assert_eq!(locations[0].range.start.line, 4);
    shutdown(&client, thread);
}

#[test]
fn formatting_reloads_changed_config_without_watcher_support() {
    // Neovim advertises no dynamic watched-file registration. A config edit must
    // therefore become visible on the next request without relying on a
    // `workspace/didChangeWatchedFiles` notification.
    let dir = tempfile::tempdir().expect("temp dir");
    let config_path = dir.path().join("badness.toml");
    std::fs::write(&config_path, "[format]\nline-width = 20\n").expect("write config");
    let uri = path_to_file_uri(&dir.path().join("main.tex"));
    let para = "alpha beta gamma delta epsilon zeta eta theta\n";

    let (client, server_thread) = start_server(None);
    did_open(&client, &uri, 1, para);
    assert!(recv_diagnostics(&client).diagnostics.is_empty());

    let narrow = one_formatting_edit(&client, &uri, 2);
    let expected_narrow =
        format_with_style(para, FormatStyle::default().with_line_width(20)).unwrap();
    assert_eq!(narrow.new_text, expected_narrow);

    // Keep the byte length unchanged, matching `20` -> `40` in the reported bug,
    // and move the mtime explicitly so the test is reliable on coarse filesystems.
    std::fs::write(&config_path, "[format]\nline-width = 40\n").expect("rewrite config");
    let modified = std::fs::metadata(&config_path).unwrap().modified().unwrap();
    std::fs::File::options()
        .append(true)
        .open(&config_path)
        .unwrap()
        .set_modified(modified + Duration::from_secs(2))
        .unwrap();

    let wide = one_formatting_edit(&client, &uri, 3);
    let expected_wide =
        format_with_style(para, FormatStyle::default().with_line_width(40)).unwrap();
    assert_eq!(wide.new_text, expected_wide);
    assert_ne!(wide.new_text, narrow.new_text);

    shutdown(&client, server_thread);
}

#[test]
fn did_close_clears_and_allows_reopen() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///close.tex".parse().unwrap();

    did_open(&client, &uri, 1, "\\begin{itemize}\n");
    let diags = recv_diagnostics(&client);
    assert!(!diags.diagnostics.is_empty(), "unclosed env → diagnostic");

    // Close -> diagnostics cleared.
    send_notification(
        &client,
        "textDocument/didClose",
        serde_json::to_value(DidCloseTextDocumentParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
        })
        .unwrap(),
    );
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty(), "close must clear diagnostics");

    // Reopen the same URI with a clean doc -> a fresh input, clean diagnostics.
    did_open(&client, &uri, 1, "\\section{Hi}\n");
    let diags = recv_diagnostics(&client);
    assert_eq!(diags.uri, uri);
    assert!(
        diags.diagnostics.is_empty(),
        "reopened clean doc must parse cleanly, got {:?}",
        diags.diagnostics
    );

    shutdown(&client, server_thread);
}

/// Send a `textDocument/completion` at `position` and return the items.
fn complete(client: &Connection, id: i32, uri: &Uri, position: Position) -> Vec<CompletionItem> {
    send_request(
        client,
        id,
        "textDocument/completion",
        serde_json::to_value(CompletionParams {
            text_document_position: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri: uri.clone() },
                position,
            },
            work_done_progress_params: WorkDoneProgressParams::default(),
            partial_result_params: PartialResultParams::default(),
            context: None,
        })
        .unwrap(),
    );
    let resp = recv_response(client);
    assert_eq!(resp.id, RequestId::from(id));
    match serde_json::from_value::<CompletionResponse>(resp.result().unwrap()).unwrap() {
        CompletionResponse::Array(items) => items,
        CompletionResponse::List(list) => list.items,
    }
}

fn labels(items: &[CompletionItem]) -> Vec<&str> {
    items.iter().map(|i| i.label.as_str()).collect()
}

/// Send `textDocument/hover` and return the rendered markdown, or `None` when the
/// server replies with `null` (nothing to describe at the position).
fn hover_markdown(client: &Connection, id: i32, uri: &Uri, position: Position) -> Option<String> {
    send_request(
        client,
        id,
        "textDocument/hover",
        serde_json::to_value(HoverParams {
            text_document_position_params: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri: uri.clone() },
                position,
            },
            work_done_progress_params: WorkDoneProgressParams::default(),
        })
        .unwrap(),
    );
    let resp = loop {
        match recv(client) {
            Message::Response(response) => break response,
            Message::Notification(notification)
                if notification.method == "textDocument/publishDiagnostics" => {}
            other => panic!("expected a hover response, got {other:?}"),
        }
    };
    assert_eq!(resp.id, RequestId::from(id));
    let result = resp.result().unwrap();
    if result.is_null() {
        return None;
    }
    let hover: Hover = serde_json::from_value(result).unwrap();
    match hover.contents {
        HoverContents::Markup(m) => Some(m.value),
        other => panic!("expected markup hover, got {other:?}"),
    }
}

#[test]
fn lsp_hover_command_signature_and_null() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///hover.tex".parse().unwrap();

    let doc = "\\section{Intro}\n\nPlain words here.\n";
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty(), "{:?}", diags.diagnostics);

    // Hover on `\section` (line 0, on the command name).
    let md = hover_markdown(&client, 2, &uri, Position::new(0, 3)).expect("hover for \\section");
    assert!(md.contains("\\section"), "prototype: {md}");
    assert!(md.contains("sectioning level"), "facts: {md}");

    // Hover on plain prose resolves to nothing -> `null`.
    assert!(
        hover_markdown(&client, 3, &uri, Position::new(2, 2)).is_none(),
        "prose hover should be null"
    );

    shutdown(&client, server_thread);
}

/// Send a `textDocument/signatureHelp` request and decode the reply (`None` for
/// `null`).
fn signature_help(
    client: &Connection,
    id: i32,
    uri: &Uri,
    position: Position,
) -> Option<SignatureHelp> {
    send_request(
        client,
        id,
        "textDocument/signatureHelp",
        serde_json::to_value(SignatureHelpParams {
            text_document_position_params: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri: uri.clone() },
                position,
            },
            work_done_progress_params: WorkDoneProgressParams::default(),
            context: None,
        })
        .unwrap(),
    );
    let resp = recv_response(client);
    assert_eq!(resp.id, RequestId::from(id));
    match resp.result().unwrap() {
        serde_json::Value::Null => None,
        value => Some(serde_json::from_value(value).expect("valid SignatureHelp")),
    }
}

#[test]
fn lsp_signature_help_active_argument_and_null() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///sighelp.tex".parse().unwrap();

    let doc = "\\frac{a}{b}\n\nPlain words here.\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    // Inside the second `{...}` of `\frac` (line 0, right after `b`).
    let help = signature_help(&client, 2, &uri, Position::new(0, 10)).expect("help for \\frac");
    assert_eq!(help.signatures.len(), 1);
    assert_eq!(help.signatures[0].label, "\\frac{#1}{#2}");
    assert_eq!(help.active_parameter, Some(1));

    // A prose position resolves to nothing -> `null`.
    assert!(
        signature_help(&client, 3, &uri, Position::new(2, 2)).is_none(),
        "prose position should be null"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_expl3_completion_catalog_and_local_names() {
    let (client, server_thread) = start_server(None);
    for (i, (source, expected)) in [
        ("\\ExplSyntaxOn\n\\tl_|\n", "tl_set:Nn"),
        ("\\ExplSyntaxOn\n\\seq_|\n", "seq_map_inline:Nn"),
        ("\\ExplSyntaxOn\n\\cs_new:|\n", "cs_new:Npn"),
        ("\\ExplSyntaxOn\n\\l_tmpa_|\n", "l_tmpa_tl"),
        (
            "\\ExplSyntaxOn\n\\cs_new:Npn \\my_demo:n #1 {#1}\n\\my_|\n",
            "my_demo:n",
        ),
        (
            "\\ExplSyntaxOn\n\\tl_new:N \\l_demo_tl\n\\l_demo|\n",
            "l_demo_tl",
        ),
        (
            "\\ExplSyntaxOn\n\\cs_generate_variant:Nn \\my_demo:nn { V }\n\\my_demo:|\n",
            "my_demo:Vn",
        ),
        (
            "\\ExplSyntaxOn\n\\tl_const:Nn \\c_demo_tl {text}\n\\c_demo|\n",
            "c_demo_tl",
        ),
        (
            "\\ExplSyntaxOn\n\\tl_const:Nx \\c_demo_tl {text}\n\\c_demo|\n",
            "c_demo_tl",
        ),
        (
            "\\ExplSyntaxOn\n\\tl_const:cx {c_demo_tl} {text}\n\\c_demo|\n",
            "c_demo_tl",
        ),
        (
            "\\ExplSyntaxOn\n\\seq_const_from_clist:Nn \\c_demo_seq {a,b}\n\\c_demo|\n",
            "c_demo_seq",
        ),
        (
            "\\ExplSyntaxOn\n\\prop_const_from_keyval:Nn \\c_demo_prop {a=b}\n\\c_demo|\n",
            "c_demo_prop",
        ),
        (
            "\\ExplSyntaxOn\n\\intarray_const_from_clist:Nn \\c_demo_intarray {1,2}\n\\c_demo|\n",
            "c_demo_intarray",
        ),
        (
            "\\ExplSyntaxOn\n\\prop_new_linked:N \\l_demo_prop\n\\l_demo|\n",
            "l_demo_prop",
        ),
        (
            "\\ExplSyntaxOn\n\\cs_new:Npn \\PlainDemo #1 {#1}\n\\ExplSyntaxOff\n\\PlainD|\n",
            "PlainDemo",
        ),
        (
            "\\ExplSyntaxOn\n\\cs_new:Nn \\tl_set:Nn {#1#2}\n\\tl_set:|\n",
            "tl_set:Nn",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let uri: Uri = format!("file:///expl3-complete-{i}.tex").parse().unwrap();
        let (before, after) = source.split_once('|').unwrap();
        did_open(&client, &uri, 1, &format!("{before}{after}"));
        let position = Position::new(
            before.matches('\n').count() as u32,
            before.rsplit('\n').next().unwrap().len() as u32,
        );
        let items = complete_draining(&client, 10 + i as i32, &uri, position);
        assert!(
            labels(&items).contains(&expected),
            "missing {expected} for {source}: {:?}",
            labels(&items)
        );
        let matching: Vec<_> = items.iter().filter(|item| item.label == expected).collect();
        assert_eq!(matching.len(), 1, "duplicate completion for {expected}");
        let kind = if expected.starts_with("l_") {
            CompletionItemKind::VARIABLE
        } else if expected.starts_with("c_") {
            CompletionItemKind::CONSTANT
        } else {
            CompletionItemKind::FUNCTION
        };
        assert_eq!(matching[0].kind, Some(kind));
    }
    shutdown(&client, server_thread);
}

#[test]
fn lsp_expl3_completion_replaces_the_whole_name() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///expl3-edit.tex".parse().unwrap();
    let source = "\\ExplSyntaxOn\n\\tl_set:garbage\n";
    did_open(&client, &uri, 1, source);
    let items = complete_draining(&client, 2, &uri, Position::new(1, 8));
    let item = items
        .iter()
        .find(|item| item.label == "tl_set:Nn")
        .expect("expl3 candidate");
    let Some(lsp_types::CompletionTextEdit::Edit(edit)) = &item.text_edit else {
        panic!("command completion must carry an explicit replacement edit");
    };
    assert_eq!(
        apply_edits(source, std::slice::from_ref(edit)),
        "\\ExplSyntaxOn\n\\tl_set:Nn\n"
    );
    shutdown(&client, server_thread);
}

#[test]
fn lsp_expl3_completion_respects_regions() {
    let (client, server_thread) = start_server(None);
    for (i, (source, extension, expected)) in [
        ("\\tl", "tex", false),
        ("% \\ExplSyntaxOn\n\\tl", "tex", false),
        ("\\ExplSyntaxOn\n\\ExplSyntaxOff\n\\tl", "tex", false),
        (
            "\\ProvidesExplPackage{demo}{2026/01/01}{1}{Demo}\n\\tl",
            "sty",
            true,
        ),
        ("%<@@=demo>\n%    \\begin{macrocode}\n\\tl", "dtx", true),
        ("\\ExplSyntaxOn\n\\", "tex", true),
    ]
    .into_iter()
    .enumerate()
    {
        let uri: Uri = format!("file:///expl3-regions-{i}.{extension}")
            .parse()
            .unwrap();
        did_open(&client, &uri, 1, source);
        let position = Position::new(
            source.matches('\n').count() as u32,
            source.rsplit('\n').next().unwrap().len() as u32,
        );
        let items = complete_draining(&client, 20 + i as i32, &uri, position);
        assert_eq!(labels(&items).contains(&"tl_set:Nn"), expected, "{source}");
    }
    shutdown(&client, server_thread);
}

#[test]
fn lsp_expl3_completion_tracks_loaded_package_buffers() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let pkg = dir.path().join("mypkg.sty");
    let source = "\\usepackage{mypkg}\n\\ExplSyntaxOn\n\\pkg_\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&pkg, "\\ExplSyntaxOn\n\\cs_new:Nn \\pkg_old:n {#1}\n").unwrap();
    std::fs::write(
        dir.path().join("unrelated.sty"),
        "\\ExplSyntaxOn\n\\cs_new:Nn \\pkg_unrelated:n {#1}\n",
    )
    .unwrap();
    let uri = path_to_file_uri(&main);
    let pkg_uri = path_to_file_uri(&pkg);
    let (client, server_thread) = start_server(None);
    did_open(&client, &uri, 1, source);
    let items = complete_draining(&client, 2, &uri, Position::new(2, 5));
    assert!(labels(&items).contains(&"pkg_old:n"));
    assert!(!labels(&items).contains(&"pkg_unrelated:n"));
    did_open(
        &client,
        &pkg_uri,
        1,
        "\\ExplSyntaxOn\n\\cs_new:Nn \\pkg_new:n {#1}\n",
    );
    let items = complete_draining(&client, 3, &uri, Position::new(2, 5));
    assert!(labels(&items).contains(&"pkg_new:n"));
    assert!(!labels(&items).contains(&"pkg_old:n"));
    did_change_full(&client, &pkg_uri, 2, "\\ExplSyntaxOn\n");
    let items = complete_draining(&client, 4, &uri, Position::new(2, 5));
    assert!(!labels(&items).contains(&"pkg_new:n"));
    shutdown(&client, server_thread);
}

#[test]
fn lsp_completion_signatures_respect_label_details_support() {
    for support in [None, Some(false), Some(true)] {
        let capabilities = match support {
            None => ClientCapabilities::default(),
            Some(support) => serde_json::from_value(serde_json::json!({
                "textDocument": {"completion": {"completionItem": {
                    "labelDetailsSupport": support
                }}}
            }))
            .unwrap(),
        };
        let (client, server_thread) = start_server_with_capabilities(None, capabilities);
        let uri: Uri = "file:///completion-signatures.tex".parse().unwrap();
        did_open(&client, &uri, 1, "\\sec\n\\vsp\n\\ome\n\\LaT\n\\new\n");
        recv_diagnostics(&client);

        for (line, name, signature, slots, kind) in [
            (
                0,
                "section",
                "\\section[]{}",
                Some("[]{}"),
                CompletionItemKind::FUNCTION,
            ),
            (
                1,
                "vspace",
                "\\vspace{}",
                Some("{}"),
                CompletionItemKind::FUNCTION,
            ),
            (2, "omega", "\\omega", None, CompletionItemKind::CONSTANT),
            (3, "LaTeX", "\\LaTeX", None, CompletionItemKind::CONSTANT),
            (4, "newpage", "\\newpage", None, CompletionItemKind::KEYWORD),
        ] {
            let item = complete(&client, 2, &uri, Position::new(line, 4))
                .into_iter()
                .find(|i| i.label == name)
                .unwrap();
            assert_eq!(item.detail.as_deref(), Some(signature));
            assert_eq!(item.kind, Some(kind));
            assert!(item.documentation.is_none());
            if support == Some(true) {
                assert_eq!(
                    item.label_details
                        .as_ref()
                        .and_then(|d| d.detail.as_deref()),
                    slots,
                );
            } else {
                assert!(item.label_details.is_none(), "unsupported labelDetails");
            }
            send_request(
                &client,
                3,
                "completionItem/resolve",
                serde_json::to_value(&item).unwrap(),
            );
            let resolved: CompletionItem =
                serde_json::from_value(recv_response(&client).result().unwrap()).unwrap();
            assert_eq!(resolved.detail, item.detail);
            assert_eq!(resolved.kind, item.kind);
            assert_eq!(resolved.label_details, item.label_details);
            assert_eq!(resolved.text_edit, item.text_edit);
            assert!(resolved.documentation.is_some());
        }
        shutdown(&client, server_thread);
    }
}

#[test]
fn lsp_completion_commands_environments_and_refs() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///complete.tex".parse().unwrap();

    // A clean document so diagnostics stay empty (the env is matched).
    let doc = "\\section{Intro}\n\
        \\label{sec:intro}\n\
        \\ref{sec:i}\n\
        \\begin{itemize}\n\
        \\item x\n\
        \\end{itemize}\n\
        \\sub\n";
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert!(
        diags.diagnostics.is_empty(),
        "clean doc → no diagnostics, got {:?}",
        diags.diagnostics
    );

    // Command names: cursor at the end of `\sub` (line 6).
    let cmds = complete(&client, 2, &uri, Position::new(6, 4));
    let names = labels(&cmds);
    assert!(names.contains(&"subsection"), "{names:?}");
    assert!(names.contains(&"subsubsection"), "{names:?}");
    for (name, kind) in [
        ("subsection", CompletionItemKind::FUNCTION),
        ("subsubsection", CompletionItemKind::FUNCTION),
        ("subset", CompletionItemKind::CONSTANT),
        ("subseteq", CompletionItemKind::CONSTANT),
    ] {
        let item = cmds.iter().find(|item| item.label == name).unwrap();
        assert_eq!(item.kind, Some(kind), "{name}");
    }

    // Environment names inside `\begin{it|emize}` (line 3) carry the auto-`\end`
    // snippet.
    let envs = complete(&client, 3, &uri, Position::new(3, 9));
    let itemize = envs
        .iter()
        .find(|i| i.label == "itemize")
        .expect("itemize env candidate");
    assert_eq!(itemize.insert_text_format, Some(InsertTextFormat::SNIPPET));
    assert_eq!(
        itemize.insert_text.as_deref(),
        Some("itemize}\n\t$0\n\\end{itemize}")
    );

    // `\ref{sec:i|}` (line 2) completes the defined label.
    let refs = complete(&client, 4, &uri, Position::new(2, 10));
    assert_eq!(labels(&refs), vec!["sec:intro"]);
    assert_eq!(refs[0].kind, Some(CompletionItemKind::REFERENCE));

    shutdown(&client, server_thread);
}

#[test]
fn lsp_completion_file_paths() {
    // A real on-disk directory the document lives in, holding a `.tex`, an image,
    // and a subdirectory. The buffer text itself is in-memory.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("intro.tex"), "x").unwrap();
    std::fs::write(dir.path().join("logo.png"), "x").unwrap();
    std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
    std::fs::create_dir(dir.path().join("chapters")).unwrap();

    let uri = path_to_file_uri(&dir.path().join("main.tex"));
    let (client, server_thread) = start_server(None);

    // `\input{|}` -> `.tex` files and directories (not the image or the `.txt`).
    did_open(&client, &uri, 1, "\\input{}\n");
    let _ = recv_diagnostics(&client);
    let inputs = complete(&client, 2, &uri, Position::new(0, 7));
    let names = labels(&inputs);
    assert!(names.contains(&"intro.tex"), "{names:?}");
    assert!(names.contains(&"chapters"), "{names:?}");
    assert!(!names.contains(&"logo.png"), "{names:?}");
    assert!(!names.contains(&"notes.txt"), "{names:?}");
    let intro = inputs.iter().find(|i| i.label == "intro.tex").unwrap();
    assert_eq!(intro.kind, Some(CompletionItemKind::FILE));
    let chapters = inputs.iter().find(|i| i.label == "chapters").unwrap();
    assert_eq!(chapters.kind, Some(CompletionItemKind::FOLDER));

    // `\includegraphics{|}` -> the image and directories (not the `.tex`).
    send_notification(
        &client,
        "textDocument/didChange",
        serde_json::to_value(DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier {
                uri: uri.clone(),
                version: 2,
            },
            content_changes: vec![TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: "\\includegraphics{}\n".to_owned(),
            }],
        })
        .unwrap(),
    );
    let _ = recv_diagnostics(&client);
    let graphics = complete(&client, 3, &uri, Position::new(0, 17));
    let names = labels(&graphics);
    assert!(names.contains(&"logo.png"), "{names:?}");
    assert!(names.contains(&"chapters"), "{names:?}");
    assert!(!names.contains(&"intro.tex"), "{names:?}");

    shutdown(&client, server_thread);
}

#[test]
fn lsp_hover_label_number_from_aux_dir() {
    // A compiled project with an out-of-tree aux dir: `[build] aux-dir` routes the
    // label-number lookup, so hovering a `\ref` key shows the resolved number.
    let dir = tempfile::tempdir().unwrap();
    let main = "\\documentclass{article}\n\\begin{document}\n\\section{Intro}\n\\label{sec:a}\nSee \\ref{sec:a}.\n\\end{document}\n";
    let main_path = dir.path().join("main.tex");
    std::fs::write(&main_path, main).unwrap();
    std::fs::write(
        dir.path().join("badness.toml"),
        "[build]\naux-dir = \"out\"\n",
    )
    .unwrap();
    std::fs::create_dir(dir.path().join("out")).unwrap();
    std::fs::write(
        dir.path().join("out/main.aux"),
        "\\newlabel{sec:a}{{2}{1}{Intro}{section.2}{}}\n",
    )
    .unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    let _ = recv_diagnostics(&client);

    // Cursor inside the `sec:a` key of `\ref` on line 4 (`See \ref{sec:a}.`).
    let md = hover_markdown(&client, 2, &uri, Position::new(4, 10)).expect("label hover");
    assert_eq!(md, "Section 2 (Intro)");

    shutdown(&client, server_thread);
}

#[test]
fn lsp_completion_package_names() {
    // A local `.sty` sibling plus the baked name list: `\usepackage{|}` merges
    // both, deduping the local file against its baked namesake.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("mylocal.sty"), "x").unwrap();
    std::fs::write(dir.path().join("amsmath.sty"), "x").unwrap();
    // Disable the installed-tree tier so the test is hermetic (a machine with TeX
    // would otherwise fold thousands of installed stems into the results). The
    // local + baked contract under test is unaffected.

    let uri = path_to_file_uri(&dir.path().join("main.tex"));
    let (client, server_thread) =
        start_server(Some(serde_json::json!({ "texmf": { "enabled": false } })));

    // `\usepackage{|}` at column 12: local `.sty` files (as MODULE names, extension
    // stripped) and baked package names, all deduped.
    did_open(&client, &uri, 1, "\\usepackage{}\n");
    let _ = recv_diagnostics(&client);
    let items = complete(&client, 2, &uri, Position::new(0, 12));
    let names = labels(&items);
    assert!(names.contains(&"mylocal"), "local .sty offered: {names:?}");
    assert!(names.contains(&"amsmath"), "baked name offered: {names:?}");
    // `amsmath` is present once (local file deduped against baked name).
    assert_eq!(
        names.iter().filter(|n| **n == "amsmath").count(),
        1,
        "amsmath deduped: {names:?}"
    );
    let amsmath = items.iter().find(|i| i.label == "amsmath").unwrap();
    assert_eq!(amsmath.kind, Some(CompletionItemKind::MODULE));
    // Ranking is carried by `sortText`, not the alphabetical label order.
    assert!(amsmath.sort_text.is_some(), "sortText set for ranking");

    // `\documentclass{art|}` -> the baked class list (`article`), not packages.
    send_notification(
        &client,
        "textDocument/didChange",
        serde_json::to_value(DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier {
                uri: uri.clone(),
                version: 2,
            },
            content_changes: vec![TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: "\\documentclass{art}\n".to_owned(),
            }],
        })
        .unwrap(),
    );
    let _ = recv_diagnostics(&client);
    let classes = complete(&client, 3, &uri, Position::new(0, 18));
    let names = labels(&classes);
    assert!(names.contains(&"article"), "{names:?}");
    assert!(names.iter().all(|n| n.starts_with("art")), "{names:?}");

    shutdown(&client, server_thread);
}

#[test]
fn lsp_completion_colors_and_tikz_libraries() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///paint.tex".parse().unwrap();

    // `\textcolor{re|}` offers the built-in color list (kind COLOR); a document
    // `\definecolor` name is merged in; `\usetikzlibrary{cal|}` offers libraries.
    let doc = "\\definecolor{brandblue}{HTML}{0055AA}\n\\textcolor{re}{x}\n\\color{bra}\n\\usetikzlibrary{cal}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    // `\textcolor{re|}` at line 1, column 13.
    let colors = complete(&client, 2, &uri, Position::new(1, 13));
    let names = labels(&colors);
    assert!(names.contains(&"red"), "built-in color offered: {names:?}");
    let red = colors.iter().find(|i| i.label == "red").unwrap();
    assert_eq!(red.kind, Some(CompletionItemKind::COLOR));

    // A `\definecolor` name is offered at `\color{bra|}` (line 2, column 10).
    let doc_colors = complete(&client, 3, &uri, Position::new(2, 10));
    assert!(
        labels(&doc_colors).contains(&"brandblue"),
        "document color offered: {:?}",
        labels(&doc_colors)
    );

    // `\usetikzlibrary{cal|}` at line 3, column 19.
    let libs = complete(&client, 4, &uri, Position::new(3, 19));
    let names = labels(&libs);
    assert!(names.contains(&"calc"), "tikz library offered: {names:?}");
    let calc = libs.iter().find(|i| i.label == "calc").unwrap();
    assert_eq!(calc.kind, Some(CompletionItemKind::MODULE));

    shutdown(&client, server_thread);
}

/// The lint-rule codes carried by a diagnostics batch (parse diagnostics have no
/// code and are dropped), for asserting which cross-file rules fired.
fn rule_codes(diags: &PublishDiagnosticsParams) -> Vec<String> {
    diags
        .diagnostics
        .iter()
        .filter_map(|d| match &d.code {
            Some(NumberOrString::String(code)) => Some(code.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn lsp_cross_file_resolution_clears_diagnostics() {
    // A real on-disk project: a root that `\input`s a chapter (defining the
    // referenced label) and an `\addbibresource` bibliography (defining the cited
    // key). Only the root is opened; the server discovers the siblings on disk,
    // assembles a project, and the cross-file rules resolve -- no diagnostics.
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("part.tex"), "\\label{sec:intro}\n").unwrap();
    std::fs::write(
        dir.path().join("refs.bib"),
        "@article{knuth1984, title={The TeXbook}}\n",
    )
    .unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\documentclass{article}\n\
        \\addbibresource{refs.bib}\n\
        \\begin{document}\n\
        \\input{part}\n\
        \\ref{sec:intro}\n\
        \\cite{knuth1984}\n\
        \\end{document}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);

    let diags = recv_diagnostics(&client);
    assert_eq!(diags.uri, uri);
    assert!(
        diags.diagnostics.is_empty(),
        "cross-file label + citation must resolve, got {:?}",
        diags.diagnostics
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_cross_file_undefined_ref_and_citation_fire() {
    // The same shape, but the root references a label and a cite key that nothing
    // in the (now closed, rooted) project defines -- so `undefined-ref` and
    // `undefined-citation` fire live in the editor.
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("part.tex"), "\\label{sec:intro}\n").unwrap();
    std::fs::write(
        dir.path().join("refs.bib"),
        "@article{knuth1984, title={The TeXbook}}\n",
    )
    .unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\documentclass{article}\n\
        \\addbibresource{refs.bib}\n\
        \\begin{document}\n\
        \\input{part}\n\
        \\ref{sec:missing}\n\
        \\cite{lamport1986}\n\
        \\end{document}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);

    let diags = recv_diagnostics(&client);
    assert_eq!(diags.uri, uri);
    let codes = rule_codes(&diags);
    assert!(
        codes.iter().any(|c| c == "undefined-ref"),
        "expected undefined-ref, got {codes:?}"
    );
    assert!(
        codes.iter().any(|c| c == "undefined-citation"),
        "expected undefined-citation, got {codes:?}"
    );

    shutdown(&client, server_thread);
}

/// Send a `textDocument/definition` at `position` and return the locations,
/// draining any stray diagnostics (a freshly-seeded project re-lints) first.
fn definition(client: &Connection, id: i32, uri: &Uri, position: Position) -> Vec<Location> {
    send_request(
        client,
        id,
        "textDocument/definition",
        serde_json::to_value(GotoDefinitionParams {
            text_document_position_params: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri: uri.clone() },
                position,
            },
            work_done_progress_params: WorkDoneProgressParams::default(),
            partial_result_params: PartialResultParams::default(),
        })
        .unwrap(),
    );
    let resp = loop {
        match recv(client) {
            Message::Response(resp) => break resp,
            Message::Notification(_) => continue,
            Message::Request(req) if req.method == "workspace/diagnostic/refresh" => {
                client
                    .sender
                    .send(Message::Response(Response::new_ok(
                        req.id,
                        serde_json::Value::Null,
                    )))
                    .unwrap();
            }
            other => panic!("expected a response, got {other:?}"),
        }
    };
    assert_eq!(resp.id, RequestId::from(id));
    match serde_json::from_value::<GotoDefinitionResponse>(resp.result().unwrap()).unwrap() {
        GotoDefinitionResponse::Array(locs) => locs,
        GotoDefinitionResponse::Scalar(loc) => vec![loc],
        GotoDefinitionResponse::Link(_) => panic!("unexpected LocationLink response"),
    }
}

#[test]
fn lsp_definition_uses_the_included_files_declarations() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let other = dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let child = other.join("child.tex");
    let source = "\\documentclass{article}\n\\begin{document}\n\\input{other/child}\n\\ref{inner}\n\\ref{visible}\n\\end{document}\n";
    let included = "\\begin{mycode}\n\\label{inner}\n\\end{mycode}\n\\label{visible}\n";
    let config = other.join("badness.toml");
    let extension = other.join("shared.toml");
    std::fs::write(&main, source).unwrap();
    std::fs::write(&child, included).unwrap();
    std::fs::write(&config, "extend = 'shared.toml'\n").unwrap();
    std::fs::write(&extension, "[environments.mycode]\nlike = 'lstlisting'\n").unwrap();

    let (client, thread) = start_server(None);
    let main_uri = path_to_file_uri(&main);
    let child_uri = path_to_file_uri(&child);
    did_open(&client, &main_uri, 1, source);
    let _ = recv_diagnostics(&client);

    // The closed child is parsed with its own config as part of disk discovery.
    let visible = definition(&client, 2, &main_uri, Position::new(4, 6));
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].uri, child_uri);
    assert!(definition(&client, 3, &main_uri, Position::new(3, 6)).is_empty());

    // Only the closed child's config extends this file.
    std::fs::write(&extension, "").unwrap();
    did_change_watched_files(
        &client,
        &[(path_to_file_uri(&extension), FileChangeType::CHANGED)],
    );
    let inner = definition(&client, 4, &main_uri, Position::new(3, 6));
    assert_eq!(inner.len(), 1);
    assert_eq!(inner[0].uri, child_uri);

    std::fs::write(&extension, "[environments.mycode]\nlike = 'lstlisting'\n").unwrap();
    did_open(&client, &child_uri, 1, included);
    assert!(definition(&client, 5, &main_uri, Position::new(3, 6)).is_empty());
    shutdown(&client, thread);
}

#[test]
fn lsp_definition_refreshes_inherited_declarations_without_a_watcher() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let subdir = dir.path().join("chapters");
    std::fs::create_dir(&subdir).unwrap();
    let child = subdir.join("child.tex");
    let source = "\\documentclass{article}\n\\begin{document}\n\\input{chapters/child}\n\\ref{inner}\n\\end{document}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&child, "\\begin{mycode}\n\\label{inner}\n\\end{mycode}\n").unwrap();

    let (client, thread) = start_server(None);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    let _ = recv_diagnostics(&client);
    assert_eq!(definition(&client, 2, &uri, Position::new(3, 6)).len(), 1);

    // Both files now inherit the new declaration. The next request sees the
    // config change even though the client sent no watched-file notification.
    std::fs::write(
        dir.path().join("badness.toml"),
        "[environments.mycode]\nlike = 'lstlisting'\n",
    )
    .unwrap();
    assert!(definition(&client, 3, &uri, Position::new(3, 6)).is_empty());
    shutdown(&client, thread);
}

#[test]
fn lsp_watched_source_discovers_external_bibliography_in_pull_mode() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let main = project.join("main.tex");
    let child = project.join("chapter.tex");
    let bibliography = dir.path().join("refs.bib");
    let source = "\\documentclass{article}\n\\begin{document}\n\\input{chapter}\n\\cite{present}\n\\end{document}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&child, "Chapter text.\n").unwrap();
    std::fs::write(&bibliography, "@article{present, title={A title}}\n").unwrap();

    let (client, thread) = start_server_pull();
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    assert!(definition(&client, 2, &uri, Position::new(3, 7)).is_empty());

    std::fs::write(&child, "\\addbibresource{../refs.bib}\nChapter text.\n").unwrap();
    did_change_watched_files(
        &client,
        &[(path_to_file_uri(&child), FileChangeType::CHANGED)],
    );
    let targets = definition(&client, 3, &uri, Position::new(3, 7));
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].uri, path_to_file_uri(&bibliography));
    shutdown(&client, thread);
}

#[test]
fn lsp_definition_same_file_ref_to_label() {
    let (client, server_thread) = start_server(None);
    // Build the URI from a platform-absolute path: go-to-definition re-derives the
    // reply `Location`'s URI from the db's normalized (absolutized) path, so a
    // bare `file:///def.tex` round-trips on Unix but not on Windows, where
    // `/def.tex` lacks a drive and gets the cwd drive prepended. No file is
    // created; the buffer stays in-memory.
    let abs = std::path::absolute("def.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    // A label and a reference to it in the same buffer.
    let doc = "\\label{sec:intro}\n\\ref{sec:intro}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    // Cursor inside `\ref{sec:intro}` on line 1 -> jumps to the `\label` on line 0.
    let locs = definition(&client, 2, &uri, Position::new(1, 6));
    assert_eq!(locs.len(), 1, "one definition, got {locs:?}");
    assert_eq!(locs[0].uri, uri);
    assert_eq!(locs[0].range.start, Position::new(0, 0));

    // Cursor in plain prose / on nothing -> no definition (empty array).
    let none = definition(&client, 3, &uri, Position::new(0, 0));
    assert!(none.is_empty(), "the `\\label` site is not a reference");

    shutdown(&client, server_thread);
}

#[test]
fn lsp_definition_cross_file_ref_and_cite() {
    // A real on-disk project: the root `\input`s a chapter that defines the label
    // and `\addbibresource`s a `.bib` that defines the cite key. Go-to-definition
    // crosses files to both.
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("part.tex"), "\\label{sec:intro}\n").unwrap();
    std::fs::write(
        dir.path().join("refs.bib"),
        "@article{knuth1984, title={The TeXbook}}\n",
    )
    .unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\documentclass{article}\n\
        \\addbibresource{refs.bib}\n\
        \\begin{document}\n\
        \\input{part}\n\
        \\ref{sec:intro}\n\
        \\cite{knuth1984}\n\
        \\end{document}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    let _ = recv_diagnostics(&client);

    // `\ref{sec:intro}` (line 4) -> the `\label` in part.tex (line 0).
    let ref_locs = definition(&client, 2, &uri, Position::new(4, 6));
    assert_eq!(ref_locs.len(), 1, "one label definition, got {ref_locs:?}");
    assert_eq!(
        ref_locs[0].uri,
        path_to_file_uri(&dir.path().join("part.tex"))
    );
    assert_eq!(ref_locs[0].range.start, Position::new(0, 0));

    // `\cite{knuth1984}` (line 5) -> the `@article` key in refs.bib (line 0).
    let cite_locs = definition(&client, 3, &uri, Position::new(5, 8));
    assert_eq!(cite_locs.len(), 1, "one bib entry, got {cite_locs:?}");
    assert_eq!(
        cite_locs[0].uri,
        path_to_file_uri(&dir.path().join("refs.bib"))
    );
    assert_eq!(cite_locs[0].range.start.line, 0);

    shutdown(&client, server_thread);
}

#[test]
fn lsp_definition_jumps_to_include_and_package_files() {
    // Go-to-definition on a file-referencing argument (include/package) jumps to the
    // resolved file, reusing the document-link resolution. TEXMF is disabled so the
    // test stays hermetic (it asserts the local-file contract).
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("part.tex"), "\\label{a}\n").unwrap();
    std::fs::write(dir.path().join("mypkg.sty"), "% pkg\n").unwrap();

    let main_path = dir.path().join("main.tex");
    let main = "\\usepackage{mypkg}\n\\input{part}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) =
        start_server(Some(serde_json::json!({ "texmf": { "enabled": false } })));
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    let _ = recv_diagnostics(&client);

    // Cursor in `\input{part}` (line 1) -> part.tex, whole-file target.
    let input_locs = definition(&client, 2, &uri, Position::new(1, 9));
    assert_eq!(
        input_locs.len(),
        1,
        "one include target, got {input_locs:?}"
    );
    assert_eq!(
        input_locs[0].uri,
        path_to_file_uri(&dir.path().join("part.tex"))
    );
    assert_eq!(input_locs[0].range.start, Position::new(0, 0));

    // Cursor in `\usepackage{mypkg}` (line 0) -> the local mypkg.sty.
    let pkg_locs = definition(&client, 3, &uri, Position::new(0, 13));
    assert_eq!(pkg_locs.len(), 1, "one package target, got {pkg_locs:?}");
    assert_eq!(
        pkg_locs[0].uri,
        path_to_file_uri(&dir.path().join("mypkg.sty"))
    );

    shutdown(&client, server_thread);
}

/// Send a `workspace/symbol` request and return the matched symbols as
/// `(name, kind, uri)`, draining any stray diagnostics (a freshly-seeded project
/// re-lints) before the response. The server replies with the modern
/// [`WorkspaceSymbol`] shape, but its `location` is a bare `Location` on the wire,
/// so the untagged [`WorkspaceSymbolResponse`] can deserialize as either variant;
/// normalize both to the fields the assertions care about.
fn workspace_symbols(client: &Connection, id: i32, query: &str) -> Vec<(String, SymbolKind, Uri)> {
    send_request(
        client,
        id,
        "workspace/symbol",
        serde_json::to_value(WorkspaceSymbolParams {
            query: query.to_owned(),
            work_done_progress_params: WorkDoneProgressParams::default(),
            partial_result_params: PartialResultParams::default(),
        })
        .unwrap(),
    );
    let resp = loop {
        match recv(client) {
            Message::Response(resp) => break resp,
            Message::Notification(_) => continue,
            other => panic!("expected a response, got {other:?}"),
        }
    };
    assert_eq!(resp.id, RequestId::from(id));
    match serde_json::from_value::<WorkspaceSymbolResponse>(resp.result().unwrap())
        .expect("a workspace/symbol response")
    {
        WorkspaceSymbolResponse::Nested(symbols) => symbols
            .into_iter()
            .map(|s| {
                let uri = match s.location {
                    OneOf::Left(loc) => loc.uri,
                    OneOf::Right(loc) => loc.uri,
                };
                (s.name, s.kind, uri)
            })
            .collect(),
        WorkspaceSymbolResponse::Flat(symbols) => symbols
            .into_iter()
            .map(|s| (s.name, s.kind, s.location.uri))
            .collect(),
    }
}

#[test]
fn lsp_workspace_symbol_cross_file() {
    // A real on-disk project: the root `\input`s a chapter that defines a section
    // and a label. `workspace/symbol` aggregates the chapter's outline even though
    // only the root buffer is open (the sibling is seeded off disk).
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("part.tex"),
        "\\section{Chapter One}\n\\label{sec:intro}\n",
    )
    .unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\documentclass{article}\n\
        \\begin{document}\n\
        \\input{part}\n\
        \\end{document}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    let _ = recv_diagnostics(&client);

    let part_uri = path_to_file_uri(&dir.path().join("part.tex"));

    // A query matching the section title finds it in the seeded sibling.
    let secs = workspace_symbols(&client, 2, "Chapter");
    assert_eq!(secs.len(), 1, "one section match, got {secs:?}");
    assert_eq!(secs[0].0, "Chapter One");
    assert_eq!(secs[0].1, SymbolKind::MODULE);
    assert_eq!(
        secs[0].2, part_uri,
        "the section lives in the included file"
    );

    // A query matching the label finds it (also in the sibling).
    let labels = workspace_symbols(&client, 3, "sec:intro");
    assert_eq!(labels.len(), 1, "one label match, got {labels:?}");
    assert_eq!(labels[0].0, "sec:intro");
    assert_eq!(labels[0].1, SymbolKind::CONSTANT);

    // Matching is case-insensitive.
    let lower = workspace_symbols(&client, 4, "chapter one");
    assert_eq!(lower.len(), 1, "case-insensitive match, got {lower:?}");

    // A query matching nothing yields an empty result.
    let none = workspace_symbols(&client, 5, "zzz-no-such-symbol");
    assert!(none.is_empty(), "no matches → empty, got {none:?}");

    shutdown(&client, server_thread);
}

/// Send a `textDocument/references` at `position` and return the locations,
/// draining any stray diagnostics first (mirrors [`definition`]).
fn references(
    client: &Connection,
    id: i32,
    uri: &Uri,
    position: Position,
    include_declaration: bool,
) -> Vec<Location> {
    send_request(
        client,
        id,
        "textDocument/references",
        serde_json::to_value(ReferenceParams {
            text_document_position: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri: uri.clone() },
                position,
            },
            work_done_progress_params: WorkDoneProgressParams::default(),
            partial_result_params: PartialResultParams::default(),
            context: ReferenceContext {
                include_declaration,
            },
        })
        .unwrap(),
    );
    let resp = loop {
        match recv(client) {
            Message::Response(resp) => break resp,
            Message::Notification(_) => continue,
            other => panic!("expected a response, got {other:?}"),
        }
    };
    assert_eq!(resp.id, RequestId::from(id));
    serde_json::from_value::<Vec<Location>>(resp.result().unwrap()).unwrap()
}

/// Sort locations by (line, character) of their start so assertions don't depend
/// on the namespace-member iteration order.
fn sorted_starts(mut locs: Vec<Location>) -> Vec<Position> {
    locs.sort_by_key(|l| (l.range.start.line, l.range.start.character));
    locs.into_iter().map(|l| l.range.start).collect()
}

#[test]
fn lsp_references_same_file_label_uses() {
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("def.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    // A label and two references to it in the same buffer.
    let doc = "\\label{sec:intro}\n\\ref{sec:intro}\n\\ref{sec:intro}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    // Cursor inside the first `\ref` -> both `\ref` use sites, declaration excluded.
    let uses = references(&client, 2, &uri, Position::new(1, 6), false);
    assert_eq!(
        sorted_starts(uses),
        vec![Position::new(1, 0), Position::new(2, 0)],
        "both \\ref uses, no \\label"
    );

    // includeDeclaration -> the `\label` site joins the two uses.
    let with_decl = references(&client, 3, &uri, Position::new(1, 6), true);
    assert_eq!(
        sorted_starts(with_decl),
        vec![
            Position::new(0, 0),
            Position::new(1, 0),
            Position::new(2, 0),
        ],
        "the \\label declaration is included"
    );

    // Invoking on the `\label` definition itself resolves the same use set.
    let from_def = references(&client, 4, &uri, Position::new(0, 8), false);
    assert_eq!(
        sorted_starts(from_def),
        vec![Position::new(1, 0), Position::new(2, 0)],
        "find-references works from the definition site"
    );

    // Cursor past the document content (the trailing newline) is on no label/ref.
    let none = references(&client, 5, &uri, Position::new(3, 0), true);
    assert!(none.is_empty(), "no reference under an empty position");

    shutdown(&client, server_thread);
}

fn document_highlight(
    client: &Connection,
    id: i32,
    uri: &Uri,
    position: Position,
) -> Vec<DocumentHighlight> {
    send_request(
        client,
        id,
        "textDocument/documentHighlight",
        serde_json::to_value(DocumentHighlightParams {
            text_document_position_params: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri: uri.clone() },
                position,
            },
            work_done_progress_params: WorkDoneProgressParams::default(),
            partial_result_params: PartialResultParams::default(),
        })
        .unwrap(),
    );
    let resp = loop {
        match recv(client) {
            Message::Response(resp) => break resp,
            Message::Notification(_) => continue,
            other => panic!("expected a response, got {other:?}"),
        }
    };
    assert_eq!(resp.id, RequestId::from(id));
    // An unknown document replies `null`; a resolved-but-empty highlight is `[]`.
    match resp.result() {
        Some(serde_json::Value::Null) | None => Vec::new(),
        Some(v) => serde_json::from_value(v).unwrap(),
    }
}

/// Sort highlights by their start and pair each with its kind, so assertions don't
/// depend on the label-then-ref emission order.
fn highlight_starts(
    mut hl: Vec<DocumentHighlight>,
) -> Vec<(Position, Option<DocumentHighlightKind>)> {
    hl.sort_by_key(|h| (h.range.start.line, h.range.start.character));
    hl.into_iter().map(|h| (h.range.start, h.kind)).collect()
}

#[test]
fn lsp_document_highlight_label_and_refs() {
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("def.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    // A label and two references to it in the same buffer.
    let doc = "\\label{sec:intro}\n\\ref{sec:intro}\n\\ref{sec:intro}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    // Cursor on the first `\ref` key -> the key spans of the `\label` definition
    // (WRITE) and both `\ref` uses (READ).
    let expected = vec![
        (Position::new(0, 7), Some(DocumentHighlightKind::WRITE)),
        (Position::new(1, 5), Some(DocumentHighlightKind::READ)),
        (Position::new(2, 5), Some(DocumentHighlightKind::READ)),
    ];
    let from_ref = document_highlight(&client, 2, &uri, Position::new(1, 6));
    assert_eq!(
        highlight_starts(from_ref),
        expected,
        "the \\label definition and both \\ref uses, by key span"
    );

    // The same set when invoked from the `\label` definition key.
    let from_def = document_highlight(&client, 3, &uri, Position::new(0, 8));
    assert_eq!(
        highlight_starts(from_def),
        expected,
        "highlight resolves identically from the definition site"
    );

    // Strict key gating: the cursor on the command word `\ref` (not its key)
    // highlights nothing.
    let on_word = document_highlight(&client, 4, &uri, Position::new(1, 1));
    assert!(on_word.is_empty(), "cursor on the command word, not a key");

    // A position past the content is on no key.
    let none = document_highlight(&client, 5, &uri, Position::new(3, 0));
    assert!(none.is_empty(), "no key under an empty position");

    shutdown(&client, server_thread);
}

#[test]
fn lsp_document_highlight_cref_isolates_each_key() {
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("def.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    // `\cref{a,b}` is a multi-key list command; `a` and `b` are independent keys.
    let doc = "\\cref{a,b}\n\\ref{a}\n\\label{a}\n\\label{b}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    // Cursor on `a` in `\cref{a,b}` -> only the `a` family; the sibling `b` and
    // `\label{b}` are untouched.
    let on_a = document_highlight(&client, 2, &uri, Position::new(0, 6));
    assert_eq!(
        highlight_starts(on_a),
        vec![
            (Position::new(0, 6), Some(DocumentHighlightKind::READ)), // `\cref` key `a`
            (Position::new(1, 5), Some(DocumentHighlightKind::READ)), // `\ref{a}`
            (Position::new(2, 7), Some(DocumentHighlightKind::WRITE)), // `\label{a}`
        ],
        "only the `a` key family, the sibling `b` excluded"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_document_highlight_citation_keys() {
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("def.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    let doc = "\\cite{foo}\n\\cite{foo}\n\\cite{bar}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    // Cursor on a `\cite{foo}` key -> both `foo` citations (READ); `bar` excluded.
    let on_foo = document_highlight(&client, 2, &uri, Position::new(0, 7));
    assert_eq!(
        highlight_starts(on_foo),
        vec![
            (Position::new(0, 6), Some(DocumentHighlightKind::READ)),
            (Position::new(1, 6), Some(DocumentHighlightKind::READ)),
        ],
        "both \\cite{{foo}} keys, the \\cite{{bar}} excluded"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_document_highlight_environment_pair() {
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("env.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    let doc = "\\begin{equation}\nx\n\\end{equation}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    // Cursor on the `\begin` name -> both the begin and end name spans (TEXT).
    let expected = vec![
        (Position::new(0, 7), Some(DocumentHighlightKind::TEXT)),
        (Position::new(2, 5), Some(DocumentHighlightKind::TEXT)),
    ];
    let on_begin = document_highlight(&client, 2, &uri, Position::new(0, 8));
    assert_eq!(
        highlight_starts(on_begin),
        expected,
        "the paired \\begin/\\end names, from the \\begin side"
    );

    // The same pair when invoked from the `\end` name.
    let on_end = document_highlight(&client, 3, &uri, Position::new(2, 6));
    assert_eq!(
        highlight_starts(on_end),
        expected,
        "the pair resolves identically from the \\end side"
    );

    // A cursor in the body (not on a delimiter) highlights nothing.
    let in_body = document_highlight(&client, 4, &uri, Position::new(1, 0));
    assert!(in_body.is_empty(), "cursor in the body, not on a delimiter");

    shutdown(&client, server_thread);
}

/// Send a change-environment `workspace/executeCommand` under `command` (the
/// `badness....` id or its `texlab....` alias), with the texlab-shaped single
/// `RenameParams` argument.
fn change_environment(
    client: &Connection,
    id: i32,
    command: &str,
    uri: &Uri,
    position: Position,
    new_name: &str,
) {
    send_request(
        client,
        id,
        "workspace/executeCommand",
        serde_json::to_value(ExecuteCommandParams {
            command: command.to_owned(),
            arguments: vec![
                serde_json::to_value(RenameParams {
                    text_document_position: TextDocumentPositionParams {
                        text_document: TextDocumentIdentifier { uri: uri.clone() },
                        position,
                    },
                    new_name: new_name.to_owned(),
                    work_done_progress_params: Default::default(),
                })
                .unwrap(),
            ],
            work_done_progress_params: Default::default(),
        })
        .unwrap(),
    );
}

/// Receive the server's `workspace/applyEdit` push for command `id`, ack it, then
/// assert the command itself resolves with a `null` result. Skips interleaved
/// notifications (diagnostics pushes).
fn recv_apply_edit_then_ok(client: &Connection, id: i32) -> ApplyWorkspaceEditParams {
    let params = loop {
        match recv(client) {
            Message::Request(req) if req.method == "workspace/applyEdit" => {
                let params = serde_json::from_value(req.params).expect("valid applyEdit params");
                client
                    .sender
                    .send(Message::Response(Response::new_ok(
                        req.id,
                        serde_json::json!({ "applied": true }),
                    )))
                    .unwrap();
                break params;
            }
            Message::Notification(_) => continue,
            other => panic!("expected a workspace/applyEdit request, got {other:?}"),
        }
    };
    loop {
        match recv(client) {
            Message::Response(resp) => {
                assert_eq!(resp.id, RequestId::from(id));
                assert!(
                    resp.error().is_none(),
                    "the command must succeed, got {:?}",
                    resp.error()
                );
                break;
            }
            Message::Notification(_) => continue,
            other => panic!("expected the command response, got {other:?}"),
        }
    }
    params
}

/// Receive an **error** response to command `id` (no `applyEdit` may precede it)
/// and return its message. Skips interleaved notifications.
fn recv_command_error(client: &Connection, id: i32) -> String {
    loop {
        match recv(client) {
            Message::Response(resp) => {
                assert_eq!(resp.id, RequestId::from(id));
                return resp.error().expect("the command must fail").message;
            }
            Message::Notification(_) => continue,
            other => panic!("expected an error response, got {other:?}"),
        }
    }
}

/// The `(line, start_col, end_col, new_text)` of each edit for `uri`, sorted.
fn edit_summary(params: &ApplyWorkspaceEditParams, uri: &Uri) -> Vec<(u32, u32, u32, String)> {
    let mut edits: Vec<_> = params
        .edit
        .changes
        .as_ref()
        .and_then(|changes| changes.get(uri))
        .expect("edits keyed by the document URI")
        .iter()
        .map(|edit| {
            assert_eq!(edit.range.start.line, edit.range.end.line);
            (
                edit.range.start.line,
                edit.range.start.character,
                edit.range.end.character,
                edit.new_text.clone(),
            )
        })
        .collect();
    edits.sort();
    edits
}

#[test]
fn lsp_change_environment_rewrites_pair() {
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("change-env.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    let doc = "\\begin{center}\n\\begin{itemize}\nhi\n\\end{itemize}\n\\end{center}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    // A cursor in the inner body targets the *innermost* environment.
    change_environment(
        &client,
        2,
        "badness.changeEnvironment",
        &uri,
        Position::new(2, 0),
        "enumerate",
    );
    let params = recv_apply_edit_then_ok(&client, 2);
    assert_eq!(
        edit_summary(&params, &uri),
        vec![
            (1, 7, 14, "enumerate".to_owned()),
            (3, 5, 12, "enumerate".to_owned()),
        ],
        "both itemize names, nothing else"
    );
    assert_eq!(
        params.label.as_deref(),
        Some("change environment: itemize -> enumerate")
    );

    // The texlab alias, invoked from the outer `\end` name, targets the outer pair.
    change_environment(
        &client,
        3,
        "texlab.changeEnvironment",
        &uri,
        Position::new(4, 6),
        "figure",
    );
    let params = recv_apply_edit_then_ok(&client, 3);
    assert_eq!(
        edit_summary(&params, &uri),
        vec![
            (0, 7, 13, "figure".to_owned()),
            (4, 5, 11, "figure".to_owned()),
        ],
        "the outer center pair"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_change_environment_unclosed_rewrites_begin_only() {
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("change-env-unclosed.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    let doc = "\\begin{center}\nhi\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    change_environment(
        &client,
        2,
        "badness.changeEnvironment",
        &uri,
        Position::new(1, 0),
        "figure",
    );
    let params = recv_apply_edit_then_ok(&client, 2);
    assert_eq!(
        edit_summary(&params, &uri),
        vec![(0, 7, 13, "figure".to_owned())],
        "just the unclosed \\begin name"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_change_environment_declines_without_environment() {
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("change-env-none.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    let doc = "hello world\n\\begin{center}\nhi\n\\end{center}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    // No environment encloses the cursor -> an error, never a silent no-op.
    change_environment(
        &client,
        2,
        "badness.changeEnvironment",
        &uri,
        Position::new(0, 2),
        "figure",
    );
    let message = recv_command_error(&client, 2);
    assert!(
        message.contains("no environment"),
        "explains the miss, got {message:?}"
    );

    // A new name that would corrupt the surface syntax is rejected up front.
    change_environment(
        &client,
        3,
        "badness.changeEnvironment",
        &uri,
        Position::new(2, 0),
        "fig{ure",
    );
    let message = recv_command_error(&client, 3);
    assert!(
        message.contains("not a valid environment name"),
        "rejects the brace, got {message:?}"
    );

    // An unknown command id is an error too.
    send_request(
        &client,
        4,
        "workspace/executeCommand",
        serde_json::to_value(ExecuteCommandParams {
            command: "badness.doesNotExist".to_owned(),
            arguments: vec![],
            work_done_progress_params: Default::default(),
        })
        .unwrap(),
    );
    let message = recv_command_error(&client, 4);
    assert!(
        message.contains("unknown workspace command"),
        "got {message:?}"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_references_cross_file_cite_from_tex_and_bib() {
    // A real on-disk project: the root `\input`s a chapter and `\addbibresource`s a
    // `.bib`. Both the chapter and the root cite the same key.
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("refs.bib"),
        "@article{knuth1984, title={The TeXbook}}\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("part.tex"), "\\cite{knuth1984}\n").unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\documentclass{article}\n\
        \\addbibresource{refs.bib}\n\
        \\begin{document}\n\
        \\input{part}\n\
        \\cite{knuth1984}\n\
        \\end{document}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let main_uri = path_to_file_uri(&main_path);
    did_open(&client, &main_uri, 1, main);
    let _ = recv_diagnostics(&client);

    let part_uri = path_to_file_uri(&dir.path().join("part.tex"));
    let bib_uri = path_to_file_uri(&dir.path().join("refs.bib"));

    // From the `\cite` in main (line 4) -> both cite sites across the namespace.
    let uses = references(&client, 2, &main_uri, Position::new(4, 8), false);
    let mut found: Vec<(Uri, u32)> = uses
        .iter()
        .map(|l| (l.uri.clone(), l.range.start.line))
        .collect();
    found.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()).then(a.1.cmp(&b.1)));
    assert_eq!(
        found,
        vec![(main_uri.clone(), 4), (part_uri.clone(), 0)],
        "both \\cite sites, declaration excluded, got {uses:?}"
    );

    // includeDeclaration adds the `.bib` entry.
    let with_decl = references(&client, 3, &main_uri, Position::new(4, 8), true);
    assert!(
        with_decl.iter().any(|l| l.uri == bib_uri),
        "the bib entry is included, got {with_decl:?}"
    );
    assert_eq!(
        with_decl.len(),
        3,
        "two cites + one entry, got {with_decl:?}"
    );

    // Invoking on the `@article` key in the `.bib` finds the same `\cite` uses.
    did_open(
        &client,
        &bib_uri,
        1,
        "@article{knuth1984, title={The TeXbook}}\n",
    );
    let _ = recv_diagnostics(&client);
    let from_bib = references(&client, 4, &bib_uri, Position::new(0, 12), false);
    let mut bib_found: Vec<(Uri, u32)> = from_bib
        .iter()
        .map(|l| (l.uri.clone(), l.range.start.line))
        .collect();
    bib_found.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()).then(a.1.cmp(&b.1)));
    assert_eq!(
        bib_found,
        vec![(main_uri.clone(), 4), (part_uri.clone(), 0)],
        "cite uses resolved from the bib entry, got {from_bib:?}"
    );

    shutdown(&client, server_thread);
}

/// Send a `textDocument/prepareRename` at `position` and return the raw response
/// value (`null` when declined), draining stray diagnostics first.
fn prepare_rename(
    client: &Connection,
    id: i32,
    uri: &Uri,
    position: Position,
) -> serde_json::Value {
    send_request(
        client,
        id,
        "textDocument/prepareRename",
        serde_json::to_value(TextDocumentPositionParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            position,
        })
        .unwrap(),
    );
    let resp = loop {
        match recv(client) {
            Message::Response(resp) => break resp,
            Message::Notification(_) => continue,
            other => panic!("expected a response, got {other:?}"),
        }
    };
    assert_eq!(resp.id, RequestId::from(id));
    resp.result().unwrap()
}

/// Send a `textDocument/rename` at `position` and return the resulting per-URI
/// edit map (empty when the server declined with `null`), draining stray
/// diagnostics first.
fn rename(
    client: &Connection,
    id: i32,
    uri: &Uri,
    position: Position,
    new_name: &str,
) -> std::collections::HashMap<Uri, Vec<TextEdit>> {
    send_request(
        client,
        id,
        "textDocument/rename",
        serde_json::to_value(RenameParams {
            text_document_position: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri: uri.clone() },
                position,
            },
            new_name: new_name.to_owned(),
            work_done_progress_params: WorkDoneProgressParams::default(),
        })
        .unwrap(),
    );
    let resp = loop {
        match recv(client) {
            Message::Response(resp) => break resp,
            Message::Notification(_) => continue,
            other => panic!("expected a response, got {other:?}"),
        }
    };
    assert_eq!(resp.id, RequestId::from(id));
    match resp.result().unwrap() {
        serde_json::Value::Null => std::collections::HashMap::new(),
        value => serde_json::from_value::<WorkspaceEdit>(value)
            .unwrap()
            .changes
            .unwrap_or_default(),
    }
}

/// Apply a single file's `TextEdit`s to `text` and return the result. Edits are
/// applied last-to-first so earlier byte offsets stay valid.
fn apply_edits(text: &str, edits: &[TextEdit]) -> String {
    let index = badness_dev::text::LineIndex::new(text);
    let mut spans: Vec<(usize, usize, &str)> = edits
        .iter()
        .map(|edit| {
            let start = index.offset_at(edit.range.start.line, edit.range.start.character);
            let end = index.offset_at(edit.range.end.line, edit.range.end.character);
            (start, end, edit.new_text.as_str())
        })
        .collect();
    spans.sort_by_key(|(start, _, _)| *start);
    let mut out = text.to_owned();
    for (start, end, new_text) in spans.into_iter().rev() {
        out.replace_range(start..end, new_text);
    }
    out
}

fn absolute_file_rename_tempdir() -> tempfile::TempDir {
    // Windows temporary directories can contain short names such as RUNNER~1.
    // These fixtures embed absolute paths in TeX, where `~` is not a literal.
    let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    std::fs::create_dir_all(&target).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("lsp-absolute-path-")
        .tempdir_in(target)
        .unwrap();
    let path = dir.path().to_str().unwrap().replace('\\', "/");
    assert!(
        !path.contains("  ")
            && !path.chars().any(|c| {
                c.is_control()
                    || matches!(
                        c,
                        '{' | '}' | '%' | '#' | '$' | '^' | '~' | '&' | ',' | '[' | ']' | '"'
                    )
            }),
        "absolute-path fixtures require a literal TeX path: {path}"
    );
    dir
}

fn start_file_rename_server(
    root: &std::path::Path,
    hooks: bool,
) -> (Connection, std::thread::JoinHandle<()>) {
    start_file_rename_server_with_encoding(root, hooks, false, false)
}

fn start_file_rename_server_with_encoding(
    root: &std::path::Path,
    hooks: bool,
    versioned: bool,
    utf8: bool,
) -> (Connection, std::thread::JoinHandle<()>) {
    start_file_rename_server_in_workspaces(&[root], hooks, versioned, utf8)
}

fn start_file_rename_server_in_workspaces(
    roots: &[&std::path::Path],
    hooks: bool,
    versioned: bool,
    utf8: bool,
) -> (Connection, std::thread::JoinHandle<()>) {
    let (server, client) = Connection::memory();
    let thread = std::thread::spawn(move || badness_dev::lsp::serve(server).unwrap());
    // Neovim advertises resource operations without documentChanges.
    send_request(
        &client,
        1,
        "initialize",
        serde_json::json!({
            "workspaceFolders": roots.iter().map(|root| serde_json::json!({
                "uri": path_to_file_uri(root), "name": "test"
            })).collect::<Vec<_>>(),
            "capabilities": {"general":{"positionEncodings": [if utf8 {"utf-8"} else {"utf-16"}]}, "workspace": {
                "workspaceEdit": {"resourceOperations": ["rename"], "documentChanges": if versioned {serde_json::json!(true)} else {serde_json::Value::Null}},
                "fileOperations": {"willRename": hooks, "didRename": hooks}
            }}
        }),
    );
    let response = recv_response(&client);
    assert!(response.error().is_none());
    if hooks {
        let result = response.result().unwrap();
        for operation in ["willRename", "didRename"] {
            let pattern = &result["capabilities"]["workspace"]["fileOperations"][operation]["filters"]
                [0]["pattern"];
            assert_eq!(pattern["glob"], "**/*.{tex,sty,cls,dtx,ins,tikz,pgf}");
            assert_eq!(pattern["options"]["ignoreCase"], true);
        }
    }
    send_notification(&client, "initialized", serde_json::json!({}));
    (client, thread)
}

fn file_rename_request(
    client: &Connection,
    method: &str,
    params: serde_json::Value,
) -> serde_json::Value {
    send_request(client, 200, method, params);
    loop {
        if let Message::Response(response) = recv(client) {
            assert_eq!(response.id, RequestId::from(200));
            assert!(response.error().is_none(), "{:?}", response.error());
            return response.result().unwrap();
        }
    }
}

fn file_rename_text_edits(value: &serde_json::Value, uri: &Uri) -> Vec<TextEdit> {
    if let Some(changes) = value.get("changes") {
        return changes
            .get(uri.as_str())
            .map(|v| serde_json::from_value(v.clone()).unwrap())
            .unwrap_or_default();
    }
    value["documentChanges"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|change| change["textDocument"]["uri"] == uri.as_str())
        .flat_map(|change| {
            serde_json::from_value::<Vec<TextEdit>>(change["edits"].clone()).unwrap()
        })
        .collect()
}

fn file_rename_error(
    client: &Connection,
    method: &str,
    params: serde_json::Value,
) -> ResponseError {
    send_request(client, 200, method, params);
    loop {
        if let Message::Response(response) = recv(client) {
            assert_eq!(response.id, RequestId::from(200));
            return response.error().expect("rename must be rejected");
        }
    }
}

#[test]
fn lsp_file_rename_input_preserves_relative_paths_in_live_sources() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let target = dir.path().join("foobar.tex");
    let source = "\\input{foobar}\n\\input{foobar.tex}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&target, "disk text\n").unwrap();
    std::fs::write(dir.path().join("figure.pdf"), "image").unwrap();
    std::fs::write(dir.path().join("other.tex"), "\\input{./foobar}\n").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), false);
    let main_uri = path_to_file_uri(&main);
    let target_uri = path_to_file_uri(&target);
    did_open(&client, &main_uri, 1, source);
    did_open(
        &client,
        &target_uri,
        2,
        "\\includegraphics{figure}\nunsaved\n",
    );
    let prepared = prepare_rename(&client, 2, &main_uri, Position::new(0, 8));
    assert_eq!(prepared["placeholder"], "foobar");
    assert_eq!(
        prepared["range"],
        serde_json::json!({"start":{"line":0,"character":7},"end":{"line":0,"character":13}})
    );
    let edit = file_rename_request(
        &client,
        "textDocument/rename",
        serde_json::json!({
            "textDocument": {"uri": main_uri}, "position": {"line":0,"character":8}, "newName":"appendix"
        }),
    );
    assert_eq!(
        apply_edits(source, &file_rename_text_edits(&edit, &main_uri)),
        "\\input{appendix}\n\\input{appendix.tex}\n"
    );
    assert_eq!(
        apply_edits(
            "\\includegraphics{figure}\nunsaved\n",
            &file_rename_text_edits(&edit, &target_uri)
        ),
        "\\includegraphics{figure}\nunsaved\n"
    );
    let resource = edit["documentChanges"].as_array().unwrap().last().unwrap();
    assert_eq!(resource["kind"], "rename");
    assert_eq!(
        resource["newUri"],
        path_to_file_uri(&dir.path().join("appendix.tex")).as_str()
    );
    assert!(target.exists(), "the server must not perform the move");
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_explorer_folder_updates_source_and_asset_references() {
    let dir = tempfile::tempdir().unwrap();
    let chapter_dir = dir.path().join("chapters");
    std::fs::create_dir(&chapter_dir).unwrap();
    let main = dir.path().join("main.tex");
    let chapter = chapter_dir.join("one.tex");
    let main_text =
        "\\input{chapters/one}\n\\import{chapters/}{one}\n\\includegraphics{chapters/figure}\n";
    let chapter_text = "\\label{chapter}\n";
    std::fs::write(&main, main_text).unwrap();
    std::fs::write(&chapter, chapter_text).unwrap();
    std::fs::write(dir.path().join("shared.tex"), "shared").unwrap();
    std::fs::write(chapter_dir.join("figure.pdf"), "image").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    // Explorer operations must discover the project even without open documents.
    let edit = file_rename_request(
        &client,
        "workspace/willRenameFiles",
        serde_json::json!({"files":[{
            "oldUri":path_to_file_uri(&chapter_dir), "newUri":path_to_file_uri(&dir.path().join("new/parts"))
        }]}),
    );
    assert_eq!(
        apply_edits(
            main_text,
            &file_rename_text_edits(&edit, &path_to_file_uri(&main))
        ),
        "\\input{new/parts/one}\n\\import{new/parts/}{one}\n\\includegraphics{new/parts/figure}\n"
    );
    assert_eq!(
        apply_edits(
            chapter_text,
            &file_rename_text_edits(&edit, &path_to_file_uri(&chapter))
        ),
        chapter_text
    );
    assert!(!edit.to_string().contains("\"kind\":\"rename\""));
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_updates_tikz_inputs_and_skips_pgf_images() {
    let dir = tempfile::tempdir().unwrap();
    let main_path = dir.path().join("main.tex");
    let old = dir.path().join("figure.tikz");
    let new = dir.path().join("renamed.tikz");
    let image = dir.path().join("image.pgf");
    let main = "\\input{figure.tikz}\n";
    std::fs::write(&main_path, main).unwrap();
    std::fs::write(&old, "A figure.\n").unwrap();
    std::fs::write(
        &image,
        b"PGF\x76\x10\x00\x00\x00\x01\x00\x00\x00\x01\x00\x00\x00\xff",
    )
    .unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let edit = file_rename_request(
        &client,
        "workspace/willRenameFiles",
        serde_json::json!({"files":[
            {"oldUri":path_to_file_uri(&image), "newUri":path_to_file_uri(&dir.path().join("renamed.pgf"))},
            {"oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&new)}
        ]}),
    );
    assert_eq!(
        apply_edits(
            main,
            &file_rename_text_edits(&edit, &path_to_file_uri(&main_path))
        ),
        "\\input{renamed.tikz}\n"
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_cursor_is_self_contained_with_explorer_hooks() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    std::fs::write(&main, "\\input{foo}\n").unwrap();
    std::fs::write(dir.path().join("foo.tex"), "text").unwrap();
    let other = dir.path().join("other.tex");
    let other_source = "\\input{baz}\n";
    std::fs::write(&other, other_source).unwrap();
    std::fs::write(dir.path().join("baz.tex"), "text").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, "\\input{foo}\n");
    let edit = file_rename_request(
        &client,
        "textDocument/rename",
        serde_json::json!({
            "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":"bar"
        }),
    );
    let changes = edit["documentChanges"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[1]["kind"], "rename");
    let updated = apply_edits("\\input{foo}\n", &file_rename_text_edits(&edit, &uri));
    assert_eq!(updated, "\\input{bar}\n");
    let params = serde_json::json!({"files":[{
        "oldUri":changes[1]["oldUri"], "newUri":changes[1]["newUri"]
    }]});
    // A proposal can be canceled. Until edits arrive, an independent explorer
    // request still needs the reference edits, even for the same paths.
    let retry = file_rename_request(&client, "workspace/willRenameFiles", params.clone());
    assert_eq!(
        apply_edits("\\input{foo}\n", &file_rename_text_edits(&retry, &uri)),
        updated
    );
    did_change_full(&client, &uri, 2, &updated);
    let applied = file_rename_request(&client, "workspace/willRenameFiles", params);
    assert!(file_rename_text_edits(&applied, &uri).is_empty());
    let edit = file_rename_request(
        &client,
        "workspace/willRenameFiles",
        serde_json::json!({"files":[
            {"oldUri":changes[1]["oldUri"], "newUri":changes[1]["newUri"]},
            {"oldUri":path_to_file_uri(&dir.path().join("baz.tex")),
             "newUri":path_to_file_uri(&dir.path().join("quux.tex"))}
        ]}),
    );
    assert!(file_rename_text_edits(&edit, &uri).is_empty());
    assert_eq!(
        apply_edits(
            other_source,
            &file_rename_text_edits(&edit, &path_to_file_uri(&other))
        ),
        "\\input{quux}\n"
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_reconciles_closed_target_without_file_notifications() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let old = dir.path().join("foo.tex");
    let new = dir.path().join("parts/bar.tex");
    let source = "\\input{foo}\n\\ref{sec:x}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&old, "\\label{sec:x}\n").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), false);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    let edit = file_rename_request(
        &client,
        "textDocument/rename",
        serde_json::json!({
            "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":"parts/bar"
        }),
    );
    let updated = apply_edits(source, &file_rename_text_edits(&edit, &uri));
    std::fs::write(&main, &updated).unwrap();
    did_change_full(&client, &uri, 2, &updated);
    std::fs::create_dir(new.parent().unwrap()).unwrap();
    std::fs::rename(&old, &new).unwrap();
    let locations = definition(&client, 201, &uri, Position::new(1, 7));
    assert_eq!(locations.len(), 1, "{locations:?}");
    assert_eq!(locations[0].uri, path_to_file_uri(&new));
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_preserves_import_directories_parents_and_resource_lists() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("chapters")).unwrap();
    let main = dir.path().join("main.tex");
    let old = dir.path().join("chapters/one.tex");
    let main_text = "\\documentclass{article}\n\\begin{document}\n\\import{chapters/}{one}\n\\loadglsentries{chapters/one}\n\\end{document}\n";
    let child_text =
        "\\documentclass[../main.tex]{subfiles}\n\\bibliography{ ../refs , ../other }\n";
    std::fs::write(&main, main_text).unwrap();
    std::fs::write(&old, child_text).unwrap();
    std::fs::write(dir.path().join("refs.bib"), "").unwrap();
    std::fs::write(dir.path().join("other.bib"), "").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let edit = file_rename_request(
        &client,
        "workspace/willRenameFiles",
        serde_json::json!({"files":[{
            "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&dir.path().join("chapters/two.tex"))
        }]}),
    );
    assert_eq!(
        apply_edits(
            main_text,
            &file_rename_text_edits(&edit, &path_to_file_uri(&main))
        ),
        "\\documentclass{article}\n\\begin{document}\n\\import{chapters/}{two}\n\\loadglsentries{chapters/two}\n\\end{document}\n"
    );
    assert_eq!(
        apply_edits(
            child_text,
            &file_rename_text_edits(&edit, &path_to_file_uri(&old))
        ),
        child_text
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_prepare_requires_supported_literal_target_and_client() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    std::fs::write(dir.path().join("foo.tex"), "").unwrap();
    let source = "\\input{ foo }\n\\input{\\foo}\n\\input{missing}\n\\includegraphics{foo.tex}\n";
    std::fs::write(&main, source).unwrap();
    let uri = path_to_file_uri(&main);
    let (client, thread) = start_file_rename_server(dir.path(), false);
    did_open(&client, &uri, 1, source);
    for (line, column) in [
        (0, 1),
        (0, 6),
        (0, 7),
        (0, 11),
        (0, 12),
        (1, 8),
        (2, 8),
        (3, 18),
    ] {
        assert!(
            prepare_rename(
                &client,
                100 + line as i32 * 20 + column as i32,
                &uri,
                Position::new(line, column)
            )
            .is_null(),
            "{line}:{column}"
        );
    }
    assert_eq!(
        prepare_rename(&client, 199, &uri, Position::new(0, 9))["placeholder"],
        "foo"
    );
    shutdown(&client, thread);
    let (client, thread) = start_server(None);
    did_open(&client, &uri, 1, source);
    assert!(prepare_rename(&client, 2, &uri, Position::new(0, 9)).is_null());
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_unicode_ranges_and_document_versions() {
    for utf8 in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("main.tex");
        let source = "😀\\input{röle}\n";
        std::fs::write(&main, source).unwrap();
        std::fs::write(dir.path().join("röle.tex"), "").unwrap();
        let (client, thread) =
            start_file_rename_server_with_encoding(dir.path(), false, true, utf8);
        let uri = path_to_file_uri(&main);
        did_open(&client, &uri, 42, source);
        let start = if utf8 { 11 } else { 9 };
        let edit = file_rename_request(
            &client,
            "textDocument/rename",
            serde_json::json!({
                "textDocument":{"uri":uri}, "position":{"line":0,"character":start+1}, "newName":"suite"
            }),
        );
        let text_edit = &edit["documentChanges"][0];
        assert_eq!(text_edit["textDocument"]["version"], 42);
        assert_eq!(text_edit["edits"][0]["range"]["start"]["character"], start);
        assert_eq!(
            text_edit["edits"][0]["range"]["end"]["character"],
            start + if utf8 { 5 } else { 4 }
        );
        assert_eq!(text_edit["edits"][0]["newText"], "suite");
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_rejects_conflicts_and_invalid_paths() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    std::fs::write(&main, "\\input{foo}\n").unwrap();
    std::fs::write(dir.path().join("foo.tex"), "").unwrap();
    std::fs::write(dir.path().join("taken.tex"), "keep").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), false);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, "\\input{foo}\n");
    let unsaved = path_to_file_uri(&dir.path().join("unsaved.tex"));
    did_open(&client, &unsaved, 1, "keep unsaved");
    for name in [
        "taken",
        "unsaved",
        "../outside",
        "bad%name",
        "bar\"baz.tex",
        "\\macro",
        "foo.bib",
        "",
    ] {
        send_request(
            &client,
            200,
            "textDocument/rename",
            serde_json::json!({
                "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":name
            }),
        );
        loop {
            if let Message::Response(response) = recv(&client) {
                assert!(response.error().is_some(), "must reject {name:?}");
                break;
            }
        }
    }
    assert_eq!(
        std::fs::read_to_string(dir.path().join("taken.tex")).unwrap(),
        "keep"
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_notifications_preserve_overlays_and_tolerate_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let old_dir = dir.path().join("chapters");
    let new_dir = dir.path().join("parts");
    std::fs::create_dir(&old_dir).unwrap();
    let old = old_dir.join("one.tex");
    let new = new_dir.join("one.tex");
    let main = dir.path().join("main.tex");
    let source = "\\input{chapters/one}\n\\ref{live}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&old, "\\label{disk}\n").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let uri = path_to_file_uri(&main);
    let old_uri = path_to_file_uri(&old);
    let new_uri = path_to_file_uri(&new);
    did_open(&client, &uri, 1, source);
    did_open(&client, &old_uri, 2, "\\label{live}\n");
    let params = serde_json::json!({"files":[{"oldUri":path_to_file_uri(&old_dir),"newUri":path_to_file_uri(&new_dir)}]});
    let edit = file_rename_request(&client, "workspace/willRenameFiles", params.clone());
    let updated = apply_edits(source, &file_rename_text_edits(&edit, &uri));
    did_change_full(&client, &uri, 2, &updated);
    std::fs::rename(&old_dir, &new_dir).unwrap();
    send_notification(&client, "workspace/didRenameFiles", params.clone());
    send_notification(&client, "workspace/didRenameFiles", params);
    send_notification(
        &client,
        "textDocument/didClose",
        serde_json::json!({"textDocument":{"uri":old_uri}}),
    );
    did_change_watched_files(
        &client,
        &[
            (old_uri, FileChangeType::DELETED),
            (new_uri.clone(), FileChangeType::CREATED),
        ],
    );
    let found = definition(&client, 202, &uri, Position::new(1, 6));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].uri, new_uri);
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_updates_all_include_forms_by_identity() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("other")).unwrap();
    std::fs::write(dir.path().join("other/foo.tex"), "").unwrap();
    std::fs::write(dir.path().join("foo.tex"), "").unwrap();
    std::fs::write(
        dir.path().join("badness.toml"),
        "exclude = [\"ignored.tex\"]\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("ignored.tex"), "\\input{foo}\n").unwrap();
    let main = dir.path().join("main.tex");
    let before = "\\input{foo}\n\\include{foo.tex}\n\\subfile{foo}\n\\subfileinclude{./foo}\n\\import{./}{foo}\n\\subimport{./}{foo}\n\\loadglsentries{foo}\n\\documentclass[foo.tex]{subfiles}\n";
    let untouched =
        "\\input{other/foo}\n% \\input{foo}\n\\begin{verbatim}\n\\input{foo}\n\\end{verbatim}\n";
    let source = format!("{before}{untouched}");
    std::fs::write(&main, &source).unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), false);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, &source);
    let edit = file_rename_request(
        &client,
        "textDocument/rename",
        serde_json::json!({
            "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":"bar"
        }),
    );
    let expected = "\\input{bar}\n\\include{bar.tex}\n\\subfile{bar}\n\\subfileinclude{bar}\n\\import{./}{bar}\n\\subimport{./}{bar}\n\\loadglsentries{bar}\n\\documentclass[bar.tex]{subfiles}\n";
    assert_eq!(
        apply_edits(&source, &file_rename_text_edits(&edit, &uri)),
        format!("{expected}{untouched}")
    );
    assert!(
        file_rename_text_edits(&edit, &path_to_file_uri(&dir.path().join("ignored.tex")))
            .is_empty()
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_batch_updates_reciprocal_references() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.tex");
    let b = dir.path().join("b.tex");
    std::fs::write(&a, "\\input{b}\n").unwrap();
    std::fs::write(&b, "\\input{a.tex}\n").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let edit = file_rename_request(
        &client,
        "workspace/willRenameFiles",
        serde_json::json!({"files":[
            {"oldUri":path_to_file_uri(&a),"newUri":path_to_file_uri(&dir.path().join("first.tex"))},
            {"oldUri":path_to_file_uri(&b),"newUri":path_to_file_uri(&dir.path().join("second.tex"))}
        ]}),
    );
    assert_eq!(
        apply_edits(
            "\\input{b}\n",
            &file_rename_text_edits(&edit, &path_to_file_uri(&a))
        ),
        "\\input{second}\n"
    );
    assert_eq!(
        apply_edits(
            "\\input{a.tex}\n",
            &file_rename_text_edits(&edit, &path_to_file_uri(&b))
        ),
        "\\input{first.tex}\n"
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_declines_ambiguous_references_in_unchanged_children() {
    let dir = tempfile::tempdir().unwrap();
    let chapters = dir.path().join("chapters");
    std::fs::create_dir(&chapters).unwrap();
    let main = dir.path().join("main.tex");
    let child = chapters.join("one.tex");
    std::fs::write(&main, "\\input{chapters/one}\n").unwrap();
    std::fs::write(&child, "\\input{shared}\n").unwrap();
    std::fs::write(dir.path().join("shared.tex"), "compilation root").unwrap();
    std::fs::write(chapters.join("shared.tex"), "child directory").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let error = file_rename_error(
        &client,
        "workspace/willRenameFiles",
        serde_json::json!({"files":[{
            "oldUri":path_to_file_uri(&chapters.join("shared.tex")),
            "newUri":path_to_file_uri(&chapters.join("renamed.tex"))
        }]}),
    );
    assert!(error.message.contains("compilation"), "{error:?}");
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_checks_transitive_compilation_and_import_contexts() {
    for imported in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let chapters = dir.path().join("chapters");
        let nested = chapters.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        let main = if imported {
            "\\import{chapters/}{nested/one}\n"
        } else {
            "\\input{chapters/outer}\n"
        };
        std::fs::write(dir.path().join("main.tex"), main).unwrap();
        std::fs::write(chapters.join("outer.tex"), "\\input{chapters/nested/one}\n").unwrap();
        std::fs::write(nested.join("one.tex"), "\\input{shared}\n").unwrap();
        let compilation_dir = if imported { &chapters } else { dir.path() };
        std::fs::write(compilation_dir.join("shared.tex"), "included").unwrap();
        std::fs::write(nested.join("shared.tex"), "standalone").unwrap();
        let (client, thread) = start_file_rename_server(dir.path(), true);
        let error = file_rename_error(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":path_to_file_uri(&nested.join("shared.tex")),
                "newUri":path_to_file_uri(&nested.join("renamed.tex"))
            }]}),
        );
        assert!(error.message.contains("compilation"), "{error:?}");
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_rejects_moved_callers_with_transitive_relative_loads() {
    for cursor in [false, true] {
        for shadowed in [false, true] {
            let dir = absolute_file_rename_tempdir();
            let main = dir.path().join("main.tex");
            let child = dir.path().join("child.tex");
            let nested = dir.path().join("nested.tex");
            let sub = dir.path().join("sub");
            let absolute_input = |path: &std::path::Path| {
                format!("\\input{{{}}}\n", path.to_str().unwrap().replace('\\', "/"))
            };
            std::fs::write(&main, absolute_input(&child)).unwrap();
            std::fs::write(&child, absolute_input(&nested)).unwrap();
            std::fs::write(&nested, "\\input{leaf}\n").unwrap();
            std::fs::write(dir.path().join("leaf.tex"), "original").unwrap();
            if shadowed {
                std::fs::create_dir(&sub).unwrap();
                std::fs::write(sub.join("leaf.tex"), "different file").unwrap();
            }
            let caller = dir.path().join("caller.tex");
            std::fs::write(&caller, "\\input{main}\n").unwrap();
            let (client, thread) = start_file_rename_server(dir.path(), true);
            let error = if cursor {
                let uri = path_to_file_uri(&caller);
                did_open(&client, &uri, 1, "\\input{main}\n");
                file_rename_error(
                    &client,
                    "textDocument/rename",
                    serde_json::json!({
                        "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":"sub/main"
                    }),
                )
            } else {
                file_rename_error(
                    &client,
                    "workspace/willRenameFiles",
                    serde_json::json!({"files":[{
                        "oldUri":path_to_file_uri(&main), "newUri":path_to_file_uri(&sub.join("main.tex"))
                    }]}),
                )
            };
            assert!(error.message.contains("compilation"), "{error:?}");
            shutdown(&client, thread);
        }
    }
}

#[test]
fn lsp_file_rename_allows_moved_callers_with_transitive_absolute_loads() {
    let dir = absolute_file_rename_tempdir();
    let main = dir.path().join("main.tex");
    let child = dir.path().join("child.tex");
    let leaf = dir.path().join("leaf.tex");
    let absolute_input = |path: &std::path::Path| {
        format!("\\input{{{}}}\n", path.to_str().unwrap().replace('\\', "/"))
    };
    std::fs::write(&main, absolute_input(&child)).unwrap();
    std::fs::write(&child, absolute_input(&leaf)).unwrap();
    std::fs::write(&leaf, "text").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let edit = file_rename_request(
        &client,
        "workspace/willRenameFiles",
        serde_json::json!({"files":[{
            "oldUri":path_to_file_uri(&main),
            "newUri":path_to_file_uri(&dir.path().join("sub/main.tex"))
        }]}),
    );
    assert_eq!(edit, serde_json::json!({"changes":{}}));
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_checks_subfiles_parent_preamble_contexts() {
    for indirect in [false, true] {
        let dir = absolute_file_rename_tempdir();
        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let main = dir.path().join("main.tex");
        let source =
            "\\documentclass{article}\n\\input{foo}\n\\begin{document}\nParent.\n\\end{document}\n";
        let (reference_source, reference_text, line) = if indirect {
            let preamble = dir.path().join("preamble.tex");
            let argument = preamble.to_str().unwrap().replace('\\', "/");
            std::fs::write(&main, source.replace("{foo}", &format!("{{{argument}}}"))).unwrap();
            std::fs::write(&preamble, "\\input{foo}\n").unwrap();
            (preamble, "\\input{foo}\n", 0)
        } else {
            std::fs::write(&main, source).unwrap();
            (main, source, 1)
        };
        std::fs::write(
            sub.join("child.tex"),
            "\\documentclass[../main.tex]{subfiles}\n\\begin{document}\nChild.\n\\end{document}\n",
        )
        .unwrap();
        let old = dir.path().join("foo.tex");
        std::fs::write(&old, "root").unwrap();
        std::fs::write(sub.join("foo.tex"), "child").unwrap();
        let (client, thread) = start_file_rename_server(dir.path(), true);
        let error = file_rename_error(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":path_to_file_uri(&old),
                "newUri":path_to_file_uri(&dir.path().join("bar.tex"))
            }]}),
        );
        assert!(error.message.contains("compilation"), "{error:?}");
        let uri = path_to_file_uri(&reference_source);
        did_open(&client, &uri, 1, reference_text);
        assert!(prepare_rename(&client, 201, &uri, Position::new(line, 8)).is_null());
        assert!(
            file_rename_request(
                &client,
                "textDocument/rename",
                serde_json::json!({
                    "textDocument":{"uri":uri}, "position":{"line":line,"character":8}, "newName":"bar"
                }),
            )
            .is_null()
        );
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_excludes_parent_body_from_subfiles_contexts() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    let main = dir.path().join("main.tex");
    let source = "\\documentclass{article}\n\\begin{document}\n\\input{foo}\n\\end{document}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(
        sub.join("child.tex"),
        "\\documentclass[../main.tex]{subfiles}\n\\begin{document}\nChild.\n\\end{document}\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("foo.tex"), "root").unwrap();
    std::fs::write(sub.join("foo.tex"), "child").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    assert_eq!(
        prepare_rename(&client, 201, &uri, Position::new(2, 8))["placeholder"],
        "foo"
    );
    let edit = file_rename_request(
        &client,
        "textDocument/rename",
        serde_json::json!({
            "textDocument":{"uri":uri}, "position":{"line":2,"character":8}, "newName":"bar"
        }),
    );
    assert_eq!(
        apply_edits(source, &file_rename_text_edits(&edit, &uri)),
        source.replace("{foo}", "{bar}")
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_cursor_declines_ambiguous_compilation_and_import_bases() {
    for inclusion in ["\\input{chapters/one}\n", "\\import{./}{chapters/one}\n"] {
        let dir = tempfile::tempdir().unwrap();
        let chapters = dir.path().join("chapters");
        std::fs::create_dir(&chapters).unwrap();
        std::fs::write(dir.path().join("main.tex"), inclusion).unwrap();
        let child = chapters.join("one.tex");
        let source = "\\input{shared}\n";
        std::fs::write(&child, source).unwrap();
        std::fs::write(dir.path().join("shared.tex"), "root").unwrap();
        std::fs::write(chapters.join("shared.tex"), "child").unwrap();
        let (client, thread) = start_file_rename_server(dir.path(), true);
        let uri = path_to_file_uri(&child);
        did_open(&client, &uri, 1, source);
        assert!(prepare_rename(&client, 2, &uri, Position::new(0, 8)).is_null());
        assert!(
            file_rename_request(
                &client,
                "textDocument/rename",
                serde_json::json!({
                    "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":"renamed"
                }),
            )
            .is_null()
        );
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_uses_nested_project_exclusions() {
    for cursor in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        std::fs::create_dir(&docs).unwrap();
        std::fs::write(docs.join("badness.toml"), "exclude = ['ignored.tex']\n").unwrap();
        let main = docs.join("main.tex");
        let ignored = docs.join("ignored.tex");
        let source = "\\input{foo}\n";
        std::fs::write(&main, source).unwrap();
        std::fs::write(&ignored, source).unwrap();
        let old = docs.join("foo.tex");
        std::fs::write(&old, "text").unwrap();
        let (client, thread) = start_file_rename_server(dir.path(), true);
        let uri = path_to_file_uri(&main);
        let edit = if cursor {
            did_open(&client, &uri, 1, source);
            file_rename_request(
                &client,
                "textDocument/rename",
                serde_json::json!({
                    "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":"bar"
                }),
            )
        } else {
            file_rename_request(
                &client,
                "workspace/willRenameFiles",
                serde_json::json!({"files":[{
                    "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&docs.join("bar.tex"))
                }]}),
            )
        };
        assert_eq!(
            apply_edits(source, &file_rename_text_edits(&edit, &uri)),
            "\\input{bar}\n"
        );
        assert!(file_rename_text_edits(&edit, &path_to_file_uri(&ignored)).is_empty());
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_honors_exclusions_outside_the_anchor_project() {
    for cursor in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        let vendor = docs.join("vendor");
        std::fs::create_dir_all(&vendor).unwrap();
        std::fs::write(
            dir.path().join("badness.toml"),
            "exclude = ['root-only.tex']\n",
        )
        .unwrap();
        std::fs::write(
            docs.join("badness.toml"),
            "exclude = ['/ignored.tex', 'vendor/']\n",
        )
        .unwrap();
        let old = dir.path().join("foo.tex");
        let main = dir.path().join("main.tex");
        let source = "\\input{foo}\n";
        std::fs::write(&old, "text").unwrap();
        std::fs::write(&main, source).unwrap();
        std::fs::write(dir.path().join("ignored.tex"), source).unwrap();
        std::fs::write(dir.path().join("root-only.tex"), source).unwrap();
        let nested_source = "\\input{../foo}\n";
        std::fs::write(docs.join("main.tex"), nested_source).unwrap();
        std::fs::write(docs.join("root-only.tex"), nested_source).unwrap();
        std::fs::write(docs.join("ignored.tex"), nested_source).unwrap();
        std::fs::write(vendor.join("example.tex"), "\\input{../../foo}\n").unwrap();
        let (client, thread) = start_file_rename_server(dir.path(), true);
        if cursor {
            did_open(
                &client,
                &path_to_file_uri(&docs.join("ignored.tex")),
                1,
                nested_source,
            );
            let _ = recv_diagnostics(&client);
            did_open(
                &client,
                &path_to_file_uri(&vendor.join("example.tex")),
                1,
                "\\input{../../foo}\n",
            );
            let _ = recv_diagnostics(&client);
        }
        let uri = path_to_file_uri(&main);
        let edit = if cursor {
            did_open(&client, &uri, 1, source);
            file_rename_request(
                &client,
                "textDocument/rename",
                serde_json::json!({
                    "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":"bar"
                }),
            )
        } else {
            file_rename_request(
                &client,
                "workspace/willRenameFiles",
                serde_json::json!({"files":[{
                    "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&dir.path().join("bar.tex"))
                }]}),
            )
        };
        for path in [&main, &dir.path().join("ignored.tex")] {
            assert_eq!(
                apply_edits(
                    source,
                    &file_rename_text_edits(&edit, &path_to_file_uri(path))
                ),
                "\\input{bar}\n"
            );
        }
        for path in [docs.join("main.tex"), docs.join("root-only.tex")] {
            assert_eq!(
                apply_edits(
                    nested_source,
                    &file_rename_text_edits(&edit, &path_to_file_uri(&path))
                ),
                "\\input{../bar}\n"
            );
        }
        for path in [
            dir.path().join("root-only.tex"),
            docs.join("ignored.tex"),
            vendor.join("example.tex"),
        ] {
            assert!(
                file_rename_text_edits(&edit, &path_to_file_uri(&path)).is_empty(),
                "excluded source was edited: {}",
                path.display()
            );
        }
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_uses_each_referring_projects_declarations() {
    for nested in [false, true] {
        for anchor_declares in [false, true] {
            for cursor in [false, true] {
                let dir = absolute_file_rename_tempdir();
                let a = dir.path().join("a");
                let b = dir.path().join("b");
                std::fs::create_dir(&a).unwrap();
                std::fs::create_dir(&b).unwrap();
                let declaring = if anchor_declares { &a } else { &b };
                std::fs::write(
                    declaring.join("badness.toml"),
                    "[environments.mycode]\nlike = 'lstlisting'\n",
                )
                .unwrap();
                let old = a.join("foo.tex");
                let new = a.join("bar.tex");
                std::fs::write(&old, "text").unwrap();
                let main = a.join("main.tex");
                std::fs::write(&main, "\\input{foo}\n").unwrap();
                let other = b.join("main.tex");
                let argument = old.to_str().unwrap().replace('\\', "/");
                let source = format!("\\begin{{mycode}}\n\\input{{{argument}}}\n\\end{{mycode}}\n");
                std::fs::write(&other, &source).unwrap();
                let roots = if nested {
                    vec![dir.path()]
                } else {
                    vec![a.as_path(), b.as_path()]
                };
                let (client, thread) =
                    start_file_rename_server_in_workspaces(&roots, true, false, false);
                let uri = path_to_file_uri(&main);
                let other_uri = path_to_file_uri(&other);
                if cursor {
                    did_open(&client, &other_uri, 1, &source);
                    let _ = recv_diagnostics(&client);
                    did_open(&client, &uri, 1, "\\input{foo}\n");
                    let _ = recv_diagnostics(&client);
                }
                let edit = if cursor {
                    file_rename_request(
                        &client,
                        "textDocument/rename",
                        serde_json::json!({
                            "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":"bar"
                        }),
                    )
                } else {
                    file_rename_request(
                        &client,
                        "workspace/willRenameFiles",
                        serde_json::json!({"files":[{
                            "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&new)
                        }]}),
                    )
                };
                assert_eq!(
                    apply_edits("\\input{foo}\n", &file_rename_text_edits(&edit, &uri)),
                    "\\input{bar}\n"
                );
                let expected = if anchor_declares {
                    source.replace(&argument, &new.to_str().unwrap().replace('\\', "/"))
                } else {
                    source.clone()
                };
                assert_eq!(
                    apply_edits(&source, &file_rename_text_edits(&edit, &other_uri)),
                    expected,
                    "nested={nested}, anchor_declares={anchor_declares}, cursor={cursor}"
                );
                shutdown(&client, thread);
            }
        }
    }
}

#[test]
fn lsp_file_rename_folder_uses_its_own_declarations() {
    for absolute in [false, true] {
        let dir = absolute_file_rename_tempdir();
        let docs = dir.path().join("docs");
        std::fs::create_dir(&docs).unwrap();
        std::fs::write(
            docs.join("badness.toml"),
            "[environments.mycode]\nlike = 'lstlisting'\n",
        )
        .unwrap();
        let main = dir.path().join("main.tex");
        let source = "\\input{docs/foo}\n";
        std::fs::write(&main, source).unwrap();
        let target = docs.join("foo.tex");
        let argument = if absolute {
            target.to_str().unwrap().replace('\\', "/")
        } else {
            "foo".to_owned()
        };
        let protected = format!("\\begin{{mycode}}\n\\input{{{argument}}}\n\\end{{mycode}}\n");
        std::fs::write(&target, &protected).unwrap();
        let (client, thread) = start_file_rename_server(dir.path(), true);
        let edit = file_rename_request(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":path_to_file_uri(&docs), "newUri":path_to_file_uri(&dir.path().join("renamed"))
            }]}),
        );
        assert_eq!(
            apply_edits(
                source,
                &file_rename_text_edits(&edit, &path_to_file_uri(&main))
            ),
            "\\input{renamed/foo}\n"
        );
        assert!(file_rename_text_edits(&edit, &path_to_file_uri(&target)).is_empty());
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_rejects_unproved_compilation_bases() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let child = dir.path().join("child.tex");
    let source = "\\input{child}\n\\include{child}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&child, "disk text").unwrap();
    std::fs::write(dir.path().join("shared.tex"), "shared").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let uri = path_to_file_uri(&main);
    let child_uri = path_to_file_uri(&child);
    did_open(&client, &uri, 1, source);
    for (version, content) in ["\\input{shared}\n", "\\input{not-discovered}\n"]
        .into_iter()
        .enumerate()
    {
        if version == 0 {
            did_open(&client, &child_uri, 1, content);
        } else {
            did_change_full(&client, &child_uri, version as i32 + 1, content);
        }
        let error = file_rename_error(
            &client,
            "textDocument/rename",
            serde_json::json!({
                "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":"sub/child"
            }),
        );
        assert!(error.message.contains("relative"), "{error:?}");
        let error = file_rename_error(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":child_uri, "newUri":path_to_file_uri(&dir.path().join("sub/child.tex"))
            }]}),
        );
        assert!(error.message.contains("relative"), "{error:?}");
    }
    assert!(child.exists());
    let chapter_dir = dir.path().join("chapters");
    std::fs::create_dir(&chapter_dir).unwrap();
    std::fs::write(chapter_dir.join("one.tex"), "\\input{../shared}\n").unwrap();
    let error = file_rename_error(
        &client,
        "workspace/willRenameFiles",
        serde_json::json!({"files":[{
            "oldUri":path_to_file_uri(&chapter_dir), "newUri":path_to_file_uri(&dir.path().join("new/chapters"))
        }]}),
    );
    assert!(error.message.contains("relative"), "{error:?}");
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_preserves_nested_import_context() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("chapters/nested")).unwrap();
    let main = dir.path().join("main.tex");
    let child = dir.path().join("chapters/nested/one.tex");
    let source = "\\import{chapters/}{nested/one}\n\\subimport{chapters/}{nested/one.tex}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&child, "\\input{shared}\n").unwrap();
    std::fs::write(dir.path().join("chapters/shared.tex"), "shared").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), false);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    let edit = file_rename_request(
        &client,
        "textDocument/rename",
        serde_json::json!({
            "textDocument":{"uri":uri}, "position":{"line":0,"character":23}, "newName":"nested/two"
        }),
    );
    assert_eq!(
        apply_edits(source, &file_rename_text_edits(&edit, &uri)),
        "\\import{chapters/}{nested/two}\n\\subimport{chapters/}{nested/two.tex}\n"
    );
    assert!(file_rename_text_edits(&edit, &path_to_file_uri(&child)).is_empty());
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_allows_empty_import_directories() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let old = dir.path().join("foo.tex");
    let source = "\\import{}{foo}\n\\subimport{}{foo.tex}\n\\import{}{}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&old, "text").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let uri = path_to_file_uri(&main);
    for cursor in [false, true] {
        let edit = if cursor {
            did_open(&client, &uri, 1, source);
            assert_eq!(
                prepare_rename(&client, 201, &uri, Position::new(0, 11))["placeholder"],
                "foo"
            );
            file_rename_request(
                &client,
                "textDocument/rename",
                serde_json::json!({
                    "textDocument":{"uri":uri}, "position":{"line":0,"character":11}, "newName":"bar"
                }),
            )
        } else {
            file_rename_request(
                &client,
                "workspace/willRenameFiles",
                serde_json::json!({"files":[{
                    "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&dir.path().join("bar.tex"))
                }]}),
            )
        };
        assert_eq!(
            apply_edits(source, &file_rename_text_edits(&edit, &uri)),
            "\\import{}{bar}\n\\subimport{}{bar.tex}\n\\import{}{}\n"
        );
    }
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_updates_includeonly_lists() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let source = "\\includeonly{ other , foo ,foo.tex}\n\\include{foo}\n% \\includeonly{foo}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(dir.path().join("foo.tex"), "chapter").unwrap();
    std::fs::write(dir.path().join("other.tex"), "other chapter").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), false);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    let edit = file_rename_request(
        &client,
        "textDocument/rename",
        serde_json::json!({
            "textDocument":{"uri":uri}, "position":{"line":1,"character":10}, "newName":"bar"
        }),
    );
    assert_eq!(
        apply_edits(source, &file_rename_text_edits(&edit, &uri)),
        "\\includeonly{ other , bar ,bar.tex}\n\\include{bar}\n% \\includeonly{foo}\n"
    );
    shutdown(&client, thread);
}

#[cfg(unix)]
#[test]
fn lsp_file_rename_aborts_when_workspace_discovery_fails() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let old = dir.path().join("foo.tex");
    let source = "\\input{foo}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(dir.path().join("other.tex"), source).unwrap();
    std::fs::write(&old, "chapter").unwrap();
    let unreadable = dir.path().join("unreadable");
    std::fs::create_dir(&unreadable).unwrap();
    let permissions = std::fs::metadata(&unreadable).unwrap().permissions();
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&unreadable).is_ok() {
        // Privileged users can bypass the permission failure this test needs.
        std::fs::set_permissions(&unreadable, permissions).unwrap();
        return;
    }
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    let mut responses = Vec::new();
    for (method, params) in [
        (
            "textDocument/rename",
            serde_json::json!({
                "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":"bar"
            }),
        ),
        (
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&dir.path().join("bar.tex"))
            }]}),
        ),
    ] {
        send_request(&client, 200, method, params);
        loop {
            if let Message::Response(response) = recv(&client) {
                assert_eq!(response.id, RequestId::from(200));
                responses.push(response);
                break;
            }
        }
    }
    std::fs::set_permissions(&unreadable, permissions).unwrap();
    shutdown(&client, thread);
    for response in responses {
        let error = response
            .error()
            .expect("incomplete discovery must abort the rename");
        assert_eq!(error.code, -32803);
        assert!(error.message.contains("unreadable"), "{error:?}");
    }
}

#[test]
fn lsp_file_rename_aborts_when_source_is_not_utf8() {
    for cached in [false, true] {
        for moved_source in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let main = dir.path().join("main.tex");
            let old = dir.path().join("foo.tex");
            let other = dir.path().join("other.tex");
            let source = "\\input{foo}\n";
            std::fs::write(&main, source).unwrap();
            std::fs::write(&old, "chapter").unwrap();
            std::fs::write(&other, "cached text without references").unwrap();
            let (client, thread) = start_file_rename_server(dir.path(), true);
            let uri = path_to_file_uri(&main);
            did_open(&client, &uri, 1, source);
            let (target, destination) = if moved_source {
                (&other, dir.path().join("nested/other.tex"))
            } else {
                (&old, dir.path().join("bar.tex"))
            };
            let params = serde_json::json!({"files":[{
                "oldUri":path_to_file_uri(target), "newUri":path_to_file_uri(&destination)
            }]});
            if cached {
                file_rename_request(&client, "workspace/willRenameFiles", params.clone());
            }
            let mut invalid = source.as_bytes().to_vec();
            invalid.push(0xff);
            std::fs::write(&other, invalid).unwrap();
            for (method, params) in [
                ("workspace/willRenameFiles", params),
                (
                    "textDocument/rename",
                    serde_json::json!({
                        "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":"bar"
                    }),
                ),
            ] {
                let error = file_rename_error(&client, method, params);
                assert_eq!(error.code, -32803);
                assert!(error.message.contains("other.tex"), "{error:?}");
            }
            shutdown(&client, thread);
        }
    }
}

#[cfg(unix)]
#[test]
fn lsp_file_rename_aborts_when_source_is_unreadable() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let old = dir.path().join("foo.tex");
    let other = dir.path().join("other.tex");
    let source = "\\input{foo}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&old, "chapter").unwrap();
    std::fs::write(&other, source).unwrap();
    let permissions = std::fs::metadata(&other).unwrap().permissions();
    std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_to_string(&other).is_ok() {
        // Privileged users can bypass the permission failure this test needs.
        std::fs::set_permissions(&other, permissions).unwrap();
        return;
    }
    let (client, thread) = start_file_rename_server(dir.path(), true);
    send_request(
        &client,
        200,
        "workspace/willRenameFiles",
        serde_json::json!({"files":[{
            "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&dir.path().join("bar.tex"))
        }]}),
    );
    let response = loop {
        if let Message::Response(response) = recv(&client) {
            assert_eq!(response.id, RequestId::from(200));
            break response;
        }
    };
    std::fs::set_permissions(&other, permissions).unwrap();
    shutdown(&client, thread);
    let error = response
        .error()
        .expect("an unreadable source must abort the rename");
    assert_eq!(error.code, -32803);
    assert!(error.message.contains("other.tex"), "{error:?}");
}

#[test]
fn lsp_file_rename_allows_unreadable_disk_text_with_an_overlay_or_exclusion() {
    for excluded in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("main.tex");
        let old = dir.path().join("foo.tex");
        let other = dir.path().join("other.tex");
        let source = "\\input{foo}\n";
        std::fs::write(&main, source).unwrap();
        std::fs::write(&old, "chapter").unwrap();
        std::fs::write(&other, [0xff]).unwrap();
        if excluded {
            std::fs::write(
                dir.path().join("badness.toml"),
                "exclude = ['/other.tex']\n",
            )
            .unwrap();
        }
        let (client, thread) = start_file_rename_server(dir.path(), true);
        let other_uri = path_to_file_uri(&other);
        if !excluded {
            did_open(&client, &other_uri, 1, source);
        }
        let edit = file_rename_request(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&dir.path().join("bar.tex"))
            }]}),
        );
        assert_eq!(
            apply_edits(
                source,
                &file_rename_text_edits(&edit, &path_to_file_uri(&main))
            ),
            "\\input{bar}\n"
        );
        assert_eq!(
            apply_edits(source, &file_rename_text_edits(&edit, &other_uri)),
            if excluded { source } else { "\\input{bar}\n" }
        );
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_preserves_includeonly_membership() {
    for (only, include) in [
        ("./foo", "foo"),
        ("foo", "./foo"),
        ("bar", "foo"),
        ("bar.tex", "foo"),
    ] {
        for separate_file in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let main = dir.path().join("main.tex");
            let source = format!("\\include{{{include}}}\n");
            let selection = format!("\\includeonly{{{only}}}\n");
            let source = if separate_file {
                std::fs::write(dir.path().join("selection.tex"), selection).unwrap();
                format!("{source}\\input{{selection}}\n")
            } else {
                format!("{source}{selection}")
            };
            std::fs::write(&main, &source).unwrap();
            let old = dir.path().join("foo.tex");
            std::fs::write(&old, "chapter").unwrap();
            let (client, thread) = start_file_rename_server(dir.path(), true);
            let uri = path_to_file_uri(&main);
            did_open(&client, &uri, 1, &source);
            for (method, params) in [
                (
                    "textDocument/rename",
                    serde_json::json!({
                        "textDocument":{"uri":uri}, "position":{"line":0,"character":10}, "newName":"bar"
                    }),
                ),
                (
                    "workspace/willRenameFiles",
                    serde_json::json!({"files":[{
                        "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&dir.path().join("bar.tex"))
                    }]}),
                ),
            ] {
                let error = file_rename_error(&client, method, params);
                assert!(error.message.contains("includeonly"), "{error:?}");
            }
            shutdown(&client, thread);
        }
    }
}

#[test]
fn lsp_file_rename_allows_matching_includeonly_spellings_across_files() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let selection = dir.path().join("selection.tex");
    let source = "\\input{selection}\n\\include{./foo}\n";
    let selection_text = "\\includeonly{./foo.tex}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&selection, selection_text).unwrap();
    std::fs::write(dir.path().join("foo.tex"), "chapter").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    let edit = file_rename_request(
        &client,
        "textDocument/rename",
        serde_json::json!({
            "textDocument":{"uri":uri}, "position":{"line":1,"character":12}, "newName":"bar"
        }),
    );
    assert_eq!(
        apply_edits(source, &file_rename_text_edits(&edit, &uri)),
        "\\input{selection}\n\\include{bar}\n"
    );
    assert_eq!(
        apply_edits(
            selection_text,
            &file_rename_text_edits(&edit, &path_to_file_uri(&selection))
        ),
        "\\includeonly{bar.tex}\n"
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_rejects_input_suffix_shadows() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let old = dir.path().join("foo.dtx");
    let new = dir.path().join("bar.dtx");
    std::fs::write(&main, "\\input{foo.dtx}\n").unwrap();
    std::fs::write(&old, "source").unwrap();
    std::fs::write(dir.path().join("bar.dtx.tex"), "shadow").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let error = file_rename_error(
        &client,
        "workspace/willRenameFiles",
        serde_json::json!({"files":[{
            "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&new)
        }]}),
    );
    assert_eq!(error.code, -32803);
    assert!(error.message.contains("preserve the target"));
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_uses_input_suffix_lookup() {
    for (name, filename, replacement) in [
        ("foo.dtx", "foo.dtx.tex", "bar"),
        ("foo.tex", "foo.tex", "bar.tex"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("main.tex");
        let old = dir.path().join(filename);
        let new = dir.path().join("bar.tex");
        let source = format!("\\input{{{name}}}\n");
        std::fs::write(&main, &source).unwrap();
        std::fs::write(dir.path().join(name), "literal").unwrap();
        std::fs::write(dir.path().join(format!("{name}.tex")), "suffixed").unwrap();
        std::fs::write(dir.path().join("bar.tex.tex"), "shadow").unwrap();
        let (client, thread) = start_file_rename_server(dir.path(), true);
        let edit = file_rename_request(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&new)
            }]}),
        );
        assert_eq!(
            apply_edits(
                &source,
                &file_rename_text_edits(&edit, &path_to_file_uri(&main))
            ),
            format!("\\input{{{replacement}}}\n"),
            "{name}"
        );
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_uses_bibliography_suffix_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let old = dir.path().join("refs");
    let new = dir.path().join("renamed");
    let source = "\\bibliography{refs/db.v1,refs/db.bib,refs/db.bib.bib}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::create_dir(&old).unwrap();
    for name in ["db.v1.bib", "db.bib", "db.bib.bib"] {
        std::fs::write(old.join(name), "").unwrap();
    }
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let edit = file_rename_request(
        &client,
        "workspace/willRenameFiles",
        serde_json::json!({"files":[{
            "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&new)
        }]}),
    );
    assert_eq!(
        apply_edits(
            source,
            &file_rename_text_edits(&edit, &path_to_file_uri(&main))
        ),
        "\\bibliography{renamed/db.v1,renamed/db.bib,renamed/db.bib.bib}\n"
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_uses_include_loader_extensions() {
    for command in ["include", "includeonly", "subfileinclude"] {
        for name in ["foo.sty", "foo", "foo.tex", "foo.tex.tex"] {
            let dir = tempfile::tempdir().unwrap();
            let main = dir.path().join("main.tex");
            let filename = format!("{}.tex", name.strip_suffix(".tex").unwrap_or(name));
            let old = dir.path().join(&filename);
            let new = dir.path().join("bar.sty.tex");
            let source = format!("\\{command}{{{name}}}\n\\input{{{filename}}}\n");
            std::fs::write(&main, &source).unwrap();
            std::fs::write(dir.path().join(name), "shadow").unwrap();
            std::fs::write(&old, "source").unwrap();
            let (client, thread) = start_file_rename_server(dir.path(), true);
            let uri = path_to_file_uri(&main);

            if name == "foo.sty" {
                let edit = file_rename_request(
                    &client,
                    "workspace/willRenameFiles",
                    serde_json::json!({"files":[{
                        "oldUri":path_to_file_uri(&dir.path().join(name)),
                        "newUri":path_to_file_uri(&dir.path().join("bar.sty"))
                    }]}),
                );
                assert!(file_rename_text_edits(&edit, &uri).is_empty(), "{command}");
            }

            let edit = file_rename_request(
                &client,
                "workspace/willRenameFiles",
                serde_json::json!({"files":[{
                    "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&new)
                }]}),
            );
            let replacement = if name.ends_with(".tex") {
                "bar.sty.tex"
            } else {
                "bar.sty"
            };
            assert_eq!(
                apply_edits(&source, &file_rename_text_edits(&edit, &uri)),
                format!("\\{command}{{{replacement}}}\n\\input{{bar.sty.tex}}\n"),
                "{command}: moving {filename}"
            );
            shutdown(&client, thread);
        }
    }
}

#[test]
fn lsp_file_rename_retains_repeated_tex_suffix() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let old = dir.path().join("foo.sty.tex");
    let new = dir.path().join("bar.tex.tex");
    let source = "\\includeonly{foo.sty}\n\\include{foo.sty}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&old, "source").unwrap();
    std::fs::write(dir.path().join("foo.sty"), "shadow").unwrap();
    std::fs::write(dir.path().join("bar.tex"), "shadow").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    let edit = file_rename_request(
        &client,
        "textDocument/rename",
        serde_json::json!({
            "textDocument":{"uri":uri}, "position":{"line":1,"character":10},
            "newName":"bar.tex.tex"
        }),
    );
    assert_eq!(
        apply_edits(source, &file_rename_text_edits(&edit, &uri)),
        "\\includeonly{bar.tex.tex}\n\\include{bar.tex.tex}\n"
    );
    let movement = edit["documentChanges"].as_array().unwrap().last().unwrap();
    assert_eq!(movement["oldUri"], path_to_file_uri(&old).as_str());
    assert_eq!(movement["newUri"], path_to_file_uri(&new).as_str());
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_uses_package_and_class_loader_extensions() {
    for (command, extension) in [
        ("usepackage", "sty"),
        ("RequirePackage", "sty"),
        ("documentclass", "cls"),
        ("LoadClass", "cls"),
        ("LoadClassWithOptions", "cls"),
    ] {
        for name in [
            "local".to_owned(),
            "local.v1".into(),
            format!("local.{extension}"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let main = dir.path().join("main.tex");
            let filename = format!("{name}.{extension}");
            let old = dir.path().join(&filename);
            let new = dir.path().join(format!("local.v2.{extension}"));
            let source = format!("\\{command}{{{name}}}\n\\input{{{filename}}}\n");
            std::fs::write(&main, &source).unwrap();
            std::fs::write(&old, "source").unwrap();
            // A dotted argument still loads the suffixed file, even when the
            // literal argument also names an existing file.
            std::fs::write(dir.path().join(&name), "shadow").unwrap();
            let (client, thread) = start_file_rename_server(dir.path(), true);
            let edit = file_rename_request(
                &client,
                "workspace/willRenameFiles",
                serde_json::json!({"files":[{
                    "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&new)
                }]}),
            );
            assert_eq!(
                apply_edits(
                    &source,
                    &file_rename_text_edits(&edit, &path_to_file_uri(&main))
                ),
                format!("\\{command}{{local.v2}}\n\\input{{local.v2.{extension}}}\n"),
                "{command}: moving {filename}"
            );
            shutdown(&client, thread);
        }
    }
}

#[test]
fn lsp_file_rename_resolves_package_arguments_without_spaces() {
    for command in ["usepackage", "RequirePackage"] {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("main.tex");
        let source = format!("\\{command}{{lo cal,lo  cal}}\n");
        std::fs::write(&main, &source).unwrap();
        for name in ["local.sty", "lo cal.sty", "lo  cal.sty"] {
            std::fs::write(dir.path().join(name), "package").unwrap();
        }
        let (client, thread) = start_file_rename_server(dir.path(), true);
        for name in ["local.sty", "lo cal.sty", "lo  cal.sty"] {
            let edit = file_rename_request(
                &client,
                "workspace/willRenameFiles",
                serde_json::json!({"files":[{
                    "oldUri":format!("{}/{}", path_to_file_uri(dir.path()).as_str(), name.replace(' ', "%20")),
                    "newUri":path_to_file_uri(&dir.path().join("renamed.sty"))
                }]}),
            );
            let expected = if name == "local.sty" {
                format!("\\{command}{{renamed,renamed}}\n")
            } else {
                source.clone()
            };
            assert_eq!(
                apply_edits(
                    &source,
                    &file_rename_text_edits(&edit, &path_to_file_uri(&main))
                ),
                expected,
                "{command}: moving {name}"
            );
        }
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_resolves_bibliography_arguments_without_spaces() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let source = "\\bibliography{lo cal/re fs,lo  cal/re  fs}\n";
    std::fs::write(&main, source).unwrap();
    for directory in ["local", "lo cal", "lo  cal"] {
        std::fs::create_dir(dir.path().join(directory)).unwrap();
        for name in ["refs.bib", "re fs.bib", "re  fs.bib"] {
            std::fs::write(dir.path().join(directory).join(name), "").unwrap();
        }
    }
    let (client, thread) = start_file_rename_server(dir.path(), true);
    for directory in ["local", "lo cal", "lo  cal"] {
        let edit = file_rename_request(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":format!("{}/{}", path_to_file_uri(dir.path()).as_str(), directory.replace(' ', "%20")),
                "newUri":path_to_file_uri(&dir.path().join("renamed"))
            }]}),
        );
        let expected = if directory == "local" {
            "\\bibliography{renamed/refs,renamed/refs}\n"
        } else {
            source
        };
        assert_eq!(
            apply_edits(
                source,
                &file_rename_text_edits(&edit, &path_to_file_uri(&main))
            ),
            expected,
            "moving {directory}"
        );
    }
    shutdown(&client, thread);
}

#[cfg(unix)]
#[test]
fn lsp_file_rename_rejects_symlink_ancestors() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let old = dir.path().join("foo.tex");
    std::fs::write(&old, "local").unwrap();
    std::fs::write(outside.path().join("external.tex"), "external").unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("missing"), dir.path().join("broken")).unwrap();
    let source = "\\input{foo}\n\\input{link/external}\n";
    std::fs::write(&main, source).unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    for destination in ["link/bar", "link/missing/bar", "broken/bar"] {
        let error = file_rename_error(
            &client,
            "textDocument/rename",
            serde_json::json!({
                "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":destination
            }),
        );
        assert!(error.message.contains("symbolic link"), "{error:?}");
    }
    assert!(prepare_rename(&client, 201, &uri, Position::new(1, 14)).is_null());
    for (old, new) in [
        (old.clone(), dir.path().join("link/bar.tex")),
        (
            dir.path().join("link/external.tex"),
            dir.path().join("bar.tex"),
        ),
    ] {
        let error = file_rename_error(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&new)
            }]}),
        );
        assert!(error.message.contains("symbolic link"), "{error:?}");
    }
    assert!(old.exists());
    assert!(!outside.path().join("bar.tex").exists());
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_rejects_spaces_for_package_loads() {
    for command in ["usepackage", "RequirePackage"] {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("local.sty");
        std::fs::write(&old, "text").unwrap();
        std::fs::write(
            dir.path().join("main.tex"),
            format!("\\{command}{{local}}\n"),
        )
        .unwrap();
        let (client, thread) = start_file_rename_server(dir.path(), true);
        let error = file_rename_error(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":path_to_file_uri(&old),
                "newUri":path_to_file_uri(&old).as_str().replace("local.", "new%20name.")
            }]}),
        );
        assert!(error.message.contains(command), "{error:?}");
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_checks_spaces_against_the_loading_command() {
    for (command, name, accepts_spaces) in [
        ("bibliography", "refs.bib", false),
        ("addbibresource", "refs.bib", true),
        ("usepackage", "local.sty", false),
        ("documentclass", "local.cls", true),
        ("LoadClass", "local.cls", true),
        ("LoadClassWithOptions", "local.cls", true),
        ("input", "part.tex", true),
        ("includegraphics", "figure.pdf", true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("assets");
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join(name), "").unwrap();
        let main = dir.path().join("main.tex");
        let argument = if matches!(
            command,
            "usepackage" | "bibliography" | "documentclass" | "LoadClass" | "LoadClassWithOptions"
        ) {
            std::path::Path::new(name)
                .file_stem()
                .unwrap()
                .to_str()
                .unwrap()
        } else {
            name
        };
        let source = format!("\\{command}{{assets/{argument}}}\n");
        std::fs::write(&main, &source).unwrap();
        let (client, thread) = start_file_rename_server(dir.path(), true);
        let params = serde_json::json!({"files":[{
            "oldUri":path_to_file_uri(&old),
            "newUri":format!("{}/new%20assets", path_to_file_uri(dir.path()).as_str())
        }]});
        if accepts_spaces {
            let edit = file_rename_request(&client, "workspace/willRenameFiles", params);
            assert_eq!(
                apply_edits(
                    &source,
                    &file_rename_text_edits(&edit, &path_to_file_uri(&main))
                ),
                source.replace("assets/", "new assets/")
            );
        } else {
            let error = file_rename_error(&client, "workspace/willRenameFiles", params);
            assert!(error.message.contains(command), "{error:?}");
        }
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_matches_filesystem_casing() {
    for directory in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("main.tex");
        let (old, new, alternate, source, updated) = if directory {
            let old = dir.path().join("chapters");
            std::fs::create_dir(&old).unwrap();
            std::fs::write(old.join("intro.tex"), "text").unwrap();
            (
                old,
                dir.path().join("appendices"),
                dir.path().join("Chapters/intro.tex"),
                "\\input{Chapters/intro}\n",
                "\\input{appendices/intro}\n",
            )
        } else {
            let old = dir.path().join("chapter.tex");
            std::fs::write(&old, "text").unwrap();
            (
                old,
                dir.path().join("appendix.tex"),
                dir.path().join("Chapter.tex"),
                "\\input{Chapter}\n",
                "\\input{appendix}\n",
            )
        };
        let insensitive = alternate.is_file();
        if !insensitive {
            if directory {
                std::fs::create_dir(alternate.parent().unwrap()).unwrap();
            }
            std::fs::write(&alternate, "a distinct file").unwrap();
        }
        std::fs::write(&main, source).unwrap();
        let (client, thread) = start_file_rename_server(dir.path(), true);
        let edit = file_rename_request(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&new)
            }]}),
        );
        assert_eq!(
            apply_edits(
                source,
                &file_rename_text_edits(&edit, &path_to_file_uri(&main))
            ),
            if insensitive { updated } else { source },
            "directory={directory}, insensitive={insensitive}"
        );
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_rejects_pipe_prefixed_arguments() {
    for nested in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let docs = if nested {
            let docs = dir.path().join("docs");
            std::fs::create_dir(&docs).unwrap();
            docs
        } else {
            dir.path().to_path_buf()
        };
        let main = docs.join("main.tex");
        let old = docs.join("foo.tex");
        let source = "\\input{foo}\n";
        std::fs::write(&main, source).unwrap();
        std::fs::write(&old, "text").unwrap();
        let (client, thread) = start_file_rename_server(dir.path(), true);
        let uri = path_to_file_uri(&main);
        did_open(&client, &uri, 1, source);
        for new_name in ["|foo", "./|foo"] {
            let error = file_rename_error(
                &client,
                "textDocument/rename",
                serde_json::json!({
                    "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":new_name
                }),
            );
            assert!(error.message.contains("literal"), "{error:?}");
        }
        let error = file_rename_error(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":path_to_file_uri(&old),
                "newUri":path_to_file_uri(&old).as_str().replace("foo.tex", "%7Cfoo.tex")
            }]}),
        );
        assert!(error.message.contains("literal"), "{error:?}");
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_explorer_rejects_quoted_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("foo.tex");
    std::fs::write(&old, "text").unwrap();
    let old_uri = path_to_file_uri(&old);
    let new_uri = old_uri.as_str().replace("foo.tex", "bar%22baz.tex");
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let error = file_rename_error(
        &client,
        "workspace/willRenameFiles",
        serde_json::json!({"files":[{"oldUri":old_uri, "newUri":new_uri}]}),
    );
    assert!(error.message.contains("literal"), "{error:?}");
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_rejects_leading_spaces_in_generated_arguments() {
    for nested in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let docs = if nested {
            let docs = dir.path().join("docs");
            std::fs::create_dir(&docs).unwrap();
            docs
        } else {
            dir.path().to_path_buf()
        };
        let main = docs.join("main.tex");
        let old = docs.join("foo.tex");
        let source = "\\input{foo}\n";
        std::fs::write(&main, source).unwrap();
        std::fs::write(&old, "text").unwrap();
        let (client, thread) = start_file_rename_server(dir.path(), true);
        let uri = path_to_file_uri(&main);
        did_open(&client, &uri, 1, source);
        let error = file_rename_error(
            &client,
            "textDocument/rename",
            serde_json::json!({
                "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":"./ bar"
            }),
        );
        assert!(error.message.contains("literal"), "{error:?}");
        let error = file_rename_error(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":path_to_file_uri(&old),
                "newUri":path_to_file_uri(&old).as_str().replace("foo.tex", "%20bar.tex")
            }]}),
        );
        assert!(error.message.contains("literal"), "{error:?}");
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_file_rename_rejects_consecutive_spaces_in_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let old = dir.path().join("foo.tex");
    let source = "\\input{foo}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&old, "text").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    for name in ["new  name", "new  directory/name"] {
        let error = file_rename_error(
            &client,
            "textDocument/rename",
            serde_json::json!({
                "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":name
            }),
        );
        assert!(error.message.contains("literal"), "{error:?}");
        let error = file_rename_error(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":path_to_file_uri(&old),
                "newUri":path_to_file_uri(&old).as_str().replace("foo.tex", &format!("{}.tex", name.replace(' ', "%20")))
            }]}),
        );
        assert!(error.message.contains("literal"), "{error:?}");
    }
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_declines_consecutive_spaces_in_reference_identities() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let source = "\\input{old  name}\n\\import{old  directory/}{foo}\n";
    std::fs::write(&main, source).unwrap();
    for name in ["old name.tex", "old  name.tex"] {
        std::fs::write(dir.path().join(name), "text").unwrap();
    }
    for directory in ["old directory", "old  directory"] {
        let directory = dir.path().join(directory);
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(directory.join("foo.tex"), "text").unwrap();
    }
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    for (line, character, old) in [
        (0, 8, "old%20%20name.tex"),
        (1, 26, "old%20%20directory/foo.tex"),
    ] {
        assert!(prepare_rename(&client, 201, &uri, Position::new(line, character)).is_null());
        assert!(
            file_rename_request(
                &client,
                "textDocument/rename",
                serde_json::json!({
                    "textDocument":{"uri":uri}, "position":{"line":line,"character":character}, "newName":"bar"
                }),
            )
            .is_null()
        );
        let edit = file_rename_request(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":format!("{}/{old}", path_to_file_uri(dir.path()).as_str()),
                "newUri":path_to_file_uri(&dir.path().join("bar.tex"))
            }]}),
        );
        assert!(file_rename_text_edits(&edit, &uri).is_empty());
    }
    shutdown(&client, thread);
}

#[cfg(unix)]
#[test]
fn lsp_file_rename_checks_symlinks_before_parent_normalization() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::create_dir(outside.path().join("subdir")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("subdir"), dir.path().join("link")).unwrap();
    let old = dir.path().join("foo.tex");
    std::fs::write(&old, "local").unwrap();
    std::fs::write(outside.path().join("foo.tex"), "external").unwrap();
    let main = dir.path().join("main.tex");
    let source = "\\input{foo}\n\\input{link/../foo}\n\\import{link/../}{foo}\n";
    std::fs::write(&main, source).unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    for (line, character) in [(1, 10), (2, 19)] {
        assert!(prepare_rename(&client, 2, &uri, Position::new(line, character)).is_null());
        assert!(
            file_rename_request(
                &client,
                "textDocument/rename",
                serde_json::json!({
                    "textDocument":{"uri":uri}, "position":{"line":line,"character":character}, "newName":"bar"
                }),
            )
            .is_null()
        );
    }
    let error = file_rename_error(
        &client,
        "textDocument/rename",
        serde_json::json!({
            "textDocument":{"uri":uri}, "position":{"line":0,"character":8}, "newName":"link/../bar"
        }),
    );
    assert!(error.message.contains("symbolic link"), "{error:?}");
    for (old, new) in [
        (old.clone(), dir.path().join("link/../bar.tex")),
        (
            dir.path().join("link/../foo.tex"),
            dir.path().join("bar.tex"),
        ),
    ] {
        let error = file_rename_error(
            &client,
            "workspace/willRenameFiles",
            serde_json::json!({"files":[{
                "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&new)
            }]}),
        );
        assert!(error.message.contains("symbolic link"), "{error:?}");
    }
    let edit = file_rename_request(
        &client,
        "workspace/willRenameFiles",
        serde_json::json!({"files":[{
            "oldUri":path_to_file_uri(&old), "newUri":path_to_file_uri(&dir.path().join("bar.tex"))
        }]}),
    );
    assert_eq!(
        apply_edits(source, &file_rename_text_edits(&edit, &uri)),
        "\\input{bar}\n\\input{link/../foo}\n\\import{link/../}{foo}\n"
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_file_rename_close_before_notification_rediscovers_destination() {
    let dir = tempfile::tempdir().unwrap();
    for folder in ["docs", "old", "new"] {
        std::fs::create_dir(dir.path().join(folder)).unwrap();
    }
    let main = dir.path().join("docs/main.tex");
    let old = dir.path().join("old/child.tex");
    let new = dir.path().join("new/child.tex");
    let source = "\\input{../old/child}\n\\ref{sec:x}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&old, "\\label{sec:x}\n").unwrap();
    let (client, thread) = start_file_rename_server(dir.path(), true);
    let uri = path_to_file_uri(&main);
    let old_uri = path_to_file_uri(&old);
    did_open(&client, &uri, 1, source);
    did_open(&client, &old_uri, 1, "\\label{sec:x}\n");
    let params = serde_json::json!({"files":[{"oldUri":old_uri,"newUri":path_to_file_uri(&new)}]});
    let edit = file_rename_request(&client, "workspace/willRenameFiles", params.clone());
    did_change_full(
        &client,
        &uri,
        2,
        &apply_edits(source, &file_rename_text_edits(&edit, &uri)),
    );
    send_notification(
        &client,
        "textDocument/didClose",
        serde_json::json!({"textDocument":{"uri":old_uri}}),
    );
    std::fs::rename(&old, &new).unwrap();
    send_notification(&client, "workspace/didRenameFiles", params);
    let found = definition(&client, 202, &uri, Position::new(1, 7));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].uri, path_to_file_uri(&new));
    shutdown(&client, thread);
}

#[test]
fn lsp_prepare_rename_anchors_to_key_token() {
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("def.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    let doc = "\\label{sec:intro}\n\\ref{sec:intro}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    // Cursor inside the `\ref` key -> the prepare range covers exactly `sec:intro`
    // (line 1, characters 5..14), with the key as the placeholder.
    let prepared = prepare_rename(&client, 2, &uri, Position::new(1, 6));
    let response: PrepareRenameResponse = serde_json::from_value(prepared).unwrap();
    match response {
        PrepareRenameResponse::RangeWithPlaceholder { range, placeholder } => {
            assert_eq!(range, Range::new(Position::new(1, 5), Position::new(1, 14)));
            assert_eq!(placeholder, "sec:intro");
        }
        other => panic!("expected RangeWithPlaceholder, got {other:?}"),
    }

    // Cursor on the `\ref` command word (not the key) -> declined (`null`).
    let on_command = prepare_rename(&client, 3, &uri, Position::new(1, 2));
    assert!(on_command.is_null(), "the command word is not renameable");

    // Cursor on an empty line -> declined.
    let on_nothing = prepare_rename(&client, 4, &uri, Position::new(2, 0));
    assert!(on_nothing.is_null(), "no key under an empty position");

    shutdown(&client, server_thread);
}

#[test]
fn lsp_environment_option_label_supports_definition_and_rename() {
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("option-label.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    let doc = "\\begin{lstlisting}[label={lst:intro}]\n\
               code\n\
               \\end{lstlisting}\n\
               \\ref{lst:intro}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    let locs = definition(&client, 2, &uri, Position::new(3, 6));
    assert_eq!(locs.len(), 1, "one option definition, got {locs:?}");
    assert_eq!(locs[0].uri, uri);
    assert_eq!(locs[0].range.start, Position::new(0, 19));
    assert_eq!(locs[0].range.end, Position::new(0, 36));

    let prepared = prepare_rename(&client, 3, &uri, Position::new(0, 28));
    let response: PrepareRenameResponse = serde_json::from_value(prepared).unwrap();
    match response {
        PrepareRenameResponse::RangeWithPlaceholder { range, placeholder } => {
            assert_eq!(
                range,
                Range::new(Position::new(0, 26), Position::new(0, 35))
            );
            assert_eq!(placeholder, "lst:intro");
        }
        other => panic!("expected RangeWithPlaceholder, got {other:?}"),
    }

    let changes = rename(&client, 4, &uri, Position::new(0, 28), "lst:overview");
    let rewritten = apply_edits(doc, &changes[&uri]);
    assert!(rewritten.contains("label={lst:overview}"), "{rewritten}");
    assert!(rewritten.contains("\\ref{lst:overview}"), "{rewritten}");

    shutdown(&client, server_thread);
}

#[test]
fn lsp_rename_label_rewrites_def_and_uses_cross_file() {
    // A real on-disk project: the root `\input`s a chapter that defines the label,
    // and references it from both files (one via a `\cref` list alongside a sibling
    // key that must stay untouched).
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("part.tex"),
        "\\label{sec:intro}\n\\cref{sec:intro,other}\n",
    )
    .unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\documentclass{article}\n\
        \\begin{document}\n\
        \\input{part}\n\
        \\ref{sec:intro}\n\
        \\end{document}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let main_uri = path_to_file_uri(&main_path);
    did_open(&client, &main_uri, 1, main);
    let _ = recv_diagnostics(&client);

    let part_uri = path_to_file_uri(&dir.path().join("part.tex"));

    // Rename from the `\ref` in main (line 3) -> edits in both files.
    let changes = rename(&client, 2, &main_uri, Position::new(3, 6), "sec:overview");
    assert_eq!(changes.len(), 2, "edits span both files, got {changes:?}");

    // The chapter: the `\label` def and the matching `\cref` key are rewritten; the
    // sibling key `other` is left alone.
    let part_src = "\\label{sec:intro}\n\\cref{sec:intro,other}\n";
    let part_out = apply_edits(part_src, &changes[&part_uri]);
    assert_eq!(
        part_out, "\\label{sec:overview}\n\\cref{sec:overview,other}\n",
        "definition + list key renamed, sibling key untouched"
    );

    // The root: the `\ref` use is rewritten.
    let main_out = apply_edits(main, &changes[&main_uri]);
    assert!(
        main_out.contains("\\ref{sec:overview}"),
        "the \\ref use is renamed, got {main_out:?}"
    );

    // An invalid new name (contains a brace) is declined.
    let declined = rename(&client, 3, &main_uri, Position::new(3, 6), "bad}name");
    assert!(
        declined.is_empty(),
        "a syntactically unsafe key is declined"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_rename_cite_key_rewrites_entry_and_uses() {
    // The root `\addbibresource`s a `.bib` and cites its key; rename rewrites the
    // `@entry` key and every `\cite` use, case-insensitively.
    let dir = tempfile::tempdir().expect("temp dir");
    let bib_src = "@article{Knuth1984, title={The TeXbook}}\n";
    std::fs::write(dir.path().join("refs.bib"), bib_src).unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\documentclass{article}\n\
        \\addbibresource{refs.bib}\n\
        \\begin{document}\n\
        \\cite{knuth1984}\n\
        \\end{document}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let main_uri = path_to_file_uri(&main_path);
    did_open(&client, &main_uri, 1, main);
    let _ = recv_diagnostics(&client);

    let bib_uri = path_to_file_uri(&dir.path().join("refs.bib"));

    // Rename from the `\cite` use (line 3) -> the bib entry and the cite use.
    let changes = rename(&client, 2, &main_uri, Position::new(3, 8), "knuth-texbook");
    assert_eq!(changes.len(), 2, "edits span the .tex and the .bib");

    let bib_out = apply_edits(bib_src, &changes[&bib_uri]);
    assert_eq!(
        bib_out, "@article{knuth-texbook, title={The TeXbook}}\n",
        "the @entry key is rewritten despite the case mismatch"
    );
    let main_out = apply_edits(main, &changes[&main_uri]);
    assert!(
        main_out.contains("\\cite{knuth-texbook}"),
        "the \\cite use is rewritten, got {main_out:?}"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_citation_rename_refreshes_cached_positions_after_edits() {
    let dir = tempfile::tempdir().unwrap();
    let main_path = dir.path().join("main.tex");
    let bib_path = dir.path().join("refs.bib");
    let main = "\\documentclass{article}\n\\addbibresource{refs.bib}\n\\begin{document}\n𝕏 \\cite{key}\n\\end{document}\n";
    let bib = "@article{KEY, title={Title}}\n";
    std::fs::write(&main_path, main).unwrap();
    std::fs::write(&bib_path, bib).unwrap();
    let main_uri = path_to_file_uri(&main_path);
    let bib_uri = path_to_file_uri(&bib_path);
    let (client, server_thread) = start_server(None);
    did_open(&client, &main_uri, 1, main);
    let _ = recv_diagnostics(&client);

    for (round, text, bibliography) in [
        (0, main.to_owned(), bib.to_owned()),
        (1, format!("% edited\r\n{main}"), format!("% 𝕏\r\n{bib}")),
    ] {
        if round == 1 {
            did_change_full(&client, &main_uri, 2, &text);
            did_open(&client, &bib_uri, 1, &bibliography);
        }
        let idx = badness_dev::text::LineIndex::new(&text);
        let (line, character) = idx.position(text.find("{key}").unwrap() + 1);
        let changes = rename(
            &client,
            2 + round,
            &main_uri,
            Position::new(line, character),
            "new",
        );
        assert_eq!(changes.len(), 2);
        assert_eq!(
            apply_edits(&text, &changes[&main_uri]),
            text.replace("{key}", "{new}")
        );
        assert_eq!(
            apply_edits(&bibliography, &changes[&bib_uri]),
            bibliography.replace("{KEY,", "{new,")
        );
    }
    shutdown(&client, server_thread);
}

#[test]
fn lsp_lone_fragment_has_no_cross_file_diagnostics() {
    // A bare chapter opened standalone (no `\documentclass`): its namespace is
    // rootless, so `undefined-ref` stays inert even though `\ref{x}` resolves to
    // nothing -- exactly the gate that keeps fragments quiet.
    let dir = tempfile::tempdir().expect("temp dir");
    let frag_path = dir.path().join("frag.tex");
    let frag = "\\section{Loose}\n\\ref{nowhere}\n";
    std::fs::write(&frag_path, frag).unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&frag_path);
    did_open(&client, &uri, 1, frag);

    let diags = recv_diagnostics(&client);
    assert_eq!(diags.uri, uri);
    assert!(
        rule_codes(&diags).iter().all(|c| c != "undefined-ref"),
        "a rootless fragment must not flag undefined-ref, got {:?}",
        diags.diagnostics
    );

    shutdown(&client, server_thread);
}

/// Like [`complete`], but drains interleaved notifications (a freshly-opened `.bib`
/// or a seeded project re-lints) before the response.
fn complete_draining(
    client: &Connection,
    id: i32,
    uri: &Uri,
    position: Position,
) -> Vec<CompletionItem> {
    send_request(
        client,
        id,
        "textDocument/completion",
        serde_json::to_value(CompletionParams {
            text_document_position: TextDocumentPositionParams {
                text_document: TextDocumentIdentifier { uri: uri.clone() },
                position,
            },
            work_done_progress_params: WorkDoneProgressParams::default(),
            partial_result_params: PartialResultParams::default(),
            context: None,
        })
        .unwrap(),
    );
    let resp = loop {
        match recv(client) {
            Message::Response(resp) => break resp,
            Message::Notification(_) => continue,
            other => panic!("expected a response, got {other:?}"),
        }
    };
    assert_eq!(resp.id, RequestId::from(id));
    match serde_json::from_value::<CompletionResponse>(resp.result().unwrap()).unwrap() {
        CompletionResponse::Array(items) => items,
        CompletionResponse::List(list) => list.items,
    }
}

#[test]
fn lsp_bib_completion_entry_types() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///refs.bib".parse().unwrap();

    // Cursor at the end of `@art` -> entry-type candidates.
    did_open(&client, &uri, 1, "@art\n");
    let items = complete_draining(&client, 2, &uri, Position::new(0, 4));
    let names = labels(&items);
    assert!(names.contains(&"article"), "{names:?}");
    let article = items.iter().find(|i| i.label == "article").unwrap();
    assert_eq!(article.kind, Some(CompletionItemKind::STRUCT));

    shutdown(&client, server_thread);
}

#[test]
fn lsp_bib_completion_field_names() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///fields.bib".parse().unwrap();

    // Cursor at the end of `au` (a field-name position inside an `@article`).
    did_open(&client, &uri, 1, "@article{k,\n  au\n}\n");
    let items = complete_draining(&client, 2, &uri, Position::new(1, 4));
    let names = labels(&items);
    assert!(names.contains(&"author"), "{names:?}");
    let author = items.iter().find(|i| i.label == "author").unwrap();
    assert_eq!(author.kind, Some(CompletionItemKind::FIELD));

    shutdown(&client, server_thread);
}

#[test]
fn lsp_bib_completion_string_macros() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///strings.bib".parse().unwrap();

    // A `@string` def then a value position referencing it -> macro candidates.
    let doc = "@string{els = {Elsevier}}\n@article{k, publisher = e}\n";
    did_open(&client, &uri, 1, doc);
    let items = complete_draining(&client, 2, &uri, Position::new(1, 25));
    let names = labels(&items);
    assert!(names.contains(&"els"), "{names:?}");
    let els = items.iter().find(|i| i.label == "els").unwrap();
    assert_eq!(els.kind, Some(CompletionItemKind::CONSTANT));

    shutdown(&client, server_thread);
}

#[test]
fn lsp_cite_completion_cross_file() {
    // A real on-disk project: the root `\addbibresource`s a `.bib` defining the key.
    // Only the root is opened; the server seeds the sibling and offers its keys.
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("refs.bib"),
        "@article{knuth1984, title={The TeXbook}}\n",
    )
    .unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\addbibresource{refs.bib}\n\\cite{kn}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);

    // Cursor inside `\cite{kn|}` -> the project's entry key. The list is not
    // prefix-filtered server-side; each item carries a `filterText` of key + title +
    // authors for the client to filter on.
    let items = complete_draining(&client, 2, &uri, Position::new(1, 8));
    let names = labels(&items);
    assert!(names.contains(&"knuth1984"), "{names:?}");
    let key = items.iter().find(|i| i.label == "knuth1984").unwrap();
    assert_eq!(key.kind, Some(CompletionItemKind::REFERENCE));
    let filter = key.filter_text.as_deref().unwrap_or_default();
    assert!(
        filter.contains("knuth1984"),
        "filterText has key: {filter:?}"
    );
    assert!(
        filter.contains("TeXbook"),
        "filterText has title: {filter:?}"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_gls_completion_cross_file() {
    // A real on-disk project: the root defines an acronym in its preamble and
    // `\input`s a chapter that uses `\gls`. Only the chapter is opened; the
    // server seeds the sibling root and offers its keys across the namespace.
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("main.tex"),
        "\\documentclass{article}\n\\newacronym{fps}{FPS}{frames per second}\n\\input{chap}\n",
    )
    .unwrap();
    let chap_path = dir.path().join("chap.tex");
    let chap = "\\gls{fp}\n";
    std::fs::write(&chap_path, chap).unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&chap_path);
    did_open(&client, &uri, 1, chap);

    // Cursor inside `\gls{fp|}` -> the preamble-defined key, prefix-filtered.
    let items = complete_draining(&client, 2, &uri, Position::new(0, 7));
    let names = labels(&items);
    assert!(names.contains(&"fps"), "{names:?}");
    let key = items.iter().find(|i| i.label == "fps").unwrap();
    assert_eq!(key.kind, Some(CompletionItemKind::REFERENCE));

    shutdown(&client, server_thread);
}

#[test]
fn lsp_gls_completion_via_loadglsentries() {
    // Entries live in a dedicated file pulled in by `\loadglsentries`; the edge
    // joins it to the document namespace, so its keys complete in the root.
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        dir.path().join("entries.tex"),
        "\\newglossaryentry{ex}{name={example},description={an example}}\n",
    )
    .unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\loadglsentries{entries}\n\\gls{e}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);

    // Cursor inside `\gls{e|}`.
    let items = complete_draining(&client, 2, &uri, Position::new(1, 6));
    let names = labels(&items);
    assert!(names.contains(&"ex"), "{names:?}");

    shutdown(&client, server_thread);
}

/// Helper: send a whole-buffer `didChange` (version `v`) replacing the document text.
fn did_change_full(client: &Connection, uri: &Uri, v: i32, text: &str) {
    send_notification(
        client,
        "textDocument/didChange",
        serde_json::to_value(DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier {
                uri: uri.clone(),
                version: v,
            },
            content_changes: vec![TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: text.to_owned(),
            }],
        })
        .unwrap(),
    );
}

#[test]
fn lsp_pull_diagnostics_suppress_push_and_report_full() {
    let (client, server_thread) = start_server_pull();
    let uri: Uri = "file:///pull.tex".parse().unwrap();

    // didOpen a broken document. A pull-capable client must NOT receive a push.
    did_open(&client, &uri, 1, "\\begin{itemize}\n\\item a\n");

    // Pull on demand: the report carries the parse error.
    pull_diagnostic(&client, 10, &uri, None);
    let report = recv_document_diagnostic_report(&client, 10);
    let items = report_items(&report).expect("a broken document yields a full report");
    assert!(
        !items.is_empty(),
        "an unclosed environment must produce at least one pulled diagnostic"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_pull_diagnostics_current_right_after_change() {
    // A pull queued immediately after an edit must see the latest buffer.
    let (client, server_thread) = start_server_pull();
    let uri: Uri = "file:///pull_change.tex".parse().unwrap();

    // Open broken, then change to a valid document and pull at once.
    did_open(&client, &uri, 1, "\\begin{itemize}\n\\item a\n");
    did_change_full(&client, &uri, 2, "\\section{Hi}\n\ntext.\n");
    pull_diagnostic(&client, 11, &uri, None);

    let report = recv_document_diagnostic_report(&client, 11);
    let items = report_items(&report).expect("expected a full report");
    assert!(
        items.is_empty(),
        "the pull must reflect the fixed buffer, got {items:?}"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_pull_diagnostics_unchanged_result_id() {
    let (client, server_thread) = start_server_pull();
    let uri: Uri = "file:///pull_unchanged.tex".parse().unwrap();

    did_open(&client, &uri, 1, "\\section{Hi}\n\ntext.\n");

    // First pull: a full report with a result_id.
    pull_diagnostic(&client, 12, &uri, None);
    let first = recv_document_diagnostic_report(&client, 12);
    assert!(matches!(first, DocumentDiagnosticReport::Full(_)));
    let result_id = report_result_id(&first).expect("full report carries a result_id");

    // Second pull with that result_id and no edit between: an unchanged report.
    pull_diagnostic(&client, 13, &uri, Some(result_id.clone()));
    let second = recv_document_diagnostic_report(&client, 13);
    assert!(
        matches!(second, DocumentDiagnosticReport::Unchanged(_)),
        "an unchanged document must report `unchanged`, got {second:?}"
    );
    assert_eq!(report_result_id(&second), Some(result_id));

    shutdown(&client, server_thread);
}

#[test]
fn lsp_push_client_still_receives_pushes() {
    // A client that does NOT advertise pull support keeps the push model.
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///push.tex".parse().unwrap();

    did_open(&client, &uri, 1, "\\begin{itemize}\n\\item a\n");
    let diags = recv_diagnostics(&client);
    assert_eq!(diags.uri, uri);
    assert!(
        !diags.diagnostics.is_empty(),
        "push-mode client must still receive pushed diagnostics"
    );

    shutdown(&client, server_thread);
}

/// Handshake as a client that advertises dynamic file-watcher registration. After
/// `initialized` the server registers watchers via a `client/registerCapability`
/// request; capture and ack it, returning its [`RegistrationParams`].
fn start_server_watching() -> (Connection, std::thread::JoinHandle<()>, RegistrationParams) {
    let (server, client) = Connection::memory();
    let server_thread = std::thread::spawn(move || badness_dev::lsp::serve(server).unwrap());

    let params = InitializeParams {
        capabilities: ClientCapabilities {
            workspace: Some(WorkspaceClientCapabilities {
                did_change_watched_files: Some(DidChangeWatchedFilesClientCapabilities {
                    dynamic_registration: Some(true),
                    relative_pattern_support: None,
                }),
                ..Default::default()
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    send_request(
        &client,
        1,
        "initialize",
        serde_json::to_value(params).unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(1));
    send_notification(
        &client,
        "initialized",
        serde_json::to_value(InitializedParams {}).unwrap(),
    );
    let reg = match recv(&client) {
        Message::Request(req) if req.method == "client/registerCapability" => {
            client
                .sender
                .send(Message::Response(Response::new_ok(
                    req.id,
                    serde_json::Value::Null,
                )))
                .unwrap();
            serde_json::from_value::<RegistrationParams>(req.params)
                .expect("valid RegistrationParams")
        }
        other => panic!("expected client/registerCapability, got {other:?}"),
    };
    (client, server_thread, reg)
}

/// Send a `workspace/didChangeWatchedFiles` notification for the given `(uri, type)`
/// events.
fn did_change_watched_files(client: &Connection, events: &[(Uri, FileChangeType)]) {
    let changes = events
        .iter()
        .map(|(uri, typ)| FileEvent::new(uri.clone(), *typ))
        .collect();
    send_notification(
        client,
        "workspace/didChangeWatchedFiles",
        serde_json::to_value(DidChangeWatchedFilesParams { changes }).unwrap(),
    );
}

/// Drain server messages until a `publishDiagnostics` for `uri` whose rule codes
/// satisfy `want`, acking any server->client request along the way. Panics on timeout.
fn recv_diagnostics_matching(
    client: &Connection,
    uri: &Uri,
    want: impl Fn(&[String]) -> bool,
) -> PublishDiagnosticsParams {
    loop {
        match recv(client) {
            Message::Notification(not) if not.method == "textDocument/publishDiagnostics" => {
                let diags: PublishDiagnosticsParams =
                    serde_json::from_value(not.params).expect("valid PublishDiagnosticsParams");
                if &diags.uri == uri && want(&rule_codes(&diags)) {
                    return diags;
                }
            }
            Message::Notification(_) => {}
            Message::Request(req) => {
                client
                    .sender
                    .send(Message::Response(Response::new_ok(
                        req.id,
                        serde_json::Value::Null,
                    )))
                    .unwrap();
            }
            Message::Response(_) => {}
        }
    }
}

#[test]
fn lsp_registers_file_watchers_on_initialized() {
    // A watcher-capable client receives a `client/registerCapability` for
    // `workspace/didChangeWatchedFiles` covering both the project leaves and the config.
    let (client, server_thread, reg) = start_server_watching();
    assert_eq!(reg.registrations.len(), 1, "one registration: {reg:?}");
    let r = &reg.registrations[0];
    assert_eq!(r.method, "workspace/didChangeWatchedFiles");
    let opts = r.register_options.as_ref().expect("watcher options");
    let globs: Vec<String> = opts["watchers"]
        .as_array()
        .expect("watchers array")
        .iter()
        .map(|w| w["globPattern"].as_str().expect("string glob").to_owned())
        .collect();
    assert!(
        globs
            .contains(&"**/*.{[tT][eE][xX],[tT][iI][kK][zZ],[pP][gG][fF],[bB][iI][bB]}".to_owned()),
        "expected the project sources glob, got {globs:?}"
    );
    assert!(
        globs.contains(&"**/*.toml".to_owned()),
        "expected the config glob, got {globs:?}"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_no_watcher_registration_without_capability() {
    // The default client advertises no dynamic registration, so the server must not
    // send a `client/registerCapability`. `initialized` is processed before `didOpen`,
    // so a stray registration would arrive ahead of the diagnostics push -- asserting
    // the first message is `publishDiagnostics` is sufficient.
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///nowatch.tex".parse().unwrap();
    did_open(&client, &uri, 1, "\\bf hi\n");
    let diags = recv_diagnostics(&client); // panics if a register request comes first
    assert_eq!(diags.uri, uri);

    shutdown(&client, server_thread);
}

#[test]
fn lsp_watched_tikz_change_reanalyzes_open_doc() {
    // A root references a label defined in a non-open `\input` sibling. Editing that
    // sibling on disk (out of editor) and signalling the watcher makes the now-dangling
    // `\ref` fire `undefined-ref` in the still-open root.
    let dir = tempfile::tempdir().expect("temp dir");
    let part_path = dir.path().join("part.TiKz");
    std::fs::write(&part_path, "\\label{sec:intro}\n").unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\documentclass{article}\n\
        \\begin{document}\n\
        \\input{part.TiKz}\n\
        \\ref{sec:intro}\n\
        \\end{document}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    // Initially the label resolves cross-file: no `undefined-ref`.
    recv_diagnostics_matching(&client, &uri, |codes| {
        !codes.iter().any(|c| c == "undefined-ref")
    });

    // Drop the label on disk, then notify the watcher.
    std::fs::write(&part_path, "% the label is gone now\n").unwrap();
    did_change_watched_files(
        &client,
        &[(path_to_file_uri(&part_path), FileChangeType::CHANGED)],
    );

    let diags = recv_diagnostics_matching(&client, &uri, |codes| {
        codes.iter().any(|c| c == "undefined-ref")
    });
    assert!(
        rule_codes(&diags).iter().any(|c| c == "undefined-ref"),
        "expected undefined-ref after the label was removed on disk, got {:?}",
        diags.diagnostics
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_does_not_add_excluded_figures_from_watcher_events() {
    let dir = tempfile::tempdir().unwrap();
    let figure = dir.path().join("plot.pgf");
    let ignored = dir.path().join("ignored.tikz");
    let main_path = dir.path().join("main.tex");
    let main = "\\documentclass{article}\n\\begin{document}\n\\input{plot.pgf}\n\\input{ignored.tikz}\n\\label{fig:plot}\n\\end{document}\n";
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    std::fs::write(dir.path().join(".gitignore"), "ignored.tikz\n").unwrap();
    std::fs::write(dir.path().join("badness.toml"), "exclude = ['plot.pgf']\n").unwrap();
    std::fs::write(&figure, "\\label{fig:plot}\n").unwrap();
    std::fs::write(&ignored, "\\label{fig:plot}\n").unwrap();
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server_pull();
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    did_change_watched_files(
        &client,
        &[
            (path_to_file_uri(&figure), FileChangeType::CHANGED),
            (path_to_file_uri(&ignored), FileChangeType::CHANGED),
        ],
    );
    pull_diagnostic(&client, 10, &uri, None);
    let report = recv_document_diagnostic_report(&client, 10);
    let items = report_items(&report).unwrap();
    assert!(items.is_empty(), "{items:?}");
    shutdown(&client, server_thread);
}

#[test]
fn lsp_watched_bib_change_reanalyzes_open_doc() {
    // The same shape over a `.bib` resource: rewriting the bibliography on disk to drop
    // the cited key makes `undefined-citation` fire in the open root.
    let dir = tempfile::tempdir().expect("temp dir");
    let bib_path = dir.path().join("refs.bib");
    std::fs::write(&bib_path, "@article{knuth1984, title={The TeXbook}}\n").unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\documentclass{article}\n\
        \\addbibresource{refs.bib}\n\
        \\begin{document}\n\
        \\cite{knuth1984}\n\
        \\end{document}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    recv_diagnostics_matching(&client, &uri, |codes| {
        !codes.iter().any(|c| c == "undefined-citation")
    });

    std::fs::write(&bib_path, "@article{lamport1986, title={LaTeX}}\n").unwrap();
    did_change_watched_files(
        &client,
        &[(path_to_file_uri(&bib_path), FileChangeType::CHANGED)],
    );

    let diags = recv_diagnostics_matching(&client, &uri, |codes| {
        codes.iter().any(|c| c == "undefined-citation")
    });
    assert!(
        rule_codes(&diags).iter().any(|c| c == "undefined-citation"),
        "expected undefined-citation after the key was removed on disk, got {:?}",
        diags.diagnostics
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_watched_config_change_reanalyzes_open_doc() {
    // Dropping a `badness.toml` beside an open doc (out of editor) and signalling the
    // watcher re-resolves settings: a rule disabled in the new config stops firing.
    let dir = tempfile::tempdir().expect("temp dir");
    let main_path = dir.path().join("main.tex");
    let main = "\\bf hi\n"; // `\bf` trips the `deprecated-command` rule
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    let diags = recv_diagnostics_matching(&client, &uri, |codes| {
        codes.iter().any(|c| c == "deprecated-command")
    });
    assert!(
        rule_codes(&diags).iter().any(|c| c == "deprecated-command"),
        "expected deprecated-command before the config ignores it, got {:?}",
        diags.diagnostics
    );

    // Write a config that ignores the rule, then notify the watcher.
    let config_path = dir.path().join("badness.toml");
    std::fs::write(&config_path, "[lint]\nignore = [\"deprecated-command\"]\n").unwrap();
    did_change_watched_files(
        &client,
        &[(path_to_file_uri(&config_path), FileChangeType::CREATED)],
    );

    let diags = recv_diagnostics_matching(&client, &uri, |codes| {
        !codes.iter().any(|c| c == "deprecated-command")
    });
    assert!(
        !rule_codes(&diags).iter().any(|c| c == "deprecated-command"),
        "deprecated-command must stop firing once the config ignores it, got {:?}",
        diags.diagnostics
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_watched_extended_config_change_reanalyzes_open_doc() {
    let dir = tempfile::tempdir().expect("temp dir");
    let main_path = dir.path().join("main.tex");
    let base_path = dir.path().join("shared.toml");
    let main = "\\bf hi\n";
    std::fs::write(&main_path, main).unwrap();
    std::fs::write(&base_path, "[lint]\nignore = []\n").unwrap();
    std::fs::write(dir.path().join("badness.toml"), "extend = 'shared.toml'\n").unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    recv_diagnostics_matching(&client, &uri, |codes| {
        codes.iter().any(|c| c == "deprecated-command")
    });

    std::fs::write(&base_path, "[lint]\nignore = ['deprecated-command']\n").unwrap();
    did_change_watched_files(
        &client,
        &[(path_to_file_uri(&base_path), FileChangeType::CHANGED)],
    );
    recv_diagnostics_matching(&client, &uri, |codes| {
        !codes.iter().any(|c| c == "deprecated-command")
    });

    shutdown(&client, server_thread);
}

#[test]
fn lsp_watched_config_change_reseeds_declarations() {
    // A verbatim declaration affects the cached tree, not just lint
    // selection. The finding disappears only after the open buffer reparses.
    let dir = tempfile::tempdir().expect("temp dir");
    let main_path = dir.path().join("main.tex");
    let main = "\\begin{mycode}\nWait ... what\n\\end{mycode}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    let diags =
        recv_diagnostics_matching(&client, &uri, |codes| codes.iter().any(|c| c == "ellipsis"));
    assert!(
        rule_codes(&diags).iter().any(|c| c == "ellipsis"),
        "undeclared, the body is ordinary prose, got {:?}",
        diags.diagnostics
    );

    let config_path = dir.path().join("badness.toml");
    std::fs::write(&config_path, "[environments.mycode]\nlike = 'lstlisting'\n").unwrap();
    did_change_watched_files(
        &client,
        &[(path_to_file_uri(&config_path), FileChangeType::CREATED)],
    );

    let diags = recv_diagnostics_matching(&client, &uri, |codes| {
        !codes.iter().any(|c| c == "ellipsis")
    });
    assert!(
        !rule_codes(&diags).iter().any(|c| c == "ellipsis"),
        "a declared verbatim body must protect its contents, got {:?}",
        diags.diagnostics
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_declared_reference_command_drives_diagnostics_completion_and_definition() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("main.tex");
    let doc = "\\documentclass{article}\n\\begin{document}\n\\label{first}\n\\eqrefs{first}\n\\end{document}\n";
    std::fs::write(&path, doc).unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&path);
    did_open(&client, &uri, 1, doc);
    let diags = recv_diagnostics(&client);
    assert!(
        rule_codes(&diags)
            .iter()
            .any(|code| code == "unreferenced-label"),
        "the undeclared command should not count as a reference, got {:?}",
        diags.diagnostics
    );

    let config_path = dir.path().join("badness.toml");
    std::fs::write(&config_path, "[commands.eqrefs]\nlike = 'cref'\n").unwrap();
    did_change_watched_files(
        &client,
        &[(path_to_file_uri(&config_path), FileChangeType::CREATED)],
    );

    let diags = recv_diagnostics_matching(&client, &uri, |codes| {
        !codes
            .iter()
            .any(|code| matches!(code.as_str(), "unreferenced-label" | "undefined-ref"))
    });
    assert!(
        !rule_codes(&diags)
            .iter()
            .any(|code| matches!(code.as_str(), "unreferenced-label" | "undefined-ref")),
        "declared references should resolve, got {:?}",
        diags.diagnostics
    );

    let items = complete(&client, 2, &uri, Position::new(3, 11));
    assert!(labels(&items).contains(&"first"), "{items:?}");

    let locations = definition(&client, 3, &uri, Position::new(3, 10));
    assert_eq!(locations.len(), 1, "{locations:?}");
    assert_eq!(locations[0].range.start, Position::new(2, 0));

    shutdown(&client, server_thread);
}

#[test]
fn lsp_requests_reload_declarations_without_watcher_notifications() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("main.tex");
    let config = dir.path().join("badness.toml");
    let doc = "\\label{first}\n\\eqrefs{first}\n";
    std::fs::write(&path, doc).unwrap();
    let uri = path_to_file_uri(&path);
    let (client, server_thread) = start_server(None);
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);
    assert!(definition(&client, 2, &uri, Position::new(1, 10)).is_empty());

    std::fs::write(&config, "[commands.eqrefs]\nlike = 'cref'\n").unwrap();
    let locations = definition(&client, 3, &uri, Position::new(1, 10));
    assert_eq!(locations.len(), 1);
    assert_eq!(locations[0].uri, uri);
    assert_eq!(locations[0].range.start, Position::new(0, 0));

    std::fs::remove_file(config).unwrap();
    assert!(definition(&client, 4, &uri, Position::new(1, 10)).is_empty());
    shutdown(&client, server_thread);
}

#[test]
fn lsp_a_request_is_answered_under_its_own_workspace_declarations() {
    // Alternate outlines in a session with two workspaces. Each source's
    // declarations govern how the same environment body is parsed.
    let declaring = tempfile::tempdir().expect("temp dir");
    let plain = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        declaring.path().join("badness.toml"),
        "[environments.mycode]\nlike = 'lstlisting'\n",
    )
    .unwrap();

    // The same bytes in both workspaces: a `\section` inside `mycode`. Declared
    // verbatim, the body is protected and the outline sees nothing in it.
    let doc = "\\begin{mycode}\n\\section{Inside}\n\\end{mycode}\n";
    let declared_path = declaring.path().join("main.tex");
    let plain_path = plain.path().join("main.tex");
    std::fs::write(&declared_path, doc).unwrap();
    std::fs::write(&plain_path, doc).unwrap();

    let (client, server_thread) = start_server(None);
    let declared_uri = path_to_file_uri(&declared_path);
    let plain_uri = path_to_file_uri(&plain_path);
    did_open(&client, &declared_uri, 1, doc);
    let _ = recv_diagnostics(&client);
    did_open(&client, &plain_uri, 1, doc);
    let _ = recv_diagnostics(&client);

    let sections = |id: i32, uri: &Uri| -> Vec<String> {
        send_request(
            &client,
            id,
            "textDocument/documentSymbol",
            serde_json::to_value(DocumentSymbolParams {
                text_document: TextDocumentIdentifier { uri: uri.clone() },
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            })
            .unwrap(),
        );
        let resp = recv_response(&client);
        // An empty outline comes back as a bare `[]`, which deserializes as the
        // flat variant -- so both are accepted here rather than only the nested
        // one the populated case produces.
        match serde_json::from_value::<DocumentSymbolResponse>(resp.result().unwrap())
            .expect("a documentSymbol response")
        {
            DocumentSymbolResponse::Nested(symbols) => {
                symbols.into_iter().map(|s| s.name).collect()
            }
            DocumentSymbolResponse::Flat(symbols) => symbols.into_iter().map(|s| s.name).collect(),
        }
    };

    assert!(
        !sections(2, &declared_uri).contains(&"Inside".to_owned()),
        "the declaring workspace's own block must govern its request"
    );
    // The control, and what keeps the assertion above from passing vacuously:
    // the identical bytes under no declaration *do* surface the section.
    assert!(
        sections(3, &plain_uri).contains(&"Inside".to_owned()),
        "an undeclaring workspace must still read the body as document content"
    );
    assert!(
        !sections(4, &declared_uri).contains(&"Inside".to_owned()),
        "the declaring workspace must still protect its verbatim body"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_watched_change_for_open_buffer_is_ignored() {
    // A watcher event for a file open in the editor must not clobber the live buffer
    // with disk text: the editor overlay is authoritative. Open a clean buffer, change
    // the file on disk to something dirty, and assert no new diagnostics fire for it.
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("open.tex");
    std::fs::write(&path, "\\bf on disk\n").unwrap(); // dirty on disk
    let uri = path_to_file_uri(&path);

    let (client, server_thread) = start_server(None);
    // The editor buffer is clean (no deprecated command), unlike the disk.
    did_open(&client, &uri, 1, "clean buffer\n");
    let diags = recv_diagnostics(&client);
    assert_eq!(diags.uri, uri);
    assert!(
        !rule_codes(&diags).iter().any(|c| c == "deprecated-command"),
        "the clean buffer must not report the disk's deprecated command, got {:?}",
        diags.diagnostics
    );

    // A watcher event for the open file must be ignored (no re-read of the dirty disk).
    did_change_watched_files(&client, &[(uri.clone(), FileChangeType::CHANGED)]);

    // The buffer is still clean. Round-trip a real edit to flush the pipeline: if the
    // watcher event had wrongly re-read disk, a deprecated-command push would be queued
    // ahead of this edit's push. We assert the next push for the buffer stays clean.
    did_change_full(&client, &uri, 2, "still clean\n");
    let diags = recv_diagnostics_matching(&client, &uri, |_| true);
    assert!(
        !rule_codes(&diags).iter().any(|c| c == "deprecated-command"),
        "an open buffer's diagnostics must track the overlay, not disk, got {:?}",
        diags.diagnostics
    );

    shutdown(&client, server_thread);
}

/// A client offering `utf-8` in `general.positionEncodings` is answered with a
/// `positionEncoding: "utf-8"` capability, and every position on the wire then
/// counts columns in bytes: symbol ranges come back byte-counted, and a ranged
/// `didChange` splice is interpreted byte-wise. ("→" is 3 UTF-8 bytes but 1
/// UTF-16 unit, so the two encodings are cleanly told apart.)
#[test]
fn lsp_negotiates_utf8_position_encoding() {
    let (server, client) = Connection::memory();
    let server_thread = std::thread::spawn(move || badness_dev::lsp::serve(server).unwrap());

    let params = InitializeParams {
        capabilities: ClientCapabilities {
            general: Some(GeneralClientCapabilities {
                position_encodings: Some(vec![
                    PositionEncodingKind::UTF8,
                    PositionEncodingKind::UTF16,
                ]),
                ..Default::default()
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    send_request(
        &client,
        1,
        "initialize",
        serde_json::to_value(params).unwrap(),
    );
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(1));
    let init: InitializeResult = serde_json::from_value(resp.result().unwrap()).unwrap();
    assert_eq!(
        init.capabilities.position_encoding,
        Some(PositionEncodingKind::UTF8),
        "a client offering utf-8 must be served utf-8 positions"
    );
    send_notification(
        &client,
        "initialized",
        serde_json::to_value(InitializedParams {}).unwrap(),
    );

    let uri: Uri = "file:///utf8.tex".parse().unwrap();
    // Byte layout: "→" 0..3, "\section" 3..11, "{" 11, "Intro" 12..17, "}" 17.
    did_open(&client, &uri, 1, "→\\section{Intro}\n");
    let diags = recv_diagnostics(&client);
    assert!(diags.diagnostics.is_empty(), "clean doc → no diagnostics");

    let symbols = |id: i32, client: &Connection| -> Vec<DocumentSymbol> {
        send_request(
            client,
            id,
            "textDocument/documentSymbol",
            serde_json::to_value(DocumentSymbolParams {
                text_document: TextDocumentIdentifier { uri: uri.clone() },
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            })
            .unwrap(),
        );
        let resp = recv_response(client);
        assert_eq!(resp.id, RequestId::from(id));
        match serde_json::from_value(resp.result().unwrap()).expect("a documentSymbol response") {
            DocumentSymbolResponse::Nested(symbols) => symbols,
            other => panic!("expected a nested documentSymbol response, got {other:?}"),
        }
    };

    // Output positions count bytes: the section starts after the 3-byte arrow
    // (a UTF-16 server would say character 1).
    let syms = symbols(2, &client);
    assert_eq!(syms.len(), 1);
    assert_eq!(syms[0].name, "Intro");
    assert_eq!(syms[0].range.start, Position::new(0, 3));

    // Input positions count bytes too: splice "Intro" (bytes 12..17) by its
    // byte-counted range. A UTF-16 server would splice inside "\section".
    send_notification(
        &client,
        "textDocument/didChange",
        serde_json::to_value(DidChangeTextDocumentParams {
            text_document: VersionedTextDocumentIdentifier {
                uri: uri.clone(),
                version: 2,
            },
            content_changes: vec![TextDocumentContentChangeEvent {
                range: Some(Range {
                    start: Position::new(0, 12),
                    end: Position::new(0, 17),
                }),
                range_length: None,
                text: "Body".to_owned(),
            }],
        })
        .unwrap(),
    );
    let diags = recv_diagnostics(&client);
    assert!(
        diags.diagnostics.is_empty(),
        "the byte-spliced doc still parses cleanly, got {:?}",
        diags.diagnostics
    );

    let syms = symbols(3, &client);
    assert_eq!(syms.len(), 1);
    assert_eq!(
        syms[0].name, "Body",
        "the didChange range must be interpreted in utf-8"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_references_command_same_file() {
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("def.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    // A definition and two uses; `\foobar` must not match `\foo` by prefix.
    let doc = "\\newcommand{\\foo}{x}\n\\foo bar\n\\foo and \\foobar\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    // From a use: both uses, the definition-site name excluded without the flag.
    let uses = references(&client, 2, &uri, Position::new(1, 2), false);
    assert_eq!(
        sorted_starts(uses),
        vec![Position::new(1, 0), Position::new(2, 0)],
        "both uses, no declaration, no prefix match"
    );
    let with_decl = references(&client, 3, &uri, Position::new(1, 2), true);
    assert_eq!(
        sorted_starts(with_decl),
        vec![
            Position::new(0, 12),
            Position::new(1, 0),
            Position::new(2, 0)
        ],
        "the `\\foo` inside `\\newcommand` is the declaration"
    );

    // Find-references resolves identically from the definition-site name.
    let from_def = references(&client, 4, &uri, Position::new(0, 14), false);
    assert_eq!(
        sorted_starts(from_def),
        vec![Position::new(1, 0), Position::new(2, 0)]
    );

    // prepareRename anchors to the name behind the backslash.
    let prepared = prepare_rename(&client, 5, &uri, Position::new(1, 2));
    let response: PrepareRenameResponse = serde_json::from_value(prepared).unwrap();
    match response {
        PrepareRenameResponse::RangeWithPlaceholder { range, placeholder } => {
            assert_eq!(range, Range::new(Position::new(1, 1), Position::new(1, 4)));
            assert_eq!(placeholder, "foo");
        }
        other => panic!("expected RangeWithPlaceholder, got {other:?}"),
    }

    shutdown(&client, server_thread);
}

#[test]
fn lsp_references_command_cross_file() {
    // The root defines `\foo` and `\input`s a chapter using it.
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("part.tex"), "\\foo\n").unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\documentclass{article}\n\
        \\newcommand{\\foo}{x}\n\
        \\begin{document}\n\
        \\input{part}\n\
        \\foo\n\
        \\end{document}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let main_uri = path_to_file_uri(&main_path);
    did_open(&client, &main_uri, 1, main);
    let _ = recv_diagnostics(&client);

    let part_uri = path_to_file_uri(&dir.path().join("part.tex"));
    let uses = references(&client, 2, &main_uri, Position::new(4, 2), false);
    let mut by_file: Vec<(String, Position)> = uses
        .into_iter()
        .map(|l| (l.uri.as_str().to_owned(), l.range.start))
        .collect();
    by_file.sort();
    assert_eq!(
        by_file,
        vec![
            (main_uri.as_str().to_owned(), Position::new(4, 0)),
            (part_uri.as_str().to_owned(), Position::new(0, 0)),
        ],
        "uses in both files, declaration excluded"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_rename_command_rewrites_def_in_local_sty() {
    // The definition lives in a local package: rename from a `.tex` use must reach
    // the `.sty` (package-load edge), and rename from the `.sty` definition must
    // reach the documents loading it (the reverse direction).
    let dir = tempfile::tempdir().expect("temp dir");
    let sty_src = "\\newcommand{\\foo}{x}\n";
    std::fs::write(dir.path().join("mystyle.sty"), sty_src).unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\documentclass{article}\n\
        \\usepackage{mystyle}\n\
        \\begin{document}\n\
        \\foo\n\
        \\end{document}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let main_uri = path_to_file_uri(&main_path);
    did_open(&client, &main_uri, 1, main);
    let _ = recv_diagnostics(&client);

    let sty_uri = path_to_file_uri(&dir.path().join("mystyle.sty"));

    // From the use in main: both files rewritten.
    let changes = rename(&client, 2, &main_uri, Position::new(3, 2), "qux");
    assert_eq!(changes.len(), 2, "edits span the .tex and the .sty");
    assert_eq!(
        apply_edits(sty_src, &changes[&sty_uri]),
        "\\newcommand{\\qux}{x}\n",
        "the definition in the package is rewritten"
    );
    assert!(apply_edits(main, &changes[&main_uri]).contains("\\qux\n"));

    // A leading backslash in the typed name is accepted too.
    let with_backslash = rename(&client, 3, &main_uri, Position::new(3, 2), "\\qux");
    assert_eq!(
        with_backslash[&sty_uri], changes[&sty_uri],
        "`\\qux` and `qux` produce identical edits"
    );

    // From the definition site inside the .sty: the reverse direction.
    did_open(&client, &sty_uri, 1, sty_src);
    let _ = recv_diagnostics(&client);
    let from_sty = rename(&client, 4, &sty_uri, Position::new(0, 14), "qux");
    assert_eq!(
        from_sty.len(),
        2,
        "rename from the package reaches the loading document"
    );
    assert!(apply_edits(main, &from_sty[&main_uri]).contains("\\qux\n"));

    shutdown(&client, server_thread);
}

#[test]
fn lsp_rename_command_gated_to_user_defined() {
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("def.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    let doc = "\\textbf{x}\n\\textbf{y}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    // A built-in has no project definition site: prepareRename and rename decline.
    let prepared = prepare_rename(&client, 2, &uri, Position::new(0, 3));
    assert!(prepared.is_null(), "built-in commands are not renameable");
    let changes = rename(&client, 3, &uri, Position::new(0, 3), "strong");
    assert!(changes.is_empty(), "rename declines on a built-in");

    // References stay ungated: a pure occurrence search still works.
    let uses = references(&client, 4, &uri, Position::new(0, 3), false);
    assert_eq!(
        sorted_starts(uses),
        vec![Position::new(0, 0), Position::new(1, 0)],
        "find-references works for built-ins"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_rename_command_edit_shapes_and_validation() {
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("def.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    // Adjacent word, braced argument, adjacent control word, star variant.
    let doc = "\\newcommand{\\foo}{x}\n\\foo bar \\foo{y} \\foo\\bar\n\\foo*\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    let changes = rename(&client, 2, &uri, Position::new(1, 2), "qux");
    assert_eq!(
        apply_edits(doc, &changes[&uri]),
        "\\newcommand{\\qux}{x}\n\\qux bar \\qux{y} \\qux\\bar\n\\qux*\n",
        "every token boundary survives: word, brace, control word, star"
    );

    // A digit would end the control word early at every use site; `@` outside a
    // letter-mode name would mis-lex. Both decline.
    assert!(
        rename(&client, 3, &uri, Position::new(1, 2), "my2cmd").is_empty(),
        "digits are not control-word letters"
    );
    assert!(
        rename(&client, 4, &uri, Position::new(1, 2), "a@b").is_empty(),
        "a plain name must not gain `@`"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_rename_command_at_names_in_sty() {
    // In a `.sty`, `@` is a letter, so `\my@helper` is one token; the new name may
    // keep `@` because the old one proves every site is in `\makeatletter` scope.
    let (client, server_thread) = start_server(None);
    let dir = tempfile::tempdir().expect("temp dir");
    let sty_path = dir.path().join("mystyle.sty");
    let sty_src = "\\newcommand{\\my@helper}{x}\n\\my@helper\n";
    std::fs::write(&sty_path, sty_src).unwrap();
    let sty_uri = path_to_file_uri(&sty_path);
    did_open(&client, &sty_uri, 1, sty_src);
    let _ = recv_diagnostics(&client);

    let changes = rename(&client, 2, &sty_uri, Position::new(1, 3), "my@other");
    assert_eq!(
        apply_edits(sty_src, &changes[&sty_uri]),
        "\\newcommand{\\my@other}{x}\n\\my@other\n",
        "`@` is allowed when the old name already used it"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_rename_command_skips_comments_and_verbatim() {
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("def.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    let doc = "\\newcommand{\\foo}{x}\n\
        % \\foo in a comment\n\
        \\begin{verbatim}\n\
        \\foo\n\
        \\end{verbatim}\n\
        \\foo\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    let changes = rename(&client, 2, &uri, Position::new(5, 2), "qux");
    let out = apply_edits(doc, &changes[&uri]);
    assert!(
        out.contains("% \\foo in a comment") && out.contains("\\begin{verbatim}\n\\foo\n"),
        "comment and verbatim occurrences are untouched, got {out:?}"
    );
    assert!(
        out.starts_with("\\newcommand{\\qux}{x}") && out.ends_with("\\qux\n"),
        "the real definition and use are rewritten, got {out:?}"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_references_and_rename_environment_cross_file() {
    // `\newenvironment` in the root; balanced pairs in both files plus an
    // unbalanced `\begin` in the chapter (name-based, not pair-based).
    let dir = tempfile::tempdir().expect("temp dir");
    let part_src = "\\begin{myenv}\ny\n\\end{myenv}\n\\begin{myenv}\n";
    std::fs::write(dir.path().join("part.tex"), part_src).unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\documentclass{article}\n\
        \\newenvironment{myenv}{a}{b}\n\
        \\begin{document}\n\
        \\begin{myenv}\n\
        x\n\
        \\end{myenv}\n\
        \\input{part}\n\
        \\end{document}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let main_uri = path_to_file_uri(&main_path);
    did_open(&client, &main_uri, 1, main);
    let _ = recv_diagnostics(&client);

    let part_uri = path_to_file_uri(&dir.path().join("part.tex"));

    // References from the name in main's `\begin{myenv}`: every delimiter name in
    // both files; the `\newenvironment{myenv}` name only with the declaration flag.
    let uses = references(&client, 2, &main_uri, Position::new(3, 8), false);
    assert_eq!(uses.len(), 5, "2 in main + 3 in part, got {uses:?}");
    let with_decl = references(&client, 3, &main_uri, Position::new(3, 8), true);
    assert_eq!(with_decl.len(), 6, "plus the definition name");
    assert!(
        with_decl
            .iter()
            .any(|l| l.uri == main_uri && l.range.start == Position::new(1, 16)),
        "the declaration is the `\\newenvironment` name argument"
    );

    // Rename rewrites every delimiter and the definition name.
    let changes = rename(&client, 4, &main_uri, Position::new(3, 8), "blockx");
    let main_out = apply_edits(main, &changes[&main_uri]);
    assert!(
        main_out.contains("\\newenvironment{blockx}")
            && main_out.contains("\\begin{blockx}\nx\n\\end{blockx}"),
        "definition + main pair renamed, got {main_out:?}"
    );
    assert_eq!(
        apply_edits(part_src, &changes[&part_uri]),
        "\\begin{blockx}\ny\n\\end{blockx}\n\\begin{blockx}\n",
        "the unbalanced trailing \\begin is renamed too"
    );

    // A cursor in the body (not on a delimiter or name) declines.
    let in_body = prepare_rename(&client, 5, &main_uri, Position::new(4, 0));
    assert!(in_body.is_null(), "the body is not a name");

    // A built-in environment declines rename (no project definition).
    let builtin = rename(&client, 6, &main_uri, Position::new(2, 9), "doc");
    assert!(builtin.is_empty(), "`document` is not user-defined");

    shutdown(&client, server_thread);
}

#[test]
fn lsp_references_cref_command_word_still_resolves_labels() {
    // Precedence regression: the cursor on `\cref`'s control word sits inside the
    // reference's whole-command range, so the label path must win over the
    // command-name fallback (which would see the `cref` token instead).
    let (client, server_thread) = start_server(None);
    let abs = std::path::absolute("def.tex").expect("absolute path");
    let uri = path_to_file_uri(&abs);
    let doc = "\\label{a}\n\\cref{a}\n\\cref{a}\n";
    did_open(&client, &uri, 1, doc);
    let _ = recv_diagnostics(&client);

    let with_decl = references(&client, 2, &uri, Position::new(1, 2), true);
    assert_eq!(
        sorted_starts(with_decl),
        vec![
            Position::new(0, 0),
            Position::new(1, 0),
            Position::new(2, 0)
        ],
        "label resolution wins: the \\label declaration is included"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_definition_user_command_and_environment() {
    // Goto-definition jumps from a use to the definition-site name, across the
    // package-load edge into a local `.sty`.
    let dir = tempfile::tempdir().expect("temp dir");
    let sty_src = "\\newcommand{\\foo}{x}\n";
    std::fs::write(dir.path().join("mystyle.sty"), sty_src).unwrap();
    let main_path = dir.path().join("main.tex");
    let main = "\\documentclass{article}\n\
        \\usepackage{mystyle}\n\
        \\newenvironment{myenv}{a}{b}\n\
        \\begin{document}\n\
        \\foo\n\
        \\begin{myenv}\n\
        \\textbf{x}\n\
        \\end{myenv}\n\
        \\end{document}\n";
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let main_uri = path_to_file_uri(&main_path);
    did_open(&client, &main_uri, 1, main);
    let _ = recv_diagnostics(&client);

    let sty_uri = path_to_file_uri(&dir.path().join("mystyle.sty"));

    // Command use -> the `\foo` name inside the `.sty` definition.
    let defs = definition(&client, 2, &main_uri, Position::new(4, 2));
    assert_eq!(defs.len(), 1);
    assert_eq!(defs[0].uri, sty_uri);
    assert_eq!(
        defs[0].range,
        Range::new(Position::new(0, 12), Position::new(0, 16))
    );

    // Environment name -> the `\newenvironment{myenv}` name argument.
    let env_defs = definition(&client, 3, &main_uri, Position::new(5, 9));
    assert_eq!(env_defs.len(), 1);
    assert_eq!(env_defs[0].uri, main_uri);
    assert_eq!(
        env_defs[0].range,
        Range::new(Position::new(2, 16), Position::new(2, 21))
    );

    // A built-in with no project definition yields nothing.
    let builtin = definition(&client, 4, &main_uri, Position::new(6, 3));
    assert!(builtin.is_empty(), "`\\textbf` has no definition site");

    shutdown(&client, server_thread);
}

// ---------------------------------------------------------------------------
// Forward search (`textDocument/forwardSearch`).
//
// The "viewer" throughout is `badness debug echo-args`, which records its argv
// to a file: the one program guaranteed to exist wherever CI runs, and it shows
// exactly what `%f`/`%p`/`%l` expanded to.
// ---------------------------------------------------------------------------

/// `initializationOptions` configuring `badness debug echo-args --out <record>`
/// as the PDF viewer, with `args` appended after the recorder's own flags.
fn viewer_options(record: &std::path::Path, args: &[&str]) -> serde_json::Value {
    let mut argv = vec![
        "debug".to_owned(),
        "echo-args".to_owned(),
        "--out".to_owned(),
        record.display().to_string(),
    ];
    argv.extend(args.iter().map(|a| (*a).to_owned()));
    serde_json::json!({
        "forwardSearch": {
            "executable": env!("CARGO_BIN_EXE_badness"),
            "args": argv,
        }
    })
}

fn forward_search(client: &Connection, id: i32, uri: &Uri, position: Position) -> u8 {
    send_request(
        client,
        id,
        "textDocument/forwardSearch",
        serde_json::to_value(TextDocumentPositionParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            position,
        })
        .unwrap(),
    );
    let resp = loop {
        match recv(client) {
            Message::Response(resp) if resp.id == RequestId::from(id) => break resp,
            // Diagnostics for the `didOpen` may still be in flight.
            Message::Notification(_) => continue,
            other => panic!("expected the forwardSearch response, got {other:?}"),
        }
    };
    let result = resp
        .result()
        .expect("forwardSearch never fails the request");
    result["status"].as_u64().expect("a numeric status") as u8
}

/// The viewer runs in its own process, so the recording lands asynchronously.
/// Poll on the same ~5 s bound [`recv`] uses.
fn recorded_args(record: &std::path::Path) -> Vec<String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = std::fs::read_to_string(record) {
            return text.lines().map(str::to_owned).collect();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the viewer never wrote {}",
            record.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn forward_search_without_settings_is_unconfigured() {
    // No viewer configured: status 3, and nothing is spawned.
    let dir = tempfile::tempdir().unwrap();
    let main = "\\documentclass{article}\n\\begin{document}\nhi\n\\end{document}\n";
    let main_path = dir.path().join("main.tex");
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server(None);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    let _ = recv_diagnostics(&client);

    assert_eq!(forward_search(&client, 2, &uri, Position::new(2, 0)), 3);

    shutdown(&client, server_thread);
}

#[test]
fn forward_search_without_a_pdf_reports_failure() {
    // A configured viewer but an uncompiled project: status 2, so the client can
    // say "build it first" instead of the viewer opening onto nothing.
    let dir = tempfile::tempdir().unwrap();
    let main = "\\documentclass{article}\n\\begin{document}\nhi\n\\end{document}\n";
    let main_path = dir.path().join("main.tex");
    std::fs::write(&main_path, main).unwrap();
    let record = dir.path().join("viewer-args.txt");

    let (client, server_thread) = start_server(Some(viewer_options(&record, &["%p"])));
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    let _ = recv_diagnostics(&client);

    assert_eq!(forward_search(&client, 2, &uri, Position::new(2, 0)), 2);
    assert!(
        !record.exists(),
        "no viewer may be launched when the PDF is missing"
    );

    shutdown(&client, server_thread);
}

#[test]
fn forward_search_invokes_the_viewer_with_substituted_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let main = "\\documentclass{article}\n\\begin{document}\nhi\n\\end{document}\n";
    let main_path = dir.path().join("main.tex");
    std::fs::write(&main_path, main).unwrap();
    std::fs::write(dir.path().join("main.pdf"), "%PDF-1.7\n").unwrap();
    let record = dir.path().join("viewer-args.txt");

    let (client, server_thread) =
        start_server(Some(viewer_options(&record, &["%p", "%f", "%l", "%%f"])));
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    let _ = recv_diagnostics(&client);

    // Line 2 (0-based) is `hi`; SyncTeX counts from 1, so `%l` must be `3`.
    assert_eq!(forward_search(&client, 2, &uri, Position::new(2, 0)), 0);
    assert_eq!(
        recorded_args(&record),
        vec![
            dir.path().join("main.pdf").display().to_string(),
            main_path.display().to_string(),
            "3".to_owned(),
            "%f".to_owned(),
        ]
    );

    shutdown(&client, server_thread);
}

#[test]
fn forward_search_targets_the_root_documents_pdf_from_a_child() {
    // `%f` is the *cursor's* file (SyncTeX indexes per input file) while `%p` is
    // the *root's* PDF -- a `\input`ed child has no PDF of its own.
    let dir = tempfile::tempdir().unwrap();
    let main = "\\documentclass{article}\n\\begin{document}\n\\input{chapter}\n\\end{document}\n";
    let chapter = "Chapter text.\n";
    let main_path = dir.path().join("main.tex");
    let chapter_path = dir.path().join("chapter.tex");
    std::fs::write(&main_path, main).unwrap();
    std::fs::write(&chapter_path, chapter).unwrap();
    std::fs::write(dir.path().join("main.pdf"), "%PDF-1.7\n").unwrap();
    std::fs::write(dir.path().join("scratch.tex"), "\\input{chapter}\n").unwrap();
    let record = dir.path().join("viewer-args.txt");

    let (client, server_thread) = start_server(Some(viewer_options(&record, &["%p", "%f"])));
    let main_uri = path_to_file_uri(&main_path);
    let chapter_uri = path_to_file_uri(&chapter_path);
    did_open(&client, &main_uri, 1, main);
    let _ = recv_diagnostics(&client);
    did_open(&client, &chapter_uri, 1, chapter);
    let _ = recv_diagnostics(&client);

    assert_eq!(
        forward_search(&client, 2, &chapter_uri, Position::new(0, 0)),
        0
    );
    assert_eq!(
        recorded_args(&record),
        vec![
            dir.path().join("main.pdf").display().to_string(),
            chapter_path.display().to_string(),
        ],
        "%p must be the root's PDF while %f stays the cursor's file"
    );

    shutdown(&client, server_thread);
}

#[test]
fn forward_search_honors_build_pdf_dir_and_pdf_filename() {
    let dir = tempfile::tempdir().unwrap();
    let main = "\\documentclass{article}\n\\begin{document}\nhi\n\\end{document}\n";
    let main_path = dir.path().join("main.tex");
    std::fs::write(&main_path, main).unwrap();
    std::fs::write(
        dir.path().join("badness.toml"),
        "[build]\npdf-dir = \"out\"\npdf-filename = \"thesis\"\n",
    )
    .unwrap();
    std::fs::create_dir(dir.path().join("out")).unwrap();
    std::fs::write(dir.path().join("out/thesis.pdf"), "%PDF-1.7\n").unwrap();
    let record = dir.path().join("viewer-args.txt");

    let (client, server_thread) = start_server(Some(viewer_options(&record, &["%p"])));
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    let _ = recv_diagnostics(&client);

    assert_eq!(forward_search(&client, 2, &uri, Position::new(2, 0)), 0);
    assert_eq!(
        recorded_args(&record),
        vec![
            dir.path()
                .join("out")
                .join("thesis.pdf")
                .display()
                .to_string()
        ],
        "`pdf-filename` without an extension must still resolve to a .pdf"
    );

    shutdown(&client, server_thread);
}

#[test]
fn forward_search_honors_build_root_for_an_unseeded_parent() {
    // The classic layout: the root lives one directory above the chapter being
    // edited. The server seeds directories lazily, so opening only
    // `chapters/ch1.tex` never loads `../main.tex` and the include-graph scan
    // finds no root at all. `[build] root` is what makes this work.
    let dir = tempfile::tempdir().unwrap();
    let main =
        "\\documentclass{article}\n\\begin{document}\n\\input{chapters/ch1}\n\\end{document}\n";
    std::fs::write(dir.path().join("main.tex"), main).unwrap();
    std::fs::write(dir.path().join("main.pdf"), "%PDF-1.7\n").unwrap();
    std::fs::write(
        dir.path().join("badness.toml"),
        "[build]\nroot = \"main.tex\"\n",
    )
    .unwrap();
    std::fs::create_dir(dir.path().join("chapters")).unwrap();
    let chapter = "Chapter text.\n";
    let chapter_path = dir.path().join("chapters").join("ch1.tex");
    std::fs::write(&chapter_path, chapter).unwrap();
    let record = dir.path().join("viewer-args.txt");

    let (client, server_thread) = start_server(Some(viewer_options(&record, &["%p", "%f"])));
    let uri = path_to_file_uri(&chapter_path);
    did_open(&client, &uri, 1, chapter);
    let _ = recv_diagnostics(&client);

    assert_eq!(forward_search(&client, 2, &uri, Position::new(0, 0)), 0);
    // Compare *files*, not path spellings. This is the one branch where the root
    // comes from `[build] root`, which is absolutized against the config's own
    // directory -- and `Config::discover` reaches that directory by canonicalizing.
    // So on macOS `%p` comes back under `/private/var` while `%f`, taken straight
    // off the LSP URI, stays under `/var`. Which of the two spellings a viewer
    // receives is not what this test pins.
    let recorded: Vec<std::path::PathBuf> = recorded_args(&record)
        .iter()
        .map(|arg| {
            std::path::Path::new(arg)
                .canonicalize()
                .unwrap_or_else(|err| panic!("recorded viewer path `{arg}`: {err}"))
        })
        .collect();
    assert_eq!(
        recorded,
        vec![
            dir.path().join("main.pdf").canonicalize().unwrap(),
            chapter_path.canonicalize().unwrap(),
        ]
    );

    shutdown(&client, server_thread);
}

// ---------------------------------------------------------------------------
// Inverse search (viewer -> IPC -> `window/showDocument`).
// ---------------------------------------------------------------------------

/// Spawn an in-process server that advertises `window/showDocument` support and
/// points its inverse-search IPC at `ipc_dir`, so the test can play the viewer.
fn start_server_show_document(
    ipc_dir: &std::path::Path,
    roots: &[&std::path::Path],
) -> (Connection, std::thread::JoinHandle<()>) {
    let (server, client) = Connection::memory();
    let server_thread = std::thread::spawn(move || badness_dev::lsp::serve(server).unwrap());

    // `window.showDocument` and `workspaceFolders` are both read straight off the
    // raw `initialize` JSON by the server, so build the params as JSON rather
    // than round-tripping a partly-defaulted `InitializeParams`.
    let params = serde_json::json!({
        "capabilities": { "window": { "showDocument": { "support": true } } },
        "workspaceFolders": roots
            .iter()
            .map(|root| serde_json::json!({
                "uri": path_to_file_uri(root).as_str(),
                "name": "test",
            }))
            .collect::<Vec<_>>(),
        "initializationOptions": {
            "forwardSearch": { "ipcDir": ipc_dir.display().to_string() }
        },
    });
    send_request(&client, 1, "initialize", params);
    let resp = recv_response(&client);
    assert_eq!(resp.id, RequestId::from(1));
    let init: InitializeResult = serde_json::from_value(resp.result().unwrap()).unwrap();
    assert_server_capabilities(&init);
    send_notification(
        &client,
        "initialized",
        serde_json::to_value(InitializedParams {}).unwrap(),
    );
    (client, server_thread)
}

/// Block until the server has published its inverse-search advertisement.
///
/// The `initialize` response is sent before `main_loop` runs, so a test that
/// dials immediately can beat the server to its own socket. A real viewer runs
/// minutes later; this just restores that ordering.
fn wait_for_ipc_advertisement(ipc_dir: &std::path::Path) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let published = std::fs::read_dir(ipc_dir).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|e| e.path().extension().is_some_and(|ext| ext == "json"))
        });
        if published {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the server never published an inverse-search advertisement in {}",
            ipc_dir.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Wait for the server's `window/showDocument`, acking anything else on the way.
fn recv_show_document(client: &Connection) -> lsp_types::ShowDocumentParams {
    loop {
        match recv(client) {
            Message::Request(req) if req.method == "window/showDocument" => {
                let params = serde_json::from_value(req.params).expect("ShowDocumentParams");
                client
                    .sender
                    .send(Message::Response(Response::new_ok(
                        req.id,
                        serde_json::json!({ "success": true }),
                    )))
                    .unwrap();
                return params;
            }
            Message::Notification(_) => continue,
            // Ack any other server-initiated request (e.g. watcher registration).
            Message::Request(req) => {
                client
                    .sender
                    .send(Message::Response(Response::new_ok(
                        req.id,
                        serde_json::Value::Null,
                    )))
                    .unwrap();
            }
            other => panic!("expected window/showDocument, got {other:?}"),
        }
    }
}

#[test]
fn inverse_search_reveals_the_position_via_show_document() {
    let dir = tempfile::tempdir().unwrap();
    let ipc_dir = dir.path().join("ipc");
    let main = "\\documentclass{article}\n\\begin{document}\nhi\n\\end{document}\n";
    let main_path = dir.path().join("main.tex");
    std::fs::write(&main_path, main).unwrap();

    let (client, server_thread) = start_server_show_document(&ipc_dir, &[dir.path()]);
    let uri = path_to_file_uri(&main_path);
    did_open(&client, &uri, 1, main);
    wait_for_ipc_advertisement(&ipc_dir);

    // Play the viewer. The client blocks on the server's ack, so it has to run
    // off-thread: this test is both ends of the IPC at once.
    let viewer = {
        let (ipc_dir, main_path) = (ipc_dir.clone(), main_path.clone());
        std::thread::spawn(move || {
            badness_dev::ipc::send_inverse_search_in(&ipc_dir, &main_path, 3, 0)
        })
    };

    let params = recv_show_document(&client);
    assert_eq!(params.uri, uri);
    assert_eq!(params.take_focus, Some(true));
    assert_eq!(params.external, Some(false));
    // The wire is 1-based, LSP is 0-based, and the selection is collapsed.
    assert_eq!(
        params.selection,
        Some(Range {
            start: Position::new(2, 0),
            end: Position::new(2, 0),
        })
    );
    viewer.join().unwrap().expect("the server accepted");

    shutdown(&client, server_thread);
}

#[test]
fn inverse_search_declines_a_file_outside_the_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let ipc_dir = dir.path().join("ipc");
    let workspace = dir.path().join("workspace");
    std::fs::create_dir(&workspace).unwrap();

    let (client, server_thread) = start_server_show_document(&ipc_dir, &[&workspace]);
    wait_for_ipc_advertisement(&ipc_dir);

    // A file under neither the workspace root nor any open buffer: the server must
    // decline, so the viewer-side command can report that nobody owns it rather
    // than have this server answer for a project it knows nothing about.
    let stranger = dir.path().join("elsewhere.tex");
    let err = badness_dev::ipc::send_inverse_search_in(&ipc_dir, &stranger, 1, 0)
        .expect_err("no server owns this file");
    assert!(
        matches!(err, badness_dev::ipc::IpcError::NoServerForFile(_)),
        "{err:?}"
    );

    shutdown(&client, server_thread);
}

#[test]
fn a_client_without_show_document_support_never_advertises() {
    // Inverse search ends in `window/showDocument`; a server that cannot finish
    // the job must not claim the request from one that can.
    let dir = tempfile::tempdir().unwrap();
    let ipc_dir = dir.path().join("ipc");
    let (client, server_thread) = start_server(Some(serde_json::json!({
        "forwardSearch": { "ipcDir": ipc_dir.display().to_string() }
    })));

    let err =
        badness_dev::ipc::send_inverse_search_in(&ipc_dir, &dir.path().join("main.tex"), 1, 0)
            .expect_err("nothing should be listening");
    assert!(
        matches!(err, badness_dev::ipc::IpcError::NoServer),
        "{err:?}"
    );

    shutdown(&client, server_thread);
}

#[test]
fn lsp_preserves_ambiguous_dollar_math() {
    let (client, server_thread) = start_server(None);
    let uri: Uri = "file:///ambiguous-dollars.tex".parse().unwrap();
    let doc = "We define $$. Then\n$$\na = b\n$$\n\nOther   prose.\n";
    did_open(&client, &uri, 1, doc);
    recv_diagnostics(&client);
    send_request(
        &client,
        2,
        "textDocument/rangeFormatting",
        serde_json::to_value(DocumentRangeFormattingParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            range: Range::new(Position::new(0, 1), Position::new(0, 3)),
            options: FormattingOptions {
                tab_size: 2,
                insert_spaces: true,
                ..Default::default()
            },
            work_done_progress_params: Default::default(),
        })
        .unwrap(),
    );
    let edits: Vec<TextEdit> =
        serde_json::from_value(recv_response(&client).result().unwrap()).unwrap();
    assert!(edits.is_empty());
    let edit = one_formatting_edit(&client, &uri, 3);
    assert_eq!(edit.new_text, doc.replace("Other   prose.", "Other prose."));
    shutdown(&client, server_thread);
}

#[test]
fn lsp_rename_checks_every_document_that_sees_a_shared_edit() {
    for (a_body, b_body, shared, expected_files) in [
        (
            "\\label{key}\\ref{key}",
            "\\label{key}\\ref{key}",
            "% shared",
            1,
        ),
        (
            "\\label{key}\\ref{key}",
            "\\label{key}\\ref{key}",
            "\\ref{key}",
            0,
        ),
        ("\\ref{key}", "\\ref{key}", "\\label{key}", 3),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("a.tex");
        let uri = path_to_file_uri(&root);
        let document = |body| {
            format!(
                "\\documentclass{{article}}\n\\input{{shared}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n"
            )
        };
        let a = document(a_body);
        std::fs::write(&root, &a).unwrap();
        std::fs::write(dir.path().join("b.tex"), document(b_body)).unwrap();
        std::fs::write(dir.path().join("shared.tex"), shared).unwrap();

        let (client, thread) = start_server(None);
        did_open(&client, &uri, 1, &a);
        assert!(recv_diagnostics(&client).diagnostics.is_empty());
        let cursor = Position::new(3, (a_body.rfind("{key}").unwrap() + 2) as u32);
        let b_uri = path_to_file_uri(&dir.path().join("b.tex"));
        let found = definition(&client, 2, &uri, cursor);
        assert_eq!(found.len(), 1);
        assert_ne!(found[0].uri, b_uri);
        let refs = references(&client, 3, &uri, cursor, false);
        assert_eq!(refs.iter().any(|loc| loc.uri == b_uri), expected_files == 3);
        let prepared = prepare_rename(&client, 4, &uri, cursor);
        assert_eq!(prepared.is_null(), expected_files == 0);
        let changes = rename(&client, 5, &uri, cursor, "new");
        assert_eq!(changes.len(), expected_files, "{changes:?}");
        if expected_files == 1 {
            assert!(changes.contains_key(&uri));
        }
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_rename_shared_bibliography_entry_reaches_both_documents() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.tex");
    let b = dir.path().join("b.tex");
    let bib = dir.path().join("shared.bib");
    let source = "\\documentclass{article}\n\\bibliography{shared}\n\\cite{key}\n";
    for path in [&a, &b] {
        std::fs::write(path, source).unwrap();
    }
    std::fs::write(
        &bib,
        "@book{KEY, title={Book}, author={Jane Smith}, year={2025}}\n",
    )
    .unwrap();
    let (client, thread) = start_server(None);
    let a_uri = path_to_file_uri(&a);
    did_open(&client, &a_uri, 1, source);
    assert!(recv_diagnostics(&client).diagnostics.is_empty());
    let changes = rename(&client, 2, &a_uri, Position::new(2, 7), "new");
    assert_eq!(changes.len(), 3);
    for path in [&a, &b, &bib] {
        assert_eq!(changes[&path_to_file_uri(path)].len(), 1);
    }
    shutdown(&client, thread);
}

#[test]
fn lsp_citation_rename_checks_conflicts_in_every_affected_scope() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.tex");
    let other_bib = dir.path().join("other.bib");
    let a_source = "\\documentclass{article}\n\\bibliography{shared}\n\\cite{key}\n";
    let entry =
        |key| format!("@book{{{key}, title={{Book}}, author={{Jane Smith}}, year={{2025}}}}\n");
    let other_source = entry("Kelvin");
    for (path, text) in [
        (a.clone(), a_source.to_owned()),
        (
            dir.path().join("b.tex"),
            a_source.replace("{shared}", "{shared,other}"),
        ),
        (dir.path().join("shared.bib"), entry("KEY")),
        (other_bib.clone(), other_source.clone()),
    ] {
        std::fs::write(path, text).unwrap();
    }

    let (client, thread) = start_server(None);
    let uri = path_to_file_uri(&a);
    did_open(&client, &uri, 1, a_source);
    let _ = recv_diagnostics(&client);
    let cursor = Position::new(2, 7);
    assert_eq!(rename(&client, 2, &uri, cursor, "new").len(), 3);
    assert_eq!(rename(&client, 3, &uri, cursor, "kEy").len(), 3);
    // The folded index can report a possible conflict for a distinct key.
    assert_eq!(rename(&client, 4, &uri, cursor, "kelvin").len(), 3);
    assert!(rename(&client, 5, &uri, cursor, "KELVIN").is_empty());

    let updated = other_source + &entry("NEW");
    did_open(&client, &path_to_file_uri(&other_bib), 1, &updated);
    let _ = recv_diagnostics(&client);
    assert!(rename(&client, 6, &uri, cursor, "new").is_empty());
    shutdown(&client, thread);
}

#[test]
fn lsp_rename_keeps_uses_in_wrappers_without_root_markers() {
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("shared.tex");
    let shared_source = "\\label{key}\n";
    let wrapper = "\\input{preamble}\n\\input{shared}\n\\ref{key}\n\\end{document}\n";
    for (file, source) in [
        (
            "main.tex",
            "\\documentclass{article}\n\\input{shared}\n\\ref{key}\n",
        ),
        (
            "preamble.tex",
            "\\documentclass{article}\n\\begin{document}\n",
        ),
        ("wrapper.tex", wrapper),
        ("shared.tex", shared_source),
    ] {
        std::fs::write(dir.path().join(file), source).unwrap();
    }
    let (client, thread) = start_server(None);
    let uri = path_to_file_uri(&shared);
    did_open(&client, &uri, 1, shared_source);
    let _ = recv_diagnostics(&client);
    let changes = rename(&client, 2, &uri, Position::new(0, 8), "new");
    assert_eq!(changes.len(), 3, "{changes:?}");
    assert_eq!(
        apply_edits(
            wrapper,
            &changes[&path_to_file_uri(&dir.path().join("wrapper.tex"))]
        ),
        wrapper.replace("{key}", "{new}")
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_rename_corrects_unresolved_references_in_one_document() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let source = "\\documentclass{article}\n\\input{part}\n\\label{actual}\\ref{misspelled}\n";
    let part = "\\ref{misspelled}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(dir.path().join("part.tex"), part).unwrap();
    let (client, thread) = start_server(None);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    let _ = recv_diagnostics(&client);
    let cursor = Position::new(2, 21);
    assert!(!prepare_rename(&client, 2, &uri, cursor).is_null());
    let changes = rename(&client, 3, &uri, cursor, "actual");
    assert_eq!(changes.len(), 2);
    assert_eq!(
        apply_edits(source, &changes[&uri]),
        source.replace("{misspelled}", "{actual}")
    );
    assert_eq!(
        apply_edits(
            part,
            &changes[&path_to_file_uri(&dir.path().join("part.tex"))]
        ),
        "\\ref{actual}\n",
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_rename_accepts_repeated_declarations_of_the_same_subfiles_parent() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let source =
        "\\documentclass{article}\n\\usepackage{subfiles}\n\\subfile{part}\n\\label{key}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(dir.path().join("part.tex"),
        "\\iftrue\n\\documentclass[main.tex]{subfiles}\n\\else\n\\documentclass[./main]{subfiles}\n\\fi\n\\ref{key}\n",
    ).unwrap();
    let (client, thread) = start_server(None);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    let _ = recv_diagnostics(&client);
    let changes = rename(&client, 2, &uri, Position::new(3, 8), "new");
    assert_eq!(changes.len(), 2, "{changes:?}");
    shutdown(&client, thread);
}

#[cfg(unix)]
#[test]
fn lsp_rename_refuses_edits_to_a_definition_tracked_through_two_paths() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.tex");
    let b = dir.path().join("b.tex");
    let shared = dir.path().join("shared.tex");
    let alias = dir.path().join("alias.tex");
    let def = "\\label{key}\n";
    let a_source = "\\documentclass{article}\n\\input{alias}\n\\ref{key}\n";
    for (path, source) in [
        (&a, a_source),
        (
            &b,
            "\\documentclass{article}\n\\input{shared}\n\\ref{key}\n",
        ),
        (&shared, def),
    ] {
        std::fs::write(path, source).unwrap();
    }
    std::os::unix::fs::symlink(&shared, &alias).unwrap();
    let (client, thread) = start_server(None);
    let a_uri = path_to_file_uri(&a);
    let alias_uri = path_to_file_uri(&alias);
    did_open(&client, &alias_uri, 1, def);
    let _ = recv_diagnostics(&client);
    did_open(&client, &a_uri, 1, a_source);
    let _ = recv_diagnostics(&client);
    let cursor = Position::new(2, 6);
    let found = definition(&client, 2, &a_uri, cursor);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].uri, alias_uri);
    assert!(prepare_rename(&client, 3, &a_uri, cursor).is_null());
    assert!(rename(&client, 4, &a_uri, cursor, "new").is_empty());
    shutdown(&client, thread);
}

#[test]
fn lsp_rename_includes_references_from_a_class_only_preamble() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let preamble = dir.path().join("preamble.tex");
    let source = "\\input{preamble}\n\\begin{document}\n\\label{key}\n\\end{document}\n";
    let callback = "\\documentclass{article}\n\\AtBeginDocument{\\ref{key}}\n";
    std::fs::write(&main, source).unwrap();
    std::fs::write(&preamble, callback).unwrap();
    let (client, thread) = start_server(None);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    let _ = recv_diagnostics(&client);
    let changes = rename(&client, 2, &uri, Position::new(2, 8), "new");
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert_eq!(
        apply_edits(callback, &changes[&path_to_file_uri(&preamble)]),
        callback.replace("{key}", "{new}"),
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_rename_reaches_a_subfile_whose_parent_delegates_its_body() {
    let dir = tempfile::tempdir().unwrap();
    let complete = dir.path().join("complete.tex");
    let chapter = dir.path().join("chapter.tex");
    let source = "\\documentclass{article}\n\\usepackage{subfiles}\n\\AtBeginDocument{\\label{key}}\n\\begin{document}\nHello.\n\\end{document}\n";
    let chapter_source =
        "\\documentclass[main.tex]{subfiles}\n\\begin{document}\n\\ref{key}\n\\end{document}\n";
    std::fs::write(&complete, source).unwrap();
    std::fs::write(dir.path().join("main.tex"), "\\input{complete}\n").unwrap();
    std::fs::write(&chapter, chapter_source).unwrap();

    let (client, thread) = start_server(None);
    let uri = path_to_file_uri(&complete);
    did_open(&client, &uri, 1, source);
    let _ = recv_diagnostics(&client);
    let cursor = Position::new(2, 25);
    let changes = rename(&client, 2, &uri, cursor, "new");
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert_eq!(
        apply_edits(chapter_source, &changes[&path_to_file_uri(&chapter)]),
        chapter_source.replace("{key}", "{new}"),
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_hover_reads_aux_from_a_wrapper() {
    for (configured, aliased) in [
        (false, false),
        (true, false),
        #[cfg(unix)]
        (true, true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir(&project).unwrap();
        let main = project.join("main.tex");
        let source = "\\documentclass{article}\n\\begin{document}\n\\section{Intro}\\label{key}\n\\include{chapter}\n\\ref{key}\\ref{chapter}\n\\end{document}\n";
        std::fs::write(&main, source).unwrap();
        std::fs::write(project.join("draft.tex"), "\\input{main}\n").unwrap();
        std::fs::write(project.join("draft.aux"), "\\newlabel{key}{{7}{1}}\n").unwrap();
        std::fs::write(
            project.join("chapter.tex"),
            "\\section{Chapter}\\label{chapter}\n",
        )
        .unwrap();
        std::fs::write(project.join("chapter.aux"), "\\newlabel{chapter}{{8}{2}}\n").unwrap();
        if configured {
            std::fs::write(
                project.join("badness.toml"),
                "[build]\nroot = \"draft.tex\"\n",
            )
            .unwrap();
        }
        let main = if aliased {
            #[cfg(unix)]
            {
                let alias = dir.path().join("alias");
                std::os::unix::fs::symlink(&project, &alias).unwrap();
                alias.join("main.tex")
            }
            #[cfg(not(unix))]
            unreachable!()
        } else {
            main
        };
        let (client, thread) = start_server(None);
        let uri = path_to_file_uri(&main);
        did_open(&client, &uri, 1, source);
        let _ = recv_diagnostics(&client);
        assert_eq!(
            hover_markdown(&client, 2, &uri, Position::new(4, 6)).as_deref(),
            Some("Section 7 (Intro)"),
        );
        assert_eq!(
            hover_markdown(&client, 3, &uri, Position::new(4, 15)).as_deref(),
            Some("Section 8 (Chapter)"),
        );
        shutdown(&client, thread);
    }
}

#[test]
fn lsp_label_resolution_uses_the_preamble_of_an_included_body() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let part = dir.path().join("part.tex");
    let preamble = "\\documentclass{article}\n\\AtBeginDocument{\\label{key}}\n\\input{part}\n";
    let body = "\\begin{document}\n\\ref{key}\n\\end{document}\n";
    std::fs::write(&main, preamble).unwrap();
    std::fs::write(&part, body).unwrap();
    std::fs::write(main.with_extension("aux"), "\\newlabel{key}{{7}{1}}\n").unwrap();

    let (client, thread) = start_server(None);
    let uri = path_to_file_uri(&part);
    did_open(&client, &uri, 1, body);
    let _ = recv_diagnostics(&client);
    let cursor = Position::new(1, 6);
    let preview = hover_markdown(&client, 2, &uri, cursor).unwrap();
    assert!(preview.contains('7'), "{preview}");
    let changes = rename(&client, 3, &uri, cursor, "new");
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert_eq!(
        apply_edits(preamble, &changes[&path_to_file_uri(&main)]),
        preamble.replace("{key}", "{new}")
    );
    assert_eq!(
        apply_edits(body, &changes[&uri]),
        body.replace("{key}", "{new}")
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_rename_updates_labels_in_both_conditional_branches() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let source = "\\documentclass{article}\n\\begin{document}\n\\iftrue\\label{key}\\else\\label{key}\\fi\n\\ref{key}\n\\end{document}\n";
    std::fs::write(&main, source).unwrap();

    let (client, thread) = start_server(None);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, source);
    let _ = recv_diagnostics(&client);
    let cursor = Position::new(3, 6);
    assert!(!prepare_rename(&client, 2, &uri, cursor).is_null());
    let changes = rename(&client, 3, &uri, cursor, "new");
    assert_eq!(
        apply_edits(source, &changes[&uri]),
        source.replace("{key}", "{new}")
    );
    shutdown(&client, thread);
}

#[test]
fn lsp_split_document_wrapper_resolves_labels_from_both_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let preamble = dir.path().join("preamble.tex");
    let body = dir.path().join("body.tex");
    let main_source = "\\input{preamble}\n\\AtBeginDocument{\\ref{missing}}\n\\input{body}\n";
    let preamble_source = "\\documentclass{article}\n\\AtBeginDocument{\\label{key}}\n";
    let body_source = "\\begin{document}\n\\ref{key}\n\\end{document}\n";
    for (path, source) in [
        (&main, main_source),
        (&preamble, preamble_source),
        (&body, body_source),
    ] {
        std::fs::write(path, source).unwrap();
    }

    let (client, thread) = start_server(None);
    let uri = path_to_file_uri(&main);
    did_open(&client, &uri, 1, main_source);
    let diagnostics = recv_diagnostics(&client);
    assert!(
        rule_codes(&diagnostics)
            .iter()
            .any(|code| code == "undefined-ref")
    );

    let body_uri = path_to_file_uri(&body);
    did_open(&client, &body_uri, 1, body_source);
    let _ = recv_diagnostics(&client);
    let changes = rename(&client, 2, &body_uri, Position::new(1, 6), "new");
    assert_eq!(changes.len(), 2, "{changes:?}");
    for (path, source) in [(&preamble, preamble_source), (&body, body_source)] {
        assert_eq!(
            apply_edits(source, &changes[&path_to_file_uri(path)]),
            source.replace("{key}", "{new}"),
        );
    }
    shutdown(&client, thread);
}

#[test]
fn lsp_rename_updates_shared_conditional_labels_in_both_documents() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.tex");
    let b = dir.path().join("b.tex");
    let shared = dir.path().join("shared.tex");
    let document = "\\documentclass{article}\n\\begin{document}\n\\input{shared}\n\\ref{key}\n\\end{document}\n";
    let branches = "\\iftrue\\label{key}\\else\\label{key}\\fi\n\\ref{key}\n";
    let files = [(&a, document), (&b, document), (&shared, branches)];
    for (path, source) in files {
        std::fs::write(path, source).unwrap();
    }

    let (client, thread) = start_server(None);
    let uri = path_to_file_uri(&shared);
    did_open(&client, &uri, 1, branches);
    let _ = recv_diagnostics(&client);
    let cursor = Position::new(1, 6);
    assert!(!prepare_rename(&client, 2, &uri, cursor).is_null());
    let changes = rename(&client, 3, &uri, cursor, "new");
    assert_eq!(changes.len(), 3, "{changes:?}");
    for (path, source) in files {
        assert_eq!(
            apply_edits(source, &changes[&path_to_file_uri(path)]),
            source.replace("{key}", "{new}"),
        );
    }
    shutdown(&client, thread);
}

#[test]
fn lsp_rename_ignores_inactive_document_markers() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.tex");
    let chapter = dir.path().join("chapter.tex");
    let document = "\\documentclass{article}\n\\begin{document}\n\\label{key}\n\\input{chapter}\n\\end{document}\n";
    let fragment = "\\iffalse\n\\documentclass{article}\n\n\\begin{document}\n\\end{document}\n\\fi\n\\ref{key}\n";
    std::fs::write(&main, document).unwrap();
    std::fs::write(&chapter, fragment).unwrap();

    let (client, thread) = start_server(None);
    let uri = path_to_file_uri(&chapter);
    did_open(&client, &uri, 1, fragment);
    let _ = recv_diagnostics(&client);
    let changes = rename(&client, 2, &uri, Position::new(6, 6), "new");
    assert_eq!(changes.len(), 2, "{changes:?}");
    for (path, source) in [(&main, document), (&chapter, fragment)] {
        assert_eq!(
            apply_edits(source, &changes[&path_to_file_uri(path)]),
            source.replace("{key}", "{new}"),
        );
    }
    shutdown(&client, thread);
}
