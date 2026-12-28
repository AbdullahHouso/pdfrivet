//! PDFRivet desktop app: a thin Tauri layer over `rivet-core`.
//!
//! - Commands (`open_document`, `get_outline`, …) are called from the UI with `invoke`.
//! - Page images are served by the `rivet://` protocol (see [`page_protocol`]),
//!   which sends raw pixels instead of encoded PNGs for speed.
//! - Files opened from the OS ("Open with", double-click, a second launch) are
//!   queued and announced to the UI with the `open-files` event.

mod default_app;
mod folders;
mod html_pdf;
#[cfg(windows)]
mod taskbar_tabs;
mod text_edit;
mod tools;

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use rivet_core::{
    Annotation, DocId, DocInfo, Engine, Error, ErrorCode, FieldChange, FormField, OutlineItem,
    PageLink, PageRect, Rotation, SearchBatch, SearchQuery, StampImage, TextRange,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State, http};
use tauri_plugin_window_state::StateFlags;

/// App-wide state. The engine is `None` if PDFium failed to load at startup.
pub(crate) struct AppState {
    engine: Option<Engine>,
    startup_error: Option<String>,
    /// PDFs passed in by the OS before the UI was ready to receive them.
    pending_files: Mutex<Vec<PathBuf>>,
}

impl AppState {
    pub(crate) fn engine(&self) -> Result<&Engine, Error> {
        self.engine.as_ref().ok_or_else(|| {
            Error::new(
                ErrorCode::LibraryNotFound,
                self.startup_error.clone().unwrap_or_default(),
            )
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OpenedDocument {
    pub(crate) doc_id: DocId,
    pub(crate) info: DocInfo,
}

/// Runs a blocking engine call off the async runtime.
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| Error::new(ErrorCode::Internal, e.to_string()))?
}

#[tauri::command]
async fn open_document(
    path: PathBuf,
    password: Option<String>,
    state: State<'_, AppState>,
) -> Result<OpenedDocument, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.open(&path, password))
        .await
        .map(|(doc_id, info)| OpenedDocument { doc_id, info })
}

/// Facts about a document that is already open, for a window taking over its tab.
#[tauri::command]
async fn document_info(doc_id: DocId, state: State<'_, AppState>) -> Result<DocInfo, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.info(doc_id)).await
}

#[tauri::command]
async fn get_outline(doc_id: DocId, state: State<'_, AppState>) -> Result<Vec<OutlineItem>, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.outline(doc_id)).await
}

#[tauri::command]
async fn get_annotations_from(
    doc_id: DocId,
    first: u32,
    state: State<'_, AppState>,
) -> Result<rivet_core::AnnotationBatch, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.annotations_from(doc_id, first)).await
}

#[tauri::command]
async fn set_outline(
    doc_id: DocId,
    items: Vec<OutlineItem>,
    state: State<'_, AppState>,
) -> Result<(), Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.set_outline(doc_id, items)).await
}

#[tauri::command]
async fn get_links(
    doc_id: DocId,
    page: u32,
    state: State<'_, AppState>,
) -> Result<Vec<PageLink>, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.links(doc_id, page)).await
}

#[tauri::command]
async fn get_form_fields(
    doc_id: DocId,
    page: u32,
    state: State<'_, AppState>,
) -> Result<Vec<FormField>, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.form_fields(doc_id, page)).await
}

#[tauri::command]
async fn change_field(
    doc_id: DocId,
    page: u32,
    field: u32,
    change: FieldChange,
    state: State<'_, AppState>,
) -> Result<(), Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.change_field(doc_id, page, field, change)).await
}

/// The text of a range of characters (for copying).
#[tauri::command]
async fn get_text(
    doc_id: DocId,
    range: TextRange,
    state: State<'_, AppState>,
) -> Result<String, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.text(doc_id, range)).await
}

/// Searches from page `first` on; returns after a batch of pages (continue from `nextPage`).
#[tauri::command]
async fn search_document(
    doc_id: DocId,
    query: SearchQuery,
    first: u32,
    state: State<'_, AppState>,
) -> Result<SearchBatch, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.search(doc_id, query, first)).await
}

/// Fonts that text boxes can use: PDFRivet's own, then the installed ones.
/// Looks at the system's font folders, so it runs off the main thread.
#[tauri::command]
async fn list_fonts() -> Result<Vec<rivet_core::FontInfo>, Error> {
    blocking(|| {
        rivet_core::fonts::refresh();
        Ok(rivet_core::fonts::list())
    })
    .await
}

/// Looks for fonts installed or removed since the last time; true if there were any.
#[tauri::command]
async fn refresh_fonts() -> Result<bool, Error> {
    blocking(|| Ok(rivet_core::fonts::refresh())).await
}

/// The size (points) a text box needs for its text.
#[tauri::command]
async fn measure_text(
    text: String,
    style: rivet_core::TextStyle,
) -> Result<rivet_core::TextBoxSize, Error> {
    blocking(move || Ok(rivet_core::measure_text(&text, &style))).await
}

/// The name of the user signed in to the OS (the default author of annotations).
#[tauri::command]
fn user_name() -> String {
    ["USERNAME", "USER", "LOGNAME"]
        .iter()
        .find_map(|var| std::env::var(var).ok().filter(|v| !v.is_empty()))
        .unwrap_or_default()
}

#[tauri::command]
async fn get_annotations(
    doc_id: DocId,
    page: u32,
    state: State<'_, AppState>,
) -> Result<Vec<Annotation>, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.annotations(doc_id, page)).await
}

/// Adds an annotation; returns its id.
#[tauri::command]
async fn add_annotation(
    doc_id: DocId,
    page: u32,
    annotation: Annotation,
    state: State<'_, AppState>,
) -> Result<String, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.add_annotation(doc_id, page, annotation)).await
}

/// Changes an annotation (found by its id); returns its id.
#[tauri::command]
async fn update_annotation(
    doc_id: DocId,
    page: u32,
    annotation: Annotation,
    state: State<'_, AppState>,
) -> Result<String, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.update_annotation(doc_id, page, annotation)).await
}

/// Permanently removes what is under `areas` of a page.
#[tauri::command]
async fn redact(
    doc_id: DocId,
    page: u32,
    areas: Vec<PageRect>,
    state: State<'_, AppState>,
) -> Result<(), Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.redact(doc_id, page, areas)).await
}

#[tauri::command]
async fn restore_annotation(
    doc_id: DocId,
    page: u32,
    id: String,
    state: State<'_, AppState>,
) -> Result<(), Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.restore_annotation(doc_id, page, id)).await
}

#[tauri::command]
async fn set_annotation_hidden(
    doc_id: DocId,
    page: u32,
    id: String,
    hidden: bool,
    state: State<'_, AppState>,
) -> Result<(), Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.set_annotation_hidden(doc_id, page, id, hidden)).await
}

/// What comes before the pixels in `add_image_stamp`'s body.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StampRequest {
    doc_id: DocId,
    page: u32,
    annotation: Annotation,
    width: u32,
    height: u32,
}

/// Places a picture (a signature) as a stamp; returns its id. The body is
/// binary, so the pixels don't go through JSON: the length of a JSON header
/// (`u32`, little-endian), the header ([`StampRequest`]), then RGBA pixels.
#[tauri::command]
async fn add_image_stamp(
    request: tauri::ipc::Request<'_>,
    state: State<'_, AppState>,
) -> Result<String, Error> {
    let bad = |detail: &str| Error::new(ErrorCode::Internal, detail);
    let tauri::ipc::InvokeBody::Raw(body) = request.body() else {
        return Err(bad("expected a binary body"));
    };
    let header_len = body
        .get(..4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .ok_or_else(|| bad("missing header length"))?;
    let header = body
        .get(4..4 + header_len)
        .ok_or_else(|| bad("missing header"))?;
    let stamp: StampRequest = serde_json::from_slice(header).map_err(|e| bad(&e.to_string()))?;
    let image = StampImage {
        width: stamp.width,
        height: stamp.height,
        rgba: body[4 + header_len..].to_vec(),
    };
    let engine = state.engine()?.clone();
    blocking(move || engine.add_image_stamp(stamp.doc_id, stamp.page, stamp.annotation, image))
        .await
}

#[tauri::command]
async fn delete_annotation(
    doc_id: DocId,
    page: u32,
    id: String,
    state: State<'_, AppState>,
) -> Result<(), Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.delete_annotation(doc_id, page, id)).await
}

#[tauri::command]
async fn save_document(
    doc_id: DocId,
    path: PathBuf,
    state: State<'_, AppState>,
) -> Result<(), Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.save(doc_id, &path)).await
}

#[tauri::command]
async fn document_properties(
    doc_id: DocId,
    state: State<'_, AppState>,
) -> Result<rivet_core::metadata::DocProperties, Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.properties(doc_id)).await
}

#[tauri::command]
async fn set_metadata(
    doc_id: DocId,
    metadata: rivet_core::metadata::Metadata,
    state: State<'_, AppState>,
) -> Result<(), Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.set_metadata(doc_id, metadata)).await
}

#[tauri::command]
async fn list_printers() -> Result<Vec<rivet_core::print::PrinterInfo>, Error> {
    blocking(rivet_core::print::list_printers).await
}

/// Where a page lands on the paper, for the print preview (same maths as printing).
#[tauri::command]
fn print_placement(
    page_width: f32,
    page_height: f32,
    paper_width_mm: f32,
    paper_height_mm: f32,
    scaling: rivet_core::print::Scaling,
    orientation: rivet_core::print::Orientation,
) -> rivet_core::print::Placement {
    use rivet_core::print::{DEFAULT_MARGIN_PT, MM_TO_PT, place_page};
    place_page(
        page_width,
        page_height,
        paper_width_mm * MM_TO_PT,
        paper_height_mm * MM_TO_PT,
        DEFAULT_MARGIN_PT,
        scaling,
        orientation,
    )
}

/// Shows the printer driver's own settings window (Windows). Returns `null` if
/// cancelled.
#[cfg(windows)]
#[tauri::command]
async fn printer_properties(
    window: tauri::WebviewWindow,
    printer: String,
    current: Option<Vec<u8>>,
) -> Result<Option<serde_json::Value>, Error> {
    let hwnd = window
        .hwnd()
        .map_err(|e| Error::new(ErrorCode::Internal, e.to_string()))?
        .0 as isize;
    blocking(move || {
        rivet_core::print::printer_properties(hwnd, &printer, current.as_deref())
            .map(|p| p.map(|p| serde_json::to_value(p).unwrap_or_default()))
    })
    .await
}

/// Other systems have no driver settings window; the dialog hides the button.
#[cfg(not(windows))]
#[tauri::command]
async fn printer_properties(
    _window: tauri::WebviewWindow,
    _printer: String,
    _current: Option<Vec<u8>>,
) -> Result<Option<serde_json::Value>, Error> {
    Ok(None)
}

#[tauri::command]
async fn print_document(
    doc_id: DocId,
    settings: rivet_core::print::PrintSettings,
    printer_settings: Option<Vec<u8>>,
    state: State<'_, AppState>,
) -> Result<(), Error> {
    let engine = state.engine()?.clone();
    blocking(move || engine.print(doc_id, settings, printer_settings)).await
}

#[tauri::command]
fn set_visible_pages(
    doc_id: DocId,
    first: u32,
    last: u32,
    state: State<'_, AppState>,
) -> Result<(), Error> {
    state.engine()?.set_visible_pages(doc_id, first, last);
    Ok(())
}

#[tauri::command]
fn close_document(doc_id: DocId, state: State<'_, AppState>) -> Result<(), Error> {
    state.engine()?.close(doc_id);
    Ok(())
}

/// Returns (and clears) the PDFs the OS asked us to open before the UI was ready.
#[tauri::command]
fn take_pending_files(state: State<'_, AppState>) -> Vec<PathBuf> {
    state
        .pending_files
        .lock()
        .map(|mut files| std::mem::take(&mut *files))
        .unwrap_or_default()
}

/// Which of the given paths still exist (for the recent-files list).
#[tauri::command]
fn files_exist(paths: Vec<PathBuf>) -> Vec<bool> {
    paths.iter().map(|p| p.is_file()).collect()
}

/// Whether PDFRivet opens PDF files by default; `None` if that can't be told or
/// changed here (a development build on Linux, for one).
#[tauri::command]
async fn is_default_pdf_app(app: AppHandle) -> Result<Option<bool>, Error> {
    blocking(move || Ok(default_app::is_default(&app))).await
}

/// Makes PDFRivet the default for PDF files, or opens the system settings where
/// the user can (Windows).
#[tauri::command]
async fn make_default_pdf_app(app: AppHandle) -> Result<default_app::Outcome, Error> {
    blocking(move || {
        default_app::make_default(&app).map_err(|e| Error::new(ErrorCode::Internal, e))
    })
    .await
}

/// Keeps only existing files from command-line style arguments.
fn files_from_args(args: impl IntoIterator<Item = String>, cwd: &Path) -> Vec<PathBuf> {
    args.into_iter()
        .filter(|a| !a.starts_with('-'))
        .map(|a| {
            let p = PathBuf::from(a);
            if p.is_absolute() { p } else { cwd.join(p) }
        })
        .filter(|p| p.is_file())
        .collect()
}

/// Windows: shows each tab as its own preview in the taskbar (see `taskbar_tabs`).
/// `enabled` is false when the setting is off or documents open in separate windows.
#[cfg(windows)]
#[tauri::command]
fn set_taskbar_tabs(
    window: tauri::WebviewWindow,
    tabs: Vec<taskbar_tabs::TaskbarTab>,
    active: Option<u32>,
    enabled: bool,
) {
    let target = window.clone();
    let _ = window.run_on_main_thread(move || taskbar_tabs::sync(&target, tabs, active, enabled));
}

/// Taskbar previews per tab are a Windows feature; elsewhere this does nothing.
#[cfg(not(windows))]
#[tauri::command]
fn set_taskbar_tabs(_tabs: Vec<serde_json::Value>, _active: Option<u32>, _enabled: bool) {}

/// Windows: captures the window as the active tab's taskbar preview.
#[cfg(windows)]
#[tauri::command]
fn capture_taskbar_tab(window: tauri::WebviewWindow) {
    let _ = window.run_on_main_thread(taskbar_tabs::capture_active);
}

#[cfg(not(windows))]
#[tauri::command]
fn capture_taskbar_tab() {}

/// Hands files to the UI: queued for `take_pending_files`, plus an event for a running UI.
///
/// With several windows open ("Separate windows" setting), only one is told, so
/// the files don't open twice: the focused window, else the main one, else any.
fn open_files(app: &AppHandle, files: Vec<PathBuf>) {
    if files.is_empty() {
        return;
    }
    if let Ok(mut pending) = app.state::<AppState>().pending_files.lock() {
        pending.extend(files.iter().cloned());
    }
    let windows = app.webview_windows();
    let target = windows
        .values()
        .find(|w| w.is_focused().unwrap_or(false))
        .or_else(|| windows.get("main"))
        .or_else(|| windows.values().next());
    if let Some(window) = target {
        let _ = window.emit_to(window.label(), "open-files", ());
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Finds the PDFium library: bundled next to the app in release builds,
/// or in `vendor/pdfium/<platform>` (from `cargo xtask fetch-pdfium`) during development.
fn pdfium_dir(app: &tauri::App) -> PathBuf {
    let bundled = app.path().resource_dir().map(|d| d.join("pdfium"));
    match bundled {
        Ok(dir) if dir.is_dir() => dir,
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../vendor/pdfium")
            .join(rivet_core::pdfium_platform()),
    }
}

/// Handles `rivet://localhost/page/<doc>/<page>?scale=<f32>&rot=<degrees>[&thumb=1][&cached=1][&prefetch=1]`.
///
/// The body is an 8-byte header (width and height as little-endian u32)
/// followed by raw RGBA pixels, ready for `ImageData` on a canvas.
/// Pages that scrolled out of view get an empty `204 No Content`, and so do
/// `cached=1` requests for pages that aren't rendered at that size yet.
fn page_protocol(engine: &Engine, uri: &http::Uri) -> http::Response<Vec<u8>> {
    let parts: Vec<&str> = uri.path().trim_matches('/').split('/').collect();
    let query = |name: &str| {
        uri.query()?
            .split('&')
            .find_map(|kv| kv.strip_prefix(name)?.strip_prefix('='))
    };
    let scale = query("scale")
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(1.0);
    let rotation = Rotation::from_degrees(query("rot").and_then(|s| s.parse().ok()).unwrap_or(0));

    // Text: /text/<doc>/<page> returns every character with its box (see `PageText::to_bytes`).
    if let ["text", doc, page] = parts.as_slice() {
        let text = match (doc.parse(), page.parse()) {
            (Ok(doc), Ok(page)) => engine.page_text(doc, page).map(|t| t.to_bytes()),
            _ => Err(Error::new(ErrorCode::Internal, "bad text URL")),
        };
        return binary_response(text);
    }

    // Fonts for text boxes: /font/<name> returns a bundled font file, so the
    // editor shows text in the same font the page will.
    if let ["font", name] = parts.as_slice() {
        return match rivet_core::fonts::bundled_file(name) {
            Some(bytes) => http::Response::builder()
                .header("Access-Control-Allow-Origin", "*")
                .header("Cache-Control", "max-age=31536000, immutable")
                .header("Content-Type", "font/ttf")
                .body(bytes.to_vec())
                .unwrap_or_else(|_| http::Response::new(Vec::new())),
            None => binary_response(Err(Error::new(ErrorCode::Internal, "no such font"))),
        };
    }

    // Printing: /print/<doc>/<page>?dpi=<n> returns a JPEG of the upright page.
    if let ["print", doc, page] = parts.as_slice() {
        let dpi = query("dpi")
            .and_then(|s| s.parse::<f32>().ok())
            .unwrap_or(200.0)
            .clamp(72.0, 600.0);
        return print_page(engine, doc, page, dpi);
    }

    let area = || -> Option<[u32; 4]> {
        Some([
            query("x")?.parse().ok()?,
            query("y")?.parse().ok()?,
            query("w")?.parse().ok()?,
            query("h")?.parse().ok()?,
        ])
    };
    let result = match parts.as_slice() {
        // One area of a page: /region/<doc>/<page>?scale&rot&x&y&w&h.
        ["region", doc, page] => match (doc.parse(), page.parse(), area()) {
            (Ok(doc), Ok(page), Some(area)) => {
                engine.render_region(doc, page, scale, rotation, area)
            }
            _ => Err(Error::new(ErrorCode::Internal, "bad region URL")),
        },
        ["page", doc, page] => match (doc.parse(), page.parse()) {
            (Ok(doc), Ok(page)) if query("cached").is_some() => {
                engine.cached(doc, page, scale, rotation)
            }
            (Ok(doc), Ok(page)) if query("prefetch").is_some() => {
                engine.prefetch(doc, page, scale, rotation)
            }
            (Ok(doc), Ok(page)) if query("thumb").is_some() => {
                engine.render_thumbnail(doc, page, scale, rotation)
            }
            (Ok(doc), Ok(page)) => engine.render(doc, page, scale, rotation),
            _ => Err(Error::new(ErrorCode::Internal, "bad page URL")),
        },
        _ => Err(Error::new(ErrorCode::Internal, "unknown path")),
    };

    // Set RIVET_DEBUG=1 to log every page request (handy when pages don't appear).
    if std::env::var_os("RIVET_DEBUG").is_some() {
        match &result {
            Ok(p) => eprintln!("[rivet] {uri} -> {}x{}", p.width, p.height),
            Err(e) => eprintln!("[rivet] {uri} -> {:?}", e.code),
        }
    }

    let builder = http::Response::builder()
        // The page is fetched from the app's own origin, which differs from rivet://.
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "no-store");
    match result {
        Ok(page) => {
            let mut body = Vec::with_capacity(8 + page.rgba.len());
            body.extend_from_slice(&page.width.to_le_bytes());
            body.extend_from_slice(&page.height.to_le_bytes());
            body.extend_from_slice(&page.rgba);
            builder
                .header("Content-Type", "application/octet-stream")
                .body(body)
        }
        Err(e) if e.code == ErrorCode::Cancelled => builder
            .status(http::StatusCode::NO_CONTENT)
            .body(Vec::new()),
        Err(e) => builder
            .status(http::StatusCode::BAD_REQUEST)
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(&e).unwrap_or_default()),
    }
    .unwrap_or_else(|_| http::Response::new(Vec::new()))
}

/// A plain binary answer, or the error as JSON.
fn binary_response(result: Result<Vec<u8>, Error>) -> http::Response<Vec<u8>> {
    let builder = http::Response::builder()
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "no-store");
    match result {
        Ok(bytes) => builder
            .header("Content-Type", "application/octet-stream")
            .body(bytes),
        Err(e) => builder
            .status(http::StatusCode::BAD_REQUEST)
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(&e).unwrap_or_default()),
    }
    .unwrap_or_else(|_| http::Response::new(Vec::new()))
}

/// Renders a page for printing and encodes it as JPEG (much smaller than raw
/// pixels, so even long documents fit in memory while the print dialog is open).
fn print_page(engine: &Engine, doc: &str, page: &str, dpi: f32) -> http::Response<Vec<u8>> {
    let rendered = match (doc.parse(), page.parse()) {
        (Ok(doc), Ok(page)) => engine.render_for_print(doc, page, dpi / 72.0),
        _ => Err(Error::new(ErrorCode::Internal, "bad print URL")),
    };
    let jpeg = rendered.and_then(|p| {
        // JPEG has no transparency; pages are rendered on white anyway.
        let (pixels, _) = p.rgba.as_chunks::<4>();
        let rgb: Vec<u8> = pixels.iter().flat_map(|px| [px[0], px[1], px[2]]).collect();
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92)
            .encode(&rgb, p.width, p.height, image::ExtendedColorType::Rgb8)
            .map_err(|e| Error::new(ErrorCode::Internal, e.to_string()))?;
        Ok(out)
    });
    let builder = http::Response::builder()
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "no-store");
    match jpeg {
        Ok(bytes) => builder.header("Content-Type", "image/jpeg").body(bytes),
        Err(e) => builder
            .status(http::StatusCode::BAD_REQUEST)
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(&e).unwrap_or_default()),
    }
    .unwrap_or_else(|_| http::Response::new(Vec::new()))
}

/// Tells the UI the OS languages before it starts, so PDFRivet opens in the
/// user's language. (Some webviews don't report the OS language reliably.)
fn system_locales_script() -> String {
    let locales: Vec<String> = sys_locale::get_locales().collect();
    format!(
        "window.__RIVET_SYSTEM_LOCALES__ = {};",
        serde_json::to_string(&locales).unwrap_or_else(|_| "[]".into())
    )
}

/// Draws text with greyscale smoothing, as macOS does, instead of ClearType's
/// coloured edges. Set for the whole process, because every WebView2 window
/// must start with the same browser arguments (windows opened from the UI
/// can't be given their own). The first flag repeats what wry passes by default.
#[cfg(windows)]
#[allow(unsafe_code)]
fn smooth_text() {
    const ARGS: &str =
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-lcd-text";
    // SAFETY: runs first thing in `run`, before any other thread exists.
    unsafe { std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", ARGS) };
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(windows)]
    smooth_text();
    tauri::Builder::default()
        // Must be the first plugin: a second launch hands its files to this instance and exits.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            let files = files_from_args(args.into_iter().skip(1), Path::new(&cwd));
            open_files(app, files);
        }))
        .manage(folders::Scans::default())
        .plugin(tauri_plugin_dialog::init())
        // Opens web links from PDFs in the default browser (http, https and mailto only).
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        // Remembers the main window's size, position and screen. Windows opened for
        // single documents ("Separate windows") are placed next to the one they came
        // from. Windows start hidden and the UI shows them once drawn (reveal.ts), so
        // the plugin must not show them: that would show a blank window on the
        // default screen before it moves to the remembered one.
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_filter(|label| label == "main")
                .with_state_flags(StateFlags::all() - StateFlags::VISIBLE)
                .build(),
        )
        // Restarts the app after an update.
        .plugin(tauri_plugin_process::init())
        .append_invoke_initialization_script(system_locales_script())
        .setup(|app| {
            // Checks for, downloads and installs signed updates (see `updater.svelte.ts`).
            #[cfg(desktop)]
            app.handle()
                .plugin(tauri_plugin_updater::Builder::new().build())?;
            let (engine, startup_error) = match Engine::start(&pdfium_dir(app)) {
                Ok(engine) => (Some(engine), None),
                Err(e) => {
                    eprintln!("Failed to start PDFium: {e}");
                    (None, Some(e.to_string()))
                }
            };
            let cwd = std::env::current_dir().unwrap_or_default();
            let initial = files_from_args(std::env::args().skip(1), &cwd);
            app.manage(AppState {
                engine,
                startup_error,
                pending_files: Mutex::new(initial),
            });
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("rivet", |ctx, request, responder| {
            // Web pages being printed to PDF (html_pdf.rs) must not see open documents.
            if html_pdf::is_render_window(ctx.webview_label()) {
                responder.respond(
                    http::Response::builder()
                        .status(http::StatusCode::FORBIDDEN)
                        .body(Vec::new())
                        .unwrap(),
                );
                return;
            }
            let Some(engine) = ctx.app_handle().state::<AppState>().engine.clone() else {
                responder.respond(
                    http::Response::builder()
                        .status(http::StatusCode::SERVICE_UNAVAILABLE)
                        .body(Vec::new())
                        .unwrap(),
                );
                return;
            };
            // Render on another thread so the webview never waits on PDFium.
            std::thread::spawn(move || responder.respond(page_protocol(&engine, request.uri())));
        })
        .invoke_handler({
            let commands: Box<dyn Fn(tauri::ipc::Invoke) -> bool + Send + Sync> =
                Box::new(tauri::generate_handler![
                    open_document,
                    document_info,
                    get_outline,
                    get_links,
                    get_form_fields,
                    change_field,
                    get_text,
                    search_document,
                    user_name,
                    get_annotations,
                    add_annotation,
                    update_annotation,
                    delete_annotation,
                    add_image_stamp,
                    restore_annotation,
                    redact,
                    set_annotation_hidden,
                    save_document,
                    list_printers,
                    document_properties,
                    set_metadata,
                    set_outline,
                    get_annotations_from,
                    list_fonts,
                    refresh_fonts,
                    measure_text,
                    print_placement,
                    printer_properties,
                    print_document,
                    set_visible_pages,
                    close_document,
                    take_pending_files,
                    set_taskbar_tabs,
                    capture_taskbar_tab,
                    files_exist,
                    folders::scan_folder,
                    folders::stop_scan,
                    folders::are_folders,
                    folders::rename_pdf,
                    folders::move_pdf,
                    is_default_pdf_app,
                    make_default_pdf_app,
                    tools::new_document,
                    tools::arrange_pages,
                    tools::rotate_pages,
                    tools::import_pages,
                    tools::extract_pages,
                    tools::finish_merge,
                    tools::repair_pdf,
                    tools::compress_pdf,
                    tools::flatten_document,
                    html_pdf::html_to_pdf,
                    tools::add_image_page,
                    tools::export_page_image,
                    tools::set_protection,
                    tools::unlock_owner,
                    tools::swap_snapshot,
                    text_edit::editable_lines,
                    text_edit::check_line,
                    text_edit::change_line,
                    text_edit::swap_page_snapshot,
                    tools::drop_snapshots
                ]);
            // Web pages being printed to PDF run in their own windows
            // (html_pdf.rs) and may call none of the app's commands. (Tauri's
            // permissions only cover plugins here; app commands need this check.)
            move |invoke| {
                if html_pdf::is_render_window(invoke.message.webview_ref().label()) {
                    invoke.resolver.reject("not allowed");
                    return true;
                }
                commands(invoke)
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building PDFRivet")
        .run(|_app, _event| {
            // macOS delivers "Open with" files as an event instead of arguments.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = _event {
                let files = urls
                    .into_iter()
                    .filter_map(|u| u.to_file_path().ok())
                    .collect();
                open_files(_app, files);
            }
        });
}
