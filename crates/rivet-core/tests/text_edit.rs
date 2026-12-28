//! Changing text that is already on a page.

mod common;

use common::{fixture, page_text, pdf, serial, temp_dir};
use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use rivet_core::textedit::{self, LineAlign, NewFont, PageLines, Script, TextLine};
use rivet_core::{Color, RenderedPage, Rotation};

fn lines(bytes: &[u8]) -> Vec<String> {
    lines_of(bytes, 0)
}

fn lines_of(bytes: &[u8], page: u32) -> Vec<String> {
    let read = textedit::text_lines(bytes, page).unwrap();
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

/// `page_with` content on each of `pages` pages, which all draw the group
/// (form XObject) `Fm` with content `group`.
fn pages_with_group(content: &str, group: &str, pages: usize) -> Vec<u8> {
    let mut doc = Document::load_mem(&page_with(content)).unwrap();
    let first = doc.get_pages()[&1];
    let resources = doc
        .get_dictionary(first)
        .unwrap()
        .get(b"Resources")
        .unwrap()
        .clone();
    let form = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 400.into(), 400.into()],
            "Matrix" => vec![1.into(), 0.into(), 0.into(), 1.into(), 10.into(), 0.into()],
            "Resources" => resources,
        },
        group.into(),
    ));
    let page = doc.get_dictionary_mut(first).unwrap();
    let resources = page.get_mut(b"Resources").unwrap().as_dict_mut().unwrap();
    resources.set("XObject", dictionary! { "Fm" => form });
    let page = page.clone();
    let tree = page.get(b"Parent").unwrap().as_reference().unwrap();
    for _ in 1..pages {
        let more = doc.add_object(page.clone());
        let tree = doc.get_dictionary_mut(tree).unwrap();
        tree.get_mut(b"Kids")
            .unwrap()
            .as_array_mut()
            .unwrap()
            .push(more.into());
    }
    let tree = doc.get_dictionary_mut(tree).unwrap();
    tree.set("Count", pages as i64);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

/// Whether any stream of the file draws `text`, spelled out in its content.
fn file_draws(bytes: &[u8], text: &str) -> bool {
    let doc = Document::load_mem(bytes).unwrap();
    doc.objects.values().any(|o| {
        let content = o.as_stream().ok().and_then(|s| s.get_plain_content().ok());
        content.is_some_and(|c| String::from_utf8_lossy(&c).contains(text))
    })
}

#[test]
fn changes_text_in_a_group_on_its_page_only() {
    let _serial = serial();
    let body = "BT /F1 10 Tf 20 200 Td (Body) Tj ET q 1 0 0 1 0 5 cm /Fm Do Q";
    let group = "BT /F1 10 Tf 20 300 Td (Header) Tj ET";
    for new in ["Changed", "عنوان"] {
        let before = pages_with_group(body, group, 2);
        assert_eq!(lines(&before), ["Body", "Header"]);
        let old = textedit::text_lines(&before, 0).unwrap().lines[1].clone();
        assert_eq!(old.start, (30.0, 305.0));
        let (after, _) = textedit::replace_line(&before, 0, 1, new).unwrap();
        assert_eq!(lines(&after), ["Body", new]);
        let other = textedit::text_lines(&after, 1).unwrap().lines;
        assert_eq!(other[1].text, "Header");
        let (_, text) = shown("group.pdf", &after);
        assert!(text.contains("Body") && !text.contains("Header"), "{text}");
        // Changed again, and the body of the same page.
        let (again, _) = textedit::replace_line(&after, 0, 1, "Twice").unwrap();
        let (again, _) = textedit::replace_line(&again, 0, 0, "Text").unwrap();
        assert_eq!(lines(&again), ["Text", "Twice"]);

        // Drawn by one page only, the old text leaves the file.
        let before = pages_with_group(body, group, 1);
        let (after, _) = textedit::replace_line(&before, 0, 1, new).unwrap();
        assert_eq!(lines(&after), ["Body", new]);
        assert!(file_draws(&before, "Header") && !file_draws(&after, "Header"));
    }
}

/// The same group twice on a page: one of them changes.
#[test]
fn changes_one_of_two_equal_groups() {
    let body = "/Fm Do q 1 0 0 1 0 -100 cm /Fm Do Q";
    let before = pages_with_group(body, "BT /F1 10 Tf 20 300 Td (Same) Tj ET", 1);
    let (after, _) = textedit::replace_line(&before, 0, 1, "Other").unwrap();
    assert_eq!(lines(&after), ["Same", "Other"]);
}

#[test]
fn reads_raised_text_as_part_of_its_line() {
    let before = page_with(
        "BT /F1 10 Tf 20 200 Td (x) Tj /F1 6 Tf 4 Ts (2) Tj /F1 10 Tf 0 Ts ( + y) Tj \
         /F1 6 Tf -2 Ts (10) Tj ET BT /F1 6 Tf 20 180 Td (Small print) Tj ET",
    );
    let read = textedit::text_lines(&before, 0).unwrap().lines;
    assert_eq!(read[0].text, "x² + y₁₀");
    assert_eq!(read[1].text, "Small print");
    let runs: Vec<_> = read[0]
        .runs
        .iter()
        .map(|r| (r.text.as_str(), r.script))
        .collect();
    assert_eq!(
        runs,
        [
            ("x", Script::Normal),
            ("²", Script::Raised),
            (" + y", Script::Normal),
            ("₁₀", Script::Lowered)
        ]
    );
    // All of it goes, and the new text sits on the line.
    let (after, _) = textedit::replace_line(&before, 0, 0, "z").unwrap();
    let now = textedit::text_lines(&after, 0).unwrap().lines;
    assert_eq!(now.len(), 2);
    assert_eq!((now[0].text.as_str(), now[0].start), ("z", (20.0, 200.0)));
}

#[test]
fn leaves_invisible_and_doubled_text_out() {
    let before = page_with(
        "BT 3 Tr /F1 10 Tf 20 300 Td (Scanned) Tj 0 Tr ( seen) Tj ET \
         BT /F1 10 Tf 20 200 Td (Bold) Tj ET BT /F1 10 Tf 20.3 200 Td (Bold) Tj ET",
    );
    let read = textedit::text_lines(&before, 0).unwrap();
    assert_eq!(read.hidden, 1);
    let texts: Vec<_> = read.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["seen", "Bold"]);
    // Both copies go.
    let (after, _) = textedit::replace_line(&before, 0, 1, "").unwrap();
    assert_eq!(lines(&after), ["seen"]);
}

/// Neighbouring cells stay apart though their texts nearly meet at the rule; a
/// highlighted word doesn't cut its line.
#[test]
fn rules_separate_cells() {
    let before = page_with(
        "150 190 m 150 215 l S BT /F1 10 Tf 122 200 Td (Cells) Tj 32 0 Td (meet) Tj ET \
         122 95 25 14 re f BT /F1 10 Tf 122 100 Td (Words) Tj 30 0 Td (meet) Tj ET",
    );
    assert_eq!(lines(&before), ["Cells", "meet", "Words meet"]);
}

#[test]
fn keeps_a_centred_line_centred() {
    // Three lines around x = 200 (letters are half their size wide).
    let before = page_with(
        "BT /F1 10 Tf 150 200 Td (Twenty letters long.) Tj 25 -14 Td (Ten letter) Tj \
         -10 -14 Td (Fourteen of em) Tj ET",
    );
    let read = textedit::text_lines(&before, 0).unwrap().lines;
    assert!(
        read.iter().all(|l| l.align == LineAlign::Center),
        "{read:?}"
    );
    for new in ["Word", "كلمة"] {
        let (after, _) = textedit::replace_line(&before, 0, 1, new).unwrap();
        let now = textedit::text_lines(&after, 0).unwrap().lines;
        assert_eq!(now[1].text, new);
        let middle = (now[1].start.0 + now[1].end.0) / 2.0;
        assert!((middle - 200.0).abs() < 0.3, "{:?}", now[1]);
    }
}

/// `forms.pdf` uses standard fonts without saying how wide their letters are;
/// PDFium knows it too.
#[test]
fn knows_how_wide_standard_fonts_are() {
    let _serial = serial();
    let path = fixture("forms.pdf");
    let read = textedit::text_lines(&std::fs::read(&path).unwrap(), 0).unwrap();
    assert!(read.skipped.is_empty() && !read.lines.is_empty());
    let doc = pdf().open(&path, None).unwrap();
    let chars = doc.page_text(0).unwrap().chars;
    let width = doc.page_size(0).unwrap().width;
    for line in &read.lines {
        let near = chars
            .iter()
            .any(|c| (c.right * width - line.end.0).abs() < 0.5);
        assert!(near, "no character ends where {line:?} does");
    }
}

/// What the app sees: the page as it's shown (turned pages too, and pages of
/// protected files), with colours.
#[test]
fn gives_the_app_lines_in_place_and_in_colour() {
    let _serial = serial();
    let content = "BT 1 0 0 rg /F1 10 Tf 20 200 Td (Red ) Tj 0 0 1 rg (blue) Tj ET";
    let path = temp_dir("text-edit-view").join("page.pdf");
    std::fs::write(&path, page_with(content)).unwrap();
    let mut doc = pdf().open(&path, None).unwrap();
    let line = doc.editable_lines(0).unwrap().lines.remove(0);
    let color = |r, g, b| Some(Color { r, g, b });
    let runs: Vec<_> = line
        .runs
        .iter()
        .map(|r| (r.text.as_str(), r.color))
        .collect();
    assert_eq!(
        runs,
        [("Red ", color(255, 0, 0)), ("blue", color(0, 0, 255))]
    );
    let near = |a: f32, b: f32| (a - b).abs() < 0.002;
    let [top_left, top_right, _, bottom_left] = line.corners;
    assert!(near(top_left.x, 0.05) && near(top_right.x, 0.15));
    let baseline = top_left.y + (bottom_left.y - top_left.y) * line.baseline;
    assert!(near(baseline, 0.5), "{baseline}");

    // Turned a quarter clockwise, the text runs down the page.
    doc.rotate_pages(&[0], 1).unwrap();
    let line = doc.editable_lines(0).unwrap().lines.remove(0);
    let [top_left, top_right, _, bottom_left] = line.corners;
    assert!(near(top_left.y, 0.05) && near(top_right.y, 0.15));
    assert!(bottom_left.x < top_left.x);

    let doc = pdf().open(&fixture("password.pdf"), Some("rivet")).unwrap();
    assert!(!doc.editable_lines(0).unwrap().lines.is_empty());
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
    // Every letter PDFium finds is in some line.
    let _serial = serial();
    for path in &files {
        let bytes = std::fs::read(path).unwrap();
        let doc = pdf().open(path, None).unwrap();
        // (PDFium leaves out some of the strokes that stretch words, and
        // gives some vowel signs twice.)
        let letter = |c: &char| c.is_alphanumeric() && !matches!(c, 'ـ' | '\u{64B}'..='\u{652}');
        let count = |text: &str| text.chars().filter(letter).count();
        let missing: Vec<_> = (0..doc.page_count())
            .filter_map(|page| {
                let ours: usize = lines_of(&bytes, page).iter().map(|l| count(l)).sum();
                let theirs = count(&page_text(&doc, page));
                (ours.abs_diff(theirs) * 100 > theirs).then_some((page + 1, ours, theirs))
            })
            .collect();
        println!(
            "{}: pages where the letters read differ from PDFium's by over 1% (page, ours, \
             PDFium's): {missing:?}",
            path.file_name().unwrap().to_string_lossy()
        );
    }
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
        for line in &read.lines {
            let runs: String = line.runs.iter().map(|r| r.text.as_str()).collect();
            assert_eq!(
                runs.trim_end(),
                line.text.trim_end(),
                "the runs are the line"
            );
        }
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
