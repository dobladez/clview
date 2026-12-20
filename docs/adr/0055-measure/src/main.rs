//! `measure samples <directory>` writes the synthetic documents that ADR-0055's numbers were
//! measured on:
//!
//! - `long.md`, `long.html`, `long.org`: the same 400 sections, each a heading, three paragraphs,
//!   a list, a code block and, every fourth, a table; every tenth section shows a picture
//!   (`pics/p<n>.png`, 40 in all). `mid.*` is the first 60 sections.
//! - `book.epub`: 80 chapters of 12 paragraphs, a picture every other chapter.
//! - `pictures.epub`: 20 chapters, 1,000 pictures; `gallery.epub`: 100 chapters, 10,061 pictures.
//!   Their pictures are 96 by 64, as `book.epub`'s are.
//! - `album.epub`: 30 chapters, 300 pictures of 1200 by 800, each as wide as the page.
//! - `list/`: 24 documents, eight each of Markdown, HTML and Org, 56 to 63 sections each.
//!
//! The Word documents are made from `long-word.html` (`long.html` without its pictures) by
//! macOS's `textutil`, as ADR-0005's were: `textutil -convert docx long-word.html -output long.docx`.
//!
//! Nothing is random: every run writes the same bytes.
//!
//! `measure stand-in` times what a picture's stand-in costs to write, three ways, for ADR-0056.

use std::fmt::Write as _;
use std::fs;
use std::io::{Cursor, Write as _};
use std::path::Path;
use std::time::Instant;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const WORDS: &[&str] = &[
    "the", "page", "window", "layout", "render", "terminal", "document", "reader", "picture", "table", "heading", "paragraph", "width", "font",
    "column", "margin", "search", "link", "chapter", "book", "list", "tile", "worker", "thread", "pool", "cache", "bytes", "pixels", "scale",
    "of", "and", "to", "a", "in", "is", "that", "for", "it", "as", "with", "on", "by", "at", "from", "each", "once", "again", "while",
];

/// A sentence of `n` words, the `seed`th.
fn sentence(seed: usize, n: usize) -> String {
    let mut out = String::new();
    let mut at = seed.wrapping_mul(2_654_435_761);
    for i in 0..n {
        at = at.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        let word = WORDS[(at >> 33) % WORDS.len()];
        if i == 0 {
            let mut c = word.chars();
            out.extend(c.next().map(|f| f.to_ascii_uppercase()));
            out.push_str(c.as_str());
        } else {
            out.push(' ');
            out.push_str(word);
        }
    }
    out.push('.');
    out
}

/// A paragraph of `sentences` sentences.
fn paragraph(seed: usize, sentences: usize) -> String {
    (0..sentences).map(|i| sentence(seed * 31 + i, 9 + (seed + i) % 12)).collect::<Vec<_>>().join(" ")
}

const CODE: &str = "fn laid_out(bytes: &[u8], room: &Room) -> Result<Laid, String> {\n    let document = read(bytes)?;\n    let layout = layout(&document, room);\n    if layout.pages.is_empty() {\n        return Err(\"no pages\".into());\n    }\n    Ok(Laid { document, layout })\n}";

fn markdown(sections: usize, pictures: bool) -> String {
    let mut out = String::from("# A long document\n\n");
    for s in 0..sections {
        let _ = writeln!(out, "## Section {s}: {}\n", sentence(s, 4));
        for p in 0..3 {
            let _ = writeln!(out, "{} With `code` and **bold** and [a link](#section-{}).\n", paragraph(s * 7 + p, 4), s / 2);
        }
        for i in 0..4 {
            let _ = writeln!(out, "- {}", sentence(s * 13 + i, 8));
        }
        let _ = writeln!(out, "\n```rust\n{CODE}\n```\n");
        if s % 4 == 0 {
            out.push_str("| Format | Read | Lay out | Draw |\n|---|---|---|---|\n");
            for r in 0..5 {
                let _ = writeln!(out, "| {} | {} ms | {} ms | {} ms |", sentence(s + r, 2), s + r, 3 * r + 1, r + 2);
            }
            out.push('\n');
        }
        if pictures && s % 10 == 0 {
            let _ = writeln!(out, "![picture {s}](pics/p{}.png)\n", s / 10);
        }
    }
    out
}

fn html(sections: usize, pictures: bool) -> String {
    let mut out = String::from("<!doctype html>\n<html><head><meta charset=\"utf-8\"><title>A long document</title></head><body>\n<h1>A long document</h1>\n");
    for s in 0..sections {
        let _ = writeln!(out, "<h2 id=\"section-{s}\">Section {s}: {}</h2>", sentence(s, 4));
        for p in 0..3 {
            let _ = writeln!(out, "<p>{} With <code>code</code> and <b>bold</b> and <a href=\"#section-{}\">a link</a>.</p>", paragraph(s * 7 + p, 4), s / 2);
        }
        out.push_str("<ul>\n");
        for i in 0..4 {
            let _ = writeln!(out, "<li>{}</li>", sentence(s * 13 + i, 8));
        }
        out.push_str("</ul>\n");
        let _ = writeln!(out, "<pre><code class=\"language-rust\">{}</code></pre>", CODE.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"));
        if s % 4 == 0 {
            out.push_str("<table><tr><th>Format</th><th>Read</th><th>Lay out</th><th>Draw</th></tr>\n");
            for r in 0..5 {
                let _ = writeln!(out, "<tr><td>{}</td><td>{} ms</td><td>{} ms</td><td>{} ms</td></tr>", sentence(s + r, 2), s + r, 3 * r + 1, r + 2);
            }
            out.push_str("</table>\n");
        }
        if pictures && s % 10 == 0 {
            let _ = writeln!(out, "<p><img src=\"pics/p{}.png\" alt=\"picture {s}\"></p>", s / 10);
        }
    }
    out.push_str("</body></html>\n");
    out
}

fn org(sections: usize, pictures: bool) -> String {
    let mut out = String::from("#+TITLE: A long document\n\n");
    for s in 0..sections {
        let _ = writeln!(out, "* Section {s}: {}\n", sentence(s, 4));
        for p in 0..3 {
            let _ = writeln!(out, "{} With ~code~ and *bold* and [[*Section {}][a link]].\n", paragraph(s * 7 + p, 4), s / 2);
        }
        for i in 0..4 {
            let _ = writeln!(out, "- {}", sentence(s * 13 + i, 8));
        }
        let _ = writeln!(out, "\n#+begin_src rust\n{CODE}\n#+end_src\n");
        if s % 4 == 0 {
            out.push_str("| Format | Read | Lay out | Draw |\n|---+---+---+---|\n");
            for r in 0..5 {
                let _ = writeln!(out, "| {} | {} ms | {} ms | {} ms |", sentence(s + r, 2), s + r, 3 * r + 1, r + 2);
            }
            out.push('\n');
        }
        if pictures && s % 10 == 0 {
            let _ = writeln!(out, "[[file:pics/p{}.png]]\n", s / 10);
        }
    }
    out
}

/// A PNG of `size`, of a gradient that depends on `n`.
fn picture(n: usize, (w, h): (u32, u32)) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            pixels.extend([(x * 255 / w) as u8, (y * 255 / h) as u8, ((n * 37) % 256) as u8]);
        }
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    out
}

/// A book of `chapters` chapters of `paragraphs` paragraphs, `pictures` pictures of `size` spread
/// among them.
fn epub(chapters: usize, paragraphs: usize, pictures: usize, size: (u32, u32)) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zip.start_file("mimetype", stored).unwrap();
    zip.write_all(b"application/epub+zip").unwrap();
    zip.start_file("META-INF/container.xml", deflated).unwrap();
    zip.write_all(br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#).unwrap();
    let (mut items, mut refs) = (String::new(), String::new());
    for c in 0..chapters {
        let _ = writeln!(items, r#"<item id="c{c}" href="text/c{c}.xhtml" media-type="application/xhtml+xml"/>"#);
        let _ = writeln!(refs, r#"<itemref idref="c{c}"/>"#);
    }
    for p in 0..pictures {
        let _ = writeln!(items, r#"<item id="p{p}" href="images/p{p}.png" media-type="image/png"/>"#);
    }
    let opf = format!(
        r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:uuid:0</dc:identifier><dc:title>A synthetic book</dc:title><dc:language>en</dc:language><meta property="dcterms:modified">2026-12-18T00:00:00Z</meta></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
{items}</manifest><spine>
{refs}</spine></package>"#
    );
    zip.start_file("OEBPS/content.opf", deflated).unwrap();
    zip.write_all(opf.as_bytes()).unwrap();
    let mut nav = String::from(r#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body><nav epub:type="toc"><ol>"#);
    for c in 0..chapters {
        let _ = write!(nav, r#"<li><a href="text/c{c}.xhtml">Chapter {c}</a></li>"#);
    }
    nav.push_str("</ol></nav></body></html>");
    zip.start_file("OEBPS/nav.xhtml", deflated).unwrap();
    zip.write_all(nav.as_bytes()).unwrap();
    let mut next = 0;
    for c in 0..chapters {
        let mut text = format!(r#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>Chapter {c}</title><link rel="stylesheet" href="../style.css"/></head><body><h1 id="top">Chapter {c}: {}</h1>"#, sentence(c, 4));
        // This chapter's share of the pictures.
        let until = pictures * (c + 1) / chapters;
        for p in 0..paragraphs {
            let _ = writeln!(text, r#"<p class="calibre1">{} <i>{}</i> <a href="c{}.xhtml#top">see</a>.</p>"#, paragraph(c * 97 + p, 6), sentence(c + p, 5), (c + 1) % chapters);
            if next < until && (p + 1) * (until - next.min(until)) >= 1 {
                let share = (until - next).div_ceil(paragraphs - p);
                for _ in 0..share {
                    let _ = writeln!(text, r#"<p><img src="../images/p{next}.png" alt="picture {next}"/></p>"#);
                    next += 1;
                }
            }
        }
        text.push_str("</body></html>");
        zip.start_file(format!("OEBPS/text/c{c}.xhtml"), deflated).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    for p in 0..pictures {
        zip.start_file(format!("OEBPS/images/p{p}.png"), stored).unwrap();
        zip.write_all(&picture(p, size)).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["samples", directory] => samples(Path::new(directory)),
        ["stand-in"] => stand_in(),
        _ => eprintln!("measure samples <directory> | measure stand-in"),
    }
}

/// `measure stand-in`: what a picture's stand-in costs to write, for ADR-0056. A stand-in is a PNG
/// of one grey, a bit a pixel, as `stand_in` in `src/source/picture.rs` writes it. For each size,
/// the median of 201 writes and the PNG's bytes: by the png crate at its default compression, as
/// clv wrote it; by the png crate at its fastest; and with the rows packed by hand, as clv writes
/// it now.
fn stand_in() {
    println!("| Stand-in, pixels | png crate | png crate, fastest | Packed by hand |");
    println!("|---|---|---|---|");
    for (width, height) in [(96u32, 64u32), (624, 416), (624, 864), (2133, 2133)] {
        let timed = |write: &dyn Fn() -> Vec<u8>| {
            let mut micros: Vec<f64> = (0..201)
                .map(|_| {
                    let began = Instant::now();
                    let png = std::hint::black_box(write());
                    let took = began.elapsed().as_secs_f64() * 1e6;
                    drop(png);
                    took
                })
                .collect();
            micros.sort_by(f64::total_cmp);
            format!("{:.1} µs, {} bytes", micros[100], write().len())
        };
        let balanced = timed(&|| by_the_crate(width, height, png::Compression::Balanced));
        let fastest = timed(&|| by_the_crate(width, height, png::Compression::Fastest));
        let by_hand = timed(&|| by_hand(width, height));
        println!("| {width} by {height} | {balanced} | {fastest} | {by_hand} |");
    }
}

/// The stand-in's header, as clv writes it.
fn stand_in_header(out: &mut Vec<u8>, width: u32, height: u32, compression: png::Compression) -> png::Writer<&mut Vec<u8>> {
    let mut encoder = png::Encoder::new(out, width, height);
    encoder.set_color(png::ColorType::Indexed);
    encoder.set_depth(png::BitDepth::One);
    encoder.set_palette(vec![0xD0, 0xD0, 0xD0]);
    encoder.set_compression(compression);
    encoder.add_text_chunk("id".into(), "3".into()).unwrap();
    encoder.write_header().unwrap()
}

/// The stand-in with its rows given to the png crate's compressor.
fn by_the_crate(width: u32, height: u32, compression: png::Compression) -> Vec<u8> {
    let mut out = Vec::new();
    let mut writer = stand_in_header(&mut out, width, height, compression);
    writer.write_image_data(&vec![0; (width as usize).div_ceil(8) * height as usize]).unwrap();
    writer.finish().unwrap();
    out
}

/// The stand-in with its rows packed here: `zeros_packed` is a copy of clv's.
fn by_hand(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut writer = stand_in_header(&mut out, width, height, png::Compression::Balanced);
    writer.write_chunk(png::chunk::IDAT, &zeros_packed(((width as usize).div_ceil(8) + 1) * height as usize)).unwrap();
    writer.finish().unwrap();
    out
}

/// A zlib stream that unpacks to `count` zero bytes: one deflate block of the fixed Huffman codes,
/// a zero, then the 258 bytes before copied from one byte back as often as they fit, and the zeros
/// left over one by one. A copy of `zeros_packed` in `src/source/picture.rs`.
fn zeros_packed(count: usize) -> Vec<u8> {
    struct Bits {
        out: Vec<u8>,
        held: u32,
        count: u32,
    }
    impl Bits {
        fn code(&mut self, code: u32, bits: u32) {
            for bit in (0..bits.min(8)).rev() {
                self.held |= ((code >> bit) & 1) << self.count;
                self.count += 1;
                if self.count == 8 {
                    self.out.push(self.held as u8);
                    (self.held, self.count) = (0, 0);
                }
            }
        }
    }
    let mut bits = Bits { out: vec![0x78, 0x01], held: 0, count: 0 };
    bits.code(0b110, 3);
    if count > 0 {
        bits.code(0x30, 8);
    }
    let rest = count.saturating_sub(1);
    for _ in 0..rest / 258 {
        bits.code(0xC5, 8);
        bits.code(0, 5);
    }
    for _ in 0..rest % 258 {
        bits.code(0x30, 8);
    }
    bits.code(0, 7);
    if bits.count > 0 {
        bits.out.push(bits.held as u8);
    }
    bits.out.extend_from_slice(&((((count % 65521) as u32) << 16) | 1).to_be_bytes());
    bits.out
}

/// The documents, written under `at`.
fn samples(at: &Path) {
    fs::create_dir_all(at.join("pics")).unwrap();
    fs::create_dir_all(at.join("list/pics")).unwrap();
    for p in 0..40 {
        fs::write(at.join(format!("pics/p{p}.png")), picture(p, (640, 400))).unwrap();
    }
    for p in 0..6 {
        fs::write(at.join(format!("list/pics/p{p}.png")), picture(p, (640, 400))).unwrap();
    }
    for (name, sections) in [("long", 400), ("mid", 60)] {
        fs::write(at.join(format!("{name}.md")), markdown(sections, true)).unwrap();
        fs::write(at.join(format!("{name}.html")), html(sections, true)).unwrap();
        fs::write(at.join(format!("{name}.org")), org(sections, true)).unwrap();
        // For textutil, which reads no picture beside the file.
        fs::write(at.join(format!("{name}-word.html")), html(sections, false)).unwrap();
    }
    fs::write(at.join("book.epub"), epub(80, 12, 40, (96, 64))).unwrap();
    fs::write(at.join("pictures.epub"), epub(20, 12, 1000, (96, 64))).unwrap();
    fs::write(at.join("gallery.epub"), epub(100, 12, 10_061, (96, 64))).unwrap();
    fs::write(at.join("album.epub"), epub(30, 12, 300, (1200, 800))).unwrap();
    // Each of another length, so that no two are the same bytes: Org keeps what it wrote of a text.
    for n in 0..8 {
        fs::write(at.join(format!("list/doc{n}.md")), markdown(56 + n, true)).unwrap();
        fs::write(at.join(format!("list/page{n}.html")), html(56 + n, true)).unwrap();
        fs::write(at.join(format!("list/notes{n}.org")), org(56 + n, true)).unwrap();
    }
}
