<script lang="ts">
// The Edit text tool on one page: every paragraph or line that can be changed
// is outlined; a click on one opens it for typing, in its place.
import { untrack } from "svelte";
import { toHex } from "./annotate.svelte";
import type { PageBox } from "./annotGeometry";
import type { PageRect } from "./bindings/PageRect";
import FontPicker from "./FontPicker.svelte";
import { i18n } from "./i18n.svelte";
import type { Degrees } from "./layout";
import {
  type EditTarget,
  fitText,
  letterAt,
  lineAnchor,
  lineBounds,
  lineBox,
  lineColor,
  lineFamily,
  paragraphSet,
} from "./lineBox";
import {
  acceptFont,
  answerTooLong,
  cancelLine,
  chooseLineFont,
  confirmLine,
  lineEditing,
  openLine,
  targetsOn,
  typeLine,
} from "./lineEdit.svelte";
import { out, rise } from "./motion";
import { editableLines, type RivetError, toRivetError } from "./pdf";
import type { Tab } from "./tabs.svelte";
import { registerBundledFonts } from "./textBox";

interface Props {
  tab: Tab;
  index: number;
  /** Page size on screen, in CSS px. */
  width: number;
  height: number;
  /** Screen px per PDF point. */
  scale: number;
  rotation: Degrees;
  /** The page's colour in an area, as it's on screen. */
  colorBehind: (rect: PageRect) => string;
  onerror?: (e: RivetError) => void;
}
let { tab, index, width, height, scale, rotation, colorBehind, onerror }: Props = $props();

let box = $derived<PageBox>({ width, height, rotation });
let layer: HTMLDivElement;

function fail(e: unknown) {
  onerror?.(toRivetError(e));
}

// The page's lines, read again whenever the page or the fonts change.
$effect(() => {
  tab.pageRevision(index);
  void lineEditing.fontsRevision;
  let cancelled = false;
  editableLines(tab.docId, index)
    .then((page) => {
      if (!cancelled) tab.editable.set(index, page);
    })
    .catch((e) => !cancelled && fail(e));
  return () => {
    cancelled = true;
  };
});
$effect(() => () => untrack(() => tab.editable.delete(index)));

let page = $derived(tab.editable.get(index));
let edit = $derived(lineEditing.edit?.tab === tab && lineEditing.edit.page === index ? lineEditing.edit : null);
let line = $derived(edit?.line ?? null);
let targets = $derived(page && !page.isProtected ? targetsOn(tab, index) : []);
let notice = $derived(edit && !edit.saving ? lineEditing.notice : null);

// --- The editor ----------------------------------------------------------
// The browser can't use the file's own font, so it shows the closest it has,
// made as wide as the line and put on its baseline.

let fontsReady = $state(false);
registerBundledFonts().then(() => (fontsReady = true));

let background = $derived.by(() => {
  if (!line) return "";
  const { corners } = line;
  return untrack(() =>
    colorBehind({
      left: Math.min(...corners.map((c) => c.x)),
      top: Math.min(...corners.map((c) => c.y)),
      right: Math.max(...corners.map((c) => c.x)),
      bottom: Math.max(...corners.map((c) => c.y)),
    }),
  );
});

/** Widths of the line's text at its own size, and of the text being typed (hidden copies measure them). */
let naturalWidth = $state(0);
let typedWidth = $state(0);
const ruler = document.createElement("canvas").getContext("2d");
let look = $derived.by(() => {
  if (!line) return null;
  void fontsReady;
  const at = lineBox(line, box);
  const family = lineFamily(line);
  const natural = line.size * scale;
  const { zoom, wordSpacing } = fitText(line, naturalWidth, at.width);
  const size = natural * zoom;
  // The browser centres letters in the height they get; the page has them on the baseline.
  let drop = 0;
  const font = (px: number) => `${line.font.italic ? "italic " : ""}${line.font.bold ? 700 : 400} ${px}px ${family}`;
  if (ruler) {
    ruler.font = font(size);
    const m = ruler.measureText(line.text);
    drop = line.baseline * at.height - (at.height + m.fontBoundingBoxAscent - m.fontBoundingBoxDescent) / 2;
  }
  const color = toHex(lineColor(line));
  return { at, family, natural, size, wordSpacing, drop, anchor: lineAnchor(line), color, font };
});

/** A paragraph wraps where its lines did, as nearly as another font can. */
let set = $derived.by(() => {
  if (!edit?.lines || !look || !ruler) return null;
  void fontsReady;
  const { step, indent, inset, baseline, widths } = paragraphSet(edit, box);
  // As big as lets every line keep its words.
  ruler.font = look.font(look.natural);
  const fits = edit.lines.map((l, i) => widths[i] / (ruler.measureText(l.text).width || 1));
  const size = look.natural * Math.min(1.4, Math.max(0.7, Math.min(...fits))) * 0.995;
  ruler.font = look.font(size);
  const m = ruler.measureText(edit.lines[0].text);
  const top = baseline - (step + m.fontBoundingBoxAscent - m.fontBoundingBoxDescent) / 2;
  return { step, indent, inset, size, top };
});
/** How high the paragraph being typed is (a hidden copy measures it). */
let typedHeight = $state(0);

/** The letter of a target that was clicked. */
function caretAt(target: EditTarget, e: MouseEvent): number {
  const { text } = target.line;
  // (Not a click: opened with the keyboard.)
  if (!e.detail || !ruler) return text.length;
  const page = layer.getBoundingClientRect();
  const [x, y] = [e.clientX - page.left, e.clientY - page.top];
  let before = 0;
  let best = { away: Infinity, caret: text.length };
  for (const l of target.lines ?? [target.line]) {
    const at = lineBox(l, box);
    const turn = (at.angle * Math.PI) / 180;
    const [dx, dy] = [x - at.left, y - at.top];
    const along = (dx * Math.cos(turn) + dy * Math.sin(turn)) / (at.width || 1);
    const away = Math.abs(dy * Math.cos(turn) - dx * Math.sin(turn) - at.height / 2);
    if (away < best.away) {
      const part = Math.min(1, Math.max(0, l.rtl ? 1 - along : along));
      ruler.font = `${l.font.bold ? 700 : 400} 20px ${lineFamily(l)}`;
      best = { away, caret: before + letterAt(l.text, part, (t) => ruler.measureText(t).width) };
    }
    before += l.text.length + 1;
  }
  return best.caret;
}

function focus(el: HTMLInputElement | HTMLTextAreaElement) {
  el.focus({ preventScroll: true });
  const caret = untrack(() => edit?.caret ?? el.value.length);
  el.setSelectionRange(caret, caret);
  return () => {
    // Keys go back to the pages.
    if (document.activeElement === el) layer.closest<HTMLElement>("[role=document]")?.focus({ preventScroll: true });
  };
}

function onKey(e: KeyboardEvent) {
  // Shortcuts with Ctrl still work; other keys are for the text, not the pages.
  if (!e.ctrlKey && !e.metaKey) e.stopPropagation();
  if (e.isComposing) return;
  // (With Shift, a paragraph gets a new line.)
  if (e.key === "Enter" && !(e.shiftKey && set)) {
    e.preventDefault();
    e.stopPropagation();
    confirmLine().catch(fail);
  } else if (e.key === "Escape") {
    e.preventDefault();
    cancelLine();
  }
}

// --- The note under it ---------------------------------------------------

let noteWidth = $state(0);
let noteHeight = $state(0);
let notePlace = $derived.by(() => {
  if (!line) return { left: 0, top: 0 };
  const r = lineBounds(line, box);
  const start = i18n.dir === "rtl" ? r.right - noteWidth : r.left;
  // (Clear of the text being typed, which may be longer.)
  const typed = lineBounds(line, box, set ? 0 : typedWidth);
  const grown = set && look?.at.angle === 0 ? Math.max(0, set.top + typedHeight - look.at.height) : 0;
  const below = typed.bottom + grown + 10;
  const above = typed.top - noteHeight - 10;
  return {
    left: Math.max(8, Math.min(start, width - noteWidth - 8)),
    top: below + noteHeight > height && above >= 0 ? above : below,
  };
});

/** The font new words get when it isn't the file's: which, and whether it was chosen. */
let used = $derived.by(() => {
  if (!edit || edit.text === edit.line.text || edit.saving) return null;
  if (edit.font) return edit.font;
  const font = edit.outcome?.font;
  return font?.kind === "substitute" ? { family: font.family, bundled: true } : null;
});
let fontText = $derived.by(() => {
  const font = edit?.outcome?.font;
  if (!edit || font?.kind !== "substitute") return "";
  const name = edit.line.font.family ?? edit.line.font.rawName;
  const names = { font: name, other: font.family };
  if (!name) return i18n.t("edit-font-unknown", names);
  return i18n.t(font.embeddingForbidden ? "edit-font-forbidden" : "edit-font-missing", names);
});

/** Answers a question, then goes back to typing (if the line is still open). */
function answer(action: () => Promise<void>) {
  layer.querySelector<HTMLElement>(".line-input")?.focus({ preventScroll: true });
  action().catch(fail);
}
</script>

<div class="edit-layer" bind:this={layer}>
  {#each targets as t (`${t.lines ? "p" : "l"}${t.index}`)}
    {const l = $derived(t.line)}
    {const r = $derived(lineBox(l, box))}
    {#if !edit || t.index !== edit.index}
      <button
        class="line"
        style:left="{r.left}px"
        style:top="{r.top}px"
        style:width="{r.width}px"
        style:height="{r.height}px"
        style:transform="rotate({r.angle}deg)"
        aria-label={i18n.t("edit-line", { text: l.text })}
        onkeydown={(e) => (e.key === " " || e.key === "Enter") && e.stopPropagation()}
        onclick={(e) => openLine(tab, index, t, (e) => onerror?.(e), caretAt(t, e)).catch(fail)}
      ></button>
    {/if}
  {/each}

  {#if edit && look}
    {const l = $derived(look)}
    <div
      class={["line-editor", l.anchor, { justify: edit.line.align === "justify" }]}
      style:left="{l.at.left}px"
      style:top="{l.at.top}px"
      style:width="{l.at.width}px"
      style:height="{l.at.height}px"
      style:transform="rotate({l.at.angle}deg)"
      style:--height="{l.at.height}px"
      style:--family={l.family}
      style:--size="{l.size}px"
      style:--weight={edit.line.font.bold ? 700 : 400}
      style:--style={edit.line.font.italic ? "italic" : "normal"}
      style:--color={l.color}
      style:--background={background}
      style:--space="{l.wordSpacing}px"
      style:--drop="{l.drop}px"
    >
      {#if set}
        <div
          class="paragraph"
          style:top="{set.top}px"
          style:--step="{set.step}px"
          style:--text="{set.size}px"
          style:--indent="{set.indent}px"
          style:padding-inline-start="{set.inset}px"
        >
          <div class="cover" style:top="{-set.top - 2}px"
            style:height="{Math.max(l.at.height, set.top + typedHeight) + 4}px"></div>
          <div class="text sizer" dir={edit.line.rtl ? "rtl" : "ltr"} bind:clientHeight={typedHeight} aria-hidden="true">{edit.text}&#8203;</div>
          <textarea
            class="line-input text"
            dir={edit.line.rtl ? "rtl" : "ltr"}
            value={edit.text}
            readonly={edit.saving}
            spellcheck="false"
            autocomplete="off"
            aria-label={i18n.t("annot-edit")}
            aria-describedby={notice ? "line-note" : undefined}
            {@attach focus}
            oninput={(e) => typeLine(e.currentTarget.value)}
            onkeydown={onKey}
          ></textarea>
        </div>
      {:else}
        <span class="measure" style:font-size="{l.natural}px" style:word-spacing="0" bind:clientWidth={naturalWidth}
          aria-hidden="true">{edit.line.text}</span>
        <span class="measure" bind:clientWidth={typedWidth} aria-hidden="true">{edit.text}</span>
        <div class="field" style:width="{Math.max(l.at.width, typedWidth) + 6}px">
        <input
          class="line-input"
          type="text"
          dir={edit.line.rtl ? "rtl" : "ltr"}
          value={edit.text}
          readonly={edit.saving}
          spellcheck="false"
          autocomplete="off"
          aria-label={i18n.t("annot-edit")}
          aria-describedby={notice ? "line-note" : undefined}
          {@attach focus}
          oninput={(e) => typeLine(e.currentTarget.value)}
          onkeydown={onKey}
        />
        </div>
      {/if}
    </div>

    {#if notice || used}
      <!-- (Keys pressed on its buttons aren't for the pages.) -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="line-note"
        id="line-note"
        dir={i18n.dir}
        in:rise={{ y: -4 }}
        out:out
        style:left="{notePlace.left}px"
        style:top="{notePlace.top}px"
        style:max-width="{Math.max(160, Math.min(380, width - 16))}px"
        bind:offsetWidth={noteWidth}
        bind:offsetHeight={noteHeight}
        onkeydown={(e) => {
          if (!e.ctrlKey && !e.metaKey) e.stopPropagation();
          // (In the list of fonts, it closes just that.)
          if (e.key === "Escape" && !(e.target as Element).closest(".font-menu")) cancelLine();
        }}
      >
        {#if notice === "font"}
          <p role="status">{fontText}</p>
          <div class="actions">
            <button class="primary" onclick={() => answer(acceptFont)}>{i18n.t("edit-continue")}</button>
            <FontPicker label={i18n.t("edit-other-font")} value={used ?? { family: "", bundled: false }}
              onchange={(font) => answer(() => chooseLineFont(font))} />
          </div>
        {:else if notice === "too-long"}
          <p role="status">{i18n.t(`${edit.shrink ? "edit-still-too-long" : "edit-too-long"}${edit.lines ? "-paragraph" : ""}`)}</p>
          <div class="actions">
            {#if !edit.shrink}
              <button class="primary" onclick={() => answer(() => answerTooLong("shrink"))}>{i18n.t("edit-shrink")}</button>
            {/if}
            <button onclick={() => answer(() => answerTooLong("keep"))}>{i18n.t("edit-keep-size")}</button>
          </div>
        {:else}
          {#if notice === "error" && edit.error}
            <p role="alert">{i18n.t(`error-${edit.error.code}`)}</p>
          {/if}
          {#if used || notice === "error"}
            <div class="used">
              <span>{i18n.t("edit-font-used")}</span>
              <FontPicker value={used ?? { family: "Rubik", bundled: true }}
                onchange={(font) => answer(() => chooseLineFont(font))} />
            </div>
          {/if}
        {/if}
      </div>
    {/if}
  {/if}
</div>

<style>
  .edit-layer {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  .line {
    position: absolute;
    padding: 0;
    border: none;
    border-radius: 2px;
    background: transparent;
    outline: 1px solid color-mix(in srgb, var(--accent) 45%, transparent);
    transform-origin: 0 0;
    pointer-events: auto;
    cursor: text;
  }
  .line:hover,
  .line:focus-visible {
    outline: 1.5px solid var(--accent);
    background: color-mix(in srgb, var(--accent) 14%, transparent);
  }
  .line-editor {
    position: absolute;
    display: flex;
    transform-origin: 0 0;
  }
  /* The side that stays in place while the text grows. */
  .line-editor.left {
    justify-content: flex-start;
  }
  .line-editor.center {
    justify-content: center;
  }
  .line-editor.right {
    justify-content: flex-end;
  }
  .line-input,
  .measure {
    font-family: var(--family);
    font-size: var(--size);
    font-weight: var(--weight);
    font-style: var(--style);
    word-spacing: var(--space);
    letter-spacing: 0;
    white-space: pre;
  }
  .measure {
    position: absolute;
    visibility: hidden;
  }
  /* A paragraph: a hidden copy makes the box as high as its text. */
  .paragraph {
    position: absolute;
    inset-inline: 0;
    display: grid;
  }
  .paragraph .cover {
    position: absolute;
    inset-inline: -4px;
    border-radius: 2px;
    background: var(--background);
    outline: 1.5px solid var(--accent);
  }
  .paragraph .text {
    position: relative;
    grid-area: 1 / 1;
    inset: auto;
    width: auto;
    min-width: 0;
    margin: 0;
    /* (Room at the ends for rounding, so no word wraps too early.) */
    margin-inline: -1px;
    padding: 0;
    border: none;
    font: var(--style) var(--weight) var(--text) / var(--step) var(--family);
    letter-spacing: 0;
    word-spacing: 0;
    text-indent: var(--indent);
    white-space: pre-wrap;
    overflow-wrap: break-word;
    overflow: hidden;
    resize: none;
    transform: none;
  }
  .paragraph .sizer {
    visibility: hidden;
  }
  .justify .paragraph .text {
    text-align: justify;
  }
  .left .paragraph .sizer {
    text-align: left;
  }
  /* What the page has there is covered, and what's typed drawn in its place. */
  .field {
    position: relative;
    flex: none;
    height: calc(100% + 4px);
    margin-block: -2px;
    margin-inline: -3px;
    border-radius: 2px;
    background: var(--background);
    outline: 1.5px solid var(--accent);
  }
  .line-input {
    position: absolute;
    /* Higher than the line, so marks and tails aren't cut off. The height comes
       from the line height alone: with one of its own, WebKit cuts them anyway. */
    inset-block-start: calc((100% - 1.5 * var(--height)) / 2);
    inset-inline: 0;
    width: 100%;
    line-height: calc(1.5 * var(--height));
    padding-block: 0;
    padding-inline: 3px;
    border: none;
    border-radius: 0;
    color: var(--color);
    caret-color: var(--color);
    background: none;
    outline: none;
    transform: translateY(var(--drop));
    pointer-events: auto;
  }
  .center .line-input {
    text-align: center;
  }
  .left .line-input {
    text-align: left;
  }
  .right .line-input {
    text-align: right;
  }
  .line-note {
    position: absolute;
    z-index: 2;
    width: max-content;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
    color: var(--text);
    box-shadow: 0 8px 24px rgb(0 0 0 / 0.18);
    font-size: 13px;
    line-height: 1.6;
    pointer-events: auto;
  }
  .line-note p {
    margin: 0;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-block-start: 8px;
  }
  .used {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    color: var(--muted);
  }
  p + .used {
    margin-block-start: 8px;
  }
</style>
