// Editing a line or paragraph that is already on a page (the Edit text tool). The
// engine changes the file (rivet-core `textedit`); this holds the line being
// edited, asks the engine beforehand what would happen, and what the user has
// to know first: another font would be used, or the line has no room.

import type { EditableLine } from "./bindings/EditableLine";
import type { LineChange } from "./bindings/LineChange";
import type { LineOutcome } from "./bindings/LineOutcome";
import type { TextFont } from "./bindings/TextFont";
import { type EditTarget, editTargets } from "./lineBox";
import { changeLine, checkLine, editableLines, type RivetError, refreshFonts, toRivetError } from "./pdf";
import { settings } from "./settings.svelte";
import type { Tab } from "./tabs.svelte";

export interface LineEdit {
  tab: Tab;
  page: number;
  /** The line's number on its page, and as it is in the file; for a paragraph, all of it as one line. */
  index: number;
  line: EditableLine;
  /** The paragraph's lines, when it's one. */
  lines: EditableLine[] | null;
  text: string;
  /** Where in the text typing starts. */
  caret: number;
  /** The font chosen for new words (null: the engine picks). */
  font: TextFont | null;
  /** Make the line smaller if it doesn't fit. */
  shrink: boolean;
  /** Leave it too long for its place. */
  overflow: boolean;
  /** What the engine would do with the text; the last answer while it's asked again. */
  outcome: LineOutcome | null;
  error: RivetError | null;
  /** Being saved: the editor stays on screen until the page shows the result. */
  saving: boolean;
  onerror: (e: RivetError) => void;
}

/** What the user has to answer before the line is saved. */
export type Notice = "error" | "font" | "too-long" | null;

/** Typing pauses this long before the engine is asked. */
const CHECK_DELAY = 250;

let edit = $state.raw<LineEdit | null>(null);
/** The user tried to save; answering the last question does it. */
let wanted = false;
let finishing: Promise<boolean> | null = null;
let timer: ReturnType<typeof setTimeout> | undefined;
/** The change `outcome` (or `error`) is about. */
let checked = "";
let fontsRevision = $state(0);
let signedQuestion = $state.raw<((go: boolean) => void) | null>(null);

/** Per file, the answers so far: which font takes the place of one the computer lacks. */
interface Answers {
  signed: boolean;
  /** By the font's name in the file: another font, or null for the engine's substitute. */
  fonts: Map<string, TextFont | null>;
}
const answers = new WeakMap<Tab, Answers>();

function answersFor(tab: Tab): Answers {
  let known = answers.get(tab);
  if (!known) {
    known = { signed: false, fonts: new Map() };
    answers.set(tab, known);
  }
  return known;
}

/** What to tell the user about an edit, if anything. */
export function noticeFor(e: LineEdit, fontAccepted: boolean): Notice {
  if (e.text === e.line.text) return null;
  if (e.error) return "error";
  if (e.outcome?.font.kind === "substitute" && !fontAccepted) return "font";
  if (e.outcome && !e.outcome.fits && !e.overflow) return "too-long";
  return null;
}

// (Kept as state next to `edit`, so the note goes as soon as it's answered.)
let accepted = $state(false);

export const lineEditing = {
  get edit() {
    return edit;
  },
  get notice(): Notice {
    return edit ? noticeFor(edit, accepted) : null;
  },
  /** Goes up when fonts were installed or removed. */
  get fontsRevision() {
    return fontsRevision;
  },
  /** Set while the user is asked about changing a signed document. */
  get signedQuestion() {
    return signedQuestion;
  },
  /** A line of this document has new text that isn't in the document yet. */
  pendingIn(tab: Tab): boolean {
    return edit?.tab === tab && edit.text !== edit.line.text;
  },
};

/** The line's place in a list read again: the same text, nearest to where it was. */
export function findLine(lines: EditableLine[], line: EditableLine): number {
  const [at] = line.corners;
  const away = (l: EditableLine) => Math.hypot(l.corners[0].x - at.x, l.corners[0].y - at.y);
  let best = -1;
  lines.forEach((l, i) => {
    if (l.text === line.text && (best < 0 || away(l) < away(lines[best]))) best = i;
  });
  return best;
}

/** What can be edited on a page, by paragraph or by line as the user chose. */
export function targetsOn(tab: Tab, page: number): EditTarget[] {
  const read = tab.editable.get(page);
  return read ? editTargets(read, settings.editBy) : [];
}

/**
 * Starts editing a line or paragraph (one of `targetsOn`), ending the one being
 * edited. Typing starts at letter `caret` of its text.
 */
export async function openLine(
  tab: Tab,
  page: number,
  target: EditTarget | undefined,
  onerror: (e: RivetError) => void,
  caret = target?.line.text.length ?? 0,
) {
  const signed = tab.editable.get(page)?.isSigned ?? false;
  if (edit) {
    if (!(await finishLine())) return;
    // The lines may be others now.
    tab.editable.set(page, await editableLines(tab.docId, page));
    const now = targetsOn(tab, page);
    if (target)
      target =
        now[
          findLine(
            now.map((t) => t.line),
            target.line,
          )
        ];
  }
  if (!target || edit) return;
  const { index, line, lines } = target;
  const known = answersFor(tab);
  if (signed && !known.signed) {
    if (signedQuestion) return;
    const go = await new Promise<boolean>((resolve) => {
      signedQuestion = resolve;
    });
    signedQuestion = null;
    if (!go) return;
    known.signed = true;
  }
  const raw = line.font.rawName;
  accepted = known.fonts.has(raw);
  wanted = false;
  checked = "";
  tab.selection = null;
  tab.selectedAnnotation = null;
  edit = {
    tab,
    page,
    index,
    line,
    lines,
    text: line.text,
    caret,
    font: known.fonts.get(raw) ?? null,
    shrink: false,
    overflow: false,
    outcome: null,
    error: null,
    saving: false,
    onerror,
  };
}

function changeOf(e: LineEdit): LineChange {
  return { line: e.index, was: e.line.text, paragraph: e.lines !== null, text: e.text, font: e.font, shrink: e.shrink };
}

/** Asks the engine what saving would do, unless that's known. */
async function check() {
  clearTimeout(timer);
  // Until the answer is about what's in the editor (typing goes on meanwhile).
  while (edit && !edit.saving && edit.text !== edit.line.text) {
    const { tab, page, line } = edit;
    const change = changeOf(edit);
    const key = JSON.stringify(change);
    if (key === checked) return;
    let result: Pick<LineEdit, "outcome" | "error">;
    try {
      result = { outcome: await checkLine(tab.docId, page, change), error: null };
    } catch (e) {
      result = { outcome: null, error: toRivetError(e) };
    }
    if (edit?.line !== line) return;
    checked = key;
    if (JSON.stringify(changeOf(edit)) === key) edit = { ...edit, ...result };
  }
}

/** The text in the editor changed. */
export function typeLine(text: string) {
  if (!edit || edit.saving) return;
  wanted = false;
  edit = { ...edit, text, error: null, overflow: false };
  clearTimeout(timer);
  timer = setTimeout(check, CHECK_DELAY);
}

/** Answers were given: saves if that was being done. */
async function answered() {
  await check();
  if (wanted) await finishLine();
}

/** Goes on with the substitute font (for this font, in this file). */
export function acceptFont(): Promise<void> {
  if (edit) answersFor(edit.tab).fonts.set(edit.line.font.rawName, null);
  accepted = true;
  return answered();
}

/** Writes new words in `font` instead (also in this file's other lines in the same font). */
export function chooseLineFont(font: TextFont): Promise<void> {
  if (!edit || edit.saving) return Promise.resolve();
  answersFor(edit.tab).fonts.set(edit.line.font.rawName, font);
  accepted = true;
  edit = { ...edit, font, error: null };
  return answered();
}

/** The line is too long: makes it smaller, or leaves it. */
export function answerTooLong(answer: "shrink" | "keep"): Promise<void> {
  if (!edit || edit.saving) return Promise.resolve();
  edit = { ...edit, ...(answer === "shrink" ? { shrink: true } : { overflow: true }) };
  return answered();
}

/** Enter: saves; on a question, takes the suggested answer first. */
export function confirmLine(): Promise<void> {
  const notice = lineEditing.notice;
  wanted = true;
  if (notice === "font") return acceptFont();
  if (notice === "too-long") return answerTooLong(edit?.shrink ? "keep" : "shrink");
  return finishLine().then(() => {});
}

export function cancelLine() {
  if (edit?.saving) return;
  clearTimeout(timer);
  edit = null;
}

/**
 * Saves the line being edited. False if it's still open, waiting for an
 * answer. With `force` (the tool was put away) it's saved without asking.
 */
export async function finishLine(force = false): Promise<boolean> {
  if (finishing) return (await finishing) || (force ? finishLine(true) : false);
  if (!edit) return true;
  finishing = finish(force);
  try {
    return await finishing;
  } finally {
    finishing = null;
  }
}

async function finish(force: boolean): Promise<boolean> {
  await check();
  if (!edit) return true;
  const { tab, page, line, onerror } = edit;
  if (edit.text === line.text) {
    edit = null;
    return true;
  }
  if (!force && lineEditing.notice) {
    wanted = true;
    return false;
  }
  try {
    edit = { ...edit, saving: true };
    const { snapshot } = await changeLine(tab.docId, page, changeOf(edit));
    tab.history.record({ kind: "text", page, snapshot });
    tab.dirty = true;
    tab.textChanged(page);
    tab.bumpPage(page);
    // The editor stays until the page shows the text, so nothing blinks.
    await tab.whenPainted(page);
    edit = null;
    return true;
  } catch (e) {
    const error = toRivetError(e);
    if (force) {
      edit = null;
      onerror(error);
      return true;
    }
    if (edit) edit = { ...edit, saving: false, error };
    return false;
  }
}

/** Looks for newly installed fonts (one may be the font that was missing). */
export async function lookForFonts() {
  if (!(await refreshFonts())) return;
  fontsRevision++;
  checked = "";
  await check();
}
