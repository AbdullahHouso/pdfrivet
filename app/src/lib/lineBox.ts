// Where a line of a page's own text is on screen, and how its editor shows it.

import { type PageBox, toPx } from "./annotGeometry";
import type { Color } from "./bindings/Color";
import type { EditableLine } from "./bindings/EditableLine";
import { cssFamily } from "./textBox";

/** A line's box on the page, in px: its top left corner as the text runs, size and turn (degrees). */
export interface LineBox {
  left: number;
  top: number;
  width: number;
  height: number;
  angle: number;
}

export function lineBox(line: EditableLine, page: PageBox): LineBox {
  const [tl, tr, , bl] = line.corners.map((c) => toPx(c, page));
  return {
    left: tl.x,
    top: tl.y,
    width: Math.hypot(tr.x - tl.x, tr.y - tl.y),
    height: Math.hypot(bl.x - tl.x, bl.y - tl.y),
    angle: (Math.atan2(tr.y - tl.y, tr.x - tl.x) * 180) / Math.PI,
  };
}

/** The upright rectangle around a line, in px on the page; with a longer text in it, `width` px wide. */
export function lineBounds(line: EditableLine, page: PageBox, width = 0) {
  const at = lineBox(line, page);
  const more = Math.max(0, width - at.width);
  const before = { left: 0, center: more / 2, right: more }[lineAnchor(line)];
  const along = { x: Math.cos((at.angle * Math.PI) / 180), y: Math.sin((at.angle * Math.PI) / 180) };
  const points = line.corners.map((c, i) => {
    const p = toPx(c, page);
    const by = i === 0 || i === 3 ? -before : more - before;
    return { x: p.x + along.x * by, y: p.y + along.y * by };
  });
  const xs = points.map((p) => p.x);
  const ys = points.map((p) => p.y);
  return { left: Math.min(...xs), top: Math.min(...ys), right: Math.max(...xs), bottom: Math.max(...ys) };
}

/** The colour of most of the line (black when it's no plain colour). */
export function lineColor(line: EditableLine): Color {
  const length = new Map<string, { color: Color; letters: number }>();
  for (const { color, text } of line.runs) {
    if (!color) continue;
    const key = `${color.r},${color.g},${color.b}`;
    const known = length.get(key);
    length.set(key, { color, letters: (known?.letters ?? 0) + text.length });
  }
  const [most] = [...length.values()].sort((a, b) => b.letters - a.letters);
  return most?.color ?? { r: 0, g: 0, b: 0 };
}

/** The line's own font if the computer has it, else the one that would replace it. */
export function lineFamily({ font }: EditableLine): string {
  const other =
    font.replacement.kind === "original"
      ? cssFamily({ family: "Rubik", bundled: true })
      : cssFamily({ family: font.replacement.family, bundled: font.replacement.kind === "substitute" });
  return font.family ? `"${font.family.replace(/["\\]/g, "")}", ${other}` : other;
}

/** Which edge of the line stays where it is while its text grows. */
export function lineAnchor({ align, rtl }: EditableLine): "left" | "center" | "right" {
  if (align !== "justify") return align;
  return rtl ? "right" : "left";
}

/**
 * How to make text that is `natural` px wide as wide as the line on the page:
 * a justified line has wider spaces; otherwise the browser's font is another
 * one, and its size makes up for it.
 */
export function fitText(line: EditableLine, natural: number, width: number): { zoom: number; wordSpacing: number } {
  const spaces = line.text.split(" ").length - 1;
  if (natural <= 0 || width <= 0) return { zoom: 1, wordSpacing: 0 };
  if (line.align === "justify" && spaces > 0 && natural < width) {
    return { zoom: 1, wordSpacing: (width - natural) / spaces };
  }
  return { zoom: Math.min(1.4, Math.max(0.7, width / natural)), wordSpacing: 0 };
}

/** The colour most of the pixels have (RGBA): what a line of text is drawn on. */
export function commonColor(pixels: Uint8ClampedArray): string {
  const counts = new Map<number, number>();
  let best = 0xffffff;
  let most = 0;
  for (let i = 0; i + 3 < pixels.length; i += 4) {
    const color = (pixels[i] << 16) | (pixels[i + 1] << 8) | pixels[i + 2];
    const n = (counts.get(color) ?? 0) + 1;
    counts.set(color, n);
    if (n > most) {
      most = n;
      best = color;
    }
  }
  return `#${best.toString(16).padStart(6, "0")}`;
}
