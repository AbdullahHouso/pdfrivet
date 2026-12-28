// Annotating: which tool is active, how each tool draws, and the changes
// themselves (each one recorded for undo, the page re-rendered, the tab
// marked as changed).

import type { Annotation } from "./bindings/Annotation";
import type { Color } from "./bindings/Color";
import type { PagePoint } from "./bindings/PagePoint";
import type { PageRect } from "./bindings/PageRect";
import type { TextStyle } from "./bindings/TextStyle";
import type { Step, TextStep } from "./history.svelte";
import { finishLine } from "./lineEdit.svelte";
import { type Bookmark, copyTree } from "./outlineTree";
import { applyPageStep } from "./pageEdits";
import { loadPageText } from "./pageText";
import {
  addAnnotation,
  addImageStamp,
  deleteAnnotation,
  getAnnotations,
  measureText,
  type Picture,
  redact,
  restoreAnnotation,
  setAnnotationHidden,
  setOutline,
  swapPageSnapshot,
  updateAnnotation,
  userName,
} from "./pdf";
import { settings, type ToolStyle } from "./settings.svelte";
import { type Signature, signaturePixels } from "./signatures.svelte";
import type { Tab } from "./tabs.svelte";
import { isRtl } from "./textBox";
import { isEmpty, ordered, rangeOnPage, selectionRects } from "./textSelect";

export type AnnotTool =
  | "highlight"
  | "underline"
  | "strikeout"
  | "pen"
  | "rectangle"
  | "ellipse"
  | "line"
  | "arrow"
  | "note"
  | "text"
  | "eraser"
  | "signature"
  | "redact"
  | "edit"
  | "area";

/** Tools that draw on or click the annotation layer. (Markup and redaction work
 * on text or areas, and selecting an area, through the Viewer; editing text has a layer of its own.) */
export function worksOnLayer(tool: AnnotTool | null): boolean {
  return tool !== null && tool !== "edit" && tool !== "area" && !worksOnText(tool);
}

/** Tools that mark selected text. */
export const MARKUP_TOOLS = ["highlight", "underline", "strikeout"] as const;
export type MarkupTool = (typeof MARKUP_TOOLS)[number];

export function isMarkupTool(tool: AnnotTool | null): tool is MarkupTool {
  return MARKUP_TOOLS.includes(tool as MarkupTool);
}

/** Tools used on text you select, or on an area you drag out where there's no text (scans). */
export function worksOnText(tool: AnnotTool | null): tool is MarkupTool | "redact" {
  return isMarkupTool(tool) || tool === "redact";
}

const hex = (h: string): Color => ({
  r: Number.parseInt(h.slice(1, 3), 16),
  g: Number.parseInt(h.slice(3, 5), 16),
  b: Number.parseInt(h.slice(5, 7), 16),
});

export function toHex(c: Color): string {
  return `#${[c.r, c.g, c.b].map((v) => v.toString(16).padStart(2, "0")).join("")}`;
}

/** The colours offered in the Annotate toolbar (document content, so fixed, not themed). */
export const PALETTE: Color[] = [
  "#ffd400", // yellow
  "#7ed957", // green
  "#4aa8ff", // blue
  "#ff7eb6", // pink
  "#e53935", // red
  "#ff9800", // orange
  "#8e5cf7", // purple
  "#1b1c20", // black
].map(hex);

const DEFAULTS: Record<AnnotTool, ToolStyle> = {
  highlight: { color: hex("#ffd400"), width: 1, opacity: 1, fill: false },
  underline: { color: hex("#4aa8ff"), width: 1, opacity: 1, fill: false },
  strikeout: { color: hex("#e53935"), width: 1, opacity: 1, fill: false },
  pen: { color: hex("#e53935"), width: 2, opacity: 1, fill: false },
  rectangle: { color: hex("#e53935"), width: 2, opacity: 1, fill: false },
  ellipse: { color: hex("#e53935"), width: 2, opacity: 1, fill: false },
  line: { color: hex("#e53935"), width: 2, opacity: 1, fill: false },
  arrow: { color: hex("#e53935"), width: 2, opacity: 1, fill: false },
  note: { color: hex("#ffd400"), width: 1, opacity: 1, fill: false },
  text: { color: hex("#1b1c20"), width: 1, opacity: 1, fill: false },
  eraser: { color: hex("#1b1c20"), width: 1, opacity: 1, fill: false },
  signature: { color: hex("#1b1c20"), width: 1, opacity: 1, fill: false },
  redact: { color: hex("#1b1c20"), width: 1, opacity: 1, fill: false },
  edit: { color: hex("#1b1c20"), width: 1, opacity: 1, fill: false },
  area: { color: hex("#1b1c20"), width: 1, opacity: 1, fill: false },
};

/** A fill that keeps the outline visible: the colour mixed with white. */
export function lighter(c: Color, amount = 0.6): Color {
  const mix = (v: number) => Math.round(v + (255 - v) * amount);
  return { r: mix(c.r), g: mix(c.g), b: mix(c.b) };
}

let open = $state(false);
let tool = $state<AnnotTool | null>(null);
let signature = $state<Signature | null>(null);

/** A text box being written or edited on a page. */
export interface TextEdit {
  tab: Tab;
  page: number;
  /** The box being edited, or null for a new one. */
  original: Annotation | null;
  text: string;
  style: TextStyle;
  color: Color;
  /**
   * The box's top corner on its start side, in page fractions: its top-left,
   * or its top-right when it grows with right-to-left text (see `growsLeft`).
   */
  anchor: PagePoint;
  /** Being saved: the editor stays on screen until the page shows the result. */
  saving: boolean;
}
let textEdit = $state<TextEdit | null>(null);
let osUser: Promise<string> | null = null;

/** The OS user name, asked for once. */
function osUserName(): Promise<string> {
  osUser ??= userName().catch(() => "");
  return osUser;
}

export const annotate = {
  /** The Annotate toolbar is shown. */
  get open() {
    return open;
  },
  set open(value: boolean) {
    open = value;
    if (!value) {
      if (tool === "edit") finishLine(true);
      tool = null;
      signature = null;
    }
  },
  /** The active tool; `null` selects and moves annotations (and selects text). */
  get tool() {
    return tool;
  },
  set tool(value: AnnotTool | null) {
    // What was typed is kept when the tool is put away.
    if (tool === "edit" && value !== "edit") finishLine(true);
    tool = value;
    if (value) open = true;
    if (value !== "signature") signature = null;
  },
  /** The signature being placed (with the Signature tool). */
  get signature() {
    return signature;
  },
  /** Starts placing a signature: it follows the pointer until a click puts it down. */
  place(sig: Signature) {
    this.tool = "signature";
    open = true;
    signature = sig;
  },
  style(t: AnnotTool): ToolStyle {
    return settings.toolStyles[t] ?? DEFAULTS[t];
  },
  setStyle(t: AnnotTool, change: Partial<ToolStyle>) {
    settings.setToolStyle(t, { ...this.style(t), ...change });
  },
  /** The text box being written or edited, if any. */
  get textEdit() {
    return textEdit;
  },
  /** Who new annotations are by: the name in Settings, or the OS user name. */
  async author(): Promise<string> {
    return settings.author || (await osUserName());
  },
};

// The changes. Each is recorded for undo, re-renders the page and marks the tab as changed.

function changed(tab: Tab, page: number) {
  tab.dirty = true;
  tab.bumpPage(page);
}

/** Adds an annotation; returns it with its id. */
export async function add(tab: Tab, page: number, a: Annotation): Promise<Annotation> {
  const draft = { ...a, author: a.author || (await annotate.author()) };
  const id = await addAnnotation(tab.docId, page, draft);
  const added = { ...draft, id };
  tab.history.record({ page, before: null, after: added });
  changed(tab, page);
  return added;
}

/** Replaces `before` with `after` (same id); returns the result. */
export async function update(tab: Tab, page: number, before: Annotation, after: Annotation): Promise<Annotation> {
  const result = await updateOne(tab, page, before, after);
  changed(tab, page);
  return result;
}

/**
 * Changes several annotations of a page as one undo step. The page renders
 * once, at the end, so no in-between state shows (also when one of them fails:
 * those already changed stay changed, and can be undone).
 */
export async function updateMany(tab: Tab, page: number, changes: { before: Annotation; after: Annotation }[]) {
  if (changes.length === 0) return;
  tab.history.beginGroup();
  try {
    for (const { before, after } of changes) await updateOne(tab, page, before, after);
  } finally {
    tab.history.endGroup();
    changed(tab, page);
  }
}

async function updateOne(tab: Tab, page: number, before: Annotation, after: Annotation): Promise<Annotation> {
  const id = await updateAnnotation(tab.docId, page, after);
  // An annotation without a name gets one the first time it's changed.
  tab.history.rename(before.id, id);
  const result = { ...after, id };
  tab.history.record({ page, before: { ...before, id }, after: result });
  tab.renameSelected(before.id, id);
  return result;
}

/** Places a picture (a signature) as a stamp; returns it with its id. */
export async function addStamp(tab: Tab, page: number, a: Annotation, picture: Picture): Promise<Annotation> {
  const draft = { ...a, author: a.author || (await annotate.author()) };
  const id = await addImageStamp(tab.docId, page, draft, picture);
  const added = { ...draft, id };
  tab.history.record({ page, before: null, after: added });
  changed(tab, page);
  return added;
}

/**
 * Puts a signature on a page, in `rect` (page fractions). `pxRect` is the
 * same rectangle in screen px and `toFraction` converts screen px on the
 * page, so drawn strokes land exactly where the preview showed them.
 */
export async function placeSignature(
  tab: Tab,
  page: number,
  sig: Signature,
  rect: Annotation["rect"],
  pxRect: { left: number; top: number; width: number; height: number },
  toFraction: (x: number, y: number) => { x: number; y: number },
  pxPerPoint: number,
): Promise<Annotation> {
  const base: Annotation = {
    id: "",
    kind: { kind: "stamp" },
    rect,
    color: { r: 0, g: 0, b: 0 },
    opacity: 1,
    width: 1,
    contents: "",
    author: "",
    modified: null,
    editable: true,
    replyTo: null,
  };
  if (sig.kind === "image") {
    const pixels = await signaturePixels(sig);
    return addStamp(tab, page, base, { width: pixels.width, height: pixels.height, data: pixels.data });
  }
  const factor = pxRect.width / sig.width;
  const strokes = sig.strokes.map((s) =>
    s.map((p) => toFraction(pxRect.left + p.x * factor, pxRect.top + p.y * (pxRect.height / sig.height))),
  );
  return add(tab, page, {
    ...base,
    kind: { kind: "ink", strokes },
    color: sig.color,
    width: (sig.lineWidth * factor) / pxPerPoint,
  });
}

export function remove(tab: Tab, page: number, a: Annotation): Promise<void> {
  return removeMany(tab, page, [a]);
}

/** Deletes annotations of a page as one undo step (the page renders once, at the end). */
export async function removeMany(tab: Tab, page: number, list: Annotation[]) {
  if (list.length === 0) return;
  // Their replies go with them (undo brings them all back).
  const ids = new Set(list.map((a) => a.id));
  const replies = list.every((a) => a.replyTo)
    ? []
    : (await getAnnotations(tab.docId, page)).filter((r) => r.replyTo && ids.has(r.replyTo) && !ids.has(r.id));
  tab.history.beginGroup();
  try {
    for (const a of [...replies, ...list]) await removeOne(tab, page, a);
  } finally {
    tab.history.endGroup();
    changed(tab, page);
  }
}

async function removeOne(tab: Tab, page: number, a: Annotation) {
  // Deleted annotations stay in the document, hidden, so undo restores them exactly.
  await deleteAnnotation(tab.docId, page, a.id);
  tab.history.record({ page, before: a, after: null });
  tab.deselectAnnotation(a.id);
}

/** The annotation in another colour (a filled shape keeps a lighter fill of it). */
export function recolored(a: Annotation, color: Color): Annotation {
  const kind = a.kind;
  if ((kind.kind === "square" || kind.kind === "circle") && kind.fill) {
    return { ...a, color, kind: { ...kind, fill: lighter(color) } };
  }
  return { ...a, color };
}

/** Changes an annotation's comment. */
export function setComment(tab: Tab, page: number, a: Annotation, text: string): Promise<Annotation> {
  return update(tab, page, a, { ...a, contents: text });
}

/** Answers an annotation's comment; returns the reply. */
export async function reply(tab: Tab, page: number, parent: Annotation, text: string): Promise<Annotation> {
  // Replies point to their annotation by name; one from another app may not have one yet.
  const named = parent.id.startsWith("#") ? await update(tab, page, parent, parent) : parent;
  return add(tab, page, {
    id: "",
    kind: { kind: "note" },
    rect: named.rect,
    color: named.color,
    opacity: 1,
    width: 1,
    contents: text,
    author: "",
    modified: null,
    editable: true,
    replyTo: named.id,
  });
}

async function applyOutline(tab: Tab, items: Bookmark[]) {
  const copy = copyTree(items);
  await setOutline(tab.docId, copy);
  tab.outline = copy;
  tab.dirty = true;
}

/** Applies a step of the history: forwards (redo) or backwards (undo). The caller re-renders the page. */
async function apply(tab: Tab, page: number, from: Annotation | null, to: Annotation | null) {
  if (from && to) {
    await updateAnnotation(tab.docId, page, to);
  } else if (to) {
    // Undoing a delete or redoing an add: the annotation is still there, hidden.
    await restoreAnnotation(tab.docId, page, to.id);
  } else if (from) {
    await deleteAnnotation(tab.docId, page, from.id);
  }
  tab.selectedAnnotation = null;
}

/** Applies the steps of one undo or redo, in the given order. */
async function applySteps(tab: Tab, steps: Step[], forwards: boolean) {
  // Pages render once, after all their annotations changed, so no in-between state shows.
  const pages = new Set<number>();
  try {
    for (const step of steps) {
      if (step.kind === "outline") await applyOutline(tab, forwards ? step.after : step.before);
      else if (step.kind === "text") await applyTextStep(tab, step);
      else if (step.kind) await applyPageStep(tab, step, forwards);
      else {
        pages.add(step.page);
        await apply(tab, step.page, forwards ? step.before : step.after, forwards ? step.after : step.before);
      }
    }
  } finally {
    for (const page of pages) changed(tab, page);
  }
}

/** Undo and redo of a changed line both swap the document with the state kept for it. */
async function applyTextStep(tab: Tab, step: TextStep) {
  step.snapshot = await swapPageSnapshot(tab.docId, step.page, step.snapshot);
  tab.selectedAnnotation = null;
  tab.textChanged(step.page);
  changed(tab, step.page);
}

/** The page to show for undone or redone steps (null for bookmark and page changes). */
function pageOf([step]: Step[]): number | null {
  return "page" in step ? step.page : null;
}

/** Undoes the last change; returns the page it was on (null for bookmark and page changes). */
export async function undo(tab: Tab): Promise<number | null> {
  // A line being edited is saved first, so it's what is undone.
  if (!(await finishLine())) return null;
  const steps = tab.history.undo();
  if (!steps) return null;
  await applySteps(tab, [...steps].reverse(), false);
  return pageOf(steps);
}

export async function redo(tab: Tab): Promise<number | null> {
  if (!(await finishLine())) return null;
  const steps = tab.history.redo();
  if (!steps) return null;
  await applySteps(tab, steps, true);
  return pageOf(steps);
}

const MARKUP_STYLE = { highlight: "highlight", underline: "underline", strikeout: "strikeout" } as const;

/** Highlights, underlines or strikes out the selected text (one annotation per page). */
export async function markSelection(tab: Tab, tool: MarkupTool) {
  const sel = tab.selection;
  if (!sel || isEmpty(sel)) return;
  const [start, end] = ordered(sel);
  const style = annotate.style(tool);
  const marked: number[] = [];
  for (let page = start.page; page <= end.page; page++) {
    const range = rangeOnPage(sel, page);
    if (!range) continue;
    const text = await loadPageText(tab.docId, page);
    const quads = selectionRects(text, range[0], range[1]);
    if (quads.length === 0) continue;
    const rect = {
      left: Math.min(...quads.map((q) => q.left)),
      top: Math.min(...quads.map((q) => q.top)),
      right: Math.max(...quads.map((q) => q.right)),
      bottom: Math.max(...quads.map((q) => q.bottom)),
    };
    await add(tab, page, {
      id: "",
      kind: { kind: "markup", style: MARKUP_STYLE[tool], quads },
      rect,
      color: style.color,
      opacity: style.opacity,
      width: 1,
      contents: "",
      author: "",
      modified: null,
      editable: true,
      replyTo: null,
    });
    marked.push(page);
  }
  // The selection stays until the pages show the marks, so nothing blinks.
  await Promise.all(marked.map((page) => tab.whenPainted(page)));
  if (tab.selection === sel) tab.selection = null;
}

/** Highlights, underlines or strikes out an area of a page (pictures and scans have no text to select). */
export async function markArea(tab: Tab, page: number, tool: MarkupTool, rect: PageRect) {
  const style = annotate.style(tool);
  const added = add(tab, page, {
    id: "",
    kind: { kind: "markup", style: MARKUP_STYLE[tool], quads: [rect] },
    rect,
    color: style.color,
    opacity: style.opacity,
    width: 1,
    contents: "",
    author: "",
    modified: null,
    editable: true,
    replyTo: null,
  });
  await added;
  await tab.whenPainted(page);
}

// --- Redaction ----------------------------------------------------------------
// Areas are only marked at first (shown outlined, and can be removed again);
// they are applied, permanently, when the document is saved or with "Apply".

let nextMark = 1;

/** Marks areas of a page for redaction. */
export function markForRedaction(tab: Tab, page: number, rects: PageRect[]) {
  if (rects.length === 0) return;
  tab.redactions = [...tab.redactions, ...rects.map((rect) => ({ id: nextMark++, page, rect }))];
  tab.dirty = true;
}

/** Marks the selected text for redaction. */
export async function markSelectionForRedaction(tab: Tab) {
  const sel = tab.selection;
  if (!sel || isEmpty(sel)) return;
  const [start, end] = ordered(sel);
  for (let page = start.page; page <= end.page; page++) {
    const range = rangeOnPage(sel, page);
    if (!range) continue;
    const text = await loadPageText(tab.docId, page);
    markForRedaction(tab, page, selectionRects(text, range[0], range[1]));
  }
  tab.selection = null;
}

export function unmarkRedaction(tab: Tab, id: number) {
  tab.redactions = tab.redactions.filter((r) => r.id !== id);
}

/** Applies every marked redaction, permanently. Undo can't bring the content back. */
export async function applyRedactions(tab: Tab) {
  const byPage = new Map<number, PageRect[]>();
  for (const r of tab.redactions) byPage.set(r.page, [...(byPage.get(r.page) ?? []), r.rect]);
  for (const [page, rects] of byPage) {
    await redact(tab.docId, page, rects);
    tab.redactions = tab.redactions.filter((r) => r.page !== page);
    tab.textChanged(page);
    changed(tab, page);
  }
}

// --- Text boxes --------------------------------------------------------------

/** A box that grows with right-to-left text keeps its right edge where it is, and grows leftwards. */
export function growsLeft(text: string, style: TextStyle): boolean {
  return style.width === null && isRtl(text, style);
}

/** Starts a new text box with its start corner at `at` (page fractions). */
export function startText(tab: Tab, page: number, at: PagePoint) {
  textEdit = {
    tab,
    page,
    original: null,
    text: "",
    style: { ...settings.textStyle },
    color: annotate.style("text").color,
    anchor: at,
    saving: false,
  };
}

/** Edits an existing text box in place (it's hidden on the page meanwhile). */
export async function editText(tab: Tab, page: number, a: Annotation) {
  if (a.kind.kind !== "freeText") return;
  const { text, style } = a.kind;
  textEdit = {
    tab,
    page,
    original: a,
    text,
    style,
    color: a.color,
    anchor: growsLeft(text, style) ? { x: a.rect.right, y: a.rect.top } : { x: a.rect.left, y: a.rect.top },
    saving: false,
  };
  tab.selectedAnnotation = null;
  // The box leaves the page at once (only its area is drawn again), so its
  // text doesn't show twice under the editor.
  const lifted = await tab.liftArea(page, a.rect, () => setAnnotationHidden(tab.docId, page, a.id, true));
  lifted?.apply();
  tab.bumpPage(page);
}

/** Changes the text box being edited (its text, style or colour). */
export function changeText(change: Partial<Pick<TextEdit, "text" | "style" | "color">>) {
  if (textEdit && !textEdit.saving) textEdit = { ...textEdit, ...change };
}

/**
 * Ends editing: saves the box (a new one is added, an edited one changed, an
 * emptied one deleted), or with `cancel` leaves everything as it was.
 */
export async function finishText(cancel = false) {
  const edit = textEdit;
  if (!edit || edit.saving) return;
  const { tab, page, original } = edit;
  const text = edit.text.replace(/\s+$/u, "");
  const show = async () => {
    if (original) await setAnnotationHidden(tab.docId, page, original.id, false);
  };
  if (cancel || (!original && !text.trim())) {
    textEdit = null;
    await show();
    if (original) tab.bumpPage(page);
    return;
  }
  textEdit = { ...edit, saving: true };
  try {
    await show();
    if (!text.trim() && original) {
      await remove(tab, page, original);
    } else {
      const size = await measureText(text, edit.style);
      const pageSize = tab.info.pageSizes[page];
      const w = size.width / pageSize.width;
      const h = size.height / pageSize.height;
      const left = growsLeft(text, edit.style) ? edit.anchor.x - w : edit.anchor.x;
      const rect = { left, top: edit.anchor.y, right: left + w, bottom: edit.anchor.y + h };
      const kind = { kind: "freeText" as const, text, style: edit.style };
      if (original) {
        await update(tab, page, original, { ...original, kind, rect, color: edit.color, contents: text });
      } else {
        const added = await add(tab, page, {
          id: "",
          kind,
          rect,
          color: edit.color,
          opacity: 1,
          width: 0,
          contents: text,
          author: "",
          modified: null,
          editable: true,
          replyTo: null,
        });
        tab.selectedAnnotation = { page, id: added.id };
      }
    }
    // The editor stays until the page shows the text, so nothing blinks.
    await tab.whenPainted(page);
  } finally {
    if (textEdit?.tab === tab && textEdit.page === page) textEdit = null;
  }
}
