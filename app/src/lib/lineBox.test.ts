import { describe, expect, it } from "vitest";
import type { EditableLine } from "./bindings/EditableLine";
import { commonColor, fitText, lineAnchor, lineBounds, lineBox, lineColor, lineFamily } from "./lineBox";

const line = (change: Partial<EditableLine> = {}): EditableLine => ({
  text: "one two three",
  corners: [
    { x: 0.1, y: 0.2 },
    { x: 0.5, y: 0.2 },
    { x: 0.5, y: 0.25 },
    { x: 0.1, y: 0.25 },
  ],
  baseline: 0.8,
  size: 12,
  rtl: false,
  align: "left",
  font: {
    rawName: "ABCDEF+Tajawal-Medium",
    family: "Tajawal",
    bold: false,
    italic: false,
    replacement: { kind: "substitute", family: "Rubik", embeddingForbidden: false },
  },
  runs: [],
  ...change,
});

describe("lineBox", () => {
  it("places a line on the page", () => {
    const at = lineBox(line(), { width: 1000, height: 2000, rotation: 0 });
    expect(at.left).toBeCloseTo(100);
    expect(at.top).toBeCloseTo(400);
    expect(at.width).toBeCloseTo(400);
    expect(at.height).toBeCloseTo(100);
    expect(at.angle).toBeCloseTo(0);
  });

  it("turns with the page", () => {
    // Clockwise by a quarter: the page is 2000 wide and 1000 high on screen.
    const page = { width: 2000, height: 1000, rotation: 90 } as const;
    const at = lineBox(line(), page);
    expect(at.angle).toBeCloseTo(90);
    expect(at.width).toBeCloseTo(400);
    expect(at.height).toBeCloseTo(100);
    // Its top left corner is now at the top right.
    expect(at.left).toBeCloseTo(1600);
    expect(at.top).toBeCloseTo(100);
    const r = lineBounds(line(), page);
    expect([r.left, r.top, r.right, r.bottom].map(Math.round)).toEqual([1500, 100, 1600, 500]);
  });

  it("has room for a longer text, on the side it grows to", () => {
    const bounds = (change: Partial<EditableLine>, rotation: 0 | 90 = 0) => {
      const page = rotation ? { width: 2000, height: 1000, rotation } : { width: 1000, height: 2000, rotation };
      const r = lineBounds(line(change), page, 500);
      return [r.left, r.top, r.right, r.bottom].map(Math.round);
    };
    expect(bounds({ align: "left" })).toEqual([100, 400, 600, 500]);
    expect(bounds({ align: "right" })).toEqual([0, 400, 500, 500]);
    expect(bounds({ align: "center" })).toEqual([50, 400, 550, 500]);
    expect(bounds({ align: "left" }, 90)).toEqual([1500, 100, 1600, 600]);
  });
});

describe("the look of the editor", () => {
  it("has the colour of most of the line", () => {
    const run = (text: string, r: number) => ({
      text,
      font: line().font,
      size: 12,
      script: "normal" as const,
      color: { r, g: 0, b: 0 },
    });
    expect(lineColor(line({ runs: [run("ab", 10), run("abc", 200), run("cd", 10)] })).r).toBe(10);
    expect(lineColor(line())).toEqual({ r: 0, g: 0, b: 0 });
  });

  it("uses the line's font if there is one, then its replacement", () => {
    expect(lineFamily(line())).toMatch(/^"Tajawal", "PDFRivet Rubik"/);
    const amiri = { ...line().font, family: null, replacement: { kind: "installed" as const, family: "Amiri" } };
    expect(lineFamily(line({ font: amiri }))).toMatch(/^"Amiri", /);
  });

  it("keeps the right side in place", () => {
    expect(lineAnchor(line({ align: "center" }))).toBe("center");
    expect(lineAnchor(line({ align: "justify" }))).toBe("left");
    expect(lineAnchor(line({ align: "justify", rtl: true }))).toBe("right");
  });

  it("makes the text as wide as the line", () => {
    expect(fitText(line(), 200, 220)).toEqual({ zoom: 1.1, wordSpacing: 0 });
    expect(fitText(line(), 200, 1000).zoom).toBe(1.4);
    expect(fitText(line({ align: "justify" }), 200, 220)).toEqual({ zoom: 1, wordSpacing: 10 });
    expect(fitText(line(), 0, 220)).toEqual({ zoom: 1, wordSpacing: 0 });
  });

  it("finds what the text is drawn on", () => {
    const white = [255, 255, 255, 255];
    const ink = [0, 0, 0, 255];
    expect(commonColor(new Uint8ClampedArray([...white, ...ink, ...white]))).toBe("#ffffff");
    expect(commonColor(new Uint8ClampedArray([0, 0, 9, 255]))).toBe("#000009");
  });
});
