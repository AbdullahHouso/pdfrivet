//! Changing text that is already on a page.

mod common;

use common::{fixture, page_text, pdf, serial, temp_dir};
use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use rivet_core::textedit::{self, NewFont, PageLines, TextLine};
use rivet_core::{RenderedPage, Rotation};

fn lines(bytes: &[u8]) -> Vec<String> {
    let read = textedit::text_lines(bytes, 0).unwrap();
    read.lines.into_iter().map(|l| l.text).collect()
}

/// The first page as PDFium shows it, and its text.
fn shown(name: &str, bytes: &[u8]) -> (RenderedPage, String) {
    let path = temp_dir("text-edit").join(name);
    std::fs::write(&path, bytes).unwrap();
    let doc = pdf().open(&path, None).unwrap();
    let page = doc.render_page(0, 2.0, Rotation::None).unwrap();
    (page, page_text(&doc, 0))
}

/// The rows of pixels that differ, first and last.
fn changed_rows(a: &RenderedPage, b: &RenderedPage) -> (u32, u32) {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let row = a.width as usize * 4;
    let differs: Vec<u32> = (0..a.height)
        .filter(|&y| {
            let at = y as usize * row;
            a.rgba[at..at + row] != b.rgba[at..at + row]
        })
        .collect();
    (*differs.first().unwrap(), *differs.last().unwrap())
}

/// The changes stay within `line`'s own height.
fn assert_only_line_changed(a: &RenderedPage, b: &RenderedPage, line: &TextLine) {
    let (first, last) = changed_rows(a, b);
    let baseline = a.height as f32 - line.start.1 * 2.0;
    let reach = line.size * 2.0 * 1.2;
    assert!(
        first as f32 > baseline - reach && (last as f32) < baseline + reach,
        "rows {first} to {last} changed, the baseline is at {baseline}"
    );
}

#[test]
fn changes_a_line_in_its_own_font() {
    let _serial = serial();
    let before = std::fs::read(fixture("basic.pdf")).unwrap();
    let line = textedit::text_lines(&before, 0).unwrap().lines[1].clone();
    assert_eq!(line.text, "The quick brown fox jumps over the lazy dog.");
    assert_eq!(line.font.family.as_deref(), Some("Libertinus Serif"));

    let new = "The lazy dog jumps over the quick fox.";
    let (after, font) = textedit::replace_line(&before, 0, 1, new).unwrap();
    assert_eq!(font, NewFont::Original);
    assert_eq!(lines(&after)[1], new);

    let (a, _) = shown("own-before.pdf", &before);
    let (b, text) = shown("own-after.pdf", &after);
    assert!(text.contains(new), "{text}");
    assert!(!text.contains("brown"), "{text}");
    assert_only_line_changed(&a, &b, &line);
}

#[test]
fn writes_arabic_and_can_change_it_again() {
    let _serial = serial();
    let before = std::fs::read(fixture("arabic.pdf")).unwrap();
    let read = textedit::text_lines(&before, 0).unwrap();
    let line = read.lines[1].clone();
    assert_eq!(
        line.text,
        "هذا ملف PDF للاختبار يحتوي على نص عربي وأرقام ١٢٣ و 456."
    );
    assert!(line.rtl);

    let new = "سلام، هذا سطر معدّل رقم 77 في PDF.";
    let (once, font) = textedit::replace_line(&before, 0, 1, new).unwrap();
    assert_ne!(font, NewFont::Original);
    let edited = textedit::text_lines(&once, 0).unwrap().lines[1].clone();
    assert_eq!(edited.text, new);
    // Right-to-left text keeps its right end.
    assert!((edited.end.0 - line.end.0).abs() < 0.5, "{edited:?}");

    let (a, _) = shown("arabic-before.pdf", &before);
    let (b, text) = shown("arabic-once.pdf", &once);
    assert!(text.contains("سلام"), "{text}");
    assert!(text.contains("سطر"), "{text}");
    assert_only_line_changed(&a, &b, &line);

    let (twice, _) = textedit::replace_line(&once, 0, 1, "مرة ثانية").unwrap();
    assert_eq!(lines(&twice)[1], "مرة ثانية");
    let (c, text) = shown("arabic-twice.pdf", &twice);
    assert!(!text.contains("سطر"), "{text}");
    assert_only_line_changed(&b, &c, &line);
}

#[test]
fn removes_a_line_from_the_file_itself() {
    let _serial = serial();
    let before = std::fs::read(fixture("basic.pdf")).unwrap();
    let (after, _) = textedit::replace_line(&before, 0, 1, "").unwrap();
    assert_eq!(lines(&after).len(), lines(&before).len() - 1);
    // Nothing left behind in any stream of the file: every one that draws the
    // old line's first glyphs is gone.
    let old = Document::load_mem(&before).unwrap();
    let page = old.get_pages()[&1];
    let old_content = old.get_page_content(page);
    let new = Document::load_mem(&after).unwrap();
    for object in new.objects.values() {
        if let Object::Stream(s) = object
            && let Ok(content) = s.get_plain_content()
        {
            assert_ne!(content.trim_ascii(), old_content.trim_ascii());
        }
    }
}

/// A page with `content`, and Helvetica (as `F1`) with its widths written out.
fn page_with(content: &str) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages = doc.new_object_id();
    let descriptor = doc.add_object(dictionary! {
        "Type" => "FontDescriptor", "FontName" => "Helvetica", "Flags" => 32,
    });
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding", "FirstChar" => 32, "LastChar" => 126,
        "Widths" => vec![Object::from(500); 95], "FontDescriptor" => descriptor,
    });
    let stream = doc.add_object(Stream::new(Dictionary::new(), content.into()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages, "Contents" => stream,
        "MediaBox" => vec![0.into(), 0.into(), 400.into(), 400.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
    });
    doc.set_object(
        pages,
        dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", catalog);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

/// Text that follows the changed line depends on where that line left the
/// pen, in every way content can move it.
#[test]
fn text_after_the_line_stays_in_place() {
    let _serial = serial();
    let content = "q 2 0 0 2 0 0 cm BT/F1 5 Tf 90 Tz 0.5 Tc 1 Tw 12 TL 1 0 0 1 20 180 Tm\
        (First )Tj[(li) 30 (ne)]TJ[-6000]TJ(Cell)Tj T*(Second)Tj(Third)' 3 0.2(Fourth one)\" \
        0 -20 Td(Fifth)Tj ET Q BT /F1 10 Tf 0 1 -1 0 300 50 Tm (Upright) Tj ET";
    let before = page_with(content);
    let read = |bytes: &[u8]| textedit::text_lines(bytes, 0).unwrap();
    let PageLines { lines: old, .. } = read(&before);
    let texts: Vec<_> = old.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "First line",
            "Cell",
            "Second",
            "Third",
            "Fourth one",
            "Fifth",
            "Upright"
        ]
    );
    // Once in the same font, once in another (Arabic has to be embedded).
    for (n, new) in ["Changed", "نص عربي"].into_iter().enumerate() {
        for at in 0..old.len() {
            let (after, _) = textedit::replace_line(&before, 0, at, new).unwrap();
            let now = read(&after).lines;
            assert_eq!(now.len(), old.len(), "line {at}");
            for (i, (a, b)) in old.iter().zip(&now).enumerate() {
                let near = |p: (f32, f32), q: (f32, f32)| {
                    (p.0 - q.0).abs() < 0.02 && (p.1 - q.1).abs() < 0.02
                };
                assert!(near(a.start, b.start), "{at}: {a:?} became {b:?}");
                if i == at {
                    assert_eq!(b.text, new);
                } else {
                    assert_eq!(a.text, b.text);
                    assert!(near(a.end, b.end), "{at}: {a:?} became {b:?}");
                }
            }
            // PDFium sees the same.
            let (_, text) = shown(&format!("pen-{n}-{at}.pdf"), &after);
            for (i, line) in old.iter().enumerate().filter(|(_, l)| l.text != "Upright") {
                assert_eq!(text.contains(&line.text), i != at, "{at}: {text}");
            }
        }
    }
}

#[test]
fn says_when_no_font_has_a_character() {
    let before = page_with("BT /F1 10 Tf 20 200 Td (Hello) Tj ET");
    let error = textedit::replace_line(&before, 0, 0, "Hello \u{12000}").unwrap_err();
    assert!(error.detail.contains("no font"), "{error}");
}

/// `/ActualText` says what glyphs read as; it must not outlive them.
#[test]
fn follows_and_drops_actual_text() {
    let _serial = serial();
    let before = page_with(
        "BT /F1 10 Tf 20 200 Td (A)Tj /Span<</ActualText<FEFF00420043>>>BDC(xy)Tj EMC(D)Tj ET",
    );
    assert_eq!(lines(&before), ["ABCD"]);
    let (after, _) = textedit::replace_line(&before, 0, 0, "New").unwrap();
    assert_eq!(lines(&after), ["New"]);
    let (_, text) = shown("actual-text.pdf", &after);
    assert_eq!(text.trim(), "New");
    let doc = Document::load_mem(&after).unwrap();
    let content = doc.get_page_content(doc.get_pages()[&1]);
    assert!(!String::from_utf8_lossy(&content).contains("ActualText"));
}

/// Changes a sample of the lines of every PDF in `tests/private/` (real files,
/// never committed) and checks that all other lines stay as they were. Run
/// with `--ignored --nocapture`; prints counts only, never the files' text.
#[test]
#[ignore = "needs private files"]
fn real_files_keep_their_other_lines() {
    let dir = common::repo_root().join("tests/private");
    let files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "pdf"))
        .collect();
    std::thread::scope(|threads| {
        for path in &files {
            threads.spawn(move || check_real_file(path));
        }
    });
}

fn check_real_file(path: &std::path::Path) {
    let before = std::fs::read(path).unwrap();
    let pages = Document::load_mem(&before).unwrap().get_pages().len() as u32;
    let (mut total, mut unclear, mut changed, mut skipped, mut refused) = (0, 0, 0, 0, 0);
    let mut moved = Vec::new();
    for page in 0..pages {
        let read = textedit::text_lines(&before, page).unwrap();
        total += read.lines.len();
        unclear += read
            .lines
            .iter()
            .filter(|l| l.text.contains('\u{FFFD}'))
            .count();
        skipped += read.skipped.iter().map(|s| s.1).sum::<usize>();
        // Two lines a page, different ones on each.
        for at in [page as usize * 3, page as usize * 7 + 5] {
            if read.lines.is_empty() {
                continue;
            }
            let at = at % read.lines.len();
            // Longer text could run into what's beside it and be read as one
            // line with it: so a letter, or nothing at all.
            let new = if page % 2 == 0 { "س" } else { "" };
            let Ok((after, _)) = textedit::replace_line(&before, page, at, new) else {
                refused += 1;
                continue;
            };
            changed += 1;
            let now = textedit::text_lines(&after, page).unwrap().lines;
            for (i, old) in read.lines.iter().enumerate().filter(|(i, _)| *i != at) {
                let kept = now.iter().any(|n| {
                    n.text == old.text
                        && (n.start.0 - old.start.0).abs() < 0.05
                        && (n.start.1 - old.start.1).abs() < 0.05
                });
                if !kept {
                    moved.push((page + 1, at + 1, i + 1));
                }
            }
        }
    }
    println!(
        "{}: {pages} pages, {total} lines ({unclear} with unreadable letters, {skipped} text \
         operators skipped); {changed} changed, {refused} refused; other lines disturbed \
         (page, changed, disturbed): {moved:?}",
        path.file_name().unwrap().to_string_lossy()
    );
}
