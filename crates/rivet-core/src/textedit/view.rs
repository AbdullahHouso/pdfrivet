//! A page's lines as the UI needs them: placed on the page as it's shown, with
//! the colours PDFium draws them in; and changing them in the open document.

#![allow(unsafe_code)]

use pdfium_render::prelude::*;
use serde::Serialize;
use ts_rs::TS;

use super::{
    LineAlign, LineChange, LineFont, LineOutcome, PageLines, Script, TextLine, TextParagraph,
};
use crate::geometry::{Affine, PageGeometry};
use crate::text::TextPage;
use crate::{Color, Document, Error, ErrorCode, PagePoint, Result, Snapshot};

/// The text of a page that can be edited.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename_all = "camelCase")]
pub struct EditablePage {
    pub lines: Vec<EditableLine>,
    /// Which lines are paragraphs, that can be edited as one.
    pub paragraphs: Vec<TextParagraph>,
    /// The page has text that can't be edited (its font can't be read).
    pub has_unreadable: bool,
    /// The page is a picture, perhaps with invisible text over it: a scan.
    pub is_scan: bool,
    /// The document is digitally signed: any change breaks the signature.
    pub is_signed: bool,
    /// The document has a password or permissions: its text can't be changed.
    pub is_protected: bool,
}

/// A line of text; its place in [`EditablePage::lines`] is its number.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename_all = "camelCase")]
pub struct EditableLine {
    /// Its text in reading order. U+FFFD stands for letters the file draws
    /// without saying which they are.
    pub text: String,
    /// The corners of its box as the text runs: top left, top right, bottom
    /// right, bottom left (fractions of the page, before view rotation).
    pub corners: [PagePoint; 4],
    /// How far down the box its baseline is (0..1).
    pub baseline: f32,
    /// Text size, in points.
    pub size: f32,
    pub rtl: bool,
    pub align: LineAlign,
    /// The font most of it is written in.
    pub font: LineFont,
    /// Its text in stretches that look the same, in reading order.
    pub runs: Vec<EditableRun>,
}

/// A stretch of a line in one font, size and colour.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename_all = "camelCase")]
pub struct EditableRun {
    pub text: String,
    pub font: LineFont,
    /// In points.
    pub size: f32,
    pub script: Script,
    /// `None` when it's no plain colour (a pattern).
    pub color: Option<Color>,
}

impl Document {
    /// The lines of text on a page that can be edited, as the page is now.
    pub fn editable_lines(&self, index: u32) -> Result<EditablePage> {
        let page = self.load_page(index)?;
        let read = super::text_lines(&self.page_alone(index)?, 0)?;

        let place = PageGeometry::new(&page)
            .as_ref()
            .and_then(PageGeometry::affine);
        let colors = Colors::read(self.pdfium, &page);
        let PageLines {
            lines,
            paragraphs,
            skipped,
            pictures,
            ..
        } = read;
        Ok(EditablePage {
            has_unreadable: !skipped.is_empty(),
            is_signed: self.is_signed(),
            is_protected: self.rights().encrypted,
            is_scan: lines.is_empty() && pictures > 0 && skipped.is_empty(),
            paragraphs: if place.is_some() {
                paragraphs
            } else {
                Vec::new()
            },
            lines: match place {
                Some(place) => lines
                    .into_iter()
                    .map(|line| on_page(line, &place, &colors))
                    .collect(),
                None => Vec::new(),
            },
        })
    }

    /// A file with one page as it is now: reading a whole big file again takes
    /// too long, and this has the changes that aren't saved yet.
    fn page_alone(&self, index: u32) -> Result<Vec<u8>> {
        self.check_index(index)?;
        let mut alone = self.pdfium.create_new_pdf()?;
        alone
            .pages_mut()
            .copy_page_from_document(&self.inner, index as PdfPageIndex, 0)?;
        Ok(alone.save_to_bytes()?)
    }

    fn is_signed(&self) -> bool {
        let bindings = self.pdfium.bindings();
        let handle = bindings.get_handle_from_document(&self.inner);
        // SAFETY: `handle` is this live document's; we're on the PDFium thread.
        unsafe { bindings.FPDF_GetSignatureCount(handle) > 0 }
    }

    /// What [`Document::change_line`] would do, without doing it: to tell
    /// about another font, or a line that doesn't fit, before it happens.
    pub fn check_line(&self, index: u32, change: &LineChange) -> Result<LineOutcome> {
        self.check_can_edit_text()?;
        let (_, outcome) = super::append_change(&self.page_alone(index)?, 0, change)?;
        Ok(outcome)
    }

    /// Gives a line of a page (as [`Document::editable_lines`] numbers them)
    /// new text. Returns the state before, for undo, with what was done. If it
    /// fails, the document is as it was.
    pub fn change_line(
        &mut self,
        index: u32,
        change: &LineChange,
    ) -> Result<(Snapshot, LineOutcome)> {
        self.check_can_edit_text()?;
        self.check_index(index)?;
        let before = self.snapshot()?;
        let (bytes, outcome) = super::append_change(&before.bytes, index, change)?;
        // The old text goes from the file on the next save.
        self.restore(before.with_bytes(bytes))?;
        self.needs_prune.set(true);
        Ok((before, outcome))
    }

    fn check_can_edit_text(&self) -> Result<()> {
        if self.rights().encrypted {
            // (The old text couldn't be removed from the file: see prune.rs.)
            return Err(Error::new(
                ErrorCode::EditProtected,
                "password-protected PDF",
            ));
        }
        Ok(())
    }
}

fn on_page(line: TextLine, place: &Affine, colors: &Colors) -> EditableLine {
    let (start, end) = (line.start, line.end);
    let length = (end.0 - start.0).hypot(end.1 - start.1).max(f32::EPSILON);
    // One point up from the baseline.
    let up = (-(end.1 - start.1) / length, (end.0 - start.0) / length);
    let corner = |from: (f32, f32), by: f32| {
        let (x, y) = place.apply(from.0 + up.0 * by, from.1 + up.1 * by);
        PagePoint { x, y }
    };
    EditableLine {
        corners: [
            corner(start, line.ascent),
            corner(end, line.ascent),
            corner(end, -line.descent),
            corner(start, -line.descent),
        ],
        baseline: line.ascent / (line.ascent + line.descent),
        text: line.text,
        size: line.size,
        rtl: line.rtl,
        align: line.align,
        font: line.font,
        runs: line
            .runs
            .into_iter()
            .map(|run| EditableRun {
                color: colors.at(run.at, run.size),
                text: run.text,
                font: run.font,
                size: run.size,
                script: run.script,
            })
            .collect(),
    }
}

/// Where PDFium draws each character, and its colour. (It knows every colour
/// space and turns them into what's on the screen.)
struct Colors(Vec<((f32, f32), Color)>);

impl Colors {
    fn read(pdfium: &Pdfium, page: &PdfPage) -> Self {
        let Some(text) = TextPage::load(pdfium, page) else {
            return Self(Vec::new());
        };
        Self(
            (0..text.count())
                .filter(|&i| !text.is_generated(i))
                .filter_map(|i| Some((text.origin(i)?, text.fill(i)?)))
                .collect(),
        )
    }

    fn at(&self, point: (f32, f32), size: f32) -> Option<Color> {
        let away = |p: &(f32, f32)| (p.0 - point.0).hypot(p.1 - point.1);
        self.0
            .iter()
            .map(|(p, color)| (away(p), *color))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|(away, _)| *away < 0.1 * size)
            .map(|(_, color)| color)
    }
}
