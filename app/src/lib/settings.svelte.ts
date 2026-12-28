// User settings and the recent-files list, saved with tauri-plugin-store
// (settings.json in the app's config folder).

import { load, type Store } from "@tauri-apps/plugin-store";
import type { Color } from "./bindings/Color";
import type { TextStyle } from "./bindings/TextStyle";
import { partsWithin } from "./folderTree";
import {
  type FileView,
  findRecent,
  movedRecent,
  type RecentFile,
  removeRecent,
  touchRecent,
  updateView,
} from "./recent";
import { matchBackground } from "./reveal";
import type { PageLayout } from "./tabs.svelte";
import { defaultTextStyle } from "./textBox";

export type Theme = "system" | "light" | "dark" | "black";
/**
 * A colour laid over the pages while reading (the file isn't changed):
 * warm paper, green, dimmed, or dark pages with light text.
 */
export type PageTone = "original" | "warm" | "green" | "dimmed" | "dark";
/** The page colours, with a swatch showing what a white page looks like in each. */
export const PAGE_TONES: { value: PageTone; swatch: string }[] = [
  { value: "original", swatch: "#ffffff" },
  { value: "warm", swatch: "#f3e3bd" },
  { value: "green", swatch: "#cce8cf" },
  { value: "dimmed", swatch: "#b9b9b9" },
  { value: "dark", swatch: "#232428" },
];
/** Open documents as tabs in one window (default), or each in its own window. */
export type DocumentWindows = "tabs" | "windows";
/** The zoom new documents open at: fit the width, fit the page, or a percentage. */
export type DefaultZoom = "fit-width" | "fit-page" | `${number}`;
/** Mouse mode: click links and fields, or drag the page around. */
export type Tool = "select" | "hand";
/** What the Edit text tool opens: whole paragraphs, or one line at a time. */
export type EditBy = "paragraph" | "line";

/** How an annotation tool draws (Annotate toolbar); remembered per tool. */
export interface ToolStyle {
  color: Color;
  /** Line width in points. */
  width: number;
  /** 0–1. */
  opacity: number;
  /** Rectangles and ellipses: filled with a lighter shade of the colour. */
  fill: boolean;
}

/** Print choices remembered between prints. */
export interface PrintPrefs {
  printer?: string;
  scaling?: "fit" | "actual" | "shrink" | "custom";
  orientation?: "auto" | "portrait" | "landscape";
  duplex?: "oneSided" | "longEdge" | "shortEdge";
  grayscale?: boolean;
}

/** What the start page lists. */
export type StartView = "recent" | "folders";

let store: Store | null = null;
let theme = $state<Theme>("system");
let recent = $state<RecentFile[]>([]);
// The start page: recent files or folders (not chosen yet: null), the added
// folders, and which folders are open in their trees.
let startView = $state<StartView | null>(null);
let folders = $state.raw<string[]>([]);
let openFolders = $state.raw<string[]>([]);
// How documents open the first time (Settings → Appearance and Reading).
// Files opened before reopen the way you last viewed them.
let defaultZoom = $state<DefaultZoom>("fit-width");
let pageLayout = $state<PageLayout>("single");
let continuous = $state(true);
let tool = $state<Tool>("select");
let editBy = $state<EditBy>("paragraph");
let printPrefs = $state<PrintPrefs>({});
let pageTone = $state<PageTone>("original");
let documentWindows = $state<DocumentWindows>("tabs");
let taskbarTabs = $state(true);
let autoUpdate = $state(true);
let lastUpdateCheck = 0;
let skippedVersion = $state<string | null>(null);
// Offer to become the default PDF app, unless declined for good or for now (until a time in ms).
let defaultAppAsk = $state(true);
let defaultAppSnooze = 0;
let author = $state("");
// Animations start off when the system asks for reduced motion.
const lessMotion = typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
let animations = $state(!lessMotion);
let toolStyles = $state<Record<string, ToolStyle>>({});
// Panel widths in px (clamped to the window when shown) and thumbnails per row.
let sidebarWidth = $state(200);
let splitRatio = $state(0.5);
let commentsWidth = $state(300);
let thumbnailColumns = $state(1);
// How new text boxes look (font, size, positions, direction); colour is in toolStyles.
let textStyle = $state<TextStyle>(defaultTextStyle());

/** Turns animations on or off for the whole window (see app.css and motion.ts). */
function applyMotion(on: boolean) {
  if (typeof document !== "undefined") document.documentElement.dataset.motion = on ? "on" : "off";
}
applyMotion(!lessMotion);

function applyTheme(value: Theme) {
  if (value === "system") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = value;
  matchBackground();
}

async function save(key: string, value: unknown) {
  try {
    await store?.set(key, value);
  } catch (e) {
    console.warn("[settings] could not save", key, e);
  }
}

/** Takes over a setting changed in another window. */
function apply(key: string, value: unknown) {
  if (value === undefined || value === null) return;
  switch (key) {
    case "theme":
      theme = value as Theme;
      applyTheme(theme);
      break;
    case "recent":
      recent = value as RecentFile[];
      break;
    case "startView":
      startView = value as StartView;
      break;
    case "folders":
      folders = value as string[];
      break;
    case "openFolders":
      openFolders = value as string[];
      break;
    case "pageTone":
      pageTone = value as PageTone;
      break;
    case "documentWindows":
      documentWindows = value as DocumentWindows;
      break;
    case "taskbarTabs":
      taskbarTabs = value as boolean;
      break;
    case "defaultZoom":
      defaultZoom = value as DefaultZoom;
      break;
    case "pageLayout":
      pageLayout = value as PageLayout;
      break;
    case "continuous":
      continuous = value as boolean;
      break;
    case "tool":
      tool = value as Tool;
      break;
    case "editBy":
      editBy = value as EditBy;
      break;
    case "print":
      printPrefs = value as PrintPrefs;
      break;
    case "autoUpdate":
      autoUpdate = value as boolean;
      break;
    case "skippedVersion":
      skippedVersion = value as string;
      break;
    case "lastUpdateCheck":
      lastUpdateCheck = value as number;
      break;
    case "defaultAppAsk":
      defaultAppAsk = value as boolean;
      break;
    case "defaultAppSnooze":
      defaultAppSnooze = value as number;
      break;
    case "author":
      author = value as string;
      break;
    case "animations":
      animations = value as boolean;
      applyMotion(animations);
      break;
    case "toolStyles":
      toolStyles = value as Record<string, ToolStyle>;
      break;
    case "sidebarWidth":
      sidebarWidth = value as number;
      break;
    case "splitRatio":
      splitRatio = value as number;
      break;
    case "commentsWidth":
      commentsWidth = value as number;
      break;
    case "thumbnailColumns":
      thumbnailColumns = value as number;
      break;
    case "textStyle":
      textStyle = { ...defaultTextStyle(), ...(value as TextStyle) };
      break;
  }
}

export const settings = {
  /** Loads saved settings. Call once at startup; the app works without it. */
  async init() {
    try {
      store = await load("settings.json", { autoSave: 500, defaults: {} });
      theme = (await store.get<Theme>("theme")) ?? "system";
      recent = (await store.get<RecentFile[]>("recent")) ?? [];
      startView = (await store.get<StartView>("startView")) ?? null;
      folders = (await store.get<string[]>("folders")) ?? [];
      openFolders = (await store.get<string[]>("openFolders")) ?? [];
      defaultZoom = (await store.get<DefaultZoom>("defaultZoom")) ?? "fit-width";
      pageLayout = (await store.get<PageLayout>("pageLayout")) ?? "single";
      continuous = (await store.get<boolean>("continuous")) ?? true;
      tool = (await store.get<Tool>("tool")) ?? "select";
      editBy = (await store.get<EditBy>("editBy")) ?? "paragraph";
      printPrefs = (await store.get<PrintPrefs>("print")) ?? {};
      pageTone = (await store.get<PageTone>("pageTone")) ?? "original";
      documentWindows = (await store.get<DocumentWindows>("documentWindows")) ?? "tabs";
      taskbarTabs = (await store.get<boolean>("taskbarTabs")) ?? true;
      // Several windows share these settings: follow changes made in the others.
      await store.onChange((key, value) => apply(key, value));
      autoUpdate = (await store.get<boolean>("autoUpdate")) ?? true;
      lastUpdateCheck = (await store.get<number>("lastUpdateCheck")) ?? 0;
      skippedVersion = (await store.get<string>("skippedVersion")) ?? null;
      defaultAppAsk = (await store.get<boolean>("defaultAppAsk")) ?? true;
      defaultAppSnooze = (await store.get<number>("defaultAppSnooze")) ?? 0;
      author = (await store.get<string>("author")) ?? "";
      animations = (await store.get<boolean>("animations")) ?? animations;
      toolStyles = (await store.get<Record<string, ToolStyle>>("toolStyles")) ?? {};
      sidebarWidth = (await store.get<number>("sidebarWidth")) ?? sidebarWidth;
      splitRatio = (await store.get<number>("splitRatio")) ?? splitRatio;
      commentsWidth = (await store.get<number>("commentsWidth")) ?? commentsWidth;
      thumbnailColumns = (await store.get<number>("thumbnailColumns")) ?? thumbnailColumns;
      textStyle = { ...defaultTextStyle(), ...((await store.get<TextStyle>("textStyle")) ?? {}) };
    } catch (e) {
      console.warn("[settings] using defaults", e);
    }
    applyTheme(theme);
    applyMotion(animations);
  },

  get theme() {
    return theme;
  },
  set theme(value: Theme) {
    theme = value;
    applyTheme(value);
    save("theme", value);
  },

  /** Tabs in one window, or a window per document. */
  get documentWindows() {
    return documentWindows;
  },
  set documentWindows(value: DocumentWindows) {
    documentWindows = value;
    save("documentWindows", value);
  },
  /** Windows only: each tab gets its own preview in the taskbar. */
  get taskbarTabs() {
    return taskbarTabs;
  },
  set taskbarTabs(value: boolean) {
    taskbarTabs = value;
    save("taskbarTabs", value);
  },

  get pageTone() {
    return pageTone;
  },
  set pageTone(value: PageTone) {
    pageTone = value;
    save("pageTone", value);
  },

  get defaultZoom() {
    return defaultZoom;
  },
  set defaultZoom(value: DefaultZoom) {
    defaultZoom = value;
    save("defaultZoom", value);
  },
  get editBy() {
    return editBy;
  },
  set editBy(value: EditBy) {
    editBy = value;
    save("editBy", value);
  },
  get pageLayout() {
    return pageLayout;
  },
  set pageLayout(value: PageLayout) {
    pageLayout = value;
    save("pageLayout", value);
  },
  get continuous() {
    return continuous;
  },
  set continuous(value: boolean) {
    continuous = value;
    save("continuous", value);
  },

  get tool() {
    return tool;
  },
  set tool(value: Tool) {
    tool = value;
    save("tool", value);
  },

  get printPrefs() {
    return printPrefs;
  },
  set printPrefs(value: PrintPrefs) {
    printPrefs = value;
    save("print", value);
  },

  /** Look for a new version once a day. */
  get autoUpdate() {
    return autoUpdate;
  },
  set autoUpdate(value: boolean) {
    autoUpdate = value;
    save("autoUpdate", value);
  },
  /** When updates were last looked for (ms since 1970). */
  get lastUpdateCheck() {
    return lastUpdateCheck;
  },
  set lastUpdateCheck(value: number) {
    lastUpdateCheck = value;
    save("lastUpdateCheck", value);
  },
  /** A version the user chose to skip; automatic checks don't offer it again. */
  get skippedVersion() {
    return skippedVersion;
  },
  set skippedVersion(value: string | null) {
    skippedVersion = value;
    save("skippedVersion", value);
  },

  /** Offer to make PDFRivet the default PDF app when it isn't. */
  get defaultAppAsk() {
    return defaultAppAsk;
  },
  set defaultAppAsk(value: boolean) {
    defaultAppAsk = value;
    save("defaultAppAsk", value);
  },
  /** Until when (ms since 1970) the offer stays away after "Not now". */
  get defaultAppSnooze() {
    return defaultAppSnooze;
  },
  set defaultAppSnooze(value: number) {
    defaultAppSnooze = value;
    save("defaultAppSnooze", value);
  },

  /** Menus, dialogs and tooltips animate in and out. */
  get animations() {
    return animations;
  },
  set animations(value: boolean) {
    animations = value;
    applyMotion(value);
    save("animations", value);
  },

  /** The name written as the author of new annotations (empty: the OS user name). */
  get author() {
    return author;
  },
  set author(value: string) {
    author = value;
    save("author", value);
  },
  /** Styles chosen per annotation tool (missing tools use their defaults). */
  get toolStyles() {
    return toolStyles;
  },
  setToolStyle(tool: string, style: ToolStyle) {
    toolStyles = { ...toolStyles, [tool]: style };
    save("toolStyles", toolStyles);
  },

  /** Width of the sidebar (thumbnails, bookmarks, search), in px. */
  get sidebarWidth() {
    return sidebarWidth;
  },
  set sidebarWidth(value: number) {
    sidebarWidth = value;
    save("sidebarWidth", value);
  },
  /** Side by side: the first pane's share of the width (0..1). */
  get splitRatio() {
    return splitRatio;
  },
  set splitRatio(value: number) {
    splitRatio = value;
    save("splitRatio", value);
  },
  /** Width of the comments panel, in px. */
  get commentsWidth() {
    return commentsWidth;
  },
  set commentsWidth(value: number) {
    commentsWidth = value;
    save("commentsWidth", value);
  },
  /** Thumbnails per row (fewer than fit when the sidebar is narrow). */
  get thumbnailColumns() {
    return thumbnailColumns;
  },
  set thumbnailColumns(value: number) {
    thumbnailColumns = value;
    save("thumbnailColumns", value);
  },

  /** The style of new text boxes (a box's width and height aren't kept). */
  get textStyle() {
    return textStyle;
  },
  set textStyle(value: TextStyle) {
    textStyle = { ...value, width: null, height: null };
    save("textStyle", textStyle);
  },

  /** What the start page lists: as last chosen, else recent files once there are any (until then, how to add folders). */
  get startView(): StartView {
    return startView ?? (recent.length > 0 ? "recent" : "folders");
  },
  set startView(value: StartView) {
    startView = value;
    save("startView", value);
  },
  /** Folders added to the start page (their paths). */
  get folders() {
    return folders;
  },
  set folders(value: string[]) {
    folders = value;
    save("folders", value);
  },
  isFolderOpen(path: string) {
    return openFolders.includes(path);
  },
  setFolderOpen(path: string, open: boolean) {
    if (openFolders.includes(path) === open) return;
    openFolders = open ? [...openFolders, path] : openFolders.filter((p) => p !== path);
    save("openFolders", openFolders);
  },
  /** Forgets which folders are open in one that was removed. */
  closeFoldersIn(path: string) {
    openFolders = openFolders.filter((p) => partsWithin(path, p) === null);
    save("openFolders", openFolders);
  },

  get recent() {
    return recent;
  },
  findRecent(path: string) {
    return findRecent(recent, path);
  },
  touchRecent(entry: RecentFile) {
    recent = touchRecent(recent, entry);
    save("recent", recent);
  },
  updateView(path: string, view: FileView) {
    recent = updateView(recent, path, view);
    save("recent", recent);
  },
  movedRecent(from: string, to: string) {
    recent = movedRecent(recent, from, to);
    save("recent", recent);
  },
  clearRecent() {
    recent = [];
    save("recent", recent);
  },
  removeRecent(path: string) {
    recent = removeRecent(recent, path);
    save("recent", recent);
  },
};
