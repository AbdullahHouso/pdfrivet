import { describe, expect, it } from "vitest";
import {
  baseName,
  countFiles,
  type FolderTree,
  findFiles,
  fold,
  isTree,
  joinPath,
  MAX_RESULTS,
  parentPath,
  partsWithin,
  rowsOf,
  samePath,
  sorted,
  trimPath,
  withFile,
} from "./folderTree";

const tree: FolderTree = {
  name: "",
  files: ["10.pdf", "2.PDF", "1.pdf"],
  folders: [
    { name: "SQL", files: ["Joins.pdf"], folders: [] },
    { name: "Python", files: [], folders: [{ name: "أساسيات", files: ["الدَّرس ١.pdf"], folders: [] }] },
  ],
};

describe("paths", () => {
  it("work for Windows and other systems", () => {
    expect(joinPath("C:\\Books", "a.pdf")).toBe("C:\\Books\\a.pdf");
    expect(joinPath("C:\\", "a.pdf")).toBe("C:\\a.pdf");
    expect(joinPath("\\\\nas\\books", "a.pdf")).toBe("\\\\nas\\books\\a.pdf");
    expect(joinPath("/home/me", "a\\b.pdf")).toBe("/home/me/a\\b.pdf");
    expect(parentPath("C:\\a.pdf")).toBe("C:\\");
    expect(parentPath("C:\\Books\\a.pdf")).toBe("C:\\Books");
    expect(parentPath("/a.pdf")).toBe("/");
    expect(baseName("C:\\")).toBe("C:");
    expect(baseName("/")).toBe("/");
    expect([trimPath("C:\\Books\\"), trimPath("C:\\"), trimPath("/")]).toEqual(["C:\\Books", "C:\\", "/"]);
  });

  it("differ by capital letters only outside Windows", () => {
    expect(samePath("c:\\books\\", "C:\\Books")).toBe(true);
    expect(samePath("/Books", "/books")).toBe(false);
  });

  it("know what is inside a folder", () => {
    expect(partsWithin("C:\\Books", "c:\\books\\SQL\\New")).toEqual(["SQL", "New"]);
    expect(partsWithin("C:\\", "C:\\Books")).toEqual(["Books"]);
    expect(partsWithin("/books", "/books")).toEqual([]);
    expect(partsWithin("/books", "/books2/a")).toBeNull();
    expect(partsWithin("/books/sql", "/books")).toBeNull();
  });
});

describe("the tree", () => {
  it("is sorted the way people count", () => {
    const t = sorted(tree);
    expect(t.files).toEqual(["1.pdf", "2.PDF", "10.pdf"]);
    expect(t.folders.map((f) => f.name)).toEqual(["Python", "SQL"]);
    expect(countFiles(t)).toBe(5);
  });

  it("shows only what is in open folders", () => {
    const open = new Set(["/b", "/b/SQL"]);
    const rows = rowsOf("/b", sorted(tree), (p) => open.has(p));
    expect(rows.map((r) => `${r.depth} ${r.path}`)).toEqual([
      "0 /b",
      "1 /b/Python",
      "1 /b/SQL",
      "2 /b/SQL/Joins.pdf",
      "1 /b/1.pdf",
      "1 /b/2.PDF",
      "1 /b/10.pdf",
    ]);
    expect(rowsOf("/b", tree, () => false)).toHaveLength(1);
    expect(rowsOf("/b", null, () => true)).toHaveLength(1);
  });

  it("follows a file that moved, into a folder that wasn't listed too", () => {
    const out = withFile(tree, ["SQL"], "Joins.pdf", false);
    expect(countFiles(out)).toBe(4);
    const into = withFile(out, ["Python", "New"], "Joins.pdf", true);
    expect(into.folders.find((f) => f.name === "Python")?.folders.map((f) => f.name)).toContain("New");
    expect(countFiles(into)).toBe(5);
    // The one before is untouched.
    expect(countFiles(tree)).toBe(5);
    expect(withFile(tree, ["Nowhere"], "x.pdf", false)).toBe(tree);
  });

  it("refuses a damaged cache", () => {
    expect(isTree(tree)).toBe(true);
    for (const bad of [null, 3, {}, { name: "", files: [1], folders: [] }, { name: "", files: [], folders: [{}] }])
      expect(isTree(bad)).toBe(false);
  });
});

describe("finding files", () => {
  const roots = [{ path: "/b", tree }];
  const names = (q: string) => findFiles(roots, q).rows.map((r) => r.name);

  it("ignores diacritics, letter variants and capitals", () => {
    expect(fold("أُسْرَة إلى")).toBe(fold("اسره الي"));
    expect(names("الدرس")).toEqual(["الدَّرس ١.pdf"]);
    expect(names("joins")).toEqual(["Joins.pdf"]);
  });

  it("matches folder names too, and says where each file is", () => {
    expect(names("python درس")).toEqual(["الدَّرس ١.pdf"]);
    expect(findFiles(roots, "اساسيات").rows[0].within).toBe("b / Python / أساسيات");
    expect(names("sql python")).toEqual([]);
  });

  it("lists a file once when folders overlap, and stops at the limit", () => {
    expect(findFiles([...roots, { path: "/b/SQL", tree: tree.folders[0] }], "joins").rows).toHaveLength(1);
    const many = { name: "", folders: [], files: Array.from({ length: 5000 }, (_, i) => `x${i}.pdf`) };
    const found = findFiles([{ path: "/m", tree: many }], "x");
    expect(found.rows).toHaveLength(MAX_RESULTS);
    expect(found.more).toBe(true);
  });
});
