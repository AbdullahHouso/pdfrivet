import { beforeEach, describe, expect, it, vi } from "vitest";
import type { FolderTree } from "./folderTree";

const stores: Record<string, Map<string, unknown>> = {};
vi.mock("@tauri-apps/plugin-store", () => ({
  load: async (file: string) => {
    stores[file] ??= new Map();
    const map = stores[file];
    return {
      get: async (k: string) => map.get(k),
      set: async (k: string, v: unknown) => void map.set(k, v),
      delete: async (k: string) => map.delete(k),
      onChange: async () => () => {},
    };
  },
}));
const disk: Record<string, FolderTree | null> = {};
let waitFor: Promise<void> = Promise.resolve();
vi.mock("./pdf", () => ({
  scanFolder: async (path: string) => {
    const tree = disk[path];
    await waitFor;
    return { tree, truncated: false };
  },
  stopScan: async () => {},
  renamePdf: async (path: string, name: string) => path.replace(/[^/]+$/, `${name}.pdf`),
  movePdf: async (path: string, folder: string) => {
    if (folder === "/full") throw { code: "file-exists", detail: "" };
    return `${folder}/${path.split("/").at(-1)}`;
  },
}));

const { folders } = await import("./folders.svelte");
const { settings } = await import("./settings.svelte");

const settle = () => new Promise((r) => setTimeout(r, 5));
const files = (path: string) => folders.state(path).tree?.files;

describe("added folders", () => {
  beforeEach(async () => {
    for (const p of settings.folders) await folders.remove(p);
    disk["/b"] = { name: "", files: ["b.pdf", "a.pdf"], folders: [{ name: "sub", files: ["c.pdf"], folders: [] }] };
    waitFor = Promise.resolve();
  });

  it("are listed, opened and kept in the cache", async () => {
    folders.add(["/b/", "/b"]);
    await settle();
    expect(settings.folders).toEqual(["/b"]);
    expect(settings.isFolderOpen("/b")).toBe(true);
    expect(files("/b")).toEqual(["a.pdf", "b.pdf"]);
    expect((stores["folders.json"].get("/b") as FolderTree).files).toEqual(["a.pdf", "b.pdf"]);
    await folders.remove("/b");
    expect(settings.folders).toEqual([]);
    expect(settings.isFolderOpen("/b")).toBe(false);
    expect(stores["folders.json"].has("/b")).toBe(false);
  });

  it("show the cache at once, and keep it when they can't be read", async () => {
    stores["folders.json"].set("/usb", { name: "", files: ["old.pdf"], folders: [] });
    disk["/usb"] = null;
    folders.add(["/usb"]);
    await settle();
    expect(folders.state("/usb")).toMatchObject({ missing: true, scanning: false });
    expect(files("/usb")).toEqual(["old.pdf"]);
  });

  it("follow renamed and moved files, recent files too", async () => {
    folders.add(["/b"]);
    await settle();
    settings.touchRecent({ path: "/b/a.pdf", title: "a.pdf", lastOpened: 1, page: 4, zoom: 1, zoomMode: "custom" });
    expect(await folders.rename("/b/a.pdf", "z")).toBe("/b/z.pdf");
    expect(files("/b")).toEqual(["b.pdf", "z.pdf"]);
    expect(settings.findRecent("/b/z.pdf")).toMatchObject({ title: "z.pdf", page: 4 });
    expect(settings.findRecent("/b/a.pdf")).toBeUndefined();
    await folders.move("/b/z.pdf", "/b/sub");
    expect(files("/b")).toEqual(["b.pdf"]);
    expect(folders.state("/b").tree?.folders[0].files).toEqual(["c.pdf", "z.pdf"]);
    // Out of the list altogether.
    await folders.move("/b/b.pdf", "/elsewhere");
    expect(files("/b")).toEqual([]);
  });

  it("stay as they are when a move fails", async () => {
    folders.add(["/b"]);
    await settle();
    await expect(folders.move("/b/a.pdf", "/full")).rejects.toMatchObject({ code: "file-exists" });
    expect(files("/b")).toEqual(["a.pdf", "b.pdf"]);
    // Already there: nothing to do.
    expect(await folders.move("/b/a.pdf", "/b")).toBe("/b/a.pdf");
  });

  it("don't bring back a file that moved while they were being read", async () => {
    folders.add(["/b"]);
    await settle();
    let go = () => {};
    waitFor = new Promise((r) => {
      go = r;
    });
    folders.rescan("/b");
    await folders.move("/b/a.pdf", "/elsewhere");
    disk["/b"] = { name: "", files: ["b.pdf"], folders: [] };
    folders.rescan("/b");
    go();
    await settle();
    expect(files("/b")).toEqual(["b.pdf"]);
  });
});
