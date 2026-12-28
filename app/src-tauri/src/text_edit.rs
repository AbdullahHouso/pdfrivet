//! Commands for editing the text already on a page. Thin wrappers around
//! `rivet-core` (see `textedit`).

use rivet_core::textedit::{EditablePage, LineChange, LineOutcome};
use rivet_core::{DocId, Error, SnapshotId, fonts};
use serde::Serialize;
use tauri::State;

use crate::{AppState, blocking};

/// A line was changed: the state before it, for undo, and what was done.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LineChanged {
    snapshot: SnapshotId,
    outcome: LineOutcome,
}

/// The lines of text on a page that can be edited.
#[tauri::command]
pub(crate) async fn editable_lines(
    doc_id: DocId,
    page: u32,
    state: State<'_, AppState>,
) -> Result<EditablePage, Error> {
    let engine = state.engine()?.clone();
    blocking(move || {
        // Lines say which installed font could replace theirs. Finding the
        // fonts the first time is slow, and on the PDFium thread would hold up
        // every page.
        fonts::prepare();
        engine.editable_lines(doc_id, page)
    })
    .await
}

/// What `change_line` would do, without doing it.
#[tauri::command]
pub(crate) async fn check_line(
    doc_id: DocId,
    page: u32,
    change: LineChange,
    state: State<'_, AppState>,
) -> Result<LineOutcome, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.check_line(doc_id, page, change)).await
}

/// Gives a line of a page new text.
#[tauri::command]
pub(crate) async fn change_line(
    doc_id: DocId,
    page: u32,
    change: LineChange,
    state: State<'_, AppState>,
) -> Result<LineChanged, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.change_line(doc_id, page, change))
        .await
        .map(|(snapshot, outcome)| LineChanged { snapshot, outcome })
}

/// Undo or redo of a changed line; returns the state it replaced.
#[tauri::command]
pub(crate) async fn swap_page_snapshot(
    doc_id: DocId,
    page: u32,
    snapshot: SnapshotId,
    state: State<'_, AppState>,
) -> Result<SnapshotId, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.swap_page_snapshot(doc_id, page, snapshot)).await
}
