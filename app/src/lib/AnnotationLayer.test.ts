// @vitest-environment happy-dom
// Component test: several annotations selected, moved, recoloured and deleted
// together, each as one undo step, over a small stand-in for the engine.

import { cleanup, fireEvent, render, waitFor } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Annotation } from "./bindings/Annotation";
import type { DocInfo } from "./bindings/DocInfo";

const note = (id: string, left: number, replyTo: string | null = null): Annotation => ({
  id,
  kind: { kind: "note" },
  rect: { left, top: 0.1, right: left + 0.1, bottom: 0.2 },
  color: { r: 0, g: 0, b: 0 },
  opacity: 1,
  width: 1,
  contents: "",
  author: "me",
  modified: null,
  editable: true,
  replyTo,
});

const engine = { list: [] as Annotation[], deleted: new Set<string>(), hidden: new Set<string>(), failOn: "" };
vi.mock("./pdf", () => ({
  getAnnotations: async () => engine.list.filter((a) => !engine.deleted.has(a.id)),
  updateAnnotation: async (_doc: number, _page: number, a: Annotation) => {
    if (a.id === engine.failOn) throw { code: "save-failed", message: "" };
    engine.list = engine.list.map((x) => (x.id === a.id ? a : x));
    return a.id;
  },
  deleteAnnotation: async (_doc: number, _page: number, id: string) => void engine.deleted.add(id),
  restoreAnnotation: async (_doc: number, _page: number, id: string) => void engine.deleted.delete(id),
  setAnnotationHidden: async (_doc: number, _page: number, id: string, hidden: boolean) =>
    void (hidden ? engine.hidden.add(id) : engine.hidden.delete(id)),
  closeDocument: async () => {},
  toRivetError: (e: unknown) => e,
}));

// Fades are cancelled as the page goes, which happy-dom reports as errors.
vi.mock("./motion", () => {
  const none = () => ({ duration: 0 });
  return { fade: none, out: none, pop: none, rise: none };
});

const { default: AnnotationLayer } = await import("./AnnotationLayer.svelte");
const { undo, redo } = await import("./annotate.svelte");
const { Tab } = await import("./tabs.svelte");

const info = { pageCount: 1, rtl: false, pageSizes: [{ width: 1000, height: 1000 }] } as DocInfo;
const lefts = () => engine.list.filter((a) => !a.replyTo).map((a) => Math.round(a.rect.left * 100) / 100);

async function show() {
  const tab = new Tab(1, 1, "/a.pdf", info);
  const onerror = vi.fn();
  const { container } = render(AnnotationLayer, {
    tab,
    index: 0,
    width: 1000,
    height: 1000,
    scale: 1,
    rotation: 0,
    onerror,
  });
  await waitFor(() => expect(tab.annotations.get(0)).toHaveLength(3));
  // The page is never drawn here, so nothing waits for it.
  tab.whenPainted = async () => {};
  const layer = container.querySelector(".annot-layer") as HTMLElement;
  let captured = false;
  layer.setPointerCapture = () => {
    captured = true;
  };
  layer.releasePointerCapture = () => {
    captured = false;
  };
  layer.hasPointerCapture = () => captured;
  const at = (x: number, y: number, more = {}) => ({ button: 0, pointerId: 1, clientX: x, clientY: y, ...more });
  return { tab, layer, at, onerror, container, shapes: () => [...container.querySelectorAll("rect.hit")] };
}

describe("several annotations", () => {
  beforeEach(() => {
    engine.list = [note("a", 0.1), note("b", 0.3), note("c", 0.5), note("r", 0.1, "a")];
    engine.deleted.clear();
    engine.hidden.clear();
    engine.failOn = "";
  });
  afterEach(() => cleanup());

  it("are selected with Shift or Ctrl + click", async () => {
    const { tab, at, shapes } = await show();
    await fireEvent.pointerDown(shapes()[0], at(150, 150, { shiftKey: true }));
    await fireEvent.pointerDown(shapes()[1], at(350, 150, { ctrlKey: true }));
    expect(tab.selectedAnnotations?.ids).toEqual(["a", "b"]);
  });

  it("move together, in one undo step", async () => {
    const { tab, layer, at, shapes } = await show();
    tab.selectAnnotations(0, ["a", "b"]);
    await waitFor(() => expect(shapes()).toHaveLength(4));
    // The first shape is the space between them.
    await fireEvent.pointerDown(shapes()[1], at(150, 150));
    await fireEvent.pointerMove(layer, at(200, 150));
    await fireEvent.pointerUp(layer, at(200, 150));
    await waitFor(() => expect(lefts()).toEqual([0.15, 0.35, 0.5]));
    expect(engine.hidden.size).toBe(0);
    expect(tab.selectedAnnotations?.ids).toEqual(["a", "b"]);
    await undo(tab);
    expect(lefts()).toEqual([0.1, 0.3, 0.5]);
    expect(tab.history.canUndo).toBe(false);
    await redo(tab);
    expect(lefts()).toEqual([0.15, 0.35, 0.5]);
  });

  it("move from the space between them, and a click there clears the selection", async () => {
    const { tab, layer, at, shapes } = await show();
    tab.selectAnnotations(0, ["a", "c"]);
    await waitFor(() => expect(shapes()).toHaveLength(4));
    await fireEvent.pointerDown(shapes()[0], at(450, 150));
    await fireEvent.pointerMove(layer, at(450, 250));
    await fireEvent.pointerUp(layer, at(450, 250));
    await waitFor(() => expect(engine.list.map((a) => a.rect.top.toFixed(1))).toEqual(["0.2", "0.1", "0.2", "0.1"]));
    await waitFor(() => expect(tab.selectedAnnotations?.ids).toHaveLength(2));
    await new Promise((r) => setTimeout(r));
    await fireEvent.pointerDown(shapes()[0], at(450, 250));
    await fireEvent.pointerUp(layer, at(450, 250));
    expect(tab.selectedAnnotations).toBeNull();
    await waitFor(() => expect(engine.hidden.size).toBe(0));
  });

  it("a click on one of them selects just that one", async () => {
    const { tab, layer, at, shapes } = await show();
    tab.selectAnnotations(0, ["a", "b"]);
    await waitFor(() => expect(shapes()).toHaveLength(4));
    await fireEvent.pointerDown(shapes()[2], at(350, 150));
    await fireEvent.pointerUp(layer, at(350, 150));
    expect(tab.selectedAnnotation).toEqual({ page: 0, id: "b" });
    await waitFor(() => expect(engine.hidden.size).toBe(0));
  });

  it("are recoloured and deleted (with their replies), one undo step each", async () => {
    const { tab, container } = await show();
    tab.selectAnnotations(0, ["a", "b"]);
    await waitFor(() => expect(container.querySelector(".swatch")).toBeTruthy());
    await fireEvent.click(container.querySelector(".swatch") as Element);
    await waitFor(() => expect(engine.list.slice(0, 3).map((a) => a.color.r)).toEqual([255, 255, 0]));
    await fireEvent.click(container.querySelector(".annot-menu .icon") as Element);
    await waitFor(() => expect([...engine.deleted].sort()).toEqual(["a", "b", "r"]));
    expect(tab.selectedAnnotations).toBeNull();
    await undo(tab);
    expect(engine.deleted.size).toBe(0);
    await undo(tab);
    expect(engine.list.every((a) => a.color.r === 0)).toBe(true);
    expect(tab.history.canUndo).toBe(false);
  });

  it("show everything again and stay undoable when one can't be changed", async () => {
    const { tab, layer, at, shapes, onerror } = await show();
    tab.selectAnnotations(0, ["a", "b"]);
    await waitFor(() => expect(shapes()).toHaveLength(4));
    engine.failOn = "b";
    await fireEvent.pointerDown(shapes()[1], at(150, 150));
    await fireEvent.pointerMove(layer, at(200, 150));
    await fireEvent.pointerUp(layer, at(200, 150));
    await waitFor(() => expect(onerror).toHaveBeenCalledOnce());
    expect(engine.hidden.size).toBe(0);
    expect(lefts()).toEqual([0.15, 0.3, 0.5]);
    await undo(tab);
    expect(lefts()).toEqual([0.1, 0.3, 0.5]);
  });
});
