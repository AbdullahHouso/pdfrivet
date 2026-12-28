// The folders added to the start page: what is in them (from a cache at once,
// then from a scan in the background), and renaming and moving their PDFs.
// Which folders were added, and which are open, is in the settings.

import { load, type Store } from "@tauri-apps/plugin-store";
import {
  baseName,
  type FolderTree,
  isTree,
  parentPath,
  partsWithin,
  samePath,
  sorted,
  trimPath,
  withFile,
} from "./folderTree";
import { movePdf, renamePdf, scanFolder, stopScan } from "./pdf";
import { settings } from "./settings.svelte";

export interface FolderState {
  tree: FolderTree | null;
  scanning: boolean;
  /** It can't be read now (deleted, or on a drive that isn't connected). */
  missing: boolean;
  /** It has more PDFs than are listed. */
  truncated: boolean;
}

const UNKNOWN: FolderState = { tree: null, scanning: false, missing: false, truncated: false };

/** Coming back to the window looks for changes, but not more often than this (ms). */
const FRESH_FOR = 60_000;

let states = $state.raw<Record<string, FolderState>>({});
let cache: Promise<Store | null> | null = null;
/** Ids of the scans going on, by folder. */
const running = new Map<string, string>();
let lastRefresh = 0;

function setState(path: string, change: Partial<FolderState>) {
  states = { ...states, [path]: { ...(states[path] ?? UNKNOWN), ...change } };
}

/** What the folders had in them last time, in a file of its own (it can be long). */
function openCache(): Promise<Store | null> {
  cache ??= load("folders.json", { autoSave: 500, defaults: {} }).catch((e) => {
    console.warn("[folders] no cache", e);
    return null;
  });
  return cache;
}

async function keep(path: string, tree: FolderTree) {
  try {
    await (await openCache())?.set(path, tree);
  } catch (e) {
    console.warn("[folders] could not save the cache", e);
  }
}

/** Reads a folder again. The list stays as it was until the scan is done. */
async function scan(path: string) {
  if (states[path] === undefined) {
    setState(path, { scanning: true });
    const kept = await (await openCache())?.get(path).catch(() => null);
    if (isTree(kept) && !folders.state(path).tree) setState(path, { tree: kept });
  }
  // One at a time per folder; a new one replaces the old one.
  stop(path);
  const id = crypto.randomUUID();
  running.set(path, id);
  setState(path, { scanning: true });
  try {
    const { tree, truncated } = await scanFolder(path, id);
    if (running.get(path) !== id) return;
    if (tree) {
      const next = sorted(tree);
      // The same as before: nothing to show again or save.
      if (JSON.stringify(next) !== JSON.stringify(states[path]?.tree)) {
        setState(path, { tree: next });
        keep(path, next);
      }
      setState(path, { missing: false, truncated });
    } else setState(path, { missing: true });
  } catch (e) {
    if (running.get(path) === id) console.warn("[folders] scan failed", e);
  } finally {
    if (running.get(path) === id) {
      running.delete(path);
      setState(path, { scanning: false });
    }
  }
}

function stop(path: string) {
  const id = running.get(path);
  if (id === undefined) return;
  running.delete(path);
  stopScan(id).catch(() => {});
}

/** A PDF was renamed or moved: shows it right away, everywhere it's listed. */
function relocated(from: string, to: string) {
  for (const root of settings.folders) {
    const before = states[root]?.tree;
    if (!before) continue;
    const out = partsWithin(root, parentPath(from));
    const into = partsWithin(root, parentPath(to));
    let tree = before;
    if (out) tree = withFile(tree, out, baseName(from), false);
    if (into) tree = withFile(tree, into, baseName(to), true);
    if (tree === before) continue;
    setState(root, { tree });
    keep(root, tree);
    // A scan going on may have passed there before the change.
    if (running.has(root)) scan(root);
  }
  settings.movedRecent(from, to);
}

export const folders = {
  state(path: string): FolderState {
    return states[path] ?? UNKNOWN;
  },

  /** Looks for changes in all folders (`always`: also if that was just done). */
  refresh(always = false) {
    const now = Date.now();
    const fresh = now - lastRefresh < FRESH_FOR;
    const due = settings.folders.filter((p) => always || !fresh || states[p] === undefined);
    if (due.length === 0) return;
    lastRefresh = now;
    for (const path of due) if (!running.has(path)) scan(path);
  },

  /** Reads one folder again. */
  rescan(path: string) {
    scan(path);
  },

  /** Adds folders to the list (those already there are only opened). */
  add(paths: string[]) {
    for (const added of paths.map(trimPath)) {
      const known = settings.folders.find((p) => samePath(p, added));
      const path = known ?? added;
      if (!known) settings.folders = [...settings.folders, path];
      settings.setFolderOpen(path, true);
      scan(path);
    }
  },

  /** Takes a folder off the list. Nothing on the disk changes. */
  async remove(path: string) {
    stop(path);
    settings.folders = settings.folders.filter((p) => p !== path);
    settings.closeFoldersIn(path);
    const { [path]: _, ...others } = states;
    states = others;
    await (await openCache())?.delete(path).catch(() => {});
  },

  /** Renames a PDF; returns its new path. */
  async rename(path: string, name: string): Promise<string> {
    const to = await renamePdf(path, name);
    if (to !== path) relocated(path, to);
    return to;
  },

  /** Moves a PDF to another folder; returns its new path. */
  async move(path: string, folder: string): Promise<string> {
    if (samePath(parentPath(path), folder)) return path;
    const to = await movePdf(path, folder);
    relocated(path, to);
    return to;
  },
};
