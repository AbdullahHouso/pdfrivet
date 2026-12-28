//! Changing text that is already on a page.

mod common;

use common::{fixture, page_text, pdf, serial, temp_dir};
use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use rivet_core::textedit::{self, LineAlign, LineChange, NewFont, PageLines, Script, TextLine};
use rivet_core::{Color, ErrorCode, RenderedPage, Rotation, TextFont};

fn replace(
    bytes: &[u8],
    page: u32,
    line: usize,
    text: &str,
) -> rivet_core::Result<(Vec<u8>, NewFont)> {
    let change = LineChange {
        line: line as u32,
        text: text.to_owned(),
        ..Default::default()
    };
    let (after, outcome) = textedit::replace_line(bytes, page, &change)?;
    Ok((after, outcome.font))
}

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
    let (after, font) = replace(&before, 0, 1, new).unwrap();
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
    let (once, font) = replace(&before, 0, 1, new).unwrap();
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

    let (twice, _) = replace(&once, 0, 1, "مرة ثانية").unwrap();
    assert_eq!(lines(&twice)[1], "مرة ثانية");
    let (c, text) = shown("arabic-twice.pdf", &twice);
    assert!(!text.contains("سطر"), "{text}");
    assert_only_line_changed(&b, &c, &line);
}

#[test]
fn removes_a_line_from_the_file_itself() {
    let _serial = serial();
    let before = std::fs::read(fixture("basic.pdf")).unwrap();
    let (after, _) = replace(&before, 0, 1, "").unwrap();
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
            let (after, _) = replace(&before, 0, at, new).unwrap();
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
    let error = replace(&before, 0, 0, "Hello \u{12000}").unwrap_err();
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
    let (after, _) = replace(&before, 0, 0, "New").unwrap();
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
        let (after, _) = replace(&before, 0, 1, new).unwrap();
        assert_eq!(lines(&after), ["Body", new]);
        let other = textedit::text_lines(&after, 1).unwrap().lines;
        assert_eq!(other[1].text, "Header");
        let (_, text) = shown("group.pdf", &after);
        assert!(text.contains("Body") && !text.contains("Header"), "{text}");
        // Changed again, and the body of the same page.
        let (again, _) = replace(&after, 0, 1, "Twice").unwrap();
        let (again, _) = replace(&again, 0, 0, "Text").unwrap();
        assert_eq!(lines(&again), ["Text", "Twice"]);

        // Drawn by one page only, the old text leaves the file.
        let before = pages_with_group(body, group, 1);
        let (after, _) = replace(&before, 0, 1, new).unwrap();
        assert_eq!(lines(&after), ["Body", new]);
        assert!(file_draws(&before, "Header") && !file_draws(&after, "Header"));
    }
}

/// The same group twice on a page: one of them changes.
#[test]
fn changes_one_of_two_equal_groups() {
    let body = "/Fm Do q 1 0 0 1 0 -100 cm /Fm Do Q";
    let before = pages_with_group(body, "BT /F1 10 Tf 20 300 Td (Same) Tj ET", 1);
    let (after, _) = replace(&before, 0, 1, "Other").unwrap();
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
    let (after, _) = replace(&before, 0, 0, "z").unwrap();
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
    let (after, _) = replace(&before, 0, 1, "").unwrap();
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

/// How wide a gap between columns is goes by the text beside it, not by what
/// the row starts with.
#[test]
fn small_text_at_the_start_does_not_cut_a_line() {
    let before = page_with(
        "BT /F1 6 Tf 20 200 Td (Small) Tj /F1 12 Tf 25 0 Td (one) Tj 32 0 Td (two) Tj ET",
    );
    assert_eq!(lines(&before), ["Small one two"]);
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
        let (after, _) = replace(&before, 0, 1, new).unwrap();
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

fn change(line: u32, text: &str) -> LineChange {
    LineChange {
        line,
        text: text.to_owned(),
        ..Default::default()
    }
}

/// Words that stay keep their look, even letters the file doesn't name, and
/// their place in the order the file draws text.
#[test]
fn changes_only_the_words_that_changed() {
    let _serial = serial();
    let before = page_with(
        "BT /F1 10 Tf 20 200 Td 1 0 0 rg (Red ) Tj 0 0 1 rg (blue ) Tj 0 g (black end) Tj ET",
    );
    let colors = |bytes: &[u8]| {
        let path = temp_dir("text-edit-words").join("page.pdf");
        std::fs::write(&path, bytes).unwrap();
        let doc = pdf().open(&path, None).unwrap();
        let line = doc.editable_lines(0).unwrap().lines.remove(0);
        let runs = line.runs.into_iter().map(|r| {
            let c = r.color.unwrap();
            (r.text.trim().to_owned(), [c.r, c.g, c.b])
        });
        (runs.collect::<Vec<_>>(), page_text(&doc, 0))
    };
    let run = |text: &str, color| (text.to_owned(), color);
    let (red, blue, black) = ([255, 0, 0], [0, 0, 255], [0, 0, 0]);
    for (new, runs) in [
        (
            "Red green black end",
            vec![run("Red", red), run("green", blue), run("black end", black)],
        ),
        (
            "Red blue sky black end",
            vec![
                run("Red", red),
                run("blue sky", blue),
                run("black end", black),
            ],
        ),
        (
            "Red black end",
            vec![run("Red", red), run("black end", black)],
        ),
        (
            "Red أزرق black end",
            vec![run("Red", red), run("أزرق", blue), run("black end", black)],
        ),
    ] {
        let (after, _) = replace(&before, 0, 0, new).unwrap();
        assert_eq!(lines(&after), [new]);
        let (found, text) = colors(&after);
        assert_eq!(found, runs, "{new}");
        assert_eq!(text.trim(), new);
    }

    // The file says it doesn't know what the code of "d" shows.
    let before = page_with("BT /F1 10 Tf 20 200 Td (Some oddly nice words) Tj ET");
    let mut doc = Document::load_mem(&before).unwrap();
    let map = "1 beginbfchar <64> <FFFD> endbfchar 1 beginbfchar <6F> <006F> endbfchar";
    let map = doc.add_object(Stream::new(Dictionary::new(), map.into()));
    for object in doc.objects.values_mut() {
        if let Ok(font) = object.as_dict_mut()
            && font.has(b"BaseFont")
        {
            font.set("ToUnicode", map);
        }
    }
    let mut before = Vec::new();
    doc.save_to(&mut before).unwrap();
    let old = lines(&before).remove(0);
    assert_eq!(old, "Some o\u{FFFD}\u{FFFD}ly nice wor\u{FFFD}s");
    let new = old.replace("nice", "short");
    let (after, _) = replace(&before, 0, 0, &new).unwrap();
    assert_eq!(lines(&after), [new.as_str()]);
    let error = replace(&before, 0, 0, &old.replace("ly", "")).unwrap_err();
    assert_eq!(error.code, ErrorCode::UnreadableLetter);
}

/// A justified line still reaches both sides; one with little left doesn't.
#[test]
fn stretches_a_justified_line_again() {
    let before = page_with(
        "BT /F1 10 Tf 5 Tw 14 TL 20 200 Td (one two three four five six) Tj T* \
         (six five four three two one) Tj T* (one two three four five six) Tj ET",
    );
    let read = |bytes: &[u8]| textedit::text_lines(bytes, 0).unwrap().lines[1].clone();
    let old = read(&before);
    assert_eq!(old.align, LineAlign::Justify);
    for new in ["six five for three two one", "six five خمسة three two one"] {
        let now = read(&replace(&before, 0, 1, new).unwrap().0);
        assert_eq!(now.text, new);
        assert!((now.start.0 - old.start.0).abs() < 0.1, "{now:?}");
        assert!((now.end.0 - old.end.0).abs() < 0.1, "{now:?}");
    }
    let now = read(&replace(&before, 0, 1, "six five").unwrap().0);
    assert!(now.start.0 == old.start.0 && now.end.0 < 90.0, "{now:?}");
}

#[test]
fn shrinks_a_line_that_does_not_fit() {
    // A cell from 20 to 120, and text beside it.
    let before = page_with(
        "20 190 100 20 re S BT /F1 10 Tf 25 196 Td (In a cell) Tj 110 0 Td (Beside) Tj ET",
    );
    let mut longer = change(0, "In a cell too small for this");
    let (after, outcome) = textedit::replace_line(&before, 0, &longer).unwrap();
    assert!(!outcome.fits);
    let read = |bytes: &[u8]| textedit::text_lines(bytes, 0).unwrap().lines;
    // (It runs over what's beside it.)
    assert!(read(&after).iter().all(|l| l.text != longer.text));

    longer.shrink = true;
    let (after, outcome) = textedit::replace_line(&before, 0, &longer).unwrap();
    assert!(outcome.fits);
    let now = read(&after);
    assert_eq!(now[0].text, longer.text);
    assert!(now[0].size < 8.0 && now[0].end.0 <= 120.5, "{:?}", now[0]);
    assert_eq!((now[1].text.as_str(), now[1].size), ("Beside", 10.0));

    let (_, outcome) = textedit::replace_line(&before, 0, &change(0, "In a room")).unwrap();
    assert!(outcome.fits);
}

#[test]
fn writes_in_the_font_asked_for() {
    let before = page_with("BT /F1 10 Tf 20 200 Td (Some words) Tj ET");
    let mut amiri = change(0, "Some letters");
    amiri.font = Some(TextFont {
        family: "Amiri".to_owned(),
        bundled: true,
    });
    let (after, outcome) = textedit::replace_line(&before, 0, &amiri).unwrap();
    let family = "Amiri".to_owned();
    assert_eq!(outcome.font, NewFont::Chosen { family });
    let line = textedit::text_lines(&after, 0).unwrap().lines.remove(0);
    let fonts: Vec<_> = line.runs.iter().map(|r| r.font.family.as_deref()).collect();
    assert_eq!(fonts, [Some("Helvetica"), Some("Amiri")]);
}

/// In the open document: undo and redo, and saving, which leaves nothing of
/// the old text in the file, however often it's saved.
#[test]
fn changes_undoes_and_saves_in_an_open_document() {
    let _serial = serial();
    let dir = temp_dir("text-edit-open");
    let (path, saved) = (dir.join("page.pdf"), dir.join("saved.pdf"));
    let body = "BT /F1 10 Tf 20 200 Td (Secret text) Tj ET /Fm Do";
    let group = "BT /F1 10 Tf 20 300 Td (Hidden header) Tj ET";
    std::fs::write(&path, pages_with_group(body, group, 1)).unwrap();
    let mut doc = pdf().open(&path, None).unwrap();
    let texts = |doc: &rivet_core::Document| -> Vec<String> {
        let lines = doc.editable_lines(0).unwrap().lines;
        lines.into_iter().map(|l| l.text).collect()
    };
    let old = ["Secret text", "Hidden header"];
    assert_eq!(texts(&doc), old);

    let mut first = change(0, "Public text");
    first.was = Some("Another line".to_owned());
    assert!(doc.change_line(0, &first).is_err());
    first.was = Some("Secret text".to_owned());
    let outcome = doc.check_line(0, &first).unwrap();
    assert_eq!(texts(&doc), old, "checking changes nothing");
    let (before, done) = doc.change_line(0, &first).unwrap();
    assert_eq!(done, outcome);
    doc.change_line(0, &change(1, "عنوان")).unwrap();
    let new = ["Public text", "عنوان"];
    assert_eq!(texts(&doc), new);

    let after = doc.snapshot().unwrap();
    doc.restore(before).unwrap();
    assert_eq!(texts(&doc), old);
    doc.restore(after).unwrap();
    assert_eq!(texts(&doc), new);

    for _ in 0..2 {
        doc.save(&saved).unwrap();
        let bytes = std::fs::read(&saved).unwrap();
        assert_eq!(lines(&bytes), new);
        assert!(!file_draws(&bytes, "Secret") && !file_draws(&bytes, "Hidden"));
        assert!(!file_draws(&bytes, "536563726574"), "nor as hex");
    }

    let mut locked = pdf().open(&fixture("password.pdf"), Some("rivet")).unwrap();
    let error = locked.change_line(0, &change(0, "x")).err().unwrap();
    assert_eq!(error.code, ErrorCode::EditProtected);
}

/// Through the engine: the page's picture changes, and changes back.
#[test]
fn the_engine_draws_the_change_and_its_undo() {
    let _serial = serial();
    let engine = rivet_core::Engine::start(&common::pdfium_dir()).unwrap();
    let (doc, _) = engine.open(&fixture("basic.pdf"), None).unwrap();
    let draw = || engine.render(doc, 0, 1.0, Rotation::None).unwrap().rgba;
    let old = draw();
    let (before, _) = engine
        .change_line(doc, 0, change(1, "The quick brown cat."))
        .unwrap();
    let new = draw();
    assert!(old != new);
    let after = engine.swap_page_snapshot(doc, 0, before).unwrap();
    assert!(draw() == old);
    engine.swap_page_snapshot(doc, 0, after).unwrap();
    assert!(draw() == new);
}

/// Changes a sample of the lines of every PDF in `tests/private/` (real files,
/// never committed) and checks that all other lines stay as they were. Run
/// with `--ignored --nocapture`; prints counts only, never the files' text.
/// Changes the first paragraph of the page; its lines' text after that.
fn change_paragraph(before: &[u8], text: &str) -> (Vec<u8>, Vec<TextLine>, bool) {
    let read = textedit::text_lines(before, 0).unwrap();
    let change = LineChange {
        line: read.paragraphs[0].lines[0],
        was: Some(read.paragraphs[0].text.clone()),
        paragraph: true,
        text: text.to_owned(),
        ..Default::default()
    };
    let (after, outcome) = textedit::replace_line(before, 0, &change).unwrap();
    let mut lines = textedit::text_lines(&after, 0).unwrap().lines;
    lines.sort_by(|a, b| b.start.1.total_cmp(&a.start.1));
    (after, lines, outcome.fits)
}

fn texts(lines: &[TextLine]) -> Vec<&str> {
    lines.iter().map(|l| l.text.as_str()).collect()
}

/// Every letter is 5 wide, lines are 14 apart, and more text is below.
const PARAGRAPH: &str = "BT /F1 10 Tf 14 TL 20 300 Td (The quick red fox) Tj T* \
    0 0 1 rg (jumps over) Tj 0 g ( the lazy) Tj T* (dog and sleeps now) Tj T* (until noon.) Tj \
    0 -60 Td (Below) Tj ET";

#[test]
fn wraps_a_paragraph_again() {
    let _serial = serial();
    let before = page_with(PARAGRAPH);
    let read = textedit::text_lines(&before, 0).unwrap();
    assert_eq!(read.paragraphs.len(), 1);
    assert_eq!(read.paragraphs[0].lines, [0, 1, 2, 3]);
    let old = "The quick red fox jumps over the lazy dog and sleeps now until noon.";
    assert_eq!(read.paragraphs[0].text, old);

    // More words push others down, which keep their colour.
    let new = old.replace("quick", "very very quick");
    let (after, now, fits) = change_paragraph(&before, &new);
    assert!(fits);
    assert_eq!(
        texts(&now),
        [
            "The very very quick",
            "red fox jumps over",
            "the lazy dog and",
            "sleeps now until",
            "noon.",
            "Below"
        ]
    );
    for (i, line) in now[..5].iter().enumerate() {
        assert!((line.start.0 - 20.0).abs() < 0.02, "{line:?}");
        assert!((line.start.1 - (300.0 - 14.0 * i as f32)).abs() < 0.02);
        assert_eq!(line.font.raw_name, "Helvetica");
    }
    assert_eq!(now[5].start, read.lines[4].start);
    let (_, text) = shown("wrap.pdf", &after);
    let words: Vec<&str> = text.split_whitespace().collect();
    assert_eq!(words.join(" "), format!("{new} Below"));

    // Fewer words pull others up.
    let (_, now, _) = change_paragraph(&before, &old.replace("jumps over ", ""));
    assert_eq!(
        texts(&now),
        [
            "The quick red fox",
            "the lazy dog and",
            "sleeps now until",
            "noon.",
            "Below"
        ]
    );
    // From a line that starts where one did before, they only move.
    let (_, now, _) = change_paragraph(&before, &format!("Once\n{old}"));
    assert_eq!(now[0].text, "Once");
    assert_eq!(texts(&now)[1..], texts(&read.lines)[..]);
    assert!(
        (now[2].start.1 - 272.0).abs() < 0.02 && now[2].runs.len() == 2,
        "{now:?}"
    );
    // Lines before the change stay as they are, though the next word fits now.
    let (_, now, _) = change_paragraph(&before, &old.replace("until noon", "all day"));
    assert_eq!(texts(&now)[..3], texts(&read.lines)[..3]);
    assert_eq!(now[3].text, "all day.");
    // And back again, from the changed file.
    let (again, now, _) = change_paragraph(&after, old);
    assert_eq!(texts(&now), texts(&read.lines));
    assert_eq!(textedit::text_lines(&again, 0).unwrap().paragraphs.len(), 1);
}

#[test]
fn breaks_lines_where_asked() {
    let before = page_with(PARAGRAPH);
    let new = "The quick red fox\njumps over the lazy dog.\n\nThe end";
    let (_, now, _) = change_paragraph(&before, new);
    assert_eq!(
        texts(&now),
        [
            "The quick red fox",
            "jumps over the lazy",
            "dog.",
            "The end",
            "Below"
        ]
    );
    assert!(
        (now[3].start.1 - (300.0 - 4.0 * 14.0)).abs() < 0.02,
        "{now:?}"
    );
    let (_, now, _) = change_paragraph(&before, "");
    assert_eq!(texts(&now), ["Below"]);
}

#[test]
fn a_paragraph_stops_at_what_is_below() {
    let before = page_with(PARAGRAPH);
    let read = textedit::text_lines(&before, 0).unwrap();
    let long = format!("{} {0}", read.paragraphs[0].text);
    let (_, now, fits) = change_paragraph(&before, &long);
    assert!(!fits, "{now:?}");
    let change = LineChange {
        paragraph: true,
        shrink: true,
        text: long,
        ..Default::default()
    };
    let (after, outcome) = textedit::replace_line(&before, 0, &change).unwrap();
    assert!(outcome.fits);
    let now = textedit::text_lines(&after, 0).unwrap().lines;
    let below = now.iter().find(|l| l.text == "Below").unwrap();
    assert_eq!((below.start, below.size), (read.lines[4].start, 10.0));
    for line in now.iter().filter(|l| l.text != "Below") {
        assert!(
            line.size < 10.0 && line.start.1 > below.start.1 + 7.0,
            "{line:?}"
        );
        assert!(line.end.0 < 116.0, "{line:?}");
    }
}

/// Arabic words that go to another line keep their own glyphs.
#[test]
fn wraps_justified_and_arabic_paragraphs() {
    let _serial = serial();
    let before = page_with(
        "BT /F1 10 Tf 14 TL 20 300 Td 4 Tw (one two three four five six) Tj T* \
         (six five four three two one) Tj T* (two one six five four three) Tj T* 0 Tw (one two.) Tj ET",
    );
    let read = textedit::text_lines(&before, 0).unwrap();
    assert_eq!(read.paragraphs[0].align, LineAlign::Justify);
    let new = read.paragraphs[0]
        .text
        .replace("six six five", "six six and five");
    let (_, now, _) = change_paragraph(&before, &new);
    assert_eq!(now[0], read.lines[0]);
    for line in &now[..now.len() - 1] {
        assert!((line.start.0 - 20.0).abs() < 0.1, "{line:?}");
        assert!((line.end.0 - read.lines[0].end.0).abs() < 0.2, "{line:?}");
    }
    assert!(now[now.len() - 1].end.0 < 90.0);

    // Two Arabic lines, written by us, then one more word at the start.
    let before = page_with("BT /F1 10 Tf 240 300 Td (abcdefghijkl) Tj 35 -14 Td (ab cd) Tj ET");
    let (first, _) = replace(&before, 0, 0, "كتاب جديد عن تاريخ العلوم").unwrap();
    let second = lines(&first).iter().position(|l| l == "ab cd").unwrap();
    let (both, _) = replace(&first, 0, second, "وأثرها في حياة الناس").unwrap();
    let read = textedit::text_lines(&both, 0).unwrap();
    assert_eq!(read.paragraphs.len(), 1, "{:?}", read.lines);
    let new = format!("هذا {}", read.paragraphs[0].text);
    let (after, now, _) = change_paragraph(&both, &new);
    assert_eq!(texts(&now).join(" "), new, "{now:?}");
    assert!(now[0].text.starts_with("هذا كتاب"), "{now:?}");
    let right = read.lines[0].end.0;
    assert!(
        now.iter().all(|l| l.rtl && (l.end.0 - right).abs() < 1.0),
        "{now:?}"
    );
    let (_, text) = shown("wrap-arabic.pdf", &after);
    let words: Vec<&str> = text.split_whitespace().collect();
    assert_eq!(words.join(" "), new);
}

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
            let Ok((after, _)) = replace(&before, page, at, new) else {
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

/// Changes, adds and removes a word in lines of every page of the private
/// files: the line reads as asked, for us and for PDFium, and nothing else
/// changes. Prints counts only; `RIVET_FILE=guide` tries just that file.
#[test]
#[ignore = "needs private files"]
fn real_files_take_changed_words() {
    let _serial = serial();
    let dir = temp_dir("text-edit-words");
    for file in std::fs::read_dir(common::repo_root().join("tests/private")).unwrap() {
        let path = file.unwrap().path();
        let only = std::env::var("RIVET_FILE").unwrap_or_default();
        if !path.to_string_lossy().contains(&only) {
            continue;
        }
        let before = std::fs::read(&path).unwrap();
        let doc = pdf().open(&path, None).unwrap();
        let (mut tried, mut refused, mut misread, mut disturbed) = (0, 0, Vec::new(), Vec::new());
        let (mut shown, mut lost) = (0, Vec::new());
        for page in 0..doc.page_count() {
            let read = textedit::text_lines(&before, page).unwrap();
            let squeeze = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
            let seen = squeeze(&page_text(&doc, page));
            let long: Vec<_> = (0..read.lines.len())
                .filter(|&i| read.lines[i].text.split(' ').count() >= 4)
                .collect();
            for (n, &at) in long.iter().enumerate().skip(page as usize % 4).step_by(4) {
                let old = &read.lines[at].text;
                let mut words: Vec<&str> = old.split(' ').collect();
                let new = if read.lines[at].rtl {
                    "كتاب"
                } else {
                    "word"
                };
                match n % 3 {
                    0 => words[1] = new,
                    1 => words.insert(2, new),
                    _ => drop(words.remove(1)),
                }
                let wanted = words.join(" ");
                tried += 1;
                let Ok((after, _)) = replace(&before, page, at, &wanted) else {
                    refused += 1;
                    continue;
                };
                let now = textedit::text_lines(&after, page).unwrap().lines;
                let same = |t: &str| now.iter().any(|l| squeeze(&l.text) == squeeze(t));
                if !same(&wanted) {
                    misread.push((page + 1, at + 1));
                }
                let others = read.lines.iter().enumerate().filter(|(i, _)| *i != at);
                disturbed.extend(
                    others
                        .filter(|(_, l)| !same(&l.text))
                        .map(|(i, _)| (page + 1, at + 1, i + 1)),
                );
                // Where PDFium read the old line as we do, it does the new one.
                if seen.contains(&squeeze(old)) {
                    shown += 1;
                    let out = dir.join("changed.pdf");
                    std::fs::write(&out, &after).unwrap();
                    let text = page_text(&pdf().open(&out, None).unwrap(), page);
                    if !squeeze(&text).contains(&squeeze(&wanted)) {
                        lost.push((page + 1, at + 1, n % 3));
                    }
                }
            }
        }
        println!(
            "{}: {tried} tried, {refused} refused; misread (page, line) {misread:?}; others \
             disturbed {disturbed:?}; {shown} compared with PDFium, not found {lost:?}",
            path.file_name().unwrap().to_string_lossy()
        );
    }
}
