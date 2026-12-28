# Architecture

```
┌──────────────── app (Tauri) ────────────────┐
│  Svelte UI (app/src)                        │
│    │ invoke("open_document")   fetch(rivet://page/…)
│    ▼                           ▼            │
│  Tauri commands         rivet:// protocol   │
│  (app/src-tauri/src/lib.rs)                 │
└──────────────┬──────────────────────────────┘
               │  Engine handle (cloneable, thread-safe)
               ▼
      rivet-core::Engine ── channel ──▶ "pdfium" worker thread
                                           owns Pdf + every open Document
                                           (PDFium is not thread-safe)
```

## Crates

- **rivet-core**: all PDF logic, no UI. `Pdf` loads PDFium; `Document` is one open
  file; `Engine` puts PDFium on one worker thread and talks to it over a channel.
- **rivet-cli**: a terminal front end to rivet-core for testing and debugging.
- **rivet-app** (`app/src-tauri`): thin Tauri layer. Commands return
  `Result<T, rivet_core::Error>`; errors carry a stable `code` that the UI translates.
- **xtask**: developer tasks. `cargo xtask fetch-pdfium` downloads the pinned PDFium
  build from [bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries)
  into `vendor/pdfium/<platform>/`. Release builds bundle it as a Tauri resource.

## Rendering pages

The UI asks for `rivet://localhost/page/<doc>/<page>?scale=<s>` (on Windows:
`http://rivet.localhost/...`). The response body is 8 bytes of header (width and height,
little-endian `u32`) followed by raw RGBA pixels, which the UI paints straight onto a
`<canvas>`. Skipping PNG encoding keeps rendering fast.

`scale = zoom × 96/72 × devicePixelRatio`, so pages stay sharp on high-DPI screens.
Query parameters: `scale`, `rot` (0/90/180/270, view only) and `thumb=1` for thumbnails.

### Keeping scrolling fast

- **Virtualized viewer** (`app/src/lib/Viewer.svelte`): page positions come from the page
  sizes (`layout.ts`, pure and unit-tested). Only visible pages ±1 are mounted, so a
  10,000-page file costs the same memory as a 10-page one.
- **Visible range:** the viewer calls `set_visible_pages`; the engine answers renders for
  pages far outside that range with `Cancelled` (HTTP 204) instead of rendering them.
  Thumbnails (`thumb=1`) are exempt.
- **Most urgent, then newest first:** the engine renders one page at a time and looks at new
  requests after each, picking cache checks first, then pages on screen, then thumbnails, then
  pages prepared ahead (`prefetch=1`, in the order asked); among equals the newest. A page that
  just came on screen waits for one render at most, never for a queue of others.
- **Render cache:** a 48 MB LRU of rendered pages in the engine (`cache.rs`).
- **Progressive pages:** a page coming into view first asks the cache (`cached=1`); if it was
  rendered before at that size it appears sharp at once. Otherwise a quick low-resolution
  preview shows while the sharp page renders. When zooming, the old pixels are stretched
  until the new render arrives.
- **Pages in the webview** (`pageCanvasCache.ts`): a page leaving the screen keeps its canvas
  (32 MB budget, or three pages when pages are bigger), and a page coming back paints it in the same frame. Getting pixels from the
  engine, even from its cache, means sending megabytes through the webview, which showed the
  empty page for a moment. Reading a page at a time, the next and previous rows are rendered
  ahead into it, once the shown page has painted.
- **PDFium's own caches:** PDFium keeps fonts, images and other data of every page it has
  shown until the document is closed (about 20 MB per 100 pages in image-heavy files). After
  100 pages the engine quietly reopens the document from the same bytes
  (`Document::release_memory`, ~30 ms, between requests), which keeps memory flat. It never
  does this while filled-in form fields are unsaved, because they exist only inside PDFium.

## Tabs and files from the OS

- Each tab (`tabs.svelte.ts`) keeps its page, zoom, rotation and scroll position. Only the
  active tab's viewer is mounted, so background tabs use no page memory.
- **Side by side** (`tabs.split`): two tabs' viewers are mounted next to each other. The
  focused pane *is* the active tab, so the toolbar, sidebar, find bar, comments and shortcuts
  need no changes; focusing a pane (`tabs.focusPane`) switches them. Activating another tab puts
  it in the focused pane; closing either tab, the start page, Organize pages and separate-windows
  mode end it. App keeps a viewer handle per tab (`viewers[id]`). Sync scrolling passes
  `Viewer`'s `onscrolled` anchor (page + fraction) to the other pane's `follow`, keeping the page
  gap from when it was turned on (`syncedAnchor`); a short guard stops the panes echoing each
  other. The webview's page cache budget scales with the panes on screen (`setPaneCount`).
- `tauri-plugin-single-instance`: launching PDFRivet again (e.g. double-clicking a PDF) sends the
  file to the running window. Files are queued in Rust and the UI is told with an
  `open-files` event (`take_pending_files`). macOS delivers files via `RunEvent::Opened`.
- **Folders on the start page:** `src-tauri/src/folders.rs` lists the PDFs under an added folder
  (names only; up to 20,000 files; links to folders aren't followed) and renames or moves a PDF.
  Moving never replaces a file and is refused for files the engine still uses (`Engine::open_paths`:
  what documents were opened from or last saved to, in any window). `folders.svelte.ts` keeps the
  lists, with a cache in `folders.json` shown until the scan is done; `folderTree.ts` is the pure
  part (paths, sorting, search, rows) and `FoldersPane.svelte` shows it as one flat list of rows.
- Settings and recent files are stored with `tauri-plugin-store` (`settings.svelte.ts`) and
  edited in `SettingsDialog.svelte`. Every change is saved at once; other windows follow through
  the store's change events (the language, kept in `localStorage`, through `storage` events).
  Every window reads the same store and follows changes made in the others (`onChange`).
- **Separate windows** (setting "Open documents in"): each PDF opens in a window of its own
  (`docWindows.ts`, label `doc-*`, told its file through `?open=<path>` in the URL). Files
  from the OS are announced to one window only (the focused one), so they open once.
- **Windows taskbar previews** (`taskbar_tabs.rs`, Windows only): in tabs mode, each tab is
  represented by an invisible "proxy" window registered with `ITaskbarList3::RegisterTab`.
  The taskbar asks each proxy for its preview (`WM_DWMSENDICONICTHUMBNAIL`), answered with
  the tab's current page rendered by the engine; clicking or closing a preview is sent to the
  UI as a `taskbar-tab` event.
- **Shortcuts** (`keys.ts`): matched by the typed letter on Latin layouts and by key position
  on others, so Ctrl+S works while the Arabic layout is active.

## Types shared with TypeScript

Rust types marked `#[derive(TS)]` are exported to `app/src/lib/bindings/` when
`cargo test -p rivet-core` runs. Commit the generated files; CI fails if they are stale.

## Internationalization

- Strings live in `locales/<code>/*.ftl` ([Fluent](https://projectfluent.org) syntax).
  `locales/languages.json` lists each language's code, native name and direction.
- The UI bundles every locale at build time (`import.meta.glob`), falls back to English
  for missing strings, and sets `<html lang dir>`. Layout uses CSS logical properties only
  (`margin-inline-start`, `padding-block`…), so RTL needs no special cases.
- The OS language comes from Rust (`sys-locale`), because not every webview reports it.
- Rust never produces user-facing text: errors are codes (`error-<code>` in Fluent).

## Forms and saving

- Field **reading** uses pdfium-render's safe API (`crates/rivet-core/src/forms.rs`).
- Field **changes** go through PDFium's own form-filling engine (`FORM_*` functions, as in
  Chrome's PDF viewer): a checkbox is "clicked", a text field is focused and its text
  replaced, an option is selected. PDFium applies each field type's rules and regenerates
  the field's appearance, so results look right in other readers too.
- These functions need raw PDFium handles. pdfium-render's `get_handle_from_*` accessors
  give them, called on its raw bindings (`pdfium.bindings()`, from the
  `PdfiumLibraryBindingsAccessor` trait). Each `unsafe` call explains why it's safe.
- In the UI, `FormLayer.svelte` puts invisible controls over the fields PDFium draws. Text
  fields open a real `<input>`, so typing Arabic and using input methods work normally.
  After each change the tab's `revision` goes up and the page re-renders.
- Files up to 512 MB are **loaded into memory** when opened, so the file isn't kept open:
  saving over it works on Windows, and it can be moved while PDFRivet shows it.
- **Saving** writes `.<name>.rivet-saving` next to the target, flushes it to disk and renames
  it over the target, so a crash never leaves a half-written PDF.
- **Right-to-left values are drawn by us** (`formtext.rs`). PDFium writes a field's text as
  one `Td`/`Tj` per glyph, moving by advances that don't match the glyphs it draws, so Arabic
  joins have real gaps (at every zoom, in every reader). Where PDFium has drawn a text field
  with RTL letters, `formtext::fix_page` keeps its background and border (its path objects,
  dashes included) and replaces its text with shaped outlines from `textlayout`, clipped to
  the field. PDFium's drawing tells how the field wants its text: size and colour (from `/DA`,
  inherited), the font (the one PDFium used, embedded or installed, when it has every Arabic
  letter of the value; otherwise ours), and centring or right alignment (where PDFium put the
  text; `/Q 0`, the default, puts each paragraph on its start side). Auto-sized text shrinks
  to fit. Password and comb fields keep PDFium's drawing, as does an appearance holding
  anything but paths and text.
- **When:** PDFium draws fields again on its own: every widget of a field whose value changed,
  on any page, and every field of a `/NeedAppearances` form whenever a page is loaded into the
  form engine (inside `FPDF_FFLDraw`). So `Document::prepare_fields` loads the page into the
  form engine itself before each render and redraws fields typed into in this session, or all
  of them in a `/NeedAppearances` form. That flag and turned widgets (`/MK /R`; PDFium's
  appearance objects are unturned) are read from the file once, with lopdf (`form_facts`).
- **Flattening** turns these outlines into page content, which can't be searched or copied.
  So `flatten.rs` has PDFium draw those fields again (removing the appearance makes it), redraws
  them knowing where every glyph goes, and `hiddentext.rs` adds the value under the outlines as
  invisible text (render mode 3, Helvetica with a `ToUnicode` map, as OCR layers do). Not for
  password-protected files (lopdf would have to re-encrypt them).
- Known PDFium limitation: in fields mixing Arabic and Latin text, PDFium may order numbers
  differently from the typed order (Chrome shares this). Redrawn fields follow the Unicode
  bidi rules instead.

## Text selection

- `rivet-core/src/text.rs` reads every character of a page with its box (PDFium's "loose"
  boxes, as tall as the font's line) and sends them to the UI over the protocol as
  `GET /text/<doc>/<page>`: a compact binary form (24 bytes per character, 4-byte aligned so
  the UI reads it with typed arrays). Boxes are page fractions, like links and fields.
- A selection is a range of **character positions in PDFium's text order**, from where the drag
  started (anchor) to where it is now (focus), possibly across pages (`textSelect.ts`). This is
  how Chrome's PDF viewer works. An invisible HTML text layer would rely on the browser's bidi
  rules, which don't match how PDFs place Arabic and other right-to-left characters.
- `pageText.ts` keeps the text of recent pages; `TextLayer.svelte` loads it when a page
  appears, so matching the pointer to a character is synchronous while dragging, and draws
  the selection. The Viewer handles the pointer (drag, double/triple click, Shift+click).
- Copying asks the engine for the text of the range (`FPDFText_GetText`, so PDFium's own
  spaces and line breaks are kept) and writes it with the webview's clipboard API (falling
  back to the copy command). The document's "copy" permission is honoured, as in Chrome.
- PDFium reverses right-to-left text into reading order, and that also reverses the letters of
  a ligature (lam-alef "لا" comes out as "ال"). Letters of one ligature share one glyph box, so
  `text.rs` turns such runs back (`fix_reversed_ligatures`); selection, copying and search all
  read characters through it. Copied text is built from those characters, not `FPDFText_GetText`.
- Known PDFium limitation: a line mixing left-to-right and right-to-left text may come out with
  its parts in the wrong order (PDFium decides one direction per line). Chrome shares this.
- On Linux and macOS the right-click menu event arrives when the button goes *down*, so the
  context menu is a manual popover (an automatic one closes again on button up).

## Search

- `rivet-core/src/search.rs` searches the page characters itself instead of using PDFium's
  `FPDFText_FindStart`, which compares exactly. Page text and query are both **folded**: Arabic
  diacritics and tatweel dropped, alef forms → ا, ى/ی → ي, ک → ك, Arabic-Indic and Persian digits
  → 0–9, compatibility decomposition (presentation forms, ligatures, accents), lower case unless
  "match case", and whitespace runs (including line breaks) → one space so phrases match across
  lines. Each folded character remembers its source character, so a match is a character range,
  exactly like a selection.
- The engine searches in **batches** (up to 40 pages or 60 ms) and returns where to continue.
  `search.svelte.ts` keeps asking for the next batch, adding results as they come; a new search
  simply stops asking for the old one. Renders run between batches, so scrolling stays smooth.
- Results are drawn by `TextLayer.svelte` (same rectangles as selections). The current result is
  scrolled into view by the Viewer; the sidebar's Search pane lists all results (virtualized).

## Annotations

- `rivet-core/src/annotations.rs` reads, adds, changes and deletes annotations through PDFium's
  `FPDFAnnot_*` functions (raw calls; pdfium-render wraps only a few). The UI exchanges
  `Annotation` values in page fractions, like everything else.
- Kinds and how they're stored: text markup = Highlight/Underline/StrikeOut/Squiggly with one
  quad per line; freehand = Ink; rectangle/ellipse = Square/Circle; **lines and arrows = Ink**
  (the line plus two strokes for the head) marked with a private `PDFRivetShape` key, because
  PDFium can't write a Line annotation's end points; sticky notes = Text. Annotations from other
  apps that PDFRivet can't edit come back as `Other` (shown, deletable).
- An annotation's id is its `/NM` name (ours get a fresh one; an unnamed annotation is `#index`
  until it is first changed).
- **Appearances:** PDFium draws missing appearance streams itself the first time a page renders
  and stores them in the file, so other readers show the same thing. Changing an annotation
  removes its appearance first (PDFium also refuses to recolour one that has an appearance).
  Exceptions: notes get our own icon in their colour (PDFium always draws notes yellow).
- **Reading colours:** once drawn, PDFium no longer reports `C`/`IC`, so colours are read from
  the appearance's path objects (what you actually see). Opacity is `CA`, or `ca` when an app
  stores only that (Apple's highlighter).
- **Keeping the look:** a move or resize that only shifts/stretches the shape keeps the existing
  appearance and changes the Rect (readers fit the appearance's BBox into it), so other apps'
  drawings keep their style. Only a change of colour, width, opacity or fill redraws it.
  Ink and lines are redrawn by us (`ink_appearance`: round ends and joins, opacity through the
  `GS` state PDFium adds), not by PDFium (square ends, no `ca`).
- **No blinking:** an edit's preview (a drawn shape, a dropped annotation, a dragged-out area, a
  text selection being highlighted, a placed signature) stays on screen until the page has
  painted the change: `PageView` reports each painted revision (`tab.markPainted`), and edits
  wait for it with `tab.whenPainted(page)`. Edits re-render the page at once (only zooming waits
  for the size to settle). On drop, the dragged annotation is shown again and moved *before* the
  page renders, so no in-between image can appear.
- **Lifting** (moving an annotation, editing a text box): on pointer down the annotation is
  hidden in the document and only its area is rendered again (`render_region`, a small bitmap
  identical to that area of a full render). Nothing on screen changes until a drag really starts;
  then that area is painted over at once (no waiting for the whole page), and the pixels that
  differ between before and after are the annotation as drawn (`lift.ts`). Text boxes and pictures
  move as those pixels, so they keep their exact look (another app's font included). A plain
  click leaves the page's image as it was.
- **Several at once:** `tab.selectedAnnotations` holds the selected ids, all on one page;
  `tab.selectedAnnotation` is the only one, or null, so handles, comments and text styling apply to
  one alone. A group is lifted in one go (the area around all of them), so it moves as pixels.
  `updateMany` and `removeMany` make one undo step and render the page once, at the end; undo and
  redo do the same. The Select area tool drags its rectangle in `Viewer.svelte` (`touches` in
  `annotGeometry.ts` decides what it picks); text markup is left out, as it can't move.
- **Deleting** hides the annotation and marks it (`PDFRivetDeleted`); undo restores it exactly.
  Saving leaves marked annotations out of the *written file* (lopdf, `prune.rs`), so undo still
  works afterwards. While an annotation is dragged it's hidden the same way (flag only), so only
  the preview shows.
- Removing a square's fill writes an empty string for `IC` (PDFium has no call to delete a key);
  readers treat it as "no fill".
- **UI:** `annotate.svelte.ts` holds the Annotate toolbar's state (tool, per-tool styles saved in
  settings) and the changes (`add`, `update`, `remove`, `undo`, `redo`), each recorded in the
  tab's `History` and re-rendering only its page (`tab.pageRevisions`). `AnnotationLayer.svelte`
  sits on each page: it draws previews while drawing or dragging (SVG), invisible shapes to click
  drawings and shapes, the selection frame with handles, and the colour/comment/delete menu.
  Text markup is created from a text selection (Viewer → `markSelection`) and is selected by a
  click through the text, using the page's annotation list kept in `tab.annotations`.
  Geometry (rotation, hit testing, moving, resizing, stroke simplification) is in
  `annotGeometry.ts`.
- **Signatures** (`SignatureDialog.svelte`, `signatures.svelte.ts`, `signatureImage.ts`): drawn
  ones are placed as Ink annotations. Pictures have their background removed in the webview
  (a brightness threshold with a soft edge), are cropped and kept at most 1200 px, and are placed
  as a Stamp holding the image (`add_image_stamp`; the RGBA pixels go to Rust as a raw binary
  body, not JSON). A stamp is moved or resized by changing its Rect only: readers fit the
  appearance's BBox into the Rect. (PDFium's `FPDFAnnot_SetRect` doesn't update the BBox, so
  moving the image inside the appearance would clip it.) Saved signatures live in
  `signatures.json` next to the settings; undoing the deletion of a picture signature works while
  its pixels are known (placed in this session).
- Annotation edits mark the document as having unsaved changes (`unsaved_changes`), so the engine
  never reopens it to free memory before they're saved, and only the changed page's renders are
  dropped from the cache.

## Bookmarks

- PDFium reads the outline but can't change it. The edited tree is kept in the `Document`
  (`edited_outline`, replaced as a whole by `set_outline`) and written into the file on save by
  `outline::write` (lopdf, in the `prune.rs` pass): the tree's links (`First`, `Last`, `Next`,
  `Prev`, `Parent`, `Count`) and titles (UTF-16 when not ASCII) are rewritten.
- Entries from the file carry `origin`, their place in a walk of the original outline (the same
  order PDFium reads it). On save that finds their original dictionary, so destinations, actions
  (web links, named destinations), colours and styles are kept, and closed entries stay closed.
  New entries go to the top of their page (`/XYZ null top null`). Unused old entries are pruned.
- Not in password-protected files (lopdf can't write them): `DocInfo.canEditOutline`.
- UI: `outlineTree.ts` (pure tree edits by key: move, nest, shift, indent), `bookmarks.ts` (load,
  `editBookmarks` = copy, change, send, record one undo step), `BookmarksPane.svelte` and
  `BookmarkNode.svelte`. Dragging uses pointer events, not HTML drag and drop (Tauri's file drop
  handling takes over HTML drag and drop in WebView2).

## Comments and replies

- Every annotation can carry a comment (`contents`). The comments panel reads all of a document's
  annotations a batch of pages at a time (`annotations_from`, 40 pages or 60 ms like search), then
  reads again only pages whose revision changed (`DocComments.sync`).
- **Replies** are Text annotations with an empty appearance (nothing is drawn) and the parent's
  Rect. PDFium can't write the `/IRT` reference, so a reply carries the parent's `/NM` in a
  private `PDFRivetReplyTo` key; the save pass turns it into `/IRT <parent> /RT /R` (what Acrobat
  writes), first making inline annotation dictionaries objects of their own. Replies whose parent
  was deleted are left out. Replies from other apps are read through `FPDFAnnot_GetLinkedAnnot`.
- A parent must have a name before it can be answered: an unnamed (`#index`) annotation is named
  first through `update`. Deleting an annotation deletes its replies in the same undo group.
- Replies are left out of `tab.annotations` (they're not on the page, so they can't be clicked).
- UI: `comments.svelte.ts` (threads, filters, the text a markup marks), `CommentsPanel.svelte`,
  `CommentCard.svelte`.

## Side panels

- The sidebar and the comments panel are resized with `Splitter.svelte` (pointer drag, arrow keys,
  double-click resets), between a minimum and a quarter of the window; widths are saved in
  settings when a drag ends.
- Thumbnails are laid out by `thumbnailGrid` (`layout.ts`): a chosen number of columns that fill the
  sidebar's width, rows lined up at the bottom, virtualized by row like the viewer.

## Text boxes

- A text box is a FreeText annotation. PDFium can't shape text (Arabic would come out unjoined
  and reversed, as in some other apps), so `rivet-core/src/textlayout.rs` lays it out:
  bidi per paragraph (`unicode-bidi`, or a forced direction), a font per character (the chosen
  one, else a bundled one that has it), shaping with HarfRust (the HarfBuzz project's Rust port), line breaks at Unicode break
  opportunities (`unicode-linebreak`) when the box has a width, then each line shaped again on
  its own and put in visual order.
- The glyphs are drawn as **outlines** in the appearance stream (`FPDFAnnot_SetAP` takes only a
  content string, so a font can't be attached; outlines look the same everywhere and raise no
  embedding questions for system fonts).
- The text and style are also stored the standard ways: `/Contents`, `/DA`, `/DS` (CSS), and
  `/RC` (XHTML with a `<p dir>` per paragraph), so Acrobat can edit the box. A private
  `PDFRivetText` key keeps the exact style (JSON). `/IT /FreeTextTypeWriter` (a box that grows
  with its text) is a name PDFium can't write; the save pass adds it from a private marker.
- A box that grows with right-to-left text keeps its right edge (`growsLeft` in the UI, `rtl` in
  the layout); otherwise its left edge. Its Rect is computed by the engine from the layout.
- Fonts (`fonts.rs`): Rubik (variable weight) and Amiri are compiled in and also served to the
  webview at `rivet://…/font/<name>`; the UI loads them with `FontFace` from fetched bytes (CSS
  `@font-face` URLs on the custom protocol are blocked by the CSP's `font-src`). Installed
  fonts are found by scanning the OS font folders once, on first use, reading each face's
  name, weight and Arabic coverage with skrifa (files are memory-mapped, so only those tables
  are read).
- UI: `TextBoxEditor.svelte` is a textarea styled with the same font, size, `LINE_HEIGHT`,
  `TEXT_PADDING`, direction (`unicode-bidi: plaintext` for "from the text") and positions, so
  typing looks like the result; it also previews boxes while they're moved or resized. State and
  saving are in `annotate.svelte.ts` (`startText`, `editText`, `finishText`); style controls in
  `AnnotateBar.svelte`, `FontPicker.svelte`.
- Limits: one style per box; boxes on pages with a `/Rotate` or in a rotated view are drawn in
  the page's own orientation.

## Redaction

- Marks live in the tab (`tab.redactions`) until they're applied, on save (after a confirmation)
  or with Apply. Then `rivet-core/src/redact.rs`, per page:
  1. renders the page's content (no annotations) and paints the areas black (JPEG, ≤ 216 DPI);
  2. removes every page object except text clear of the areas, which is kept **invisible**
     (render mode 3), like OCR text over a scan: still selectable and searchable;
  3. puts the picture at the bottom, black boxes on top, removes annotations touching the areas,
     and has PDFium write the page's content.
- Why a picture: PDFium's content writer re-serializes every object and drops colours set
  through colour spaces (`/Cs1 cs 1 1 1 sc`), so editing objects in place changed pages that
  weren't otherwise touched. Invisible text doesn't care about colour.
- PDFium's save keeps every object it ever had, and the page's `/Resources` still name removed
  images. So the save rewrites the file (`prune.rs`): redacted pages get their own resources with
  only the names their content uses, then lopdf drops everything unreferenced. Tests check the
  redacted text and images are really gone from the file. Password-protected files can't be
  rewritten by lopdf, so redaction refuses them (`RedactProtected`).
- Area marks also work for highlight/underline/strikeout (one quad = the area), for scans.

## Animations

- Only opacity and transform are animated (no layout work), entries ~140 ms easing out, exits
  ~90 ms. Durations are CSS variables in `app.css` (`--motion-in`, `--motion-out`,
  `--motion-hover`) and `lib/motion.ts` for Svelte transitions; `data-motion="off"` on `<html>`
  (Settings → Animations) sets them all to zero.
- Popovers (menus) animate in CSS with `@starting-style` and `transition-behavior:
  allow-discrete` for the exit (Chromium/WebView2; older WebKitGTK just closes them at once).
  Dialogs animate in with a keyframe and out with `dialogOut` (the backdrop follows through
  `--backdrop-opacity`). Elements shown with `{#if}` use `rise`, `pop`, `fade` and `out`.
- Svelte 5 transitions are local: one on a component's root only runs when the parent's
  `{#if}` changes if it's marked `|global`.
- Dialogs must be closed by the app (prevent `cancel`, no `<form method="dialog">`): a natively
  closed dialog is hidden at once, before it can fade.
- Tooltips (`tooltip.ts`) fade in and out; moving straight to the next one swaps them at once.
- Things that change size (the Annotate row, the sidebar) only fade, never slide: sliding would
  resize the pages on every frame.

## Page display and printing

- `layout.ts` arranges pages in **rows** of one or two pages (`columns`), mirrored for
  right-to-left documents (`rtl`). The direction comes from the document, not the UI
  language: `rivet-core/src/direction.rs` samples the text of the first pages and reports
  `DocInfo.rtl`; users can override it per file ("Pages right to left"). With continuous scrolling off, the viewer shows only the
  current row and turns pages at the top/bottom edge (wheel, keys) or with ←/→.
- **Printing** has its own dialog (`PrintDialog.svelte`) with printer, copies, pages, sizing,
  paper, two-sided, grayscale and a live preview. Native printing lives in
  `rivet-core/src/print/`:
  - `mod.rs`: settings types and `place_page`, the page-on-paper maths used by both the
    preview (`print_placement` command) and real printing, so the preview matches the paper.
  - `windows.rs`: printers from the spooler (`EnumPrintersW`, `DeviceCapabilitiesW`), the
    driver's own settings window (`DocumentPropertiesW`), and printing by letting PDFium draw
    each page onto the printer DC (`FPDF_RenderPage`), like Chrome: vector output.
  - `cups.rs` (Linux/macOS): printers from `lpstat`/`lpoptions`, jobs as a PDF of the chosen
    pages sent to `lp` with CUPS options (copies, media, sides, colour mode, scaling).
  - "Use the system print dialog…" falls back to the webview flow (`print.ts`).

## Document properties

- `rivet-core/src/metadata.rs` reads the description and file details (with PDFium) and
  changes title/author/subject/keywords. PDFium can't write metadata, so every save appends an
  **incremental update** to the bytes PDFium wrote (only the Info dictionary and the XMP stream
  are appended; nothing else is rewritten): Producer becomes "PDFRivet <version>", the
  modification date is updated, and edited fields are written. Creator (the program the
  document was made in) is kept. Password-protected files are left as they are for now.
- `rivet-core/src/incremental.rs` writes that update. It reads only the cross-reference
  sections and the objects it needs (about 50 ms on a 42 MB file, where a full lopdf parse took
  0.7 s), uses lopdf to parse single objects and decode streams, and matches the file's
  cross-reference format (table or stream).
- pdfium-render reads the modification date from the `ModDate` key (our upstream fix).

## Page tools

- **Engine tasks.** Most page tools are `Engine` methods built on a generic `Request::Task`
  (a closure run on the PDFium thread), so new operations need no request variant. Work that
  needs no PDFium (compressing, encoding images) runs on the calling (Tauri blocking) thread;
  long jobs are driven page by page or file by file from the UI, for progress.
- **Rearranging (`pages.rs`).** `Document::arrange` takes the whole new order as `PageSlot`s
  (a page of this document, of another open one, or blank, plus quarter turns) and applies it
  in place: unused pages deleted, new ones imported (`copy_page_from_document`; duplicates from
  a second load of the document's own bytes), then one `FPDF_MovePages` puts everything in
  order, then rotations. Forms, links and named destinations stay; bookmarks pointing at
  deleted pages are dropped (others follow their page objects); deleted pages are pruned on
  save, like redactions.
- **Undo of structural changes.** The engine keeps `Snapshot`s (the bytes PDFium would save plus
  the page-keyed bookkeeping) within 1 GB, oldest dropped first. A `pages` history step holds one
  snapshot id; undo and redo *swap* it with the current state. Annotation ids are `/NM`, so they
  survive the reload and earlier annotation steps stay valid. `Tab.reload` clears everything the
  UI keeps per page index. Organize pages plans changes in the UI (`organize/plan.ts`, own undo)
  and applies them with one `arrange` on Done.
- **Merge, extract, split (`merge.rs`).** Pages are imported into a `new_document`, then
  `merge::finish` writes bookmarks (per file, renumbered) and rebuilds `/AcroForm`, which
  PDFium's import doesn't carry: the top-level fields of each file's widgets, with clashing
  names renamed (`Name_2`) and the files' form resources copied (read with the fast
  `incremental.rs` reader). Extraction is a one-file merge, so bookmarks and fields come along.
- **Protection (`protect.rs`, `rights.rs`).** PDFium can't write encryption: a pending
  `Protection` is applied on save — PDFium's bytes are decrypted with lopdf (when protected),
  pruned and stamped, then encrypted with AES-256 (V5/R6). Changing a restricted file's
  protection needs its owner password. Permissions are read straight from PDFium
  (`FPDF_GetDocPermissions`): pdfium-render's checks fail for revisions 5–6.
- **Compress (`compress.rs`).** lopdf only: identical streams merged, unused objects pruned,
  object and xref streams; pictures over the target resolution scaled down and photos stored as
  JPEG (8-bit gray/RGB only; drawings stay lossless; soft masks scaled along). Protected files
  are refused.
- **Images (`images.rs`).** JPEGs are embedded unchanged (turned upright first when EXIF says so);
  other pictures are decoded, and opaque ones handed to PDFium as BGRx so no mask is stored.
- **Flatten (`flatten.rs`).** `FPDFPage_Flatten` per page (no content regeneration), then the
  document is reopened from its bytes and the empty `/AcroForm` dropped on save.
- **Repair (`repair.rs`).** PDFium rebuilds broken xref tables when loading; files it rejects are
  rebuilt by lopdf's reader first.
- **Web pages and HTML (`app/src-tauri/src/html_pdf.rs`).** A hidden `html-render-*` window
  (incognito, no new windows or downloads, http/https/file navigation only) loads the page, then
  the system engine prints it: WebView2 `PrintToPdf`, WebKitGTK print-to-file, WKWebView's print
  operation. These windows reach nothing in the app: the invoke handler rejects their commands
  (Tauri's capabilities only gate plugin commands when the app has no command manifest) and the
  `rivet://` protocol refuses them.
- **UI.** `lib/tools/tools.ts` lists the tools (Tools menu, start page cards); each has a dialog
  built on `ToolDialog.svelte`; `tools/files.ts` names output files without overwriting.

## Updates

- `tauri-plugin-updater` checks
  `https://github.com/AbdullahHouso/pdfrivet/releases/latest/download/latest.json`, a file
  `tauri-action` writes into every release. "Latest" means the newest *published* release that
  is not marked as a prerelease, so drafts are never offered.
- Every update file is signed with the project's private update key (a GitHub secret). The
  public half is `plugins.updater.pubkey` in `tauri.conf.json`; the app refuses any download
  whose signature doesn't match. **Losing the private key means existing installs can never
  update again**, so it is backed up outside the repository.
- `updater.svelte.ts` runs an automatic check at most once a day, 5 s after startup (release
  builds only, and only while "Check for updates automatically" is on). Automatic checks stay
  silent unless there is a new version the user hasn't skipped; "Check for updates…" always
  shows the result.
- After downloading, the app offers to save documents with changes, then installs and restarts.
  On Windows the NSIS installer runs in passive mode (progress bar only, per-user, no admin
  prompt) and starts the new version; on Linux the AppImage is replaced (a `.deb` install asks
  for the admin password through pkexec); on macOS the `.app` is replaced.

## Editing text that is already on a page

The Edit text tool; `rivet-cli text-lines`, `edit-line` and `render --lines` do the same without the app.
PDFium writes pages back lossily and doesn't shape text, so `textedit/` edits the page's content
itself, with lopdf.

- **Reading** (`textedit::text_lines`): `content.rs` reads the operators with their place in the
  bytes; `parts.rs` finds the streams a page is drawn from (its own, and groups: form XObjects);
  `lines.rs` follows them the way a reader does, to know where each glyph lands, and gathers glyphs
  on one baseline into lines, cut at wide gaps and at table rules. Small raised and lowered text
  joins its line ("x²"). Right-to-left text is put back into reading order. Invisible text (what a
  scanner recognized) is left out.
- **Fonts** (`pdffont.rs`): what each code means and how wide it is. Shapes the file doesn't name
  read as U+FFFD. Type 3 fonts and predefined CJK encodings can't be read; `skipped` counts them.
- **Alignment** (`align.rs`): PDFs don't say it. It's guessed from the lines above and below, the
  box or cell around the line, and the page, and decides what stays in place when a line gets
  longer or shorter.
- **Paragraphs** (`paragraphs.rs`): PDFs don't have those either. Lines make one when they have the
  same size and look, are evenly spaced, start level, and each was too full for the next one's first
  word. List entries, equations, headings and lines with a rule between them stay apart. When in
  doubt they stay single lines, which can still be edited.
- **For the UI** (`Document::editable_lines`, `view.rs`): PDFium copies the page alone into a new
  file, which is then read. That has the unsaved changes, works for protected files, and takes the
  same time in big files. Colours come from PDFium, which knows every colour space.
- **Changing** (`edit.rs`): only the words that changed (`words.rs` compares old and new, whole
  words, as Arabic letters depend on their neighbours). Words that stay keep their glyphs, in their
  own operators, and only move; words that go just move the pen; new ones are written in between, in
  the order the file draws text (PDFium copies and searches in that order). Every other byte is
  kept. The line's alignment decides which side stays; a justified line's spaces are stretched
  again. `LineOutcome` says which font was used and whether the line still fits; `shrink` makes it.
- **Changing a paragraph** (`LineChange::paragraph`, `reflow.rs`): its lines are joined into one long
  line, changed as above, then put on lines again. Old lines that still hold the same words aren't
  touched, other than moving up or down. A paragraph fits if it stays in its column and above the
  text, rules, box edge or page end below it, which never move.
- **Words that change lines** (`sent.rs`) keep their glyphs. In files that draw right-to-left text
  from left to right they're also drawn with their new neighbours, or copying and searching would
  find them in the wrong order.
- **Fonts for new words**: the file's own if it has every letter, else the same font from this
  computer, else a bundled one, sized so its letters are as tall as the file's (`heights.rs`).
  `embed.rs` puts in just the glyphs used.
- **Groups** (form XObjects) are always changed in a copy that only this page draws (`parts.rs`).
- **In the open document** (`Document::change_line`): PDFium writes the document, which is also the
  undo snapshot; `excerpt.rs` reads just that page's objects from it and adds the change at the end
  as an incremental update; PDFium opens the result. About 60 ms in a 1,400-page file. The old text
  leaves the file on save (`prune.rs`), so password-protected files can't be edited.
  `Document::check_line` tries a change on the page alone, to tell the user about it first.
- **In the app**: `EditTextLayer.svelte` outlines a page's paragraphs and other lines (or
  just lines: `editBy` in the settings) and shows the editor over the open one; `lineBox.ts` places
  it, and finds the letter that was clicked. The browser can't use the file's font, so the editor shows
  the closest one, as wide as the line; the real result is drawn on saving. `lineEdit.svelte.ts`
  has the one open line or paragraph and its questions (missing font, too long, signed document). Each pause in
  typing runs `check_line`; answers about a font hold for the whole file. Whatever needs the
  document as it will be (saving, closing, undo, Organize, flatten) finishes the open line first.
- **New fonts** (`fonts.rs`): `refresh` reads only font files added or changed since, so a font
  installed while the app is open is found when its window gets the focus back.
