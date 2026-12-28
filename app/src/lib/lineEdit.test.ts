// Editing a line: what is asked before saving, and what saving does.
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { EditableLine } from "./bindings/EditableLine";
import type { EditablePage } from "./bindings/EditablePage";
import type { LineChange } from "./bindings/LineChange";
import type { LineOutcome } from "./bindings/LineOutcome";
import type { Tab } from "./tabs.svelte";

const line = (text: string, y = 0.1): EditableLine => ({
  text,
  corners: [
    { x: 0.1, y },
    { x: 0.5, y },
    { x: 0.5, y: y + 0.02 },
    { x: 0.1, y: y + 0.02 },
  ],
  baseline: 0.8,
  size: 12,
  rtl: false,
  align: "left",
  font: {
    rawName: "Missing",
    family: "Missing",
    bold: false,
    italic: false,
    replacement: { kind: "substitute", family: "Rubik", embeddingForbidden: false },
  },
  runs: [],
});
const original: LineOutcome = { font: { kind: "original" }, fits: true };
const substitute: LineOutcome = {
  font: { kind: "substitute", family: "Rubik", embeddingForbidden: false },
  fits: true,
};

const engine = {
  check: vi.fn(async (_change: LineChange): Promise<LineOutcome> => original),
  change: vi.fn(async (_change: LineChange) => ({ snapshot: 7, outcome: original })),
  lines: [] as EditableLine[],
};
const onPage = (lines: EditableLine[], isSigned = false): EditablePage => ({
  lines,
  paragraphs: [],
  isSigned,
  isScan: false,
  isProtected: false,
  hasUnreadable: false,
});
const settings = { editBy: "paragraph" };
vi.mock("./settings.svelte", () => ({ settings }));
vi.mock("./pdf", () => ({
  checkLine: (_doc: number, _page: number, change: LineChange) => engine.check(change),
  changeLine: (_doc: number, _page: number, change: LineChange) => engine.change(change),
  editableLines: async () => onPage(engine.lines),
  refreshFonts: async () => true,
  toRivetError: (e: unknown) => e,
}));

const {
  acceptFont,
  answerTooLong,
  cancelLine,
  chooseLineFont,
  confirmLine,
  findLine,
  finishLine,
  lineEditing,
  openLine: open,
  targetsOn,
  typeLine,
} = await import("./lineEdit.svelte");

/** Opens the target that has `line`'s text. */
const openLine = (tab: Tab, page: number, line: EditableLine, onerror: () => void) =>
  open(
    tab,
    page,
    targetsOn(tab, page).find((t) => t.line.text === line.text),
    onerror,
  );

const onerror = vi.fn();
function newTab(page: EditablePage) {
  return {
    docId: 1,
    dirty: false,
    editable: new Map([[0, page]]),
    history: { record: vi.fn() },
    textChanged: vi.fn(),
    bumpPage: vi.fn(),
    whenPainted: async () => {},
  } as unknown as Tab;
}

describe("editing a line", () => {
  beforeEach(() => {
    cancelLine();
    vi.clearAllMocks();
    engine.check.mockImplementation(async () => original);
    engine.change.mockImplementation(async () => ({ snapshot: 7, outcome: original }));
  });

  it("saves with Enter, as one undo step", async () => {
    const l = line("helo");
    const tab = newTab(onPage([line("first"), l]));
    await openLine(tab, 0, l, onerror);
    typeLine("hello");
    expect(lineEditing.pendingIn(tab)).toBe(true);
    await confirmLine();
    expect(engine.change).toHaveBeenCalledExactlyOnceWith({
      line: 1,
      was: "helo",
      paragraph: false,
      text: "hello",
      font: null,
      shrink: false,
    });
    expect(tab.history.record).toHaveBeenCalledExactlyOnceWith({ kind: "text", page: 0, snapshot: 7 });
    expect(tab.dirty).toBe(true);
    expect(lineEditing.edit).toBeNull();
  });

  it("saves a paragraph as one text, or its lines one by one", async () => {
    const lines = [line("one two"), line("title", 0.05), line("three", 0.12)];
    const paragraphs = [{ lines: [0, 2], text: "one two three", align: "left" as const }];
    const tab = newTab({ ...onPage(lines), paragraphs });
    expect(targetsOn(tab, 0).map((t) => t.line.text)).toEqual(["one two three", "title"]);
    await open(tab, 0, targetsOn(tab, 0)[0], onerror, 4);
    expect(lineEditing.edit?.caret).toBe(4);
    typeLine("one\ntwo three");
    await confirmLine();
    expect(engine.change.mock.lastCall?.[0]).toMatchObject({
      line: 0,
      was: "one two three",
      paragraph: true,
      text: "one\ntwo three",
    });
    settings.editBy = "line";
    expect(targetsOn(tab, 0).map((t) => t.line.text)).toEqual(["one two", "title", "three"]);
    settings.editBy = "paragraph";
  });

  it("changes nothing when cancelled or left as it was", async () => {
    const l = line("hello");
    const tab = newTab(onPage([l]));
    await openLine(tab, 0, l, onerror);
    typeLine("other");
    cancelLine();
    await openLine(tab, 0, l, onerror);
    expect(await finishLine()).toBe(true);
    expect(engine.change).not.toHaveBeenCalled();
    expect(tab.dirty).toBe(false);
  });

  it("tells about a missing font before saving, once per font", async () => {
    engine.check.mockImplementation(async () => substitute);
    const [a, b] = [line("one"), line("two", 0.3)];
    const tab = newTab(onPage([a, b]));
    await openLine(tab, 0, a, onerror);
    typeLine("ones");
    expect(await finishLine()).toBe(false);
    expect(lineEditing.notice).toBe("font");
    expect(engine.change).not.toHaveBeenCalled();
    // Continuing does what was asked for: it saves.
    await acceptFont();
    expect(engine.change).toHaveBeenCalledOnce();
    await openLine(tab, 0, b, onerror);
    typeLine("twos");
    await confirmLine();
    expect(engine.change).toHaveBeenCalledTimes(2);
  });

  it("doesn't save when the note is answered while still typing", async () => {
    vi.useFakeTimers();
    engine.check.mockImplementation(async () => substitute);
    const l = line("one");
    await openLine(newTab(onPage([l])), 0, l, onerror);
    typeLine("ones");
    await vi.advanceTimersByTimeAsync(300);
    vi.useRealTimers();
    expect(lineEditing.notice).toBe("font");
    await acceptFont();
    expect(lineEditing.notice).toBeNull();
    expect(engine.change).not.toHaveBeenCalled();
    expect(lineEditing.edit?.text).toBe("ones");
  });

  it("uses the chosen font, also in the next line in that font", async () => {
    const amiri = { family: "Amiri", bundled: true };
    engine.check.mockImplementation(async (c) =>
      c.font ? { font: { kind: "chosen", family: c.font.family }, fits: true } : substitute,
    );
    const [a, b] = [line("one"), line("two", 0.3)];
    const tab = newTab(onPage([a, b]));
    await openLine(tab, 0, a, onerror);
    typeLine("ones");
    await confirmLine();
    await chooseLineFont(amiri);
    expect(engine.change.mock.lastCall?.[0].font).toEqual(amiri);
    await openLine(tab, 0, b, onerror);
    expect(lineEditing.edit?.font).toEqual(amiri);
  });

  it("offers to shrink a line that has no room", async () => {
    engine.check.mockImplementation(async (c) => ({ ...original, fits: c.shrink }));
    const l = line("one");
    const tab = newTab(onPage([l]));
    await openLine(tab, 0, l, onerror);
    typeLine("one and more");
    await confirmLine();
    expect(lineEditing.notice).toBe("too-long");
    await answerTooLong("shrink");
    expect(engine.change.mock.lastCall?.[0].shrink).toBe(true);
    // Or leaves it as big as it was.
    await openLine(tab, 0, l, onerror);
    typeLine("one and more");
    await confirmLine();
    await answerTooLong("keep");
    expect(engine.change.mock.lastCall?.[0].shrink).toBe(false);
  });

  it("keeps the line open when it can't be written", async () => {
    engine.check.mockRejectedValue({ code: "no-font-for-letter", detail: "" });
    const l = line("one");
    await openLine(newTab(onPage([l])), 0, l, onerror);
    typeLine("one 𓀀");
    await confirmLine();
    expect(lineEditing.notice).toBe("error");
    expect(lineEditing.edit?.text).toBe("one 𓀀");
    expect(engine.change).not.toHaveBeenCalled();
  });

  it("saves without asking when the tool is put away", async () => {
    engine.check.mockImplementation(async () => ({ ...substitute, fits: false }));
    const l = line("one");
    await openLine(newTab(onPage([l])), 0, l, onerror);
    typeLine("ones");
    const asked = finishLine();
    expect(await finishLine(true)).toBe(true);
    expect(await asked).toBe(false);
    expect(engine.change).toHaveBeenCalledOnce();
  });

  it("saves the open line before another opens, and finds that one again", async () => {
    const [a, b] = [line("one"), line("two", 0.3)];
    const tab = newTab(onPage([a, b]));
    await openLine(tab, 0, a, onerror);
    typeLine("");
    // The first line is gone, so the second is the first now.
    engine.lines = [line("two", 0.3)];
    await openLine(tab, 0, b, onerror);
    expect(engine.change).toHaveBeenCalledOnce();
    expect(lineEditing.edit?.index).toBe(0);
    expect(lineEditing.edit?.text).toBe("two");
  });

  it("asks once before changing a signed document", async () => {
    const l = line("one");
    const tab = newTab(onPage([l], true));
    const first = openLine(tab, 0, l, onerror);
    lineEditing.signedQuestion?.(false);
    await first;
    expect(lineEditing.edit).toBeNull();
    const second = openLine(tab, 0, l, onerror);
    lineEditing.signedQuestion?.(true);
    await second;
    expect(lineEditing.edit).not.toBeNull();
    cancelLine();
    await openLine(tab, 0, l, onerror);
    expect(lineEditing.edit).not.toBeNull();
  });

  it("finds a line by its text, nearest to where it was", () => {
    const lines = [line("same", 0.1), line("other", 0.5), line("same", 0.52)];
    expect(findLine(lines, line("same", 0.5))).toBe(2);
    expect(findLine(lines, line("gone", 0.5))).toBe(-1);
  });
});
