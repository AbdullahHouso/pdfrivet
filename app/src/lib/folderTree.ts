// The folders on the start page: pure logic (names in, rows to show out).
// Scanning and moving files is in folders.svelte.ts and the Rust side.

/** A folder with the PDFs in it and below it, as the Rust side lists them. */
export interface FolderTree {
  name: string;
  folders: FolderTree[];
  files: string[];
}

/** A line of the tree as shown. */
export interface Row {
  kind: "root" | "folder" | "file";
  /** Full path: also what identifies the row. */
  path: string;
  name: string;
  /** 0 for the added folders. */
  depth: number;
  /** PDFs in a folder and below it. */
  count: number;
  open: boolean;
  /** For search results: the folder the file is in, from its added folder on. */
  within?: string;
}

/** Most search results shown. */
export const MAX_RESULTS = 200;

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

/** "\" in Windows paths (drive letter or network share), else "/". */
export function separator(path: string): string {
  return /^[a-z]:|^\\\\/i.test(path) ? "\\" : "/";
}

export function joinPath(folder: string, name: string): string {
  const sep = separator(folder);
  return folder.endsWith(sep) ? folder + name : folder + sep + name;
}

/** Without the separator at the end ("C:\" and "/" keep theirs). */
export function trimPath(path: string): string {
  const sep = separator(path);
  if (!path.endsWith(sep) || path === sep || /^[a-z]:\\$/i.test(path)) return path;
  return path.slice(0, -1);
}

export function baseName(path: string): string {
  const sep = separator(path);
  // A whole drive ("C:\") goes by its path.
  return (
    path
      .split(sep)
      .filter((p) => p)
      .at(-1) ?? path
  );
}

export function parentPath(path: string): string {
  const sep = separator(path);
  const cut = path.lastIndexOf(sep);
  const parent = path.slice(0, cut);
  // The top of a drive keeps its separator.
  return parent === "" || /^[a-z]:$/i.test(parent) ? parent + sep : parent;
}

/** Windows doesn't tell capital letters from small ones in paths. */
export function samePath(a: string, b: string): boolean {
  const [x, y] = [trimPath(a), trimPath(b)];
  return separator(x) === "\\" ? x.toLowerCase() === y.toLowerCase() : x === y;
}

/** The folders between `root` and `path` (empty when they're the same), or null if it isn't inside. */
export function partsWithin(root: string, path: string): string[] | null {
  if (samePath(root, path)) return [];
  const start = joinPath(trimPath(root), "");
  if (path.length <= start.length || !samePath(path.slice(0, start.length), start)) return null;
  return trimPath(path).slice(start.length).split(separator(root));
}

/** Without ".pdf". */
export function stem(file: string): string {
  return file.replace(/\.pdf$/i, "");
}

/** Sorted the way people count: 2 before 10, in any language. */
export function sorted(tree: FolderTree): FolderTree {
  return {
    name: tree.name,
    folders: tree.folders.map(sorted).sort((a, b) => collator.compare(a.name, b.name)),
    files: [...tree.files].sort((a, b) => collator.compare(stem(a), stem(b))),
  };
}

const counts = new WeakMap<FolderTree, number>();
/** PDFs in a folder and below it (remembered: trees are replaced, never changed). */
export function countFiles(tree: FolderTree): number {
  let n = counts.get(tree);
  if (n === undefined) {
    n = tree.files.length + tree.folders.reduce((sum, f) => sum + countFiles(f), 0);
    counts.set(tree, n);
  }
  return n;
}

/** Whether a value read from the cache is a tree. */
export function isTree(value: unknown): value is FolderTree {
  const t = value as FolderTree | null;
  return (
    typeof t === "object" &&
    t !== null &&
    typeof t.name === "string" &&
    Array.isArray(t.files) &&
    t.files.every((f) => typeof f === "string") &&
    Array.isArray(t.folders) &&
    t.folders.every(isTree)
  );
}

/** The rows to show for one added folder: what is in the open folders. */
export function rowsOf(root: string, tree: FolderTree | null, isOpen: (path: string) => boolean): Row[] {
  const rows: Row[] = [];
  const add = (path: string, node: FolderTree | null, depth: number) => {
    const open = isOpen(path);
    rows.push({
      kind: depth === 0 ? "root" : "folder",
      path,
      name: depth === 0 ? baseName(root) : (node?.name ?? ""),
      depth,
      count: node ? countFiles(node) : 0,
      open,
    });
    if (!open || !node) return;
    for (const f of node.folders) add(joinPath(path, f.name), f, depth + 1);
    for (const f of node.files)
      rows.push({ kind: "file", path: joinPath(path, f), name: f, depth: depth + 1, count: 0, open: false });
  };
  add(root, tree, 0);
  return rows;
}

/**
 * Text as compared when searching: no capital letters, no diacritics (Arabic
 * tashkeel included), and one form for letters often written for each other
 * (أ إ آ → ا, ى → ي, ة → ه).
 */
export function fold(text: string): string {
  return text
    .normalize("NFKD")
    .replace(/[\p{M}\u0640]/gu, "")
    .toLowerCase()
    .replace(/ٱ/g, "ا")
    .replace(/ى/g, "ي")
    .replace(/ة/g, "ه");
}

/**
 * Files matching every word of `query` in their name or their folders' names;
 * those with all of it in their own name come first. At most `MAX_RESULTS`,
 * plus whether there are more.
 */
export function findFiles(
  roots: { path: string; tree: FolderTree | null }[],
  query: string,
): { rows: Row[]; more: boolean } {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return { rows: [], more: false };
  const byName: Row[] = [];
  const byFolder: Row[] = [];
  const seen = new Set<string>();
  const look = (path: string, within: string, node: FolderTree) => {
    if (byName.length > MAX_RESULTS) return;
    const folder = fold(within);
    const left = words.filter((w) => !folder.includes(w));
    for (const file of node.files) {
      const name = fold(stem(file));
      if (!left.every((w) => name.includes(w))) continue;
      const full = joinPath(path, file);
      // (Added folders can be inside each other.)
      if (seen.has(full)) continue;
      seen.add(full);
      const row: Row = { kind: "file", path: full, name: file, depth: 0, count: 0, open: false, within };
      if (words.every((w) => name.includes(w))) byName.push(row);
      else if (byFolder.length <= MAX_RESULTS) byFolder.push(row);
    }
    for (const f of node.folders) look(joinPath(path, f.name), `${within} / ${f.name}`, f);
  };
  for (const root of roots) if (root.tree) look(root.path, baseName(root.path), root.tree);
  const all = [...byName, ...byFolder];
  return { rows: all.slice(0, MAX_RESULTS), more: all.length > MAX_RESULTS };
}

/** The tree with a file added to or taken out of the folder at `parts` (made if it isn't listed yet). */
export function withFile(tree: FolderTree, parts: string[], file: string, there: boolean): FolderTree {
  if (parts.length === 0) {
    const files = tree.files.filter((f) => f !== file);
    if (there) files.push(file);
    return { ...tree, files: files.sort((a, b) => collator.compare(stem(a), stem(b))) };
  }
  const [name, ...rest] = parts;
  const known = tree.folders.some((f) => f.name === name);
  if (!known && !there) return tree;
  const folders = known ? tree.folders : [...tree.folders, { name, folders: [], files: [] }];
  return {
    ...tree,
    folders: folders
      .map((f) => (f.name === name ? withFile(f, rest, file, there) : f))
      .sort((a, b) => collator.compare(a.name, b.name)),
  };
}
