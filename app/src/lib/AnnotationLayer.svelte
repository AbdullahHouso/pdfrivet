<script lang="ts">
// Annotations on one page: drawing new ones with the Annotate tools, and
// selecting, moving, resizing, recolouring and deleting existing ones.
// PDFium draws the annotations into the page image; this layer only shows
// what is being drawn or dragged, the selection frame and its menu.
import { untrack } from "svelte";
import {
  type AnnotTool,
  add,
  annotate,
  changeText,
  editText,
  finishText,
  growsLeft,
  lighter,
  PALETTE,
  placeSignature,
  recolored,
  remove,
  removeMany,
  startText,
  toHex,
  unmarkRedaction,
  update,
  updateMany,
  worksOnLayer,
} from "./annotate.svelte";
import {
  canMove,
  dragHandle,
  fromPx,
  type Handle,
  hits,
  keepsSize,
  moved,
  type PageBox,
  pxToRect,
  rectFrom,
  rectToPx,
  resized,
  simplify,
  toPx,
  topmostAt,
  unionRect,
} from "./annotGeometry";
import type { Annotation } from "./bindings/Annotation";
import type { Color } from "./bindings/Color";
import type { PagePoint } from "./bindings/PagePoint";
import Icon from "./Icon.svelte";
import { i18n } from "./i18n.svelte";
import { addsToSelection, modalOpen } from "./keys";
import type { Degrees } from "./layout";
import { fade, out, pop, rise } from "./motion";
import { getAnnotations, type RivetError, setAnnotationHidden, toRivetError } from "./pdf";
import { settings, type ToolStyle } from "./settings.svelte";
import TextBoxEditor from "./TextBoxEditor.svelte";
import { type Lifted, type Tab, tabs } from "./tabs.svelte";
import { stepSize, TEXT_PADDING } from "./textBox";

interface Props {
  tab: Tab;
  index: number;
  /** Size of the page on screen, in px. */
  width: number;
  height: number;
  /** Screen px per PDF point (for line widths). */
  scale: number;
  rotation: Degrees;
  onerror?: (e: RivetError) => void;
}
let { tab, index, width, height, scale, rotation, onerror }: Props = $props();

let box = $derived<PageBox>({ width, height, rotation });
let layer: HTMLDivElement;

// Load the page's annotations, again whenever the page changes.
$effect(() => {
  tab.pageRevision(index);
  let cancelled = false;
  getAnnotations(tab.docId, index)
    .then((list) => {
      // Replies aren't on the page; they show under their comment in the comments panel.
      if (!cancelled)
        tab.annotations.set(
          index,
          list.filter((a) => !a.replyTo),
        );
    })
    .catch(() => {});
  return () => {
    cancelled = true;
  };
});
$effect(() => () => untrack(() => tab.annotations.delete(index)));

let list = $derived(tab.annotations.get(index) ?? []);
let tool = $derived<AnnotTool | null>(annotate.open && settings.tool === "select" ? annotate.tool : null);
/** The layer takes the pointer for drawing tools (markup and redaction work through the Viewer: text or areas). */
let drawingTool = $derived(worksOnLayer(tool));
let selected = $derived(
  tab.selectedAnnotation?.page === index ? (list.find((a) => a.id === tab.selectedAnnotation?.id) ?? null) : null,
);

function fail(e: unknown) {
  onerror?.(toRivetError(e));
}

/** Pointer position in px on this page. */
function pointer(e: PointerEvent | MouseEvent) {
  const r = layer.getBoundingClientRect();
  return { x: e.clientX - r.left, y: e.clientY - r.top };
}

function newAnnotation(t: AnnotTool, kind: Annotation["kind"], rect: Annotation["rect"]): Annotation {
  const style = annotate.style(t);
  return {
    id: "",
    kind,
    rect,
    color: style.color,
    opacity: style.opacity,
    width: style.width,
    contents: "",
    author: "",
    modified: null,
    editable: true,
    replyTo: null,
  };
}

// --- Drawing -------------------------------------------------------------

type Draft =
  | { tool: "pen"; points: { x: number; y: number }[] }
  | { tool: "rectangle" | "ellipse" | "line" | "arrow"; from: { x: number; y: number }; to: { x: number; y: number } };
let draft = $state<Draft | null>(null);
let erased = new Set<string>();

function onLayerDown(e: PointerEvent) {
  if (!tool || e.button !== 0) return;
  e.preventDefault();
  e.stopPropagation();
  const p = pointer(e);
  tab.selectedAnnotation = null;
  if (tool === "note") {
    placeNote(p);
    return;
  }
  if (tool === "signature") {
    putSignature(p);
    return;
  }
  if (tool === "text") {
    // A click while a box is being written only ends it (see `commitOnOutsideClick`).
    if (annotate.textEdit) return;
    const boxes = list.filter((a) => a.kind.kind === "freeText" && a.editable);
    const existing = topmostAt(boxes, p.x, p.y, box);
    if (existing) editText(tab, index, existing).catch(fail);
    else startText(tab, index, fromPx(p.x, p.y, box));
    return;
  }
  layer.setPointerCapture(e.pointerId);
  if (tool === "eraser") {
    erased = new Set();
    erasing = [];
    // Everything one eraser stroke removes is undone in one go.
    tab.history.beginGroup();
    erase(p);
  } else if (tool === "pen") {
    draft = { tool, points: [p] };
  } else if (tool === "rectangle" || tool === "ellipse" || tool === "line" || tool === "arrow") {
    draft = { tool, from: p, to: p };
  }
}

function onLayerMove(e: PointerEvent) {
  if (tool === "signature" && !placing) ghostAt = pointer(e);
  if (!layer.hasPointerCapture(e.pointerId)) return;
  const p = pointer(e);
  if (tool === "eraser") erase(p);
  else if (draft?.tool === "pen") draft = { ...draft, points: [...draft.points, p] };
  else if (draft) draft = { ...draft, to: e.shiftKey ? constrain(draft.from, p, draft.tool) : p };
}

/** Shift: squares and circles, and lines at 45° steps. */
function constrain(from: { x: number; y: number }, p: { x: number; y: number }, t: string) {
  const dx = p.x - from.x;
  const dy = p.y - from.y;
  if (t === "rectangle" || t === "ellipse") {
    const size = Math.max(Math.abs(dx), Math.abs(dy));
    return { x: from.x + Math.sign(dx) * size, y: from.y + Math.sign(dy) * size };
  }
  const angle = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * (Math.PI / 4);
  const length = Math.hypot(dx, dy);
  return { x: from.x + length * Math.cos(angle), y: from.y + length * Math.sin(angle) };
}

async function onLayerUp(e: PointerEvent) {
  if (!layer.hasPointerCapture(e.pointerId)) return;
  layer.releasePointerCapture(e.pointerId);
  if (tool === "eraser") {
    const pending = erasing;
    Promise.allSettled(pending).then(() => tab.history.endGroup());
    return;
  }
  const d = draft;
  draft = null;
  if (!d || !tool) return;
  // What was drawn stays on screen until the page shows it, so it never blinks.
  held = [...held, d];
  try {
    if (d.tool === "pen") {
      const points = simplify(d.points, 0.6).map((p) => fromPx(p.x, p.y, box));
      if (points.length === 1) points.push({ x: points[0].x + 0.0005, y: points[0].y });
      await add(tab, index, newAnnotation("pen", { kind: "ink", strokes: [points] }, rectFrom(points[0], points[0])));
      await tab.whenPainted(index);
      return;
    }
    // Ignore clicks: a shape needs some size.
    if (Math.hypot(d.to.x - d.from.x, d.to.y - d.from.y) < 4) return;
    const from = fromPx(d.from.x, d.from.y, box);
    const to = fromPx(d.to.x, d.to.y, box);
    if (d.tool === "line" || d.tool === "arrow") {
      await add(
        tab,
        index,
        newAnnotation(d.tool, { kind: "line", from, to, arrow: d.tool === "arrow" }, rectFrom(from, to)),
      );
    } else {
      const style = annotate.style(d.tool);
      const fill = style.fill ? lighter(style.color) : null;
      const kind: Annotation["kind"] = d.tool === "rectangle" ? { kind: "square", fill } : { kind: "circle", fill };
      await add(tab, index, newAnnotation(d.tool, kind, rectFrom(from, to)));
    }
    await tab.whenPainted(index);
  } catch (err) {
    fail(err);
  } finally {
    held = held.filter((h) => h !== d);
  }
}

/** Finished drawings waiting for the page to show them. */
let held = $state<Draft[]>([]);

/** The eraser removes drawings and shapes it touches (text markup and notes are deleted from their menu). */
function erase(p: { x: number; y: number }) {
  const target = [...list]
    .reverse()
    .find(
      (a) =>
        a.editable &&
        ["ink", "line", "square", "circle"].includes(a.kind.kind) &&
        !erased.has(a.id) &&
        hits(a, p.x, p.y, box, 8),
    );
  if (!target) return;
  erased.add(target.id);
  erasing.push(remove(tab, index, target).catch(fail));
}

/** Deletions of the current eraser stroke still on their way. */
let erasing: Promise<unknown>[] = [];

/** Size of a note's icon, in PDF points. */
const NOTE_SIZE = 22;

async function placeNote(p: { x: number; y: number }) {
  const half = (NOTE_SIZE * scale) / 2;
  const rect = pxToRect({ left: p.x - half, top: p.y - half, width: 2 * half, height: 2 * half }, box);
  try {
    const note = await add(tab, index, newAnnotation("note", { kind: "note" }, rect));
    tab.selectedAnnotation = { page: index, id: note.id };
    editing = note.id;
    // After a note is placed, go back to selecting (like most PDF editors).
    annotate.tool = null;
  } catch (err) {
    fail(err);
  }
}

// --- Signatures ------------------------------------------------------------

/** Where the signature being placed follows the pointer (px), or null off the page. */
let ghostAt = $state<{ x: number; y: number } | null>(null);

/** The size a signature is placed at: about 150 pt wide, at most 60 pt tall, never wider than half the page. */
function signatureBox(at: { x: number; y: number }) {
  const sig = annotate.signature;
  if (!sig) return null;
  const aspect = sig.height / sig.width;
  let w = Math.min(150 * scale, width * 0.5);
  if (w * aspect > 60 * scale) w = (60 * scale) / aspect;
  const h = w * aspect;
  return { left: at.x - w / 2, top: at.y - h / 2, width: w, height: h };
}

let ghost = $derived(tool === "signature" && ghostAt ? signatureBox(ghostAt) : null);

async function putSignature(p: { x: number; y: number }) {
  const sig = annotate.signature;
  const r = signatureBox(p);
  if (!sig || !r) return;
  try {
    ghostAt = { ...p };
    placing = true;
    const placed = await placeSignature(tab, index, sig, pxToRect(r, box), r, (x, y) => fromPx(x, y, box), scale);
    await tab.whenPainted(index);
    annotate.tool = null;
    ghostAt = null;
    // Selected, so it can be moved or resized right away.
    tab.selectedAnnotation = { page: index, id: placed.id };
  } catch (err) {
    fail(err);
  } finally {
    placing = false;
  }
}

/** A signature was clicked down: its preview stays put until the page shows it. */
let placing = false;

// --- Selecting, moving and resizing -------------------------------------

type Drag = {
  pointerId: number;
  start: { x: number; y: number };
  original: Annotation;
  handle: Handle | "move" | "from" | "to";
  preview: Annotation;
  movedEnough: boolean;
  /**
   * The original lifted off the page, prepared as soon as the pointer goes
   * down: hidden in the document, its area rendered without it, its pixels
   * kept. The page only loses it once a drag really starts.
   */
  lift: Promise<Lifted | null>;
  /** Taken off the page (the drag started); its pixels move with the pointer. */
  lifted: Lifted | null;
};
let drag = $state<Drag | null>(null);

/** Pointer down on a movable annotation (Select mode): select it and start dragging. */
function onShapeDown(e: PointerEvent, a: Annotation) {
  if (e.button !== 0 || drawingTool) return;
  e.preventDefault();
  e.stopPropagation();
  // The last group is still being put down.
  if (groupDrag) return;
  tab.selection = null;
  if (addsToSelection(e)) {
    tab.toggleAnnotation(index, a.id);
    return;
  }
  // One of several selected: they move together (a click alone selects just this one).
  if (group.length > 1 && tab.isSelected(index, a.id)) {
    startGroupDrag(e, a.id);
    return;
  }
  tab.selectedAnnotation = { page: index, id: a.id };
  if (!canMove(a)) return;
  startDrag(e, a, "move");
}

function startDrag(e: PointerEvent, a: Annotation, handle: Drag["handle"]) {
  e.preventDefault();
  e.stopPropagation();
  layer.setPointerCapture(e.pointerId);
  const lift = tab
    .liftArea(index, a.rect, () => setAnnotationHidden(tab.docId, index, a.id, true))
    .catch((err) => {
      fail(err);
      return null;
    });
  drag = {
    pointerId: e.pointerId,
    start: pointer(e),
    original: a,
    handle,
    preview: a,
    movedEnough: false,
    lift,
    lifted: null,
  };
}

/** The drag started: the original leaves the page at once (only its area is drawn again). */
async function takeOff(d: Drag) {
  const lifted = await d.lift;
  if (drag?.pointerId !== d.pointerId || drag.original.id !== d.original.id) return;
  lifted?.apply();
  drag.lifted = lifted;
  // The whole page follows (it looks the same).
  tab.bumpPage(index);
}

function onDragMove(e: PointerEvent) {
  if (!drag || e.pointerId !== drag.pointerId) return;
  const p = pointer(e);
  const dx = p.x - drag.start.x;
  const dy = p.y - drag.start.y;
  if (!drag.movedEnough && Math.hypot(dx, dy) < 3) return;
  if (!drag.movedEnough) {
    drag.movedEnough = true;
    takeOff(drag);
  }
  const a = drag.original;
  if (drag.handle === "move") {
    const from = fromPx(drag.start.x, drag.start.y, box);
    const to = fromPx(p.x, p.y, box);
    drag.preview = moved(a, to.x - from.x, to.y - from.y);
  } else if ((drag.handle === "from" || drag.handle === "to") && a.kind.kind === "line") {
    const point = fromPx(p.x, p.y, box);
    const kind = { ...a.kind, [drag.handle]: point };
    drag.preview = { ...a, kind, rect: rectFrom(kind.from, kind.to) };
  } else if (drag.handle !== "from" && drag.handle !== "to" && a.kind.kind === "freeText") {
    // A text box's sides set its width (lines then wrap) and its height (room for the text to sit in).
    const handle = drag.handle;
    const r = dragHandle(rectToPx(a.rect, box), handle, dx, dy, 12);
    const s = a.kind.style;
    const style = {
      ...s,
      width: /[ew]/.test(handle) ? Math.max(s.size, r.width / scale - 2 * TEXT_PADDING) : s.width,
      height: /[ns]/.test(handle) ? Math.max(0, r.height / scale - 2 * TEXT_PADDING) : s.height,
    };
    drag.preview = { ...a, rect: pxToRect(r, box), kind: { ...a.kind, style } };
  } else if (drag.handle !== "from" && drag.handle !== "to") {
    const r = dragHandle(rectToPx(a.rect, box), drag.handle, dx, dy);
    drag.preview = resized(a, pxToRect(r, box));
  }
}

async function onDragUp(e: PointerEvent) {
  if (!drag || e.pointerId !== drag.pointerId) return;
  layer.releasePointerCapture(e.pointerId);
  const { original, preview, movedEnough, lift } = drag;
  // Keep showing the preview where it was dropped until the page has the change.
  dropped = movedEnough ? preview : null;
  droppedFrom = movedEnough ? original : null;
  droppedLift = movedEnough ? drag.lifted : null;
  drag = null;
  try {
    // Hidden while the pointer was down; shown again and moved before the page
    // renders once more, so no in-between image (hidden, or back at the old
    // place) can flash. A plain click never changed the page's image.
    await lift;
    await setAnnotationHidden(tab.docId, index, original.id, false);
    if (movedEnough) {
      await update(tab, index, original, preview);
      await tab.whenPainted(index);
    }
  } catch (err) {
    fail(err);
    tab.bumpPage(index);
  } finally {
    dropped = null;
    droppedFrom = null;
    droppedLift = null;
  }
}

// --- Several at once -------------------------------------------------------

/** The selected annotations, when there are several (one alone has its handles and comment). */
let group = $derived.by(() => {
  const s = tab.selectedAnnotations;
  return s?.page === index && s.ids.length > 1 ? list.filter((a) => s.ids.includes(a.id)) : [];
});

type GroupDrag = {
  pointerId: number;
  start: { x: number; y: number };
  /** What moves (text markup stays on its text). */
  items: Annotation[];
  /** The one that was pressed, or null for the space between them. */
  pressed: string | null;
  dx: number;
  dy: number;
  movedEnough: boolean;
  /** See `Drag`: the same, for all of them together. */
  lift: Promise<Lifted | null>;
  lifted: Lifted | null;
  /** Put down, and shown there until the page has them. */
  dropped: boolean;
};
let groupDrag = $state.raw<GroupDrag | null>(null);

function startGroupDrag(e: PointerEvent, pressed: string | null) {
  e.preventDefault();
  e.stopPropagation();
  if (groupDrag) return;
  const items = group.filter(canMove);
  const area = unionRect(items.map((a) => a.rect));
  layer.setPointerCapture(e.pointerId);
  const lift = area
    ? tab
        .liftArea(index, area, () => setHidden(items, true))
        .catch((err) => {
          fail(err);
          return null;
        })
    : Promise.resolve(null);
  groupDrag = {
    pointerId: e.pointerId,
    start: pointer(e),
    items,
    pressed,
    dx: 0,
    dy: 0,
    movedEnough: false,
    lift,
    lifted: null,
    dropped: false,
  };
}

/** Hides or shows annotations in the document; every one is tried, then a failure is reported. */
async function setHidden(items: Annotation[], hidden: boolean) {
  const results = await Promise.allSettled(items.map((a) => setAnnotationHidden(tab.docId, index, a.id, hidden)));
  const failed = results.find((r) => r.status === "rejected");
  if (failed) throw failed.reason;
}

function onGroupMove(e: PointerEvent) {
  const d = groupDrag;
  if (!d || d.dropped || e.pointerId !== d.pointerId || d.items.length === 0) return;
  const p = pointer(e);
  const dx = p.x - d.start.x;
  const dy = p.y - d.start.y;
  if (!d.movedEnough && Math.hypot(dx, dy) < 3) return;
  groupDrag = { ...d, dx, dy, movedEnough: true };
  if (!d.movedEnough) {
    d.lift.then((lifted) => {
      if (!groupDrag || groupDrag.lift !== d.lift) return;
      lifted?.apply();
      groupDrag = { ...groupDrag, lifted };
      if (!groupDrag.dropped) tab.bumpPage(index);
    });
  }
}

async function onGroupUp(e: PointerEvent) {
  const d = groupDrag;
  if (!d || d.dropped || e.pointerId !== d.pointerId) return;
  layer.releasePointerCapture(e.pointerId);
  groupDrag = { ...d, dropped: true };
  if (!d.movedEnough) tab.selectedAnnotation = d.pressed ? { page: index, id: d.pressed } : null;
  try {
    // As for one: shown again and moved before the page renders once more.
    await d.lift;
    await setHidden(d.items, false);
    if (d.movedEnough) {
      const from = fromPx(d.start.x, d.start.y, box);
      const to = fromPx(d.start.x + d.dx, d.start.y + d.dy, box);
      await updateMany(
        tab,
        index,
        d.items.map((a) => ({ before: a, after: moved(a, to.x - from.x, to.y - from.y) })),
      );
      await tab.whenPainted(index);
    }
  } catch (err) {
    fail(err);
    tab.bumpPage(index);
  } finally {
    groupDrag = null;
  }
}

/** Where the group is (px), with the frame of each of its annotations. */
let groupFrame = $derived.by(() => {
  const d = groupDrag?.movedEnough ? groupDrag : null;
  const items = d?.items ?? group;
  const all = unionRect(items.map((a) => a.rect));
  if (!all || items.length < (d ? 1 : 2)) return null;
  const shift = (r: ReturnType<typeof rectToPx>) => ({ ...r, left: r.left + (d?.dx ?? 0), top: r.top + (d?.dy ?? 0) });
  return {
    r: shift(rectToPx(all, box)),
    items: items.map((a) => ({ id: a.id, r: shift(rectToPx(a.rect, box)) })),
  };
});

/** What a colour applies to (signatures and pictures keep theirs). */
let colorable = $derived(group.filter((a) => a.editable && a.kind.kind !== "stamp"));

function recolorGroup(color: Color) {
  updateMany(
    tab,
    index,
    colorable.map((a) => ({ before: a, after: recolored(a, color) })),
  ).catch(fail);
}

/** The annotation just dropped, shown until the page has re-rendered with it. */
let dropped = $state<Annotation | null>(null);
let droppedFrom: Annotation | null = null;
let droppedLift = $state<Lifted | null>(null);

/** Text boxes and pictures move as their own pixels, so they look exactly as on the page. */
const MOVES_AS_PIXELS = ["freeText", "stamp"];

/** Where the lifted pixels go: their place on the page, shifted as the annotation moved. */
let movingPixels = $derived.by(() => {
  if (groupDrag?.movedEnough) {
    const { lifted: g, dx, dy } = groupDrag;
    if (!g) return null;
    return {
      image: g.image,
      left: g.box.left * width + dx,
      top: g.box.top * height + dy,
      width: g.box.width * width,
      height: g.box.height * height,
    };
  }
  const lifted = drag?.movedEnough ? drag.lifted : droppedLift;
  const from = drag?.movedEnough ? drag.original : droppedFrom;
  const to = drag?.movedEnough ? drag.preview : dropped;
  if (!lifted || !from || !to || !MOVES_AS_PIXELS.includes(from.kind.kind)) return null;
  if (drag?.movedEnough && drag.handle !== "move") return null;
  const a = rectToPx(from.rect, box);
  const b = rectToPx(to.rect, box);
  return {
    image: lifted.image,
    left: lifted.box.left * width + (b.left - a.left),
    top: lifted.box.top * height + (b.top - a.top),
    width: lifted.box.width * width,
    height: lifted.box.height * height,
  };
});

/** Line width of a preview: stretched along with the annotation when resized. */
function previewWidth(p: Annotation, original: Annotation) {
  const sx = (p.rect.right - p.rect.left) / Math.max(1e-6, original.rect.right - original.rect.left);
  const sy = (p.rect.bottom - p.rect.top) / Math.max(1e-6, original.rect.bottom - original.rect.top);
  return Math.max(1, p.width * scale * Math.sqrt(Math.abs(sx * sy)));
}

function onPointerDown(e: PointerEvent) {
  if (drawingTool) onLayerDown(e);
}

function onPointerMove(e: PointerEvent) {
  if (groupDrag) onGroupMove(e);
  else if (drag) onDragMove(e);
  else onLayerMove(e);
}

function onPointerUp(e: PointerEvent) {
  if (groupDrag) onGroupUp(e);
  else if (drag) onDragUp(e);
  else onLayerUp(e);
}

// --- The selected annotation's menu --------------------------------------

/** The id of the annotation whose comment is being edited. */
let editing = $state<string | null>(null);
let commentText = $state("");
/** The box was filled with this annotation's comment (only once: the page's
 *  list is read again after changes, which mustn't wipe what is being typed). */
let filledFor: string | null = null;
$effect(() => {
  if (!editing) {
    filledFor = null;
    return;
  }
  if (selected?.id !== editing || filledFor === editing) return;
  filledFor = editing;
  commentText = untrack(() => selected?.contents ?? "");
});
/** What was typed and not saved yet, with the annotation it belongs to. Saved
 *  when the box loses focus, the selection changes or the page goes away
 *  (a click elsewhere can remove the box before it loses focus). */
let pendingComment: { a: Annotation; text: string } | null = null;
// What is typed is remembered as it changes (from the bound text, which is reliable).
$effect(() => {
  const text = commentText;
  const id = editing;
  const a = untrack(() => selected);
  if (!id || a?.id !== id || filledFor !== id) return;
  pendingComment = text === a.contents ? null : { a, text };
});
// Selecting a note opens its text (once per selection, so closing it stays closed).
let lastSelected: string | null = null;
$effect(() => {
  const id = selected?.id ?? null;
  if (id === lastSelected) return;
  lastSelected = id;
  untrack(() => flushComment());
  if (!selected) editing = null;
  else if (selected.kind.kind === "note" && selected.editable) editing = selected.id;
});
// The page leaving the screen closes the box too.
$effect(() => () => untrack(() => flushComment()));

function flushComment() {
  const pending = pendingComment;
  pendingComment = null;
  if (!pending || pending.text === pending.a.contents) return;
  update(tab, index, pending.a, { ...pending.a, contents: pending.text }).catch(fail);
}

async function recolor(a: Annotation, color: Color) {
  try {
    await update(tab, index, a, recolored(a, color));
  } catch (err) {
    fail(err);
  }
}

/** A double-click on a text box's handle: back to fitting its text. */
async function fitText(a: Annotation) {
  if (a.kind.kind !== "freeText") return;
  const style = { ...a.kind.style, width: null, height: null };
  try {
    await update(tab, index, a, { ...a, kind: { ...a.kind, style } });
  } catch (err) {
    fail(err);
  }
}

// --- Writing in a text box --------------------------------------------------

let textEdit = $derived(annotate.textEdit?.tab === tab && annotate.textEdit.page === index ? annotate.textEdit : null);

/** Keys while writing: Escape or Ctrl+Enter finish, Ctrl+[ and Ctrl+] change the size. */
function onTextKey(e: KeyboardEvent) {
  // Everything typed belongs to the box, not to the app's shortcuts.
  e.stopPropagation();
  const edit = annotate.textEdit;
  if (!edit) return;
  if (e.key === "Escape" || (e.key === "Enter" && (e.ctrlKey || e.metaKey))) {
    e.preventDefault();
    finishText().catch(fail);
  } else if ((e.ctrlKey || e.metaKey) && (e.code === "BracketLeft" || e.code === "BracketRight")) {
    e.preventDefault();
    const size = stepSize(edit.style.size, e.code === "BracketRight" ? 1 : -1);
    changeText({ style: { ...edit.style, size } });
  }
}

// A click outside the box (not on the Annotate toolbar, where its style is chosen) ends it.
$effect(() => {
  if (!textEdit) return;
  const outside = (e: PointerEvent) => {
    const target = e.target as HTMLElement | null;
    if (target?.closest(".text-box, .annotate-bar, .font-menu, .size-menu")) return;
    finishText().catch(fail);
  };
  window.addEventListener("pointerdown", outside, true);
  return () => window.removeEventListener("pointerdown", outside, true);
});

// A double-click on a text box edits it. (The layer gets it: the first click
// started a possible drag, which captures the pointer.)
function onDoubleClick(e: MouseEvent) {
  if (addsToSelection(e)) return;
  const p = pointer(e);
  const boxes = list.filter((a) => a.kind.kind === "freeText" && a.editable);
  const a = topmostAt(boxes, p.x, p.y, box);
  if (a && !annotate.textEdit) editText(tab, index, a).catch(fail);
}

// Enter on a selected text box edits it.
function onWindowKey(e: KeyboardEvent) {
  const a = selected;
  if (a?.kind.kind !== "freeText" || !a.editable || e.key !== "Enter" || annotate.textEdit) return;
  // Side by side, Enter belongs to the focused pane.
  if (tabs.active !== tab) return;
  const t = e.target as HTMLElement | null;
  if (t?.closest("input, textarea, select, button, [contenteditable]") || modalOpen()) return;
  e.preventDefault();
  editText(tab, index, a).catch(fail);
}

/** px of the selection frame and its handles. */
let frame = $derived.by(() => {
  const a = drag?.preview ?? selected;
  if (!a) return null;
  return { a, r: rectToPx(a.rect, box) };
});

const HANDLES: Handle[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];
function handlePos(h: Handle, r: { left: number; top: number; width: number; height: number }) {
  const x = h.includes("w") ? r.left : h.includes("e") ? r.left + r.width : r.left + r.width / 2;
  const y = h.includes("n") ? r.top : h.includes("s") ? r.top + r.height : r.top + r.height / 2;
  return { x, y };
}

/** Width of the menu, measured, to keep it inside the page. */
let menuWidth = $state(260);

/**
 * Where the menu goes: above the annotation, or below it near the top of the
 * page. The comment box goes under the annotation (or under the menu).
 */
let menuPos = $derived.by(() => {
  const r = frame?.r ?? groupFrame?.r;
  if (!r) return null;
  const below = r.top < 52;
  // A group can be as tall as the page: its menu stays on it.
  const y = below ? (frame ? r.top + r.height + 8 : Math.min(r.top + r.height + 8, height - 44)) : r.top - 44;
  return {
    x: Math.max(4, Math.min(r.left, width - menuWidth - 4)),
    y,
    commentX: Math.max(4, Math.min(r.left, width - 244)),
    commentY: below ? y + 44 : r.top + r.height + 8,
  };
});

// --- Drawing previews ------------------------------------------------------

const rgb = (c: Color) => toHex(c);

function strokePoints(points: PagePoint[]) {
  return points
    .map((p) => toPx(p, box))
    .map((p) => `${p.x},${p.y}`)
    .join(" ");
}

let draftStyle = $derived(tool ? annotate.style(tool) : null);
</script>

{#snippet drawing(draft: Draft, draftStyle: ToolStyle)}
      {const color = $derived(rgb(draftStyle.color))}
      {const w = $derived(Math.max(1, draftStyle.width * scale))}
      {#if draft.tool === "pen"}
        <polyline class="preview" points={draft.points.map((p) => `${p.x},${p.y}`).join(" ")}
          stroke={color} stroke-width={w} opacity={draftStyle.opacity} />
      {:else if draft.tool === "line" || draft.tool === "arrow"}
        <line class="preview" x1={draft.from.x} y1={draft.from.y} x2={draft.to.x} y2={draft.to.y}
          stroke={color} stroke-width={w} opacity={draftStyle.opacity} />
      {:else}
        {const x = $derived(Math.min(draft.from.x, draft.to.x))}
        {const y = $derived(Math.min(draft.from.y, draft.to.y))}
        {const dw = $derived(Math.abs(draft.to.x - draft.from.x))}
        {const dh = $derived(Math.abs(draft.to.y - draft.from.y))}
        {const fill = $derived(draftStyle.fill ? rgb(lighter(draftStyle.color)) : "none")}
        {#if draft.tool === "rectangle"}
          <rect class="preview" {x} {y} width={dw} height={dh} stroke={color} stroke-width={w} {fill}
            opacity={draftStyle.opacity} />
        {:else}
          <ellipse class="preview" cx={x + dw / 2} cy={y + dh / 2} rx={dw / 2} ry={dh / 2} stroke={color}
            stroke-width={w} {fill} opacity={draftStyle.opacity} />
        {/if}
      {/if}
{/snippet}

<svelte:window onkeydown={onWindowKey} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class={["annot-layer", { drawing: drawingTool, eraser: tool === "eraser", writing: tool === "text" }]}
  bind:this={layer}
  onpointerdown={onPointerDown}
  onpointermove={onPointerMove}
  onpointerup={onPointerUp}
  onpointercancel={onPointerUp}
  onpointerleave={() => (ghostAt = null)}
  ondblclick={onDoubleClick}
>
  <svg {width} {height} aria-hidden="true">
    <!-- Invisible shapes to click: drawings, shapes and notes. Text markup is
         clicked through the text (see Viewer). -->
    {#if !drawingTool}
      <!-- The space between several selected ones moves them too (under them, so each can still be clicked). -->
      {#if groupFrame && group.some(canMove)}
        {const { r } = $derived(groupFrame)}
        <rect class="hit fill text" x={r.left - 6} y={r.top - 6} width={r.width + 12} height={r.height + 12}
          onpointerdown={(e) => {
            // With Shift or Ctrl, dragging here selects more (see Viewer).
            if (e.button === 0 && !addsToSelection(e)) startGroupDrag(e, null);
          }} />
      {/if}
      {#each list as a (a.id)}
        {#if a.kind.kind === "ink"}
          {#each a.kind.strokes as stroke, i (i)}
            <polyline class="hit stroke" points={strokePoints(stroke)} onpointerdown={(e) => onShapeDown(e, a)} />
          {/each}
        {:else if a.kind.kind === "line"}
          <polyline class="hit stroke" points={strokePoints([a.kind.from, a.kind.to])}
            onpointerdown={(e) => onShapeDown(e, a)} />
        {:else if a.kind.kind === "freeText"}
          {const r = $derived(rectToPx(a.rect, box))}
          <rect class="hit fill text" x={r.left} y={r.top} width={r.width} height={r.height}
            onpointerdown={(e) => onShapeDown(e, a)} />
        {:else if a.kind.kind === "square" || a.kind.kind === "circle" || a.kind.kind === "note" || a.kind.kind === "stamp"}
          {const r = $derived(rectToPx(a.rect, box))}
          {#if a.kind.kind === "circle"}
            <ellipse class={["hit", { stroke: !a.kind.fill, fill: !!a.kind.fill }]}
              cx={r.left + r.width / 2} cy={r.top + r.height / 2} rx={r.width / 2} ry={r.height / 2}
              onpointerdown={(e) => onShapeDown(e, a)} />
          {:else}
            <rect class={["hit", { stroke: a.kind.kind === "square" && !a.kind.fill, fill: a.kind.kind !== "square" || !!a.kind.fill }]}
              x={r.left} y={r.top} width={r.width} height={r.height}
              onpointerdown={(e) => onShapeDown(e, a)} />
          {/if}
        {/if}
      {/each}
    {/if}

    <!-- What is being drawn. -->
    {#each held as d, i (i)}
      {@render drawing(d, annotate.style(d.tool))}
    {/each}
    {#if draft && draftStyle}
      {@render drawing(draft, draftStyle)}
    {/if}

    <!-- The signature being placed, following the pointer. -->
    {#if ghost && annotate.signature}
      {const sig = $derived(annotate.signature)}
      {#if sig.kind === "image"}
        <image class="ghost" href={sig.png} x={ghost.left} y={ghost.top} width={ghost.width} height={ghost.height}
          preserveAspectRatio="none" />
      {:else}
        {const f = $derived(ghost.width / sig.width)}
        {#each sig.strokes as stroke, i (i)}
          <polyline class="preview ghost"
            points={stroke.map((p) => `${ghost.left + p.x * f},${ghost.top + p.y * f}`).join(" ")}
            stroke={toHex(sig.color)} stroke-width={sig.lineWidth * f} />
        {/each}
      {/if}
    {/if}

    <!-- Where a dragged annotation will go (the original is hidden meanwhile). -->
    {#if (drag?.movedEnough ? drag.preview : dropped) && (drag?.original ?? dropped)}
      {const p = $derived((drag?.movedEnough ? drag.preview : dropped) as Annotation)}
      {const color = $derived(rgb(p.color))}
      {const w = $derived(previewWidth(p, drag?.original ?? p))}
      {#if p.kind.kind === "ink"}
        {#each p.kind.strokes as stroke, i (i)}
          <polyline class="preview" points={strokePoints(stroke)} stroke={color} stroke-width={w}
            stroke-opacity={p.opacity} />
        {/each}
      {:else if p.kind.kind === "line"}
        <polyline class="preview" points={strokePoints([p.kind.from, p.kind.to])} stroke={color} stroke-width={w}
          stroke-opacity={p.opacity} />
      {:else}
        {const r = $derived(rectToPx(p.rect, box))}
        {#if p.kind.kind === "circle"}
          <ellipse class="preview" cx={r.left + r.width / 2} cy={r.top + r.height / 2} rx={r.width / 2}
            ry={r.height / 2} stroke={color} stroke-width={w} fill={p.kind.fill ? rgb(p.kind.fill) : "none"}
            opacity={p.opacity} />
        {:else if p.kind.kind === "square"}
          <rect class="preview" x={r.left} y={r.top} width={r.width} height={r.height} stroke={color}
            stroke-width={w} fill={p.kind.fill ? rgb(p.kind.fill) : "none"} opacity={p.opacity} />
        {:else if p.kind.kind === "note"}
          <rect class="preview" x={r.left} y={r.top} width={r.width} height={r.height} rx="2" stroke={rgb(p.color)}
            stroke-width="1.5" fill={rgb(lighter(p.color, 0.3))} />
        {:else if p.kind.kind === "freeText"}
          <!-- Drawn as text below. -->
        {:else if !movingPixels && !drag?.lift}
          <!-- A signature or another app's stamp, if its pixels aren't there: its outline. -->
          <rect class="preview placeholder" x={r.left} y={r.top} width={r.width} height={r.height} />
        {/if}
      {/if}
    {/if}

    <!-- Several selected: a frame around each, and one around them all. -->
    {#if groupFrame}
      {const { r, items } = $derived(groupFrame)}
      {#each items as item (item.id)}
        <rect class="frame member" x={item.r.left - 2} y={item.r.top - 2} width={item.r.width + 4}
          height={item.r.height + 4} />
      {/each}
      <rect class="frame" x={r.left - 6} y={r.top - 6} width={r.width + 12} height={r.height + 12} />
    {/if}

    <!-- The selection frame and its handles. -->
    {#if frame}
      {const { a, r } = $derived(frame)}
      <rect in:fade class="frame" x={r.left - 3} y={r.top - 3} width={r.width + 6} height={r.height + 6} />
      {#if canMove(a) && !drawingTool}
        {#if a.kind.kind === "line"}
          {#each [["from", a.kind.from], ["to", a.kind.to]] as const as [end, point] (end)}
            {const p = $derived(toPx(point, box))}
            <circle class="handle" cx={p.x} cy={p.y} r="5" onpointerdown={(e) => startDrag(e, a, end)} />
          {/each}
        {:else if !keepsSize(a)}
          {#each HANDLES as h (h)}
            {const p = $derived(handlePos(h, { left: r.left - 3, top: r.top - 3, width: r.width + 6, height: r.height + 6 }))}
            <rect class="handle {h}" x={p.x - 4} y={p.y - 4} width="8" height="8"
              onpointerdown={(e) => startDrag(e, a, h)} ondblclick={() => fitText(a)} />
          {/each}
        {/if}
      {/if}
    {/if}
  </svg>

  <!-- A text box or picture being moved: its own pixels, lifted off the page. -->
  {#if movingPixels}
    {const m = $derived(movingPixels)}
    <div class="lifted" style:left="{m.left}px" style:top="{m.top}px" style:width="{m.width}px"
      style:height="{m.height}px" {@attach (el) => {
        el.append(m.image);
        return () => m.image.remove();
      }}></div>
  {/if}

  <!-- A text box being resized: laid out again, as it will look. -->
  {#if !movingPixels && (drag?.movedEnough ? drag.handle !== "move" : !!dropped) && (drag?.movedEnough ? drag.preview : dropped)?.kind.kind === "freeText"}
    {const p = $derived((drag?.movedEnough ? drag.preview : dropped) as Annotation)}
    {#if p.kind.kind === "freeText"}
      {const r = $derived(rectToPx(p.rect, box))}
      {const left = $derived(growsLeft(p.kind.text, p.kind.style))}
      <TextBoxEditor text={p.kind.text} style={p.kind.style} color={p.color} {scale}
        x={left ? r.left + r.width : r.left} y={r.top} growLeft={left} />
    {/if}
  {/if}

  <!-- The text box being written. -->
  {#if textEdit}
    {const at = $derived(toPx(textEdit.anchor, box))}
    <TextBoxEditor
      text={textEdit.text}
      style={textEdit.style}
      color={textEdit.color}
      {scale}
      x={at.x}
      y={at.y}
      growLeft={growsLeft(textEdit.text, textEdit.style)}
      editable
      saving={textEdit.saving}
      placeholder={i18n.t("text-placeholder")}
      oninput={(text) => changeText({ text })}
      onkeydown={onTextKey}
    />
  {/if}

  <!-- Areas marked for redaction (applied when the document is saved). -->
  {#each tab.redactions.filter((m) => m.page === index) as mark (mark.id)}
    {const r = $derived(rectToPx(mark.rect, box))}
    <div class="redaction" in:fade out:out style:left="{r.left}px" style:top="{r.top}px" style:width="{r.width}px"
      style:height="{r.height}px">
      <button class="unmark" title={i18n.t("redact-unmark")} aria-label={i18n.t("redact-unmark")}
        onclick={() => unmarkRedaction(tab, mark.id)}>
        <Icon name="close" />
      </button>
    </div>
  {/each}

  {#if group.length > 1 && menuPos && !groupDrag}
    <div class="annot-menu" in:pop out:out role="toolbar" aria-label={i18n.t("annot-selected", { count: group.length })}
      style:left="{menuPos.x}px" style:top="{menuPos.y}px" bind:clientWidth={menuWidth}>
      <span class="count" dir={i18n.dir}>{i18n.t("annot-selected", { count: group.length })}</span>
      <span class="sep" aria-hidden="true"></span>
      {#if colorable.length > 0}
        {#each PALETTE as color (toHex(color))}
          <button class="swatch" style:background={toHex(color)}
            aria-pressed={colorable.every((a) => toHex(a.color) === toHex(color))} aria-label={toHex(color)}
            onclick={() => recolorGroup(color)}></button>
        {/each}
        <span class="sep" aria-hidden="true"></span>
      {/if}
      <button class="icon" title={i18n.t("annot-delete")} aria-label={i18n.t("annot-delete")} data-shortcut="Delete"
        onclick={() => removeMany(tab, index, group).catch(fail)}>
        <Icon name="trash" />
      </button>
    </div>
  {/if}

  {#if selected && menuPos && !drag}
    {const a = $derived(selected)}
    <div class="annot-menu" in:pop out:out style:left="{menuPos.x}px" style:top="{menuPos.y}px" bind:clientWidth={menuWidth}>
      {#if a.editable}
        {#each PALETTE as color (toHex(color))}
          <button class="swatch" style:background={toHex(color)} aria-pressed={toHex(color) === toHex(a.color)}
            aria-label={toHex(color)} onclick={() => recolor(a, color)}></button>
        {/each}
        <span class="sep" aria-hidden="true"></span>
        {#if a.kind.kind === "freeText"}
          <button class="icon" title={i18n.t("text-edit")} aria-label={i18n.t("text-edit")} data-shortcut="Enter"
            onclick={() => editText(tab, index, a).catch(fail)}>
            <Icon name="text" />
          </button>
        {:else}
          <button class="icon" title={i18n.t("annot-comment")} aria-label={i18n.t("annot-comment")}
            aria-pressed={editing === a.id} onclick={() => (editing = editing === a.id ? null : a.id)}>
            <Icon name="comment" />
          </button>
        {/if}
      {/if}
      <button class="icon" title={i18n.t("annot-delete")} aria-label={i18n.t("annot-delete")} data-shortcut="Delete"
        onclick={() => remove(tab, index, a).catch(fail)}>
        <Icon name="trash" />
      </button>
    </div>
    {#if editing === a.id}
      <textarea
        in:rise={{ y: -4 }}
        out:out
        class="comment"
        style:left="{menuPos.commentX}px"
        style:top="{menuPos.commentY}px"
        dir="auto"
        placeholder={i18n.t("annot-comment-placeholder")}
        bind:value={commentText}
        {@attach (el) => el.focus({ preventScroll: true })}
        onblur={() => {
          // The selection may already be gone (a click elsewhere clears it
          // first), so what is saved is the pending text, which knows its annotation.
          flushComment();
          editing = null;
        }}
        onkeydown={(e) => {
          if (e.key === "Escape") {
            commentText = a.contents;
            pendingComment = null;
            editing = null;
          }
          e.stopPropagation();
        }}
      ></textarea>
    {/if}
  {:else if selected && !selected.editable && selected.contents && menuPos}
    <p class="comment readonly" dir="auto" style:left="{menuPos.commentX}px" style:top="{menuPos.commentY}px">
      {selected.contents}
    </p>
  {/if}
</div>

<style>
  .annot-layer {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  .annot-layer.drawing {
    pointer-events: auto;
    cursor: crosshair;
    touch-action: none;
  }
  .annot-layer.eraser {
    cursor: cell;
  }
  .annot-layer.writing {
    cursor: text;
  }
  .hit.text {
    cursor: move;
  }
  .lifted {
    position: absolute;
    pointer-events: none;
  }
  .lifted :global(canvas) {
    display: block;
    width: 100%;
    height: 100%;
  }
  .ghost {
    opacity: 0.7;
    pointer-events: none;
  }
  svg {
    position: absolute;
    inset: 0;
    overflow: visible;
  }
  .hit {
    fill: none;
    stroke: transparent;
    cursor: move;
    pointer-events: none;
  }
  .hit.stroke {
    stroke-width: 12;
    stroke-linecap: round;
    pointer-events: stroke;
  }
  .hit.fill {
    fill: transparent;
    pointer-events: all;
  }
  .preview {
    fill: none;
    stroke-linecap: round;
    stroke-linejoin: round;
    pointer-events: none;
  }
  .preview.placeholder {
    fill: color-mix(in srgb, var(--accent) 12%, transparent);
    stroke: var(--accent);
    stroke-width: 1.5;
    stroke-dasharray: 5 3;
  }
  /* Marked for redaction: red outline with a light red tint (document colours, not themed). */
  .redaction {
    position: absolute;
    border: 2px solid #d32f2f;
    background: rgb(211 47 47 / 0.14);
    pointer-events: none;
  }
  .unmark {
    position: absolute;
    inset-block-start: -10px;
    inset-inline-end: -10px;
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    padding: 0;
    border-radius: 50%;
    border: none;
    background: #d32f2f;
    color: #ffffff;
    pointer-events: auto;
  }
  .unmark :global(.icon) {
    width: 12px;
    height: 12px;
  }
  .frame {
    fill: none;
    stroke: var(--accent);
    stroke-width: 1.5;
    stroke-dasharray: 4 3;
    pointer-events: none;
  }
  .frame.member {
    stroke-width: 1;
    stroke-dasharray: none;
    opacity: 0.6;
  }
  .count {
    padding-inline: 6px;
    font-size: 13px;
    white-space: nowrap;
  }
  .handle {
    fill: var(--surface);
    stroke: var(--accent);
    stroke-width: 1.5;
    pointer-events: all;
  }
  .handle.nw,
  .handle.se {
    cursor: nwse-resize;
  }
  .handle.ne,
  .handle.sw {
    cursor: nesw-resize;
  }
  .handle.n,
  .handle.s {
    cursor: ns-resize;
  }
  .handle.e,
  .handle.w {
    cursor: ew-resize;
  }
  circle.handle {
    cursor: move;
  }
  .annot-menu {
    position: absolute;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 4px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
    box-shadow: 0 4px 14px rgb(0 0 0 / 0.18);
    pointer-events: auto;
    z-index: 2;
  }
  .swatch {
    width: 20px;
    height: 20px;
    padding: 0;
    border-radius: 50%;
    border: 1px solid rgb(0 0 0 / 0.2);
  }
  .swatch[aria-pressed="true"] {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .annot-menu .icon {
    width: 28px;
    height: 28px;
  }
  .sep {
    width: 1px;
    height: 20px;
    background: var(--border);
  }
  .comment {
    position: absolute;
    width: 240px;
    height: 96px;
    margin: 0;
    padding: 8px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
    color: var(--text);
    box-shadow: 0 4px 14px rgb(0 0 0 / 0.18);
    pointer-events: auto;
    resize: none;
    z-index: 2;
    font: inherit;
    font-size: 13px;
  }
  .comment.readonly {
    height: auto;
    max-height: 160px;
    overflow: auto;
    white-space: pre-wrap;
  }
</style>
