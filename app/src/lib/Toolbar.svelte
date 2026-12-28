<script lang="ts">
import { annotate } from "./annotate.svelte";
import Icon from "./Icon.svelte";
import { i18n } from "./i18n.svelte";
import { ZOOM_STEPS } from "./layout";
import { lineEditing } from "./lineEdit.svelte";
import { westernDigits } from "./pageRange";
import RecentMenu from "./RecentMenu.svelte";
import type { ZoomMode } from "./recent";
import { PAGE_TONES, type PageTone, settings } from "./settings.svelte";
import type { PageLayout, Tab } from "./tabs.svelte";
import { TOOLS, type ToolId } from "./tools/tools";
import { formatShortcut } from "./tooltip";

interface Props {
  tab: Tab | null;
  sidebarOpen: boolean;
  commentsOpen: boolean;
  onopen: () => void;
  ontogglesidebar: () => void;
  ontogglecomments: () => void;
  ongoto: (page: number) => void;
  /** Next (+1) or previous (-1) page, or spread in two-page view. */
  onstep: (direction: 1 | -1) => void;
  onzoomstep: (direction: 1 | -1) => void;
  onzoom: (zoom: number) => void;
  onzoommode: (mode: ZoomMode) => void;
  onrotate: () => void;
  onabout: () => void;
  onsettings: () => void;
  onopenrecent: (path: string) => void;
  onclosedocument: () => void;
  oncheckupdates: () => void;
  onsave: () => void;
  onsaveas: () => void;
  onprint: () => void;
  onproperties: () => void;
  onactualsize: () => void;
  onpagelayout: (layout: PageLayout) => void;
  oncontinuous: (continuous: boolean) => void;
  onpagesrtl: (rtl: boolean) => void;
  onpagetone: (tone: PageTone) => void;
  /** A tool from the Tools menu (see tools/tools.ts). */
  ontool: (tool: ToolId) => void;
  /** Two files are shown side by side. */
  split: boolean;
  /** Another file is open to show beside this one (and documents open in tabs). */
  cansplit: boolean;
  onsplit: () => void;
}
let props: Props = $props();
let tab = $derived(props.tab);

let pageInput: HTMLInputElement | undefined = $state();
let pageText = $state("");

// Show the current page unless the user is typing in the box.
$effect(() => {
  const page = tab ? tab.page + 1 : 0;
  if (document.activeElement !== pageInput) pageText = String(page);
});

/** Lets other parts of the app focus the page box (Ctrl+G). */
export function focusPageInput() {
  pageInput?.focus();
  pageInput?.select();
}

// Accept Arabic-Indic and Persian digits too.
function parseNumber(text: string): number {
  const western = text.replace(/[٠-٩۰-۹]/g, (d) => String((d.charCodeAt(0) & 0xf) % 10));
  return Number.parseInt(western, 10);
}

function submitPage(e: Event) {
  e.preventDefault();
  if (!tab) return;
  const page = parseNumber(pageText);
  if (Number.isFinite(page)) props.ongoto(page - 1);
  pageInput?.blur();
}

// In two-page view the last spread may start one page before the end.
let lastRow = $derived(tab ? tab.page >= tab.info.pageCount - (tab.pageLayout === "double" ? 2 : 1) : true);

let zoomValue = $derived(tab ? (tab.zoomMode === "custom" ? String(Math.round(tab.zoom * 100)) : tab.zoomMode) : "");
let zoomPercents = $derived.by(() => {
  const list = ZOOM_STEPS.map((z) => Math.round(z * 100));
  const current = tab ? Math.round(tab.zoom * 100) : 100;
  return list.includes(current) ? list : [...list, current].sort((a, b) => a - b);
});

function onZoomSelect(e: Event) {
  const value = (e.currentTarget as HTMLSelectElement).value;
  if (value === "fit-width" || value === "fit-page") props.onzoommode(value);
  else props.onzoom(Number(value) / 100);
}

let appMenu: HTMLDivElement;
let toolsMenu: HTMLDivElement;

function runTool(tool: ToolId) {
  toolsMenu.hidePopover();
  props.ontool(tool);
}
let recentMenu: RecentMenu | undefined = $state();

/** Runs a File menu command after closing the menus. */
function run(command: () => void) {
  recentMenu?.close();
  appMenu.hidePopover();
  command();
}
</script>

<header class="toolbar">
  <!-- Start (left in English, right in Arabic): files -->
  <div class="zone start">
    <button class="icon" onclick={props.ontogglesidebar} disabled={!tab} aria-pressed={props.sidebarOpen}
      aria-label={i18n.t("toggle-sidebar")} title={i18n.t("toggle-sidebar")}>
      <Icon name="sidebar" />
    </button>
    <button class="primary open" onclick={props.onopen} title={i18n.t("open-file")} data-shortcut="Ctrl+O">
      <Icon name="folder" />
      <span class="label">{i18n.t("open-file")}</span>
    </button>
    {#if tab}
      <button class="icon" onclick={props.onsave} disabled={!tab.dirty && !lineEditing.pendingIn(tab)} aria-label={i18n.t("save")} title={i18n.t("save")} data-shortcut="Ctrl+S">
        <Icon name="save" />
      </button>
      <button class="icon" onclick={props.onprint} disabled={!tab.info.canPrint} aria-label={i18n.t("print")}
        title={tab.info.canPrint ? i18n.t("print") : i18n.t("print-not-allowed")} data-shortcut="Ctrl+P">
        <Icon name="print" />
      </button>
    {/if}
  </div>

  <!-- Center: moving around the document -->
  <div class="zone center">
    {#if tab?.organizing}
      <span class="mode-title">{i18n.t("organize-pages")}</span>
    {:else if tab}
      <div class="group">
        <button class="icon" onclick={() => props.onstep(-1)} disabled={tab.page === 0}
          aria-label={i18n.t("previous-page")} title={i18n.t("previous-page")}>
          <Icon name="chevron-up" />
        </button>
        <form class="page-box" onsubmit={submitPage}>
          <input bind:this={pageInput} bind:value={pageText} inputmode="numeric" aria-label={i18n.t("page-number")}
            onfocus={() => pageInput?.select()} onblur={() => tab && (pageText = String(tab.page + 1))} />
          <span class="total">{i18n.t("of-total", { total: tab.info.pageCount })}</span>
        </form>
        <button class="icon" onclick={() => props.onstep(1)} disabled={lastRow}
          aria-label={i18n.t("next-page")} title={i18n.t("next-page")}>
          <Icon name="chevron-down" />
        </button>
      </div>

      <span class="sep" aria-hidden="true"></span>

      <div class="group segmented-tools" role="radiogroup" aria-label={i18n.t("mouse-mode")}>
        <button class="icon" role="radio" aria-checked={settings.tool === "select"} onclick={() => (settings.tool = "select")}
          aria-label={i18n.t("tool-select")} title={i18n.t("tool-select")} data-shortcut="V">
          <Icon name="pointer" />
        </button>
        <button class="icon" role="radio" aria-checked={settings.tool === "hand"} onclick={() => (settings.tool = "hand")}
          aria-label={i18n.t("tool-hand")} title={i18n.t("tool-hand")} data-shortcut="H">
          <Icon name="hand" />
        </button>
      </div>
      <button class="icon annotate" aria-pressed={annotate.open} disabled={!tab.info.canAnnotate}
        onclick={() => (annotate.open = !annotate.open)}
        aria-label={i18n.t("annotate")}
        title={tab.info.canAnnotate ? i18n.t("annotate") : i18n.t("error-annotate-not-allowed")} data-shortcut="A">
        <Icon name="pen" />
      </button>

      <span class="sep" aria-hidden="true"></span>

      <div class="group">
        <button class="icon" onclick={() => props.onzoomstep(-1)} aria-label={i18n.t("zoom-out")} title={i18n.t("zoom-out")} data-shortcut="Ctrl+-">
          <Icon name="minus" />
        </button>
        <select class="zoom" value={zoomValue} onchange={onZoomSelect} aria-label={i18n.t("zoom")}>
          <option value="fit-width">{i18n.t("fit-width")}</option>
          <option value="fit-page">{i18n.t("fit-page")}</option>
          <hr />
          {#each zoomPercents as percent (percent)}
            <option value={String(percent)}>{i18n.t("zoom-level", { percent })}</option>
          {/each}
        </select>
        <button class="icon" onclick={() => props.onzoomstep(1)} aria-label={i18n.t("zoom-in")} title={i18n.t("zoom-in")} data-shortcut="Ctrl+=">
          <Icon name="plus" />
        </button>
        <button class="icon" onclick={() => props.onzoommode("fit-page")} aria-pressed={tab.zoomMode === "fit-page"}
          aria-label={i18n.t("fit-page")} title={i18n.t("fit-page")}>
          <Icon name="fit-page" />
        </button>
        <button class="icon" onclick={() => props.onzoommode("fit-width")} aria-pressed={tab.zoomMode === "fit-width"}
          aria-label={i18n.t("fit-width")} title={i18n.t("fit-width")} data-shortcut="Ctrl+0">
          <Icon name="fit-width" />
        </button>
        <button class="icon" onclick={props.onactualsize}
          aria-pressed={tab.zoomMode === "custom" && Math.abs(tab.zoom - 1) < 0.001}
          aria-label={i18n.t("actual-size")} title={i18n.t("actual-size")}>
          <Icon name="actual-size" />
        </button>
      </div>

      <span class="sep" aria-hidden="true"></span>

      <div class="group">
        <button class="icon" onclick={props.onsplit} disabled={!props.cansplit && !props.split} aria-pressed={props.split}
          aria-label={i18n.t("side-by-side")} title={i18n.t("side-by-side-hint")}>
          <Icon name="side-by-side" />
        </button>
        <button class="icon" popovertarget="view-menu" aria-label={i18n.t("page-display")} title={i18n.t("page-display")}>
          <Icon name={tab.pageLayout === "double" ? "two-pages" : "one-page"} />
        </button>
        <div id="view-menu" class="menu view-menu" popover>
          <div class="menu-section" role="radiogroup" aria-label={i18n.t("page-display")}>
            <span class="menu-label">{i18n.t("page-display")}</span>
            {#each [["single", "one-page", "single-page"], ["double", "two-pages", "two-pages"]] as const as [value, icon, label] (value)}
              <button class="menu-item option" role="radio" aria-checked={tab.pageLayout === value}
                onclick={() => props.onpagelayout(value)}>
                <Icon name={icon} />
                {i18n.t(label)}
              </button>
            {/each}
          </div>
          <label class="menu-item option check">
            <input type="checkbox" checked={tab.continuous} onchange={(e) => props.oncontinuous(e.currentTarget.checked)} />
            {i18n.t("continuous-scrolling")}
          </label>
          <label class="menu-item option check sub" title={i18n.t("pages-rtl-hint")}>
            <input type="checkbox" checked={tab.pagesRtl} onchange={(e) => props.onpagesrtl(e.currentTarget.checked)} />
            {i18n.t("pages-rtl")}
          </label>
          <div class="menu-section tones-section">
            <span class="menu-label" id="page-tone-label">{i18n.t("page-tone")}</span>
            <div class="tones" role="radiogroup" aria-labelledby="page-tone-label">
              {#each PAGE_TONES as tone (tone.value)}
                <button class="tone" role="radio" aria-checked={tab.pageTone === tone.value}
                  onclick={() => props.onpagetone(tone.value)}>
                  <span class="swatch" style:background={tone.swatch}></span>
                  <span class="tone-name">{i18n.t(`page-tone-${tone.value}`)}</span>
                </button>
              {/each}
            </div>
          </div>
        </div>
        <button class="icon" onclick={props.onrotate} aria-label={i18n.t("rotate-view")} title={i18n.t("rotate-view")}>
          <Icon name="rotate" />
        </button>
      </div>
    {/if}
  </div>

  <!-- End (right in English, left in Arabic): app menu -->
  <div class="zone end">
  <button class="icon" popovertarget="tools-menu" aria-label={i18n.t("tools")} title={i18n.t("tools")}>
    <Icon name="tools" />
  </button>
  <div id="tools-menu" class="menu tools-menu" popover bind:this={toolsMenu}>
    {#each [["document", "tools-this-document"], ["create", "tools-create"]] as const as [group, heading] (group)}
      {const list = $derived(TOOLS.filter((t) => t.group === group))}
      {#if list.length}
        <div class="menu-section" role="group" aria-label={i18n.t(heading)}>
          <span class="menu-label">{i18n.t(heading)}</span>
          {#each list as tool (tool.id)}
            {const disabled = $derived(tool.needsDocument && (!tab || (tool.needsAssemble && !tab.info.canAssemble)))}
            <button class="menu-item command" {disabled} onclick={() => runTool(tool.id)}
              title={tab && tool.needsAssemble && !tab.info.canAssemble ? i18n.t("error-assemble-not-allowed") : undefined}>
              <span class="tool-name"><Icon name={tool.icon} />{i18n.t(tool.label)}</span>
            </button>
          {/each}
        </div>
      {/if}
    {/each}
  </div>
  <button class="icon" onclick={props.ontogglecomments} disabled={!tab} aria-pressed={props.commentsOpen}
    aria-label={i18n.t("toggle-comments")} title={i18n.t("toggle-comments")} data-shortcut="Ctrl+Shift+C">
    <Icon name="comment" />
  </button>
  <button class="icon" popovertarget="app-menu" aria-label={i18n.t("menu")} title={i18n.t("menu")}>
    <Icon name="menu" />
  </button>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div id="app-menu" class="menu" popover bind:this={appMenu}
    ontoggle={(e) => e.newState === "closed" && recentMenu?.close()}
    onpointerover={(e) => {
      // Moving to any other item closes "Open recent".
      if (!(e.target as Element).closest("[aria-haspopup], .recent-menu")) recentMenu?.close();
    }}>
    <div class="file-menu" role="group" aria-label={i18n.t("file-menu")}>
      <button class="menu-item command" onclick={() => run(props.onopen)}>
        <span>{i18n.t("open-file")}</span><kbd dir="ltr">{formatShortcut("Ctrl+O")}</kbd>
      </button>
      <button class="menu-item command" aria-haspopup="menu"
        onmouseenter={(e) => recentMenu?.open(e.currentTarget)} onclick={(e) => recentMenu?.open(e.currentTarget)}>
        <span>{i18n.t("open-recent")}</span><span class="flip-rtl submenu-arrow"><Icon name="chevron-end" /></span>
      </button>
      {#if tab}
        <button class="menu-item command" disabled={!tab.dirty && !lineEditing.pendingIn(tab)} onclick={() => run(props.onsave)}>
          <span>{i18n.t("save")}</span><kbd dir="ltr">{formatShortcut("Ctrl+S")}</kbd>
        </button>
        <button class="menu-item command" onclick={() => run(props.onsaveas)}>
          <span>{i18n.t("save-as")}</span><kbd dir="ltr">{formatShortcut("Ctrl+Shift+S")}</kbd>
        </button>
        <button class="menu-item command" disabled={!tab.info.canPrint} onclick={() => run(props.onprint)}>
          <span>{i18n.t("print")}</span><kbd dir="ltr">{formatShortcut("Ctrl+P")}</kbd>
        </button>
        <button class="menu-item command" onclick={() => run(props.onproperties)}>
          <span>{i18n.t("document-properties")}</span><kbd dir="ltr">{formatShortcut("Ctrl+D")}</kbd>
        </button>
        <button class="menu-item command" onclick={() => run(props.onclosedocument)}>
          <span>{i18n.t("close-document")}</span><kbd dir="ltr">{formatShortcut("Ctrl+W")}</kbd>
        </button>
      {/if}
      <RecentMenu bind:this={recentMenu} onopen={(path) => run(() => props.onopenrecent(path))} />
    </div>
    <button class="menu-item command" onclick={() => run(props.onsettings)}>
      <span>{i18n.t("settings-menu")}</span><kbd dir="ltr">{formatShortcut("Ctrl+,")}</kbd>
    </button>
    <button class="menu-item command" onclick={() => run(props.oncheckupdates)}>
      <span>{i18n.t("check-updates")}</span>
    </button>
    <button class="menu-item command" onclick={() => run(props.onabout)}>
      <span>{i18n.t("about")}</span>
    </button>
  </div>
  </div>
</header>

<style>
  .mode-title {
    font-weight: 600;
  }
  .tools-menu {
    min-width: 240px;
  }
  .tool-name {
    display: inline-flex;
    align-items: center;
    gap: 10px;
  }
  /* Three zones; the middle one stays centred whatever the sides contain. */
  .toolbar {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
    align-items: center;
    gap: 8px;
    padding-block: 6px;
    padding-inline: 8px;
    background: var(--surface);
    border-block-end: 1px solid var(--border);
  }
  .group {
    display: flex;
    align-items: center;
    /* Room for the focus ring, so it never overlaps the next button. */
    gap: 6px;
  }
  .zone {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .zone.end {
    justify-content: flex-end;
  }
  .sep {
    width: 1px;
    height: 22px;
    margin-inline: 4px;
    background: var(--border);
  }
  .open {
    display: flex;
    align-items: center;
    gap: 6px;
    white-space: nowrap;
  }
  /* On narrow windows the Open button shows only its icon. */
  @media (max-width: 1350px) {
    .open .label {
      display: none;
    }
    .open {
      padding-inline: 8px;
    }
  }
  .annotate[aria-pressed="true"] {
    background: var(--accent);
    color: var(--accent-text);
    border-color: var(--accent);
  }
  .segmented-tools {
    gap: 0;
    padding: 2px;
    border: 1px solid var(--border);
    border-radius: 8px;
  }
  .segmented-tools button {
    border: none;
    width: 28px;
    height: 28px;
  }
  .segmented-tools button[aria-checked="true"] {
    background: var(--accent);
    color: var(--accent-text);
  }
  .page-box {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-inline: 4px;
  }
  .page-box input {
    width: 4em;
    text-align: center;
    font: inherit;
    color: inherit;
    background: var(--field);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding-block: 4px;
  }
  .total {
    color: var(--muted);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .zoom {
    padding-inline: 10px 28px;
    min-width: 7.5em;
  }
  .menu {
    /* Opens under the menu button, at the toolbar's end (mirrors in RTL). */
    position: fixed;
    margin: 0;
    inset: auto;
    inset-block-start: 46px;
    inset-inline-end: 8px;
    min-width: 240px;
    padding: 8px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
    color: var(--text);
    box-shadow: 0 8px 24px rgb(0 0 0 / 0.18);
  }
  .menu-section {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px;
  }
  .menu-label {
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
  }
  .menu-item {
    font-weight: 400;
    width: 100%;
    text-align: start;
    border: none;
    margin-block-start: 4px;
  }
  /* The view menu opens under its button, not at the toolbar's end. */
  .view-menu {
    inset-inline-end: auto;
    inset-inline-start: 50%;
    min-width: 220px;
  }
  .option {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-block-start: 0;
    padding-block: 6px;
  }
  .option[aria-checked="true"] {
    color: var(--accent);
    font-weight: 600;
  }
  .check {
    cursor: pointer;
    padding-inline: 12px;
    border-block-start: 1px solid var(--border);
    border-radius: 0;
    padding-block-start: 10px;
  }
  .check.sub {
    border-block-start: none;
    padding-block-start: 4px;
  }
  .check input {
    accent-color: var(--accent);
  }
  .file-menu {
    padding-block-end: 6px;
    margin-block-end: 4px;
    border-block-end: 1px solid var(--border);
  }
  .command {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 24px;
    margin-block-start: 0;
  }
  .command kbd {
    font: inherit;
    font-size: 12px;
    color: var(--muted);
  }
  .submenu-arrow {
    display: grid;
    color: var(--muted);
  }
  .submenu-arrow :global(.icon) {
    width: 14px;
    height: 14px;
  }
  .tones-section {
    border-block-start: 1px solid var(--border);
    margin-block-start: 8px;
    padding-block-start: 12px;
  }
  .tones {
    display: grid;
    grid-template-columns: repeat(5, 1fr);
    gap: 4px;
  }
  .tone {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 6px 2px;
    border: none;
    font-size: 12px;
    color: var(--muted);
  }
  .swatch {
    width: 28px;
    height: 28px;
    border-radius: 50%;
    border: 1px solid var(--border);
    box-shadow: inset 0 0 0 2px var(--surface);
  }
  .tone[aria-checked="true"] {
    color: var(--accent);
    font-weight: 600;
  }
  .tone[aria-checked="true"] .swatch {
    border: 2px solid var(--accent);
  }
  button.icon[aria-pressed="true"] {
    background: var(--hover);
    border-color: var(--accent);
    color: var(--accent);
  }
</style>
