//! Folders the user added to the start page: listing the PDFs in them, and
//! renaming or moving a PDF.
//!
//! Listing reads names only. No file is opened, so files that a cloud drive
//! keeps online aren't downloaded. Renaming and moving never replace a file.

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use rivet_core::{Error, ErrorCode};
use serde::Serialize;
use tauri::State;

use crate::{AppState, blocking};

/// The most PDFs listed in one added folder.
const MAX_FILES: usize = 20_000;
/// How deep subfolders are followed.
const MAX_DEPTH: usize = 40;

/// A folder with the PDFs in it and in its subfolders. Subfolders without any
/// PDF are left out. The UI sorts the names.
#[derive(Debug, Default, PartialEq, Serialize)]
pub(crate) struct Folder {
    name: String,
    folders: Vec<Folder>,
    files: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct Scan {
    /// `None`: the folder can't be read now (deleted, a drive that isn't connected…).
    tree: Option<Folder>,
    /// There are more PDFs than are listed.
    truncated: bool,
}

/// The scans going on, by the id the UI gave them, to stop them.
#[derive(Default)]
pub(crate) struct Scans(Mutex<HashMap<String, Arc<AtomicBool>>>);

/// Lists the PDFs in a folder and its subfolders (`Cancelled` after `stop_scan`).
#[tauri::command]
pub(crate) async fn scan_folder(
    path: PathBuf,
    id: String,
    scans: State<'_, Scans>,
) -> Result<Scan, Error> {
    let stop = Arc::new(AtomicBool::new(false));
    if let Ok(mut running) = scans.0.lock() {
        running.insert(id.clone(), stop.clone());
    }
    let result = blocking(move || {
        scan(&path, MAX_FILES, &stop)
            .ok_or_else(|| Error::new(ErrorCode::Cancelled, "the scan was stopped"))
    })
    .await;
    if let Ok(mut running) = scans.0.lock() {
        running.remove(&id);
    }
    result
}

#[tauri::command]
pub(crate) fn stop_scan(id: String, scans: State<'_, Scans>) {
    if let Ok(running) = scans.0.lock()
        && let Some(stop) = running.get(&id)
    {
        stop.store(true, Ordering::Relaxed);
    }
}

/// Which of the given paths are folders (for things dropped on the window).
#[tauri::command]
pub(crate) async fn are_folders(paths: Vec<PathBuf>) -> Result<Vec<bool>, Error> {
    blocking(move || Ok(paths.iter().map(|p| p.is_dir()).collect())).await
}

/// Renames a PDF, in the same folder; returns its new path.
#[tauri::command]
pub(crate) async fn rename_pdf(
    path: PathBuf,
    name: String,
    state: State<'_, AppState>,
) -> Result<PathBuf, Error> {
    let engine = state.engine.clone();
    blocking(move || {
        let open = engine.map_or(Ok(Vec::new()), |e| e.open_paths())?;
        let to = path.with_file_name(pdf_name(&name)?);
        relocate(&path, to, &open)
    })
    .await
}

/// Moves a PDF into another folder; returns its new path.
#[tauri::command]
pub(crate) async fn move_pdf(
    path: PathBuf,
    folder: PathBuf,
    state: State<'_, AppState>,
) -> Result<PathBuf, Error> {
    let engine = state.engine.clone();
    blocking(move || {
        let open = engine.map_or(Ok(Vec::new()), |e| e.open_paths())?;
        let name = path
            .file_name()
            .ok_or_else(|| Error::new(ErrorCode::FileNotFound, "no file name"))?;
        let to = folder.join(name);
        relocate(&path, to, &open)
    })
    .await
}

/// `None` if it was stopped.
fn scan(root: &Path, limit: usize, stop: &AtomicBool) -> Option<Scan> {
    let mut left = limit;
    let mut truncated = false;
    let tree = match fs::read_dir(root) {
        Ok(entries) => Some(list(entries, 0, &mut left, &mut truncated, stop)?),
        Err(_) => None,
    };
    Some(Scan { tree, truncated })
}

fn list(
    entries: fs::ReadDir,
    depth: usize,
    left: &mut usize,
    truncated: &mut bool,
    stop: &AtomicBool,
) -> Option<Folder> {
    let mut found = Folder::default();
    let mut subfolders = Vec::new();
    for entry in entries.flatten() {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        // (A name that isn't valid Unicode couldn't be passed to the UI and back.)
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if name.starts_with('.') || is_hidden(&entry) {
            continue;
        }
        if kind.is_dir() {
            subfolders.push((name, entry.path()));
        } else if is_pdf(Path::new(&name)) && (kind.is_file() || entry.path().is_file()) {
            // Links to folders are not followed (they can go round in circles); links to PDFs are.
            if *left == 0 {
                *truncated = true;
                break;
            }
            *left -= 1;
            found.files.push(name);
        }
    }
    for (name, path) in subfolders {
        if *left == 0 || depth + 1 >= MAX_DEPTH {
            // There may be more in the folders that weren't looked into.
            *truncated = true;
            break;
        }
        // A folder that can't be read is skipped.
        let Ok(entries) = fs::read_dir(&path) else {
            continue;
        };
        let mut folder = list(entries, depth + 1, left, truncated, stop)?;
        if !folder.files.is_empty() || !folder.folders.is_empty() {
            folder.name = name;
            found.folders.push(folder);
        }
    }
    Some(found)
}

#[cfg(windows)]
fn is_hidden(entry: &fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    // (Comes with the listing on Windows, without another disk access.)
    entry
        .metadata()
        .is_ok_and(|m| m.file_attributes() & (HIDDEN | SYSTEM) != 0)
}

/// Elsewhere hidden names start with a dot.
#[cfg(not(windows))]
fn is_hidden(_entry: &fs::DirEntry) -> bool {
    false
}

fn is_pdf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// The file name for what the user typed: ends in `.pdf`, and is allowed on
/// every system (files get copied between them).
fn pdf_name(typed: &str) -> Result<String, Error> {
    let typed = typed.trim();
    let name = if is_pdf(Path::new(typed)) {
        typed.to_owned()
    } else {
        format!("{typed}.pdf")
    };
    // Windows keeps these names for devices, whatever comes after the dot.
    let device = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|port| {
            device
                .strip_prefix(port)
                .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        });
    let bad = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
    // (A name starting with a dot would be hidden, on this list too.)
    if name.starts_with('.')
        || reserved
        || name.contains(bad)
        || name.encode_utf16().count() > 255
        || name.len() > 255 && !cfg!(windows)
    {
        return Err(Error::new(ErrorCode::InvalidFileName, name));
    }
    Ok(name)
}

/// Gives a PDF a new path. Never replaces another file, and leaves files that
/// are open here alone (they are still read from, and saved to, their path).
fn relocate(from: &Path, to: PathBuf, open: &[PathBuf]) -> Result<PathBuf, Error> {
    if !is_pdf(from) || !from.is_file() {
        return Err(Error::new(
            ErrorCode::FileNotFound,
            from.display().to_string(),
        ));
    }
    if from == to {
        return Ok(to);
    }
    let real = from.canonicalize().ok();
    if open
        .iter()
        .any(|p| p == from || (real.is_some() && p.canonicalize().ok() == real))
    {
        return Err(Error::new(ErrorCode::FileInUse, from.display().to_string()));
    }
    // `symlink_metadata` also sees links to nowhere. The same file under the new
    // name is fine: only the case of its letters changes (Windows, macOS).
    if fs::symlink_metadata(&to).is_ok() && !only_case_differs(from, &to) {
        return Err(Error::new(ErrorCode::FileExists, to.display().to_string()));
    }
    match fs::rename(from, &to) {
        Ok(()) => Ok(to),
        // Another drive: a copy, then the original goes.
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => copy_over(from, &to)
            .map(|()| to)
            .map_err(|e| move_error(&e)),
        Err(e) => Err(move_error(&e)),
    }
}

fn only_case_differs(from: &Path, to: &Path) -> bool {
    from.parent() == to.parent()
        && from.to_string_lossy().to_lowercase() == to.to_string_lossy().to_lowercase()
        && matches!((from.canonicalize(), to.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Copies a file to a path where there is none and deletes the original. If
/// anything fails, the copy is deleted and the original stays.
fn copy_over(from: &Path, to: &Path) -> io::Result<()> {
    let mut source = fs::File::open(from)?;
    let mut target = fs::File::create_new(to)?;
    let copied = (|| {
        let expected = source.metadata()?;
        if io::copy(&mut source, &mut target)? != expected.len() {
            return Err(io::Error::other("the copy is incomplete"));
        }
        if let Ok(modified) = expected.modified() {
            let _ = target.set_modified(modified);
        }
        target.sync_all()
    })();
    drop((source, target));
    let done = copied.and_then(|()| fs::remove_file(from));
    if done.is_err() {
        let _ = fs::remove_file(to);
    }
    done
}

fn move_error(e: &io::Error) -> Error {
    // Windows: another program has the file open (ERROR_SHARING_VIOLATION).
    let code = if cfg!(windows) && e.raw_os_error() == Some(32) {
        ErrorCode::FileInUse
    } else if e.kind() == io::ErrorKind::AlreadyExists {
        ErrorCode::FileExists
    } else {
        ErrorCode::MoveFailed
    };
    Error::new(code, e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for a test, deleted at the end.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rivet-folders-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, path: &str) -> PathBuf {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, path.to_string_lossy().as_bytes()).unwrap();
            path
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn all(root: &Path, limit: usize) -> Scan {
        scan(root, limit, &AtomicBool::new(false)).unwrap()
    }

    fn code(result: Result<PathBuf, Error>) -> ErrorCode {
        result.unwrap_err().code
    }

    #[test]
    fn lists_pdfs_in_subfolders_and_leaves_out_the_rest() {
        let t = Temp::new("list");
        t.file("root.PDF");
        t.file("notes.txt");
        t.file(".hidden.pdf");
        t.file(".git/a.pdf");
        t.file("برمجة/بايثون/درس ١.pdf");
        t.file("empty/deeper/readme.md");
        let scan = all(&t.0, 100);
        assert!(!scan.truncated);
        let tree = scan.tree.unwrap();
        assert_eq!(tree.files, ["root.PDF"]);
        assert_eq!(tree.folders.len(), 1);
        assert_eq!(tree.folders[0].name, "برمجة");
        assert_eq!(tree.folders[0].folders[0].files, ["درس ١.pdf"]);
    }

    #[test]
    fn says_when_a_folder_is_missing_or_there_is_too_much() {
        let t = Temp::new("limits");
        assert_eq!(all(&t.0.join("nowhere"), 10).tree, None);
        for i in 0..5 {
            t.file(&format!("sub/{i}.pdf"));
        }
        let scan = all(&t.0, 3);
        assert!(scan.truncated);
        assert_eq!(scan.tree.unwrap().folders[0].files.len(), 3);
        assert!(!all(&t.0, 5).truncated);
    }

    #[test]
    fn stops_when_told() {
        let t = Temp::new("stop");
        t.file("a.pdf");
        assert_eq!(scan(&t.0, 10, &AtomicBool::new(true)), None);
    }

    #[cfg(unix)]
    #[test]
    fn does_not_go_round_in_circles() {
        let t = Temp::new("loop");
        t.file("sub/a.pdf");
        std::os::unix::fs::symlink(&t.0, t.0.join("sub/again")).unwrap();
        let tree = all(&t.0, 100).tree.unwrap();
        assert_eq!(tree.folders[0].files, ["a.pdf"]);
        assert!(tree.folders[0].folders.is_empty());
    }

    #[test]
    fn makes_file_names() {
        assert_eq!(pdf_name("  الدرس الأول ").unwrap(), "الدرس الأول.pdf");
        assert_eq!(pdf_name("v1.2").unwrap(), "v1.2.pdf");
        assert_eq!(pdf_name("Report.PDF").unwrap(), "Report.PDF");
        assert_eq!(pdf_name("COM10").unwrap(), "COM10.pdf");
        for bad in [
            "", "  ", ".pdf", "../a", "a/b", "a\\b", "a:b", "what?", "nul", "com1.x", "a\nb",
        ] {
            assert_eq!(
                pdf_name(bad).unwrap_err().code,
                ErrorCode::InvalidFileName,
                "{bad:?}"
            );
        }
        assert!(pdf_name(&"a".repeat(260)).is_err());
    }

    #[test]
    fn moves_and_renames_without_replacing_anything() {
        let t = Temp::new("move");
        let a = t.file("a.pdf");
        let taken = t.file("sub/a.pdf");
        let before = fs::read(&taken).unwrap();
        assert_eq!(
            code(relocate(&a, taken.clone(), &[])),
            ErrorCode::FileExists
        );
        assert_eq!(fs::read(&taken).unwrap(), before);
        assert!(a.is_file());

        let moved = relocate(&a, t.0.join("sub/b.pdf"), &[]).unwrap();
        assert!(moved.is_file() && !a.exists());
        // Only capital letters change.
        let capital = relocate(&moved, t.0.join("sub/B.pdf"), &[]).unwrap();
        assert!(capital.is_file());
        assert_eq!(all(&t.0, 9).tree.unwrap().folders[0].files.len(), 2);

        assert_eq!(
            code(relocate(&a, t.0.join("c.pdf"), &[])),
            ErrorCode::FileNotFound
        );
        let other = t.file("notes.txt");
        assert_eq!(
            code(relocate(&other, t.0.join("c.pdf"), &[])),
            ErrorCode::FileNotFound
        );
        assert_eq!(
            code(relocate(&capital, t.0.join("nowhere/c.pdf"), &[])),
            ErrorCode::MoveFailed
        );
        assert!(capital.is_file());
    }

    #[test]
    fn leaves_open_files_alone() {
        let t = Temp::new("open");
        let a = t.file("a.pdf");
        let open = [t.0.join(".").join("a.pdf")];
        assert_eq!(
            code(relocate(&a, t.0.join("b.pdf"), &open)),
            ErrorCode::FileInUse
        );
        assert!(a.is_file());
    }

    #[test]
    fn copies_to_another_drive() {
        let t = Temp::new("copy");
        let a = t.file("a.pdf");
        let content = fs::read(&a).unwrap();
        let taken = t.file("taken.pdf");
        assert!(copy_over(&a, &taken).is_err());
        assert!(a.is_file() && taken.is_file());
        let b = t.0.join("b.pdf");
        copy_over(&a, &b).unwrap();
        assert_eq!(fs::read(&b).unwrap(), content);
        assert!(!a.exists());
    }
}
