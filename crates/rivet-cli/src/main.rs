//! `rivet-cli`: a small command-line front end to rivet-core.
//! Handy for testing the engine without starting the app.

use std::{fs::File, io::BufWriter, path::PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use rivet_core::{Pdf, textedit};

#[derive(Parser)]
#[command(version, about = "Rivet PDF command-line tool")]
struct Cli {
    /// Folder containing the PDFium library (default: vendor/pdfium/<platform>).
    #[arg(long, global = true, env = "RIVET_PDFIUM_DIR")]
    pdfium: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print basic information about a PDF.
    Info { file: PathBuf },
    /// Render one page (1-based) to a PNG image.
    /// Write a test PDF with N numbered pages (for performance testing).
    MakeTestPdf {
        output: PathBuf,
        #[arg(long, default_value_t = 500)]
        pages: u32,
    },
    Render {
        file: PathBuf,
        page: u32,
        output: PathBuf,
        /// 1.0 = 72 DPI, 2.0 = 144 DPI, ...
        #[arg(long, default_value_t = 2.0)]
        scale: f32,
        /// Outline the lines of text that can be edited, coloured by their
        /// alignment (blue left, green right, red centred, purple justified),
        /// with a bar of each stretch's colour below.
        #[arg(long)]
        lines: bool,
    },
    /// List the lines of text on a page (1-based), with their fonts.
    TextLines { file: PathBuf, page: u32 },
    /// Write other text instead of a line (numbered as in `text-lines`).
    EditLine {
        file: PathBuf,
        page: u32,
        line: u32,
        text: String,
        output: PathBuf,
        /// Make the line smaller if it doesn't fit.
        #[arg(long)]
        shrink: bool,
        /// The text is that of the line's whole paragraph, and wraps again.
        #[arg(long)]
        paragraph: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let pdfium_dir = cli.pdfium.unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../vendor/pdfium")
            .join(rivet_core::pdfium_platform())
    });
    let pdf = Pdf::load(&pdfium_dir)?;

    let page_index = |page: u32| page.checked_sub(1).context("pages are numbered from 1");
    match cli.command {
        Command::TextLines { file, page } => {
            let found = textedit::text_lines(&std::fs::read(file)?, page_index(page)?)?;
            for (i, line) in found.lines.iter().enumerate() {
                println!(
                    "{:>3}  {}\n     {:.1} pt at ({:.0}, {:.0}), {}, {:?}",
                    i + 1,
                    line.text,
                    line.size,
                    line.start.0,
                    line.start.1,
                    if line.rtl { "rtl" } else { "ltr" },
                    line.align,
                );
                for run in &line.runs {
                    println!(
                        "     - {:?}: {} ({}), {:.1} pt {:?}; replacement {:?}",
                        run.text,
                        run.font.raw_name,
                        run.font.family.as_deref().unwrap_or("name says nothing"),
                        run.size,
                        run.script,
                        run.font.replacement,
                    );
                }
            }
            for paragraph in &found.paragraphs {
                let lines: Vec<u32> = paragraph.lines.iter().map(|n| n + 1).collect();
                println!("paragraph {lines:?} {:?}", paragraph.align);
            }
            for (why, count) in &found.skipped {
                println!("skipped {count} text operators: {why}");
            }
            println!(
                "{} invisible text operators, {} pictures",
                found.hidden, found.pictures
            );
        }
        Command::EditLine {
            file,
            page,
            line,
            text,
            output,
            shrink,
            paragraph,
        } => {
            let line = line.checked_sub(1).context("lines are numbered from 1")?;
            let change = textedit::LineChange {
                line,
                text,
                shrink,
                paragraph,
                ..Default::default()
            };
            let (bytes, outcome) =
                textedit::replace_line(&std::fs::read(file)?, page_index(page)?, &change)?;
            std::fs::write(&output, bytes)?;
            println!("Wrote {} ({outcome:?})", output.display());
        }
        Command::Info { file } => {
            let info = pdf.open(&file, None)?.info()?;
            println!("Title:  {}", info.title.as_deref().unwrap_or("-"));
            println!("Author: {}", info.author.as_deref().unwrap_or("-"));
            println!("Pages:  {}", info.page_count);
            for (i, size) in info.page_sizes.iter().enumerate() {
                println!(
                    "  page {:>4}: {:.0} × {:.0} pt",
                    i + 1,
                    size.width,
                    size.height
                );
            }
        }
        Command::MakeTestPdf { output, pages } => {
            let start = std::time::Instant::now();
            pdf.write_test_document(&output, pages)?;
            println!(
                "Wrote {} ({pages} pages) in {:?}",
                output.display(),
                start.elapsed()
            );
        }
        Command::Render {
            file,
            page,
            output,
            scale,
            lines,
        } => {
            let index = page_index(page)?;
            let doc = pdf.open(&file, None)?;
            let rendered = doc.render_page(index, scale, rivet_core::Rotation::None)?;
            let mut rgba = rendered.rgba.to_vec();
            if lines {
                outline_lines(&doc.editable_lines(index)?, &mut rgba, rendered.width);
            }
            let mut encoder = png::Encoder::new(
                BufWriter::new(File::create(&output)?),
                rendered.width,
                rendered.height,
            );
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header()?.write_image_data(&rgba)?;
            println!(
                "Wrote {} ({}×{} px)",
                output.display(),
                rendered.width,
                rendered.height
            );
        }
    }
    Ok(())
}

/// Draws the boxes of a page's lines onto its picture.
fn outline_lines(page: &textedit::EditablePage, rgba: &mut [u8], width: u32) {
    let height = (rgba.len() / 4) as f32 / width as f32;
    let mut stroke = |a: (f32, f32), b: (f32, f32), color: [u8; 3]| {
        let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil().max(1.0);
        for i in 0..=steps as u32 {
            let t = i as f32 / steps;
            let (x, y) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            if x >= 0.0 && y >= 0.0 && x < width as f32 && y < height {
                let at = (y as usize * width as usize + x as usize) * 4;
                rgba[at..at + 3].copy_from_slice(&color);
            }
        }
    };
    for line in &page.lines {
        let color = match line.align {
            textedit::LineAlign::Left => [30, 100, 255],
            textedit::LineAlign::Right => [0, 160, 70],
            textedit::LineAlign::Center => [230, 30, 30],
            textedit::LineAlign::Justify => [160, 40, 220],
        };
        let c = line.corners.map(|p| (p.x * width as f32, p.y * height));
        for i in 0..4 {
            stroke(c[i], c[(i + 1) % 4], color);
        }
        // The stretches, each as long as its share of the letters.
        let total = line.text.chars().count().max(1) as f32;
        let (from, to) = if line.rtl { (c[2], c[3]) } else { (c[3], c[2]) };
        let along = |t: f32| (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        let mut done = 0.0;
        for run in &line.runs {
            let next = done + run.text.chars().count() as f32 / total;
            if let Some(color) = run.color {
                for below in 1..4 {
                    let down = |p: (f32, f32)| (p.0, p.1 + below as f32);
                    stroke(
                        down(along(done)),
                        down(along(next)),
                        [color.r, color.g, color.b],
                    );
                }
            }
            done = next;
        }
    }
}
