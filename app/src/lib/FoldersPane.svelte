<script lang="ts">
// The folders added to the start page, as one tree: open a PDF, rename it, or
// move it to another folder (dragged there, or with "Move to folder…").
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { tick, untrack } from "svelte";
import ContextMenu, { type MenuItem } from "./ContextMenu.svelte";
import { folders } from "./folders.svelte";
import { baseName, findFiles, MAX_RESULTS, parentPath, type Row, rowsOf, samePath, stem } from "./folderTree";
import Icon from "./Icon.svelte";
import { i18n } from "./i18n.svelte";
import { type RivetError, toRivetError } from "./pdf";
import { settings } from "./settings.svelte";

interface Props {
  onopenfile: (path: string) => void;
  onerror: (e: RivetError) => void;
  /** Says what was done, with a way back. */
  ondone: (text: string, undo: () => void) => void;
}
let { onopenfile, onerror, ondone }: Props = $props();

// What changed on the disk shows when the list does, and on coming back to the window.
$effect(() => {
  settings.folders;
  untrack(() => folders.refresh());
});

let query = $state("");
let searching = $derived(query.trim() !== "");
let roots = $derived(settings.folders.map((path) => ({ path, tree: folders.state(path).tree })));
let found = $derived(searching ? findFiles(roots, query) : { rows: [], more: false });
let rows = $derived(searching ? found.rows : roots.flatMap((r) => rowsOf(r.path, r.tree, settings.isFolderOpen)));
let scanning = $derived(settings.folders.some((p) => folders.state(p).scanning));

let list = $state<HTMLElement>();
/** The row the Tab key goes to; arrows move from there. */
let current = $state<string | null>(null);
let tabStop = $derived(rows.some((r) => r.path === current) ? current : (rows[0]?.path ?? null));
let menu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);

async function addFolders() {
  const picked = await open({ directory: true, multiple: true });
  if (picked?.length) folders.add(picked);
}

function focusRow(path: string) {
  current = path;
  tick().then(() => list?.querySelector<HTMLElement>(`[data-path="${CSS.escape(path)}"]`)?.focus());
}

function activate(row: Row) {
  current = row.path;
  if (row.kind === "file") onopenfile(row.path);
  else settings.setFolderOpen(row.path, !row.open);
}

function reveal(path: string) {
  revealItemInDir(path).catch(() => {});
}

// --- Renaming and moving -----------------------------------------------------

let renaming = $state<string | null>(null);

async function rename(path: string, typed: string) {
  renaming = null;
  const name = typed.trim();
  if (!name || name === stem(baseName(path))) {
    focusRow(path);
    return;
  }
  try {
    const to = await folders.rename(path, name);
    focusRow(to);
    ondone(i18n.t("folder-renamed", { name: stem(baseName(to)) }), () =>
      folders.rename(to, baseName(path)).catch((e) => onerror(toRivetError(e))),
    );
  } catch (e) {
    onerror(toRivetError(e));
    focusRow(path);
  }
}

async function moveTo(path: string, folder: string) {
  try {
    const to = await folders.move(path, folder);
    if (to === path) return;
    ondone(i18n.t("folder-moved", { name: stem(baseName(to)), folder: baseName(folder) }), () =>
      folders.move(to, parentPath(path)).catch((e) => onerror(toRivetError(e))),
    );
  } catch (e) {
    onerror(toRivetError(e));
  }
}

async function pickAndMove(path: string) {
  const folder = await open({ directory: true, multiple: false, defaultPath: parentPath(path) });
  if (folder) await moveTo(path, folder);
}

function showMenu(e: MouseEvent, row: Row) {
  e.preventDefault();
  current = row.path;
  const items: MenuItem[] =
    row.kind === "file"
      ? [
          { label: i18n.t("open-file-short"), action: () => onopenfile(row.path) },
          { label: i18n.t("folder-rename"), shortcut: "F2", action: () => (renaming = row.path) },
          { label: i18n.t("folder-move"), action: () => pickAndMove(row.path) },
          { label: i18n.t("show-in-folder"), action: () => reveal(row.path) },
        ]
      : [{ label: i18n.t("show-in-folder"), action: () => reveal(row.path) }];
  if (row.kind === "root")
    items.push(
      { label: i18n.t("folder-refresh"), action: () => folders.rescan(row.path) },
      { label: i18n.t("folder-remove"), action: () => folders.remove(row.path) },
    );
  // From the keyboard there's no pointer to open it at.
  const at = (e.currentTarget as HTMLElement).getBoundingClientRect();
  const pointer = e.clientX > 0 || e.clientY > 0;
  menu = { x: pointer ? e.clientX : at.left + 24, y: pointer ? e.clientY : at.bottom, items };
}

function onkey(e: KeyboardEvent, row: Row) {
  const rtl = i18n.dir === "rtl";
  const forward = rtl ? "ArrowLeft" : "ArrowRight";
  const back = rtl ? "ArrowRight" : "ArrowLeft";
  const i = rows.findIndex((r) => r.path === row.path && r.depth === row.depth);
  const go = (to: Row | undefined) => to && focusRow(to.path);
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  switch (e.key) {
    case "ArrowDown":
      go(rows[i + 1]);
      break;
    case "ArrowUp":
      go(rows[i - 1]);
      break;
    case "Home":
      go(rows[0]);
      break;
    case "End":
      go(rows.at(-1));
      break;
    case "F2":
      if (row.kind === "file") renaming = row.path;
      break;
    case forward:
      if (row.kind === "file") return;
      if (row.open) go(rows[i + 1]);
      else settings.setFolderOpen(row.path, true);
      break;
    case back:
      if (row.kind !== "file" && row.open) settings.setFolderOpen(row.path, false);
      else if (!searching) go(rows.slice(0, i).findLast((r) => r.depth < row.depth));
      break;
    default:
      return;
  }
  e.preventDefault();
  e.stopPropagation();
}

function onRenameKey(e: KeyboardEvent & { currentTarget: HTMLInputElement }, path: string) {
  e.stopPropagation();
  if (e.key === "Enter") {
    // (Else the same key press would also press the row, which takes the focus back.)
    e.preventDefault();
    rename(path, e.currentTarget.value);
  } else if (e.key === "Escape") {
    renaming = null;
    focusRow(path);
  }
}

// --- Dragging a file to another folder ------------------------------------------
// (With pointer events: the window takes the browser's own drag and drop for files from outside.)

let drag = $state<{ row: Row; startX: number; startY: number; x: number; y: number; moving: boolean } | null>(null);
/** The folder the file would go to. */
let target = $state<string | null>(null);
let opening: ReturnType<typeof setTimeout> | undefined;
let justDragged = false;

function setTarget(path: string | null) {
  if (path === target) return;
  target = path;
  clearTimeout(opening);
  // Waiting over a closed folder opens it.
  if (path) opening = setTimeout(() => drag?.moving && settings.setFolderOpen(path, true), 700);
}

function endDrag() {
  drag = null;
  setTarget(null);
}

function onpointermove(e: PointerEvent) {
  if (!drag) return;
  if (!drag.moving && Math.hypot(e.clientX - drag.startX, e.clientY - drag.startY) < 6) return;
  drag = { ...drag, moving: true, x: e.clientX, y: e.clientY };
  // Near the top or bottom, the page scrolls.
  const page = list?.closest(".start");
  const edge = page?.getBoundingClientRect();
  if (page && edge) {
    if (e.clientY < edge.top + 32) page.scrollTop -= 16;
    else if (e.clientY > edge.bottom - 32) page.scrollTop += 16;
  }
  const over = document.elementFromPoint(e.clientX, e.clientY)?.closest<HTMLElement>("[data-folder]");
  const folder = over && list?.contains(over) ? (over.dataset.folder ?? null) : null;
  setTarget(folder && !samePath(folder, parentPath(drag.row.path)) ? folder : null);
}

function onpointerup() {
  if (!drag) return;
  const { row, moving } = drag;
  const folder = target;
  endDrag();
  if (!moving) return;
  // The click that follows the drop shouldn't also open something.
  justDragged = true;
  setTimeout(() => (justDragged = false));
  if (folder) moveTo(row.path, folder);
}
</script>

<svelte:window
  onfocus={() => folders.refresh()}
  {onpointermove}
  {onpointerup}
  onpointercancel={endDrag}
  onkeydowncapture={(e) => {
    if (e.key !== "Escape" || !drag?.moving) return;
    e.stopPropagation();
    endDrag();
  }}
/>

{#if settings.folders.length === 0}
  <div class="empty">
    <p>{i18n.t("folders-empty")}</p>
    <button class="primary" onclick={addFolders}>{i18n.t("folder-add")}</button>
  </div>
{:else}
  <div class="bar">
    <input type="search" bind:value={query} dir="auto" placeholder={i18n.t("folders-search")}
      aria-label={i18n.t("folders-search")} onkeydown={(e) => {
        if (e.key === "ArrowDown" && tabStop) {
          e.preventDefault();
          focusRow(tabStop);
        }
      }} />
    <button class="icon" onclick={() => folders.refresh(true)} disabled={scanning} title={i18n.t("folder-refresh")}
      aria-label={i18n.t("folder-refresh")}>
      <span class={["turn", { scanning }]}><Icon name="rotate" /></span>
    </button>
    <button class="add" onclick={addFolders}><Icon name="plus" />{i18n.t("folder-add")}</button>
  </div>

  {#if searching && rows.length === 0}
    <p class="note alone">{i18n.t("folders-none-found")}</p>
  {:else}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <ul role="tree" aria-label={i18n.t("folders")} class={{ dragging: drag?.moving }} bind:this={list}
      onclickcapture={(e) => {
        if (justDragged) {
          e.stopPropagation();
          e.preventDefault();
        }
      }}>
      {#each rows as row (`${row.depth}|${row.path}`)}
        {const state = $derived(row.kind === "root" ? folders.state(row.path) : null)}
        <li role="treeitem" aria-level={row.depth + 1} aria-selected={row.path === tabStop}
          aria-expanded={row.kind === "file" ? undefined : row.open}
          data-folder={row.kind === "file" ? parentPath(row.path) : row.path}>
          {#if renaming === row.path}
            <input class="rename" dir="auto" value={stem(row.name)} aria-label={i18n.t("folder-rename")}
              style:margin-inline-start="{row.depth * 18 + 22}px"
              {@attach (el) => {
                el.focus();
                el.select();
              }}
              onkeydown={(e) => onRenameKey(e, row.path)}
              onblur={(e) => renaming === row.path && rename(row.path, e.currentTarget.value)} />
          {:else}
            <button
              class={["row", row.kind, { target: target !== null && row.kind !== "file" && row.path === target, dragged: drag?.moving && drag.row.path === row.path, missing: state?.missing }]}
              style:padding-inline-start="{row.depth * 18 + 6}px"
              data-path={row.path}
              tabindex={row.path === tabStop ? 0 : -1}
              title={row.path}
              onclick={() => activate(row)}
              onkeydown={(e) => onkey(e, row)}
              oncontextmenu={(e) => showMenu(e, row)}
              onpointerdown={(e) => {
                if (e.button === 0 && row.kind === "file")
                  drag = { row, startX: e.clientX, startY: e.clientY, x: e.clientX, y: e.clientY, moving: false };
              }}
            >
              {#if row.kind === "file"}
                <span class="toggle"></span>
                <Icon name="file" />
              {:else}
                <svg class={["toggle", "flip-rtl", { open: row.open }]} viewBox="0 0 24 24" aria-hidden="true"><path d="M9 6l6 6-6 6" /></svg>
                <Icon name="folder" />
              {/if}
              <span class="name" dir="auto">{row.kind === "file" ? stem(row.name) : row.name}</span>
              {#if row.within}<span class="within" dir="auto">{row.within}</span>{/if}
              {#if state?.missing}
                <span class="side">{i18n.t("folder-missing")}</span>
              {:else if state?.scanning && !state.tree}
                <span class="side">{i18n.t("folder-scanning")}</span>
              {:else if row.kind !== "file"}
                <span class="side">{row.count}</span>
              {/if}
            </button>
          {/if}
          {#if row.kind === "root" && row.open && !state?.missing}
            {#if state?.truncated}
              <p class="note">{i18n.t("folder-truncated")}</p>
            {:else if state?.tree && row.count === 0 && !state.scanning}
              <p class="note">{i18n.t("folder-no-pdfs")}</p>
            {/if}
          {/if}
        </li>
      {/each}
    </ul>
    {#if found.more}<p class="note alone">{i18n.t("folders-more-found", { count: MAX_RESULTS })}</p>{/if}
  {/if}
{/if}

{#if drag?.moving}
  <div class="ghost" style:left="{drag.x + 12}px" style:top="{drag.y + 8}px" aria-hidden="true" dir="auto">
    {stem(drag.row.name)}
  </div>
{/if}

{#if menu}
  <ContextMenu {...menu} onclose={() => (menu = null)} />
{/if}

<style>
  .bar {
    display: flex;
    gap: 6px;
    margin-block-end: 8px;
  }
  .bar input {
    flex: 1;
    min-width: 0;
    padding-block: 6px;
    padding-inline: 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
    color: var(--text);
  }
  .add {
    display: flex;
    align-items: center;
    gap: 6px;
    white-space: nowrap;
  }
  .add :global(.icon) {
    width: 16px;
    height: 16px;
  }
  .turn {
    display: grid;
  }
  .turn.scanning {
    animation: turn 1s linear infinite;
  }
  @keyframes turn {
    to {
      transform: rotate(1turn);
    }
  }
  :global([data-motion="off"]) .turn.scanning {
    animation: none;
    opacity: 0.5;
  }
  ul,
  .empty {
    list-style: none;
    margin: 0;
    padding: 4px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 10px;
  }
  .empty {
    padding: 28px 20px;
    text-align: center;
    color: var(--muted);
  }
  .empty p {
    margin-block: 0 16px;
  }
  li {
    /* Rows far off screen in long lists aren't laid out. */
    content-visibility: auto;
    contain-intrinsic-block-size: auto 32px;
  }
  .row {
    width: 100%;
    min-height: 32px;
    display: flex;
    align-items: center;
    gap: 8px;
    padding-block: 4px;
    padding-inline-end: 8px;
    border: none;
    background: none;
    font-weight: 400;
    text-align: start;
  }
  .row.root {
    font-weight: 600;
  }
  .row :global(.icon) {
    flex: none;
    width: 18px;
    height: 18px;
    color: var(--accent);
  }
  .row.file :global(.icon) {
    color: var(--muted);
  }
  .row.missing {
    color: var(--muted);
  }
  .row.dragged {
    opacity: 0.5;
  }
  .row.target {
    background: color-mix(in srgb, var(--accent) 22%, transparent);
    outline: 1.5px solid var(--accent);
    outline-offset: -1.5px;
  }
  .toggle {
    flex: none;
    width: 14px;
    height: 14px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    transition: rotate 120ms;
  }
  .toggle.open {
    rotate: 90deg;
  }
  :global([dir="rtl"]) .toggle.open {
    rotate: -90deg;
  }
  .name {
    flex: 0 1 auto;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .within {
    flex: 1 1 0;
    min-width: 40px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    color: var(--muted);
    text-align: end;
  }
  .side {
    flex: none;
    margin-inline-start: auto;
    font-size: 12px;
    font-weight: 400;
    color: var(--muted);
  }
  .rename {
    width: calc(100% - 60px);
    margin-block: 2px;
    padding-block: 3px;
    padding-inline: 6px;
    border: 1px solid var(--accent);
    border-radius: 6px;
    background: var(--surface);
    color: var(--text);
  }
  .note {
    margin: 0;
    padding-block: 4px;
    padding-inline: 28px 8px;
    font-size: 12px;
    color: var(--muted);
  }
  .note.alone {
    padding-block: 12px;
    text-align: center;
  }
  .dragging,
  .dragging .row {
    cursor: grabbing;
  }
  .ghost {
    position: fixed;
    z-index: 20;
    max-width: 260px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    padding: 4px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
    box-shadow: 0 4px 14px rgb(0 0 0 / 0.18);
    font-size: 13px;
    pointer-events: none;
  }
</style>
