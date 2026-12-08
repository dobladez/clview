//! The presentations' backend, `src/source/deckcraft.rs`: PowerPoint presentations (pptx and its
//! kin, ppt) shown a slide a page, as deckcraft draws them in a worker process; which files are
//! presentations; what a hostile one costs; the rule that nothing else names deckcraft; and its pin.
//! It writes its presentations with deckcraft's own exporter. Its tests on a pseudo-terminal are
//! here too, through `view_pager.rs`'s `Session`, so that no other test names deckcraft.
#![cfg(all(unix, feature = "slides"))]

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ::zip::write::SimpleFileOptions;
use ::zip::{CompressionMethod, ZipArchive, ZipWriter};
use deckcraft_model::anim::TextBuild;
use deckcraft_model::table::{Cell, Table};
use deckcraft_model::text::{Action, Hyperlink, Paragraph, Run, RunProps, TextBody};
use deckcraft_model::{AnimClass, AnimStart, Animation, CustomShow, LayoutType, Presentation, Shape, ShapeId, ShapeKind, Size, Xfrm, defaults};
use serde_json::Value;

use crate::view::{images, names, png_size, text, tmp, view};

/// A presentation of `slides` slides `width` × `height` points, each a text box reading `Slide n`,
/// as deckcraft writes it.
pub(crate) fn deck(slides: usize, width: f64, height: f64) -> Vec<u8> {
    deck_of(&(1..=slides).map(|n| format!("Slide {n}")).collect::<Vec<_>>(), width, height)
}

/// A presentation of 16:9 slides (960 × 540 points), a slide for each of `texts`, each a text box
/// reading it.
pub(crate) fn deck_of(texts: &[String], width: f64, height: f64) -> Vec<u8> {
    deckcraft_pptx::export(&presentation(texts, width, height)).unwrap()
}

/// The presentation [`deck_of`] writes.
fn presentation(texts: &[String], width: f64, height: f64) -> Presentation {
    let mut p = defaults::new_presentation(None);
    p.slide_size = Size { width, height };
    p.slides.clear();
    let blank = defaults::layout_of_kind(&p, LayoutType::Blank).unwrap();
    for text in texts {
        let mut slide = defaults::new_slide(&mut p, blank).unwrap();
        let id = ShapeId(p.alloc_id().unwrap());
        slide.shapes.push(Shape {
            id,
            xfrm: Some(Xfrm { x: 36.0, y: 36.0, w: width - 72.0, h: height - 72.0, ..Default::default() }),
            text: Some(TextBody::from_text(text)),
            text_box: true,
            ..Default::default()
        });
        p.slides.push(Arc::new(slide));
    }
    p
}

/// The parts of the zip `bytes`, by name, in order.
fn parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut part = zip.by_index(i).unwrap();
            let mut data = Vec::new();
            part.read_to_end(&mut data).unwrap();
            (part.name().unwrap().into_owned(), data)
        })
        .collect()
}

/// A zip of `parts`, by name, in order: each deflated, but a part named `mimetype` or ending in
/// `.pdf` stored.
fn zipped(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in parts {
        let stored = name == "mimetype" || name.ends_with(".pdf");
        let method = if stored { CompressionMethod::Stored } else { CompressionMethod::Deflated };
        zip.start_file(name.as_str(), SimpleFileOptions::default().compression_method(method)).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The presentation `bytes`, with `change` made to the text of each XML part it gives one for.
fn rewritten(bytes: &[u8], change: impl Fn(&str, &str) -> Option<String>) -> Vec<u8> {
    let parts: Vec<(String, Vec<u8>)> = parts(bytes)
        .into_iter()
        .map(|(name, data)| match std::str::from_utf8(&data).ok().and_then(|xml| change(&name, xml)) {
            Some(changed) => (name, changed.into_bytes()),
            None => (name, data),
        })
        .collect();
    zipped(&parts)
}

pub(crate) fn write(path: PathBuf, bytes: &[u8]) -> PathBuf {
    std::fs::write(&path, bytes).unwrap();
    path
}

/// The size of each page `clv` drew of `path`, given `args`: it must succeed and say nothing.
fn drawn(path: &Path, args: &[&str]) -> Vec<(u32, u32)> {
    let out = view(path, &[&["--protocol", "kitty"], args].concat());
    assert!(out.status.success() && out.stderr.is_empty(), "{}: {}", path.display(), text(&out.stderr));
    images(&out.stdout).iter().map(|d| png_size(&d.png)).collect()
}

/// Whether every page of `pages` is `width` to `height`, to a pixel.
fn shaped(pages: &[(u32, u32)], width: f64, height: f64) -> bool {
    pages.iter().all(|&(w, h)| (f64::from(w) * height / width - f64::from(h)).abs() <= 1.0)
}

/// What `clv` says of `path` when it fails to show it: its stderr.
fn refused(path: &Path) -> String {
    let out = view(path, &["--protocol", "kitty"]);
    assert!(!out.status.success() && images(&out.stdout).is_empty(), "{} shown", path.display());
    text(&out.stderr)
}

/// The rows over the columns of the cells that the first page of `path` is placed in.
fn placed_shape(path: &Path) -> f64 {
    let out = view(path, &["--protocol", "kitty", "--pages", "1"]);
    let keys = &images(&out.stdout)[0].keys;
    let key = |k: &str| keys.split(',').find_map(|kv| kv.strip_prefix(k)?.strip_prefix('=')).unwrap().parse::<f64>().unwrap();
    key("r") / key("c")
}

/// A presentation is a page for each slide, at the slide's size: 16:9 and 4:3, drawn and placed.
#[test]
fn a_presentation_is_a_page_for_each_slide_at_its_size() {
    let (wide, square) =
        (write(tmp("slides-pages", "wide.pptx"), &deck(3, 960.0, 540.0)), write(tmp("slides-pages", "square.pptx"), &deck(2, 720.0, 540.0)));
    let pages = drawn(&wide, &[]);
    assert!(pages.len() == 3 && shaped(&pages, 960.0, 540.0), "{pages:?}");
    let pages = drawn(&square, &[]);
    assert!(pages.len() == 2 && shaped(&pages, 720.0, 540.0), "{pages:?}");
    let ratio = placed_shape(&wide) / placed_shape(&square);
    assert!((ratio - 0.75).abs() < 0.05, "the wide page's cells over the square one's: {ratio}");
}

/// What deckcraft draws of a slide: its text, dark on its white.
#[test]
fn a_slides_text_is_drawn() {
    let path = write(tmp("slides-ink", "words.pptx"), &deck_of(&["W".repeat(40)], 960.0, 540.0));
    let out = view(&path, &["--protocol", "kitty"]);
    let page = image::load_from_memory(&images(&out.stdout)[0].png).unwrap().to_rgba8();
    let dark = page.pixels().filter(|p| p.0[..3].iter().all(|c| *c < 96)).count();
    let white = page.pixels().filter(|p| p.0[..3].iter().all(|c| *c > 240)).count();
    assert!(dark > 100 && white > page.pixels().len() / 2, "{dark} dark, {white} white");
}

/// `presentation`, written by deckcraft to `name` in a directory of the tests' own (`dir`).
fn exported(dir: &str, name: &str, presentation: &Presentation) -> PathBuf {
    write(tmp(dir, name), &deckcraft_pptx::export(presentation).unwrap())
}

/// A hidden slide keeps its place, and its page says so.
#[test]
fn a_hidden_slide_keeps_its_place_and_says_so() {
    let mut p = presentation(&["One".into(), "Two".into(), "Three".into()], 960.0, 540.0);
    Arc::make_mut(&mut p.slides[1]).hidden = true;
    let out = view(&exported("slides-hidden", "talk.pptx", &p), &["--protocol", "kitty"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!((images(&out.stdout).len(), text(&out.stderr)), (3, "warning: page 2: hidden slide\n".to_string()));
}

/// A slide's page says how many clicks its animations wait for: the steps of its main sequence,
/// not a first one that starts by itself, nor a sequence that a click on a shape starts. A slide
/// whose animations all start by themselves says nothing, nor does a presentation set to show
/// without animation.
#[test]
fn a_slides_page_says_how_many_clicks_its_animations_wait_for() {
    let mut p = presentation(&["One".into(), "Two".into(), "Three".into()], 960.0, 540.0);
    let ids: Vec<ShapeId> = p.slides.iter().map(|s| s.shapes[0].id).collect();
    let button = ShapeId(p.alloc_id().unwrap());
    let animation = |shape, start| Animation { shape, start, ..Default::default() };
    let first = Arc::make_mut(&mut p.slides[0]);
    first.shapes.push(Shape { id: button, xfrm: Some(Xfrm { x: 10.0, y: 10.0, w: 20.0, h: 20.0, ..Default::default() }), ..Default::default() });
    first.animations = vec![
        animation(ids[0], AnimStart::WithPrevious),
        animation(ids[0], AnimStart::OnClick),
        animation(ids[0], AnimStart::AfterPrevious),
        animation(ids[0], AnimStart::OnClick),
        Animation { trigger: Some(button), ..animation(ids[0], AnimStart::OnClick) },
    ];
    Arc::make_mut(&mut p.slides[1]).animations = vec![animation(ids[1], AnimStart::OnClick)];
    Arc::make_mut(&mut p.slides[2]).animations = vec![animation(ids[2], AnimStart::AfterPrevious)];
    let out = view(&exported("slides-clicks", "talk.pptx", &p), &["--protocol", "kitty"]);
    assert!(out.status.success() && images(&out.stdout).len() == 3, "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stderr),
        "warning: page 1: 2 clicks of animation, --steps-as-pages shows each\nwarning: page 2: 1 click of animation, --steps-as-pages shows each\n"
    );
    // Set to show without animation, it has none.
    p.show.without_animation = true;
    let out = view(&exported("slides-clicks", "still.pptx", &p), &["--protocol", "kitty"]);
    assert!(out.status.success() && out.stderr.is_empty(), "{}", text(&out.stderr));
}

/// What deckcraft says on reading a presentation comes with its first page, as a page's own
/// warnings do: here, a slide it can't find. Without the first page, it isn't said.
#[test]
fn what_deckcraft_says_on_reading_comes_with_the_first_page() {
    let parts: Vec<(String, Vec<u8>)> = parts(&deck(3, 960.0, 540.0)).into_iter().filter(|(name, _)| name != "ppt/slides/slide2.xml").collect();
    let path = write(tmp("slides-said", "talk.pptx"), &zipped(&parts));
    let out = view(&path, &["--protocol", "kitty"]);
    let said = text(&out.stderr);
    assert!(out.status.success() && images(&out.stdout).len() == 2, "{said}");
    assert_eq!(said, "warning: page 1: a slide that deckcraft couldn't read is left out: ppt/slides/slide2.xml\n");
    let out = view(&path, &["--protocol", "kitty", "--pages", "2"]);
    assert!(out.status.success() && out.stderr.is_empty(), "{}", text(&out.stderr));
}

/// The content type of a package's main part, for each of the names of the first group.
const MAIN: [(&str, &str); 6] = [
    ("pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"),
    ("pptm", "application/vnd.ms-powerpoint.presentation.macroEnabled.main+xml"),
    ("ppsx", "application/vnd.openxmlformats-officedocument.presentationml.slideshow.main+xml"),
    ("ppsm", "application/vnd.ms-powerpoint.slideshow.macroEnabled.main+xml"),
    ("potx", "application/vnd.openxmlformats-officedocument.presentationml.template.main+xml"),
    ("potm", "application/vnd.ms-powerpoint.template.macroEnabled.main+xml"),
];

/// A presentation is one by what it holds, whatever its name: a show, a template, with macros or
/// not, each with its own content type, in any case, and with a Word document's name. Not by its
/// name alone: a Word document, an epub and an OpenDocument presentation named `.pptx` go to the
/// backends that show them, or to none.
#[test]
fn a_presentation_is_known_by_what_it_holds_and_others_named_so_are_not() {
    let plain = deck(2, 960.0, 540.0);
    for (extension, main) in MAIN {
        let typed = rewritten(&plain, |name, xml| (name == "[Content_Types].xml").then(|| xml.replace(MAIN[0].1, main)));
        let name = format!("talk.{}", extension.to_uppercase());
        assert_eq!(drawn(&write(tmp("slides-known", &name), &typed), &[]).len(), 2, "{name}");
    }
    assert_eq!(drawn(&write(tmp("slides-known", "misnamed.docx"), &plain), &[]).len(), 2);
    // A Word document named as a presentation: the Word backend's, one portrait page.
    let document = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Words</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="4000" w:h="6000"/></w:sectPr></w:body></w:document>"#;
    let docx = zipped(&[
        ("[Content_Types].xml".into(), br#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_vec()),
        ("_rels/.rels".into(), br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_vec()),
        ("word/document.xml".into(), document.as_bytes().to_vec()),
    ]);
    let pages = drawn(&write(tmp("slides-known", "words.pptx"), &docx), &[]);
    assert!(pages.len() == 1 && pages[0].1 > pages[0].0, "{pages:?}");
    // An epub named as a presentation: the books' backend's.
    let chapter = r#"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>A chapter</title></head><body><p>Read me.</p></body></html>"#;
    let epub = zipped(&[
        ("mimetype".into(), b"application/epub+zip".to_vec()),
        ("META-INF/container.xml".into(), br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#.to_vec()),
        ("content.opf".into(), br#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">x</dc:identifier><dc:title>A book</dc:title><dc:language>en</dc:language></metadata><manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c"/></spine></package>"#.to_vec()),
        ("c.xhtml".into(), chapter.as_bytes().to_vec()),
    ]);
    let pages = drawn(&write(tmp("slides-known", "book.pptx"), &epub), &[]);
    assert!(pages.len() == 1 && pages[0].1 > pages[0].0, "{pages:?}");
    // An OpenDocument presentation named as a pptx: no backend shows it.
    let odp = zipped(&[("mimetype".into(), b"application/vnd.oasis.opendocument.presentation".to_vec()), ("content.xml".into(), b"<x/>".to_vec())]);
    assert!(!refused(&write(tmp("slides-known", "odp.pptx"), &odp)).contains("deckcraft"));
}

/// A presentation whose first part is a stored PDF is still a presentation: the PDF's header, among
/// its first bytes, is a weaker claim than its name.
#[test]
fn a_presentation_whose_first_part_is_a_pdf_is_still_one() {
    let mut parts = parts(&deck(2, 960.0, 540.0));
    parts.insert(0, ("embedded.pdf".into(), crate::fixtures::letter("Inside", 1)));
    let pages = drawn(&write(tmp("slides-pdf", "talk.pptx"), &zipped(&parts)), &[]);
    assert!(pages.len() == 2 && shaped(&pages, 960.0, 540.0), "{pages:?}");
}

/// `clv` showing what comes through its stdin, `--protocol kitty`, outside any tmux.
fn piped() -> Command {
    let mut clv = crate::bin::clv();
    for name in ["TMUX", "TMUX_PANE", "KITTY_WINDOW_ID", "TERM_PROGRAM"] {
        clv.env_remove(name);
    }
    clv.env("TERM", "dumb").args(["--protocol", "kitty", "/dev/stdin"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    clv
}

/// deckcraft's own PowerPoint 97-2003 show (`tests/data/old-talk.pps`).
fn old_talk() -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/old-talk.pps")).unwrap()
}

/// A PowerPoint 97-2003 presentation is one by its name: a presentation, a show and a template, in
/// any case. Without its name, through a pipe, it is not.
#[test]
fn a_powerpoint_97_2003_presentation_is_one_by_its_name() {
    for name in ["old.ppt", "OLD.PPS", "old.pot"] {
        let pages = drawn(&write(tmp("slides-ppt", name), &old_talk()), &[]);
        assert!(pages.len() == 1 && pages[0].0 > pages[0].1, "{name}: {pages:?}");
    }
    let mut child = piped().spawn().unwrap();
    child.stdin.take().unwrap().write_all(&old_talk()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(!out.status.success() && images(&out.stdout).is_empty(), "{}", text(&out.stderr));
}

/// A compound file of `streams`, each a stream of 4 KiB of zeros: a header, a sector of its FAT, a
/// sector of its directory, then each stream's eight sectors (512 bytes each).
fn compound(streams: &[&str]) -> Vec<u8> {
    const SECTOR: usize = 512;
    const FREE: u32 = 0xFFFF_FFFF;
    const END: u32 = 0xFFFF_FFFE;
    let per = 4096 / SECTOR;
    let sectors = 2 + streams.len() * per;
    let mut b = vec![0u8; SECTOR * (1 + sectors)];
    let put16 = |b: &mut [u8], at: usize, v: u16| b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    let put32 = |b: &mut [u8], at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    b[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    put16(&mut b, 24, 0x3E);
    put16(&mut b, 26, 3);
    put16(&mut b, 28, 0xFFFE);
    put16(&mut b, 30, 9);
    put16(&mut b, 32, 6);
    put32(&mut b, 44, 1);
    put32(&mut b, 48, 1);
    put32(&mut b, 56, 4096);
    put32(&mut b, 60, END);
    put32(&mut b, 68, END);
    for i in 0..109 {
        put32(&mut b, 76 + i * 4, FREE);
    }
    put32(&mut b, 76, 0);
    // The FAT, sector 0: itself, the directory's one sector, then each stream's chain.
    let fat = SECTOR;
    for i in 0..SECTOR / 4 {
        put32(&mut b, fat + i * 4, FREE);
    }
    put32(&mut b, fat, 0xFFFF_FFFD);
    put32(&mut b, fat + 4, END);
    for s in 0..streams.len() {
        let first = 2 + s * per;
        for k in 0..per {
            let next = if k + 1 == per { END } else { (first + k + 1) as u32 };
            put32(&mut b, fat + (first + k) * 4, next);
        }
    }
    // The directory, sector 1: the root, then the streams, each a sibling of the next.
    let dir = SECTOR * 2;
    for (k, name) in std::iter::once("Root Entry").chain(streams.iter().copied()).enumerate() {
        let e = dir + k * 128;
        let units: Vec<u16> = name.encode_utf16().collect();
        for (i, u) in units.iter().enumerate() {
            put16(&mut b, e + i * 2, *u);
        }
        put16(&mut b, e + 64, (units.len() as u16 + 1) * 2);
        b[e + 66] = if k == 0 { 5 } else { 2 };
        b[e + 67] = 1;
        put32(&mut b, e + 68, FREE);
        put32(&mut b, e + 72, if k > 0 && k < streams.len() { (k + 1) as u32 } else { FREE });
        put32(&mut b, e + 76, if k == 0 && !streams.is_empty() { 1 } else { FREE });
        put32(&mut b, e + 116, if k == 0 { END } else { (2 + (k - 1) * per) as u32 });
        put32(&mut b, e + 120, if k == 0 { 0 } else { 4096 });
    }
    b
}

/// A compound file named as a package is a presentation protected with a password, which
/// deckcraft can't open, or not a presentation.
#[test]
fn a_compound_file_named_as_a_package_is_protected_or_not_a_presentation() {
    let locked = write(tmp("slides-locked", "locked.pptx"), &compound(&["EncryptionInfo", "EncryptedPackage"]));
    let said = refused(&locked);
    assert_eq!(said, format!("clv: {}: the presentation is protected with a password, which deckcraft can't decrypt\n", locked.display()));
    let renamed = write(tmp("slides-locked", "renamed.pptx"), &old_talk());
    assert_eq!(refused(&renamed), format!("clv: {}: not a presentation: a compound file, named as a package\n", renamed.display()));
}

/// A presentation that deckcraft refuses, or that has no slides, costs that file alone: by itself
/// it is an error with deckcraft's reason, and in a list it keeps its tile. In a list, it is opened
/// only once its tile is wanted, so `--pages 1` knows nothing of it.
#[test]
fn a_presentation_deckcraft_refuses_costs_that_file_alone() {
    let hollow = write(tmp("slides-refused", "hollow.pptx"), &zipped(&[("ppt/notes.txt".into(), b"no presentation here".to_vec())]));
    let said = refused(&hollow);
    assert!(said.starts_with(&format!("clv: {}: ", hollow.display())) && said.lines().count() == 1, "{said}");
    let empty = write(tmp("slides-refused", "empty.pptx"), &deck(0, 960.0, 540.0));
    assert_eq!(refused(&empty), format!("clv: {}: the presentation has no slides\n", empty.display()));
    let dir = tmp("slides-refused", "shelf");
    std::fs::create_dir_all(&dir).unwrap();
    write(dir.join("a.pptx"), &deck(2, 960.0, 540.0));
    std::fs::copy(&hollow, dir.join("b.pptx")).unwrap();
    write(dir.join("c.pptx"), &deck(1, 720.0, 540.0));
    let out = view(&dir, &["--protocol", "kitty"]);
    assert_eq!((names(&out.stdout), images(&out.stdout).len()), (vec![" a.pptx b.pptx c.pptx".to_string()], 2));
    assert!(!out.status.success() && text(&out.stderr).contains("b.pptx: "), "{}", text(&out.stderr));
    let out = view(&dir, &["--protocol", "kitty", "--pages", "1"]);
    assert!(out.status.success() && out.stderr.is_empty(), "{}", text(&out.stderr));
    assert_eq!(images(&out.stdout).len(), 1);
}

/// In a list a presentation is a tile, its first slide, and a list of them is read by one worker in
/// turn.
#[test]
fn in_a_list_a_presentation_is_its_first_slide() {
    let dir = tmp("slides-list", "shelf");
    std::fs::create_dir_all(&dir).unwrap();
    for (n, name) in ["a.pptx", "b.pptx", "c.pptx"].iter().enumerate() {
        write(dir.join(name), &deck(n + 1, 960.0, 540.0));
    }
    std::fs::write(dir.join("d.pps"), old_talk()).unwrap();
    let out = view(&dir, &["--protocol", "kitty"]);
    assert!(out.status.success() && out.stderr.is_empty(), "{}", text(&out.stderr));
    assert_eq!((names(&out.stdout), images(&out.stdout).len()), (vec![" a.pptx b.pptx c.pptx d.pps".to_string()], 4));
}

/// A presentation through a pipe, in a zip and in a tar, and as text cells, the same as on disk.
#[test]
fn a_presentation_shows_through_a_pipe_in_an_archive_and_as_text_cells() {
    let bytes = deck(2, 960.0, 540.0);
    let mut child = piped().spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let written = bytes.clone();
    let writer = std::thread::spawn(move || stdin.write_all(&written));
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap().unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{}", text(&out.stderr));
    assert_eq!(images(&out.stdout).len(), 2);
    // In a zip: its tile, and gone into from it, through the zip's own list.
    let zip = write(tmp("slides-held", "held.zip"), &zipped(&[("talk.pptx".into(), bytes.clone())]));
    let out = view(&zip, &["--protocol", "kitty"]);
    assert!(out.status.success() && out.stderr.is_empty(), "{}", text(&out.stderr));
    assert_eq!((names(&out.stdout), images(&out.stdout).len()), (vec![" talk.pptx".to_string()], 1));
    // In a tar.
    let dir = tmp("slides-held", "packed");
    std::fs::create_dir_all(&dir).unwrap();
    write(dir.join("talk.pptx"), &bytes);
    let tar = tmp("slides-held", "held.tar");
    assert!(Command::new("tar").arg("-cf").arg(&tar).arg("-C").arg(&dir).arg("talk.pptx").status().unwrap().success());
    let out = view(&tar, &["--protocol", "kitty"]);
    assert!(out.status.success() && out.stderr.is_empty(), "{}", text(&out.stderr));
    assert_eq!((names(&out.stdout), images(&out.stdout).len()), (vec![" talk.pptx".to_string()], 1));
    // As text cells.
    let out = view(&dir.join("talk.pptx"), &["--protocol", "ascii", "--pages", "1"]);
    assert!(out.status.success() && !out.stdout.is_empty(), "{}", text(&out.stderr));
}

/// A presentation through `/dev/stdin`, redirected from a file, is read whole, as through a pipe:
/// opened again by that path, it would be read on from where its head was read, as on macOS.
#[test]
fn a_presentation_through_dev_stdin_from_a_file_is_read_whole() {
    let path = write(tmp("slides-stdin", "talk.pptx"), &deck(2, 960.0, 540.0));
    let out = piped().stdin(std::fs::File::open(&path).unwrap()).output().unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{}", text(&out.stderr));
    assert_eq!(images(&out.stdout).len(), 2);
}

/// An empty zip named as a presentation is deckcraft's, which says why it shows nothing; named
/// as a zip, it is the archives'.
#[test]
fn an_empty_zip_named_as_a_presentation_says_why_it_shows_nothing() {
    let empty = [b"PK\x05\x06".as_slice(), &[0; 18]].concat();
    let out = view(&write(tmp("slides-empty", "talk.pptx"), &empty), &["--protocol", "kitty"]);
    assert!(!out.status.success() && text(&out.stderr).contains("ppt/presentation.xml"), "{}", text(&out.stderr));
    let out = view(&write(tmp("slides-empty", "talk.zip"), &empty), &["--protocol", "kitty"]);
    assert!(text(&out.stderr).contains("nothing in it that clv shows"), "{}", text(&out.stderr));
}

/// A file past the cap, 512 MiB, is refused, the cap named, before deckcraft is asked.
#[test]
fn a_presentation_past_512_mib_is_refused() {
    let path = tmp("slides-large", "large.pptx");
    let mut file = std::fs::File::create(&path).unwrap();
    file.write_all(b"PK\x03\x04").unwrap();
    // Sparse: what isn't written reads as zeros.
    file.set_len((512 << 20) + 1).unwrap();
    drop(file);
    assert_eq!(refused(&path), format!("clv: {}: the presentation is more than 512 MiB\n", path.display()));
    std::fs::remove_file(&path).unwrap();
}

/// The presentations' workers among `view`'s processes, while they live.
fn workers(view: &crate::view_pager::Session) -> Vec<u32> {
    crate::view_pager::descendants_running(view.pid(), "--worker slides")
}

/// Wait until `view` has no presentations' worker left, or panic saying `why`.
fn no_worker(view: &crate::view_pager::Session, why: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !workers(view).is_empty() {
        assert!(Instant::now() < deadline, "{why}: the worker outlived its idle time");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// In the pager, a presentation's slides are drawn by one worker, started when the first is
/// wanted and gone once idle for 10 s; the next slide wanted after that starts another, which
/// reads the presentation again.
#[test]
fn a_worker_draws_the_slides_and_goes_once_idle() {
    use crate::view_pager::{Session, bar, drawn, pty_works};
    if !pty_works() {
        return;
    }
    let path = write(tmp("slides-pager", "talk.pptx"), &deck(12, 960.0, 540.0));
    let mut view = Session::start(&path, &["--protocol", "kitty"], 100, 30);
    view.wait_until("the first slide", |t| bar(t).contains(" talk.pptx ") && drawn(t, "page 1/12"));
    let first = workers(&view);
    assert_eq!(first.len(), 1, "one worker: {first:?}");
    let idle = Instant::now();
    no_worker(&view, "the first slide drawn");
    assert!(idle.elapsed() > Duration::from_secs(5), "gone after {:?}", idle.elapsed());
    let before = view.text().len();
    view.press("G");
    view.wait_until("the last slide", |t| t.get(before..).is_some_and(|t| drawn(t, "page 12/12")));
    let last = workers(&view);
    assert!(last.len() == 1 && last != first, "another worker: {first:?} then {last:?}");
    view.press("q");
    assert!(view.finish().success());
}

/// A list of presentations is read by one worker in turn, never more at once.
#[test]
fn a_lists_presentations_share_one_worker() {
    use crate::view_pager::{Session, drawn, pty_works};
    if !pty_works() {
        return;
    }
    let dir = tmp("slides-pager-list", "shelf");
    std::fs::create_dir_all(&dir).unwrap();
    for n in 0..6 {
        write(dir.join(format!("{n}.pptx")), &deck(n + 1, 960.0, 540.0));
    }
    let mut view = Session::start(&dir, &["--protocol", "kitty", "--per-row", "3"], 100, 48);
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut most = 0;
    while !drawn(&view.text(), "1/6") {
        assert!(Instant::now() < deadline, "the list isn't drawn");
        most = most.max(workers(&view).len());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(most, 1, "{most} workers at once");
    view.press("q");
    assert!(view.finish().success());
}

/// Where a slide of 960 × 540 points holds `Zebra`, in points from its top left: in a paragraph
/// that wraps in a box, in a box turned a quarter, in a group, and in a table's cell.
const ZEBRAS: [[f32; 4]; 4] = [[36.0, 36.0, 236.0, 236.0], [675.0, 225.0, 725.0, 425.0], [100.0, 400.0, 300.0, 450.0], [400.0, 40.0, 700.0, 80.0]];

/// Three slides of 960 × 540 points: `Opening`; [`ZEBRAS`]; and `Zebra crossing`.
fn zebras() -> Vec<u8> {
    let mut p = presentation(&["Opening".into(), String::new(), "Zebra crossing".into()], 960.0, 540.0);
    let at = |x, y, w, h| Some(Xfrm { x, y, w, h, ..Default::default() });
    let text = |p: &mut Presentation, xfrm, text: &str| Shape {
        id: ShapeId(p.alloc_id().unwrap()),
        xfrm,
        text: Some(TextBody::from_text(text)),
        text_box: true,
        ..Default::default()
    };
    let wraps = text(&mut p, at(36.0, 36.0, 200.0, 200.0), "Words that wrap round onto a Zebra line");
    let turned = text(&mut p, Some(Xfrm { rot: 90.0, ..at(600.0, 300.0, 200.0, 50.0).unwrap() }), "Zebra");
    let inner = text(&mut p, at(0.0, 0.0, 200.0, 50.0), "Grouped Zebra");
    let group = Shape {
        id: ShapeId(p.alloc_id().unwrap()),
        xfrm: at(100.0, 400.0, 200.0, 50.0),
        kind: ShapeKind::Group { children: vec![inner], child: at(0.0, 0.0, 200.0, 50.0).unwrap() },
        ..Default::default()
    };
    let mut table = Table::new(1, 2, 300.0, 40.0);
    table.rows[0].cells = vec![Cell::new("North"), Cell::new("Zebra")];
    let table = Shape { id: ShapeId(p.alloc_id().unwrap()), xfrm: at(400.0, 40.0, 300.0, 40.0), kind: ShapeKind::Table(table), ..Default::default() };
    Arc::make_mut(&mut p.slides[1]).shapes = vec![wraps, turned, group, table];
    deckcraft_pptx::export(&p).unwrap()
}

/// `/` on a presentation searches the text of its slides, a slide's text read by the worker: in a
/// paragraph that wraps, turned, in a group and in a table, each match tinted into the slide where
/// it is, and nowhere else; `n` goes on to the next slide's.
#[test]
fn slash_searches_a_presentations_text_and_tints_each_match_where_it_is() {
    use crate::view_pager::{PLACED, Session, drawn, ids_after, last_bar, next_image, pngs, pty_works};
    if !pty_works() {
        return;
    }
    let path = write(tmp("slides-search", "zebras.pptx"), &zebras());
    let mut view = Session::start(&path, &["--protocol", "kitty", "--per-row", "1"], 160, 60);
    view.wait_until("the first slide", |t| drawn(t, "page 1/3"));
    view.press("\x1b[C");
    view.wait_until("the second slide", |t| drawn(t, "page 2/3"));
    let plain_id = ids_after(&view.text(), PLACED).last().copied().unwrap();
    let plain = pngs(&view.text()).into_iter().rfind(|(id, _)| *id == plain_id).unwrap().1;
    view.press("/zebra\r");
    view.wait_until("every match counted", |t| last_bar(t).contains(" /zebra 1/5 ") && last_bar(t).contains(" page 2/3 "));
    let (_, tinted) = next_image(&view, "the slide tinted", plain_id);
    assert_eq!(tinted.dimensions(), plain.dimensions());
    let scale = plain.width() as f32 / 960.0;
    let changed: Vec<(f32, f32)> = tinted
        .enumerate_pixels()
        .zip(plain.pixels())
        .filter(|((_, _, is), was)| is != was)
        .map(|((x, y, _), _)| (x as f32 / scale, y as f32 / scale))
        .collect();
    let within =
        |(x, y): (f32, f32), [left, top, right, bottom]: [f32; 4]| (left - 1.0..right + 1.0).contains(&x) && (top - 1.0..bottom + 1.0).contains(&y);
    assert!(changed.iter().all(|at| ZEBRAS.iter().any(|zebra| within(*at, *zebra))), "tinted where no Zebra is");
    for zebra in ZEBRAS {
        assert!(changed.iter().filter(|at| within(**at, zebra)).count() > 50, "no tint within {zebra:?}");
    }
    view.press("nnnn");
    view.wait_until("the last slide's", |t| last_bar(t).contains(" /zebra 5/5 ") && last_bar(t).contains(" page 3/3 "));
    view.press("\x7fq");
    assert!(view.finish().success());
}

/// A slide whose text takes the worker past its CPU time costs the search that slide: the slides
/// around it are searched, and the reader told why. Its text, in mixed scripts, is within what a
/// search keeps of a slide, 1 MiB: deckcraft placed 810 KB of such text in 11 s, from a file it
/// read in 3 ms (`docs/architecture.md`, "A presentation's text").
#[test]
fn a_slide_past_the_workers_caps_costs_the_search_that_slide() {
    use crate::view_pager::{Session, drawn, last_bar, pty_works};
    if !pty_works() {
        return;
    }
    let scripts = "abc אבג عربي 中文字 हिन्दी 😀 ".repeat(19_000);
    assert!(scripts.len() < 1 << 20);
    let path = write(tmp("slides-search-slow", "slow.pptx"), &deck_of(&["Before".into(), scripts, "After".into()], 960.0, 540.0));
    let mut view = Session::start(&path, &["--protocol", "kitty", "--per-row", "1"], 160, 60);
    view.wait_until("the first slide", |t| drawn(t, "page 1/3"));
    view.press("/after\r");
    view.wait_until("the slides around it read", |t| last_bar(t).contains(" /after 1/1 · page 2 unread "));
    assert!(view.text().contains("slide 2's text took too long to read"), "why, said: {}", last_bar(&view.text()));
    view.press("\x7fq");
    assert!(view.finish().success());
}

/// A link that does `action`.
fn hyperlink(action: Action) -> Hyperlink {
    Hyperlink { action, tooltip: String::new(), highlight_click: false, sound: None, stop_sound: false, zoom_return: None }
}

/// Four slides of 960 × 540 points, the second hidden, the first with seven links, one under
/// another, each in the order of their labels: a hyperlink on text that wraps over two lines of its
/// box, to the third slide; shapes to the next slide, the last and the one before; one that ends
/// the show; a hyperlink on text to `other talk.pptx`, written as a URL; and a shape to a custom
/// show.
fn linked() -> Vec<u8> {
    let mut p = presentation(&["Links".into(), "Hidden".into(), "Third".into(), "Last".into()], 960.0, 540.0);
    Arc::make_mut(&mut p.slides[1]).hidden = true;
    let third = p.slides[2].id;
    let at = |y: f64, w: f64| Some(Xfrm { x: 600.0, y, w, h: 50.0, ..Default::default() });
    let text = |p: &mut Presentation, y, w, words: &str, action| {
        let run = Run::with(words, RunProps { link: Some(hyperlink(action)), ..Default::default() });
        let body = TextBody { paragraphs: vec![Paragraph { runs: vec![run], ..Default::default() }], ..Default::default() };
        Shape { id: ShapeId(p.alloc_id().unwrap()), xfrm: at(y, w), text: Some(body), text_box: true, ..Default::default() }
    };
    let shape = |p: &mut Presentation, y, action| Shape {
        id: ShapeId(p.alloc_id().unwrap()),
        xfrm: at(y, 200.0),
        click: Some(hyperlink(action)),
        ..Default::default()
    };
    let links = vec![
        text(&mut p, 10.0, 150.0, "A link that wraps round", Action::Slide { slide: third }),
        shape(&mut p, 90.0, Action::NextSlide),
        shape(&mut p, 150.0, Action::LastSlide),
        shape(&mut p, 210.0, Action::PreviousSlide),
        shape(&mut p, 270.0, Action::EndShow),
        text(&mut p, 330.0, 300.0, "Another talk", Action::Url { url: "other%20talk.pptx".into() }),
        shape(&mut p, 390.0, Action::CustomShow { name: "Short".into(), returns: true }),
    ];
    Arc::make_mut(&mut p.slides[0]).shapes.extend(links);
    p.custom_shows.push(CustomShow { name: "Short".into(), slides: vec![third] });
    deckcraft_pptx::export(&p).unwrap()
}

/// `f` on a slide labels its links, a hyperlink on text that wraps one link, and each leads where
/// it says: to a slide, the next (a hidden slide counts), the last; another presentation beside
/// it, its path a URL's; Backspace back each time. One past the first slide, the end of the show
/// and a custom show are said.
#[test]
fn f_follows_a_slides_links_to_slides_and_files_and_says_the_shows_own() {
    use crate::view_pager::{Session, bar, drawn, letters, pty_works};
    if !pty_works() {
        return;
    }
    let path = write(tmp("slides-links", "talk.pptx"), &linked());
    write(path.with_file_name("other talk.pptx"), &deck(1, 960.0, 540.0));
    let mut view = Session::start(&path, &["--protocol", "kitty", "--per-row", "1"], 160, 60);
    view.wait_until("the first slide", |t| drawn(t, "page 1/4"));
    let follow = |view: &mut Session, label: &str, then: &dyn Fn(&str) -> bool, what: &str| {
        let before = view.text().len();
        view.press("f");
        view.wait_until("the labels", |t| letters(&t[before..]).len() == 7);
        let before = view.text().len();
        view.press(label);
        view.wait_until(what, |t| t.get(before..).is_some_and(then));
    };
    let back = |view: &mut Session| {
        let before = view.text().len();
        view.press("\x7f");
        view.wait_until("back", |t| t.get(before..).is_some_and(|t| bar(t).contains(" talk.pptx ") && drawn(t, "page 1/4")));
    };
    follow(&mut view, "s", &|t| drawn(t, "page 3/4"), "the third slide");
    back(&mut view);
    follow(&mut view, "a", &|t| drawn(t, "page 2/4"), "the hidden slide, next");
    back(&mut view);
    follow(&mut view, "d", &|t| drawn(t, "page 4/4"), "the last slide");
    back(&mut view);
    follow(&mut view, "f", &|t| t.contains("no slide before the first"), "said: no slide before");
    follow(&mut view, "j", &|t| t.contains("a link that ends the slide show, which clv doesn't play"), "said: the end of the show");
    follow(&mut view, "k", &|t| bar(t).contains(" other talk.pptx ") && drawn(t, "page 1/1"), "the other talk");
    back(&mut view);
    follow(&mut view, "l", &|t| t.contains("a link to the custom show Short, which clv doesn't play"), "said: a custom show");
    view.press("q");
    assert!(view.finish().success());
}

/// `slides` slides of `boxes` text boxes each, every box reading `Crowded`: 20,000 a slide cost
/// deckcraft some 300 MiB of heap to read, each slide.
fn crowded(slides: usize, boxes: usize) -> Vec<u8> {
    let shape = |id: usize| {
        format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="T{id}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="914400" cy="457200"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" sz="800"/><a:t>Crowded</a:t></a:r></a:p></p:txBody></p:sp>"#,
            x = (id % 10) * 914_400,
            y = (id / 10 % 10) * 457_200
        )
    };
    let shapes: String = (2..boxes + 2).map(shape).collect();
    rewritten(&deck(slides, 960.0, 540.0), |name, xml| {
        (name.starts_with("ppt/slides/slide") && name.ends_with(".xml")).then(|| xml.replacen("</p:spTree>", &format!("{shapes}</p:spTree>"), 1))
    })
}

/// A hostile presentation costs it and never the viewer: one whose read takes the worker past its
/// heap is refused, saying so; one whose slide takes it past its CPU time has that page fail,
/// saying so, and the slides around it drawn by the next worker.
#[test]
fn past_the_workers_heap_or_its_cpu_time_a_presentation_or_a_slide_fails() {
    let heavy = write(tmp("slides-hostile", "heavy.pptx"), &crowded(8, 20_000));
    assert_eq!(refused(&heavy), format!("clv: {}: deckcraft took too much memory on this presentation\n", heavy.display()));
    let words = "lorem ipsum dolor sit amet consectetur ".repeat((3 << 20) / 39);
    let slow = write(tmp("slides-hostile", "slow.pptx"), &deck_of(&["Before".into(), words, "After".into()], 960.0, 540.0));
    let out = view(&slow, &["--protocol", "kitty"]);
    assert_eq!(images(&out.stdout).len(), 2, "{}", text(&out.stderr));
    assert_eq!(text(&out.stderr), "clv: page 2: deckcraft took too long on this slide\n");
}

/// What deckcraft's workspace patches that clv builds from crates.io at 0.37.0 instead: the fonts and
/// the maths of its fork of egui, whose sources are crates.io's (ADR-0047).
const FROM_CRATES_IO: [&str; 3] = ["epaint_default_fonts", "emath", "ecolor"];

/// Every deckcraft crate comes from the one commit `Cargo.toml` pins, and every craft-libs crate it
/// is built with from one commit of craft-libs, the one deckcraft names. deckcraft patches crates
/// (`[patch.crates-io]`, which Cargo honours only in the root manifest) for its app: of those,
/// only [`FROM_CRATES_IO`] may be built here, from crates.io at 0.37.0.
#[test]
fn every_deckcraft_crate_is_from_the_pinned_commit_and_of_what_it_patches_only_egui_fonts_and_maths_are_built() {
    let built = crate::fixtures::built_with(&crate::fixtures::metadata(), |name| name.starts_with("deckcraft-"));
    let render = built.iter().find(|p| p["name"] == "deckcraft-render").unwrap();
    let pinned = render["source"].as_str().unwrap();
    assert!(pinned.starts_with("git+https://github.com/storytold/deckcraft?rev="), "deckcraft-render from {pinned}");
    let ours: Vec<&Value> = built.iter().filter(|p| p["name"].as_str().is_some_and(|n| n.starts_with("deckcraft-"))).collect();
    assert!(ours.len() >= 6, "{} deckcraft crates", ours.len());
    for p in ours {
        assert_eq!(p["source"].as_str(), Some(pinned), "{} is not at the pinned commit", p["name"]);
    }
    let craft: Vec<(&str, &str)> = built
        .iter()
        .filter(|p| p["name"].as_str().is_some_and(|n| n == "craft" || n.starts_with("craft-")))
        .map(|p| (p["name"].as_str().unwrap(), p["source"].as_str().unwrap_or("a path")))
        .collect();
    let first = craft.first().map(|(_, source)| *source).unwrap_or_default();
    assert!(craft.len() >= 10 && first.starts_with("git+https://github.com/storytold/craft-libs?rev="), "{craft:?}");
    assert!(craft.iter().all(|(_, source)| *source == first), "craft-libs from more than one commit: {craft:?}");
    // deckcraft's root manifest at that commit: <root>/crates/render/Cargo.toml → <root>/Cargo.toml.
    let root = Path::new(render["manifest_path"].as_str().unwrap()).ancestors().nth(3).unwrap().join("Cargo.toml");
    let manifest: toml::Table = std::fs::read_to_string(&root).unwrap().parse().unwrap();
    let patched: Vec<&String> = manifest["patch"]["crates-io"].as_table().unwrap().keys().collect();
    assert!(patched.iter().any(|name| *name == "egui"), "read from {}: {patched:?}", root.display());
    let mut from_crates_io = Vec::new();
    for p in built.iter().filter(|p| patched.iter().any(|name| p["name"] == name.as_str())) {
        let name = p["name"].as_str().unwrap();
        assert!(FROM_CRATES_IO.contains(&name), "deckcraft patches {name}, built here without the patch");
        assert_eq!(
            (p["version"].as_str(), p["source"].as_str()),
            (Some("0.37.0"), Some("registry+https://github.com/rust-lang/crates.io-index")),
            "{name}"
        );
        from_crates_io.push(name);
    }
    from_crates_io.sort_unstable();
    assert_eq!(from_crates_io, ["ecolor", "emath", "epaint_default_fonts"]);
}

/// What the presentations' backend reads and draws with is named only by it and its tests
/// (`AGENTS.md`), so it can be swapped for another.
#[test]
fn nothing_but_this_backend_names_deckcraft() {
    crate::fixtures::named_only_in(
        &["src/source/deckcraft.rs", "tests/it/deckcraft.rs"],
        &["&deckcraft::Deckcraft,", "&deckcraft::SLIDES,", "mod deckcraft;"],
        &["deckcraft"],
    );
}

// Steps as pages (Spec-0020).

/// Where the shapes of [`steps`]'s slides are, in points: `Alpha`, `Bravo`, the two paragraphs of
/// `Charlie`'s box, and `Delta` before and after its motion path; `Echo` and `Foxtrot`; `Golf`.
const ALPHA: [f32; 4] = [40.0, 40.0, 240.0, 100.0];
const BRAVO: [f32; 4] = [40.0, 140.0, 240.0, 200.0];
const CHARLIE: [f32; 4] = [40.0, 240.0, 340.0, 380.0];
const DELTA: [f32; 4] = [40.0, 400.0, 240.0, 460.0];
const DELTA_MOVED: [f32; 4] = [520.0, 400.0, 720.0, 460.0];
const ECHO: [f32; 4] = [40.0, 40.0, 240.0, 100.0];
const FOXTROT: [f32; 4] = [40.0, 140.0, 240.0, 200.0];
const GOLF: [f32; 4] = [40.0, 40.0, 240.0, 100.0];

/// A text box at `[left, top, right, bottom]` points, reading `text`, a paragraph a line.
fn boxed(p: &mut Presentation, [left, top, right, bottom]: [f32; 4], text: &str) -> Shape {
    let xfrm = Xfrm { x: left.into(), y: top.into(), w: (right - left).into(), h: (bottom - top).into(), ..Default::default() };
    Shape { id: ShapeId(p.alloc_id().unwrap()), xfrm: Some(xfrm), text: Some(TextBody::from_text(text)), text_box: true, ..Default::default() }
}

/// Three slides of 960 × 540 points, with animations. The first has five clicks: `Alpha` enters,
/// `Bravo` leaves, `Charlie`'s two paragraphs enter one a click, and `Delta` moves half the slide's
/// width right. The second has an automatic first step, `Echo` entering, then a click, `Foxtrot`
/// entering. The third has `Golf` entering when a click on a button starts it: a trigger.
fn steps() -> Presentation {
    let mut p = presentation(&[String::new(), String::new(), String::new()], 960.0, 540.0);
    let (alpha, bravo, charlie, delta) =
        (boxed(&mut p, ALPHA, "Alpha"), boxed(&mut p, BRAVO, "Bravo"), boxed(&mut p, CHARLIE, "Charlie\nCharlie"), boxed(&mut p, DELTA, "Delta"));
    let animation = |shape: &Shape, class, start| Animation { shape: shape.id, class, start, ..Default::default() };
    let first = Arc::make_mut(&mut p.slides[0]);
    first.animations = vec![
        animation(&alpha, AnimClass::Entrance, AnimStart::OnClick),
        animation(&bravo, AnimClass::Exit, AnimStart::OnClick),
        Animation { text_build: TextBuild::ByParagraph, ..animation(&charlie, AnimClass::Entrance, AnimStart::OnClick) },
        Animation { effect: "customPath".into(), path: Some("M 0 0 L 0.5 0 E".into()), ..animation(&delta, AnimClass::Path, AnimStart::OnClick) },
    ];
    first.shapes = vec![alpha, bravo, charlie, delta];
    let (echo, foxtrot) = (boxed(&mut p, ECHO, "Echo"), boxed(&mut p, FOXTROT, "Foxtrot"));
    let second = Arc::make_mut(&mut p.slides[1]);
    second.animations =
        vec![animation(&echo, AnimClass::Entrance, AnimStart::WithPrevious), animation(&foxtrot, AnimClass::Entrance, AnimStart::OnClick)];
    second.shapes = vec![echo, foxtrot];
    let (golf, button) = (boxed(&mut p, GOLF, "Golf"), boxed(&mut p, [600.0, 400.0, 700.0, 450.0], "Go"));
    let third = Arc::make_mut(&mut p.slides[2]);
    third.animations = vec![Animation { trigger: Some(button.id), ..animation(&golf, AnimClass::Entrance, AnimStart::OnClick) }];
    third.shapes = vec![golf, button];
    p
}

/// Each page `clv` printed of `path`, given `args`, decoded, and what it said on stderr: it must
/// succeed.
fn printed(path: &Path, args: &[&str]) -> (Vec<::image::RgbImage>, String) {
    let out = view(path, &[&["--protocol", "kitty"], args].concat());
    assert!(out.status.success(), "{}: {}", path.display(), text(&out.stderr));
    let pages = images(&out.stdout).iter().map(|d| ::image::load_from_memory(&d.png).unwrap().to_rgb8()).collect();
    (pages, text(&out.stderr))
}

/// The dark pixels of `page`, a slide of 960 × 540 points, within `[left, top, right, bottom]`
/// points: ink.
fn ink(page: &::image::RgbImage, rect: [f32; 4]) -> usize {
    ink_on(page, 960.0, rect)
}

/// The dark pixels of `page`, `wide` points wide, within `[left, top, right, bottom]` points.
fn ink_on(page: &::image::RgbImage, wide: f32, [left, top, right, bottom]: [f32; 4]) -> usize {
    let scale = page.width() as f32 / wide;
    page.enumerate_pixels()
        .filter(|(x, y, pixel)| {
            let (x, y) = (*x as f32 / scale, *y as f32 / scale);
            (left..right).contains(&x) && (top..bottom).contains(&y) && pixel.0.iter().all(|c| *c < 128)
        })
        .count()
}

/// The lowest row of ink of `page` within `rect`, in points from the slide's top.
fn ink_bottom(page: &::image::RgbImage, rect: [f32; 4]) -> f32 {
    let scale = page.width() as f32 / 960.0;
    let rows = (rect[1] * scale) as u32..(rect[3] * scale) as u32;
    rows.rev().map(|y| y as f32 / scale).find(|y| ink(page, [rect[0], *y, rect[2], y + 1.0 / scale]) > 0).unwrap_or(0.0)
}

/// With `--steps-as-pages on`, a slide with N clicks is N+1 pages, page k after k clicks: an
/// entrance not there before its click, an exit gone after its, a build's paragraphs shown one a
/// click, and a motion path's shape moved. An automatic first step has played on the first page, a
/// slide without clicks is one page, and a trigger's animation is not played: its shape, which
/// enters by it, isn't there. No page says how many clicks it has.
#[test]
fn steps_a_slide_is_a_page_for_each_click() {
    let path = exported("slides-steps", "steps.pptx", &steps());
    let (pages, said) = printed(&path, &["--steps-as-pages", "on"]);
    assert_eq!((pages.len(), said.as_str()), (6 + 2 + 1, ""));
    let shown = |page: &::image::RgbImage, rect| ink(page, rect) > 20;
    let first: Vec<[bool; 4]> =
        pages[..6].iter().map(|page| [shown(page, ALPHA), shown(page, BRAVO), shown(page, DELTA), shown(page, DELTA_MOVED)]).collect();
    assert_eq!(
        first,
        [
            [false, true, true, false],
            [true, true, true, false],
            [true, false, true, false],
            [true, false, true, false],
            [true, false, true, false],
            [true, false, false, true],
        ],
        "Alpha enters, Bravo leaves, Delta moves"
    );
    let charlie: Vec<f32> = pages[..6].iter().map(|page| ink_bottom(page, CHARLIE)).collect();
    assert!(charlie[0] == 0.0 && charlie[2] == 0.0, "no paragraph before their clicks: {charlie:?}");
    assert!(charlie[3] > CHARLIE[1] && charlie[4] > charlie[3] + 10.0 && charlie[5] == charlie[4], "a paragraph a click: {charlie:?}");
    assert!(!shown(&pages[6], FOXTROT) && shown(&pages[6], ECHO), "the automatic first step played, the click not yet");
    assert!(shown(&pages[7], FOXTROT) && shown(&pages[7], ECHO));
    assert!(!shown(&pages[8], GOLF), "a trigger's entrance not played");
    // At rest, as before: three pages, Golf there, and each slide's clicks said.
    let (rest, said) = printed(&path, &[]);
    assert!(rest.len() == 3 && shown(&rest[2], GOLF) && shown(&rest[0], ALPHA), "{said}");
    assert_eq!(
        said,
        "warning: page 1: 5 clicks of animation, --steps-as-pages shows each\nwarning: page 2: 1 click of animation, --steps-as-pages shows each\n"
    );
}

/// A presentation set to show without animation still has its steps with `on`; with `off`, it says
/// nothing of its clicks, as before.
#[test]
fn steps_a_show_without_animation_has_them_too() {
    let mut p = steps();
    p.show.without_animation = true;
    let path = exported("slides-steps-still", "still.pptx", &p);
    let (pages, said) = printed(&path, &["--steps-as-pages", "on"]);
    assert_eq!((pages.len(), said.as_str()), (9, ""));
    let (pages, said) = printed(&path, &[]);
    assert_eq!((pages.len(), said.as_str()), (3, ""));
}

/// A slide whose clicks don't fit in what is left of the cap on steps, 10,000 pages beyond one a
/// slide, gives one page at rest, and so does each slide after it, even one that would fit: each
/// says its clicks and the cap, and the first page where the steps stop. The count of pages and
/// `--pages` go by the pages as shown.
#[test]
fn steps_cap_a_slide_past_it_and_those_after_are_at_rest() {
    let mut p = presentation(&["One".into(), "Two".into(), "Three".into(), "Four".into()], 960.0, 540.0);
    for (slide, clicks) in [(0, 4_000), (1, 4_000), (2, 4_000), (3, 1)] {
        let shape = p.slides[slide].shapes[0].id;
        Arc::make_mut(&mut p.slides[slide]).animations = (0..clicks).map(|_| Animation { shape, ..Default::default() }).collect();
    }
    let path = exported("slides-steps-cap", "cap.pptx", &p);
    let pages = 4_001 + 4_001 + 1 + 1;
    let (shown, said) = printed(&path, &["--steps-as-pages", "on", "--pages", &format!("1,4001,4002,{},{pages}", pages - 1)]);
    assert_eq!(shown.len(), 5);
    assert_eq!(
        said,
        format!(
            "warning: page 1: steps shown up to slide 2 of 4\nwarning: page {}: 4000 clicks of animation, past the cap on steps\nwarning: page {pages}: 1 click of animation, past the cap on steps\n",
            pages - 1
        )
    );
    let out = view(&path, &["--protocol", "kitty", "--steps-as-pages", "on", "--pages", &(pages + 1).to_string()]);
    assert!(text(&out.stderr).contains(&format!("cap.pptx has {pages} pages")), "{}", text(&out.stderr));
}

/// In the pager, `a` turns the steps on and off: the status line names each page by its slide and
/// step, and the reader stays on the same slide, on its last step when they come, on the slide when
/// they go. A turn after the worker was killed once idle starts another, which reads the
/// presentation again by Spec-0019's path, to count the clicks. On a PowerPoint 97-2003 show, `a` says the format
/// doesn't have them.
#[test]
fn pager_steps_a_turns_them_and_keeps_the_slide() {
    use crate::view_pager::{Session, drawn, last_bar, pty_works};
    if !pty_works() {
        return;
    }
    let path = exported("slides-steps-pager", "steps.pptx", &steps());
    let mut view = Session::start(&path, &["--protocol", "kitty"], 120, 30);
    view.wait_until("the first slide", |t| drawn(t, "page 1/3"));
    let before = view.text().len();
    view.press("\x1b[C");
    view.wait_until("the second slide", |t| t.get(before..).is_some_and(|t| drawn(t, "page 2/3")));
    // The worker gone once idle, the turn's count of clicks starts another, which reads the
    // presentation again.
    let first = workers(&view);
    assert_eq!(first.len(), 1, "{first:?}");
    no_worker(&view, "the slide drawn");
    let before = view.text().len();
    view.press("a");
    view.wait_until("its last step", |t| t.get(before..).is_some_and(|t| drawn(t, "page 8/9 · slide 2, step 2 of 2")));
    let again = workers(&view);
    assert!(again.len() == 1 && again != first, "another worker: {first:?} then {again:?}");
    let before = view.text().len();
    view.press("\x1b[D");
    view.wait_until("its first step", |t| t.get(before..).is_some_and(|t| drawn(t, "page 7/9 · slide 2, step 1 of 2")));
    let before = view.text().len();
    view.press("G");
    view.wait_until("the last slide, a page", |t| t.get(before..).is_some_and(|t| drawn(t, "page 9/9 · slide 3")));
    let before = view.text().len();
    view.press("7g");
    view.wait_until("page 7", |t| t.get(before..).is_some_and(|t| drawn(t, "page 7/9 · slide 2, step 1 of 2")));
    let before = view.text().len();
    view.press("a");
    view.wait_until("the slide at rest", |t| t.get(before..).is_some_and(|t| drawn(t, "page 2/3") && !last_bar(t).contains("slide 2")));
    let before = view.text().len();
    view.press("a");
    view.wait_until("the steps again", |t| t.get(before..).is_some_and(|t| drawn(t, "page 8/9 · slide 2, step 2 of 2")));
    view.press("q");
    assert!(view.finish().success());
    let old = write(tmp("slides-steps-pager", "old.pps"), &old_talk());
    let mut view = Session::start(&old, &["--protocol", "kitty", "--pager"], 120, 30);
    view.wait_until("the slide", |t| drawn(t, "page 1/1"));
    let before = view.text().len();
    view.press("a");
    view.wait_until("said", |t| t.get(before..).is_some_and(|t| last_bar(t).contains("this format doesn't show animation steps (PowerPoint does)")));
    view.press("q");
    assert!(view.finish().success());
}

/// Where the boxes of [`zebra_steps`] are, in points: `Zebra` entering, leaving, a build whose second
/// paragraph is `Zebra`, and moving half the slide's width right, before and after.
const ENTERS: [f32; 4] = [40.0, 40.0, 340.0, 100.0];
const LEAVES: [f32; 4] = [40.0, 140.0, 340.0, 200.0];
const BUILT: [f32; 4] = [40.0, 240.0, 340.0, 360.0];
const MOVES: [f32; 4] = [40.0, 400.0, 340.0, 460.0];
const MOVED: [f32; 4] = [520.0, 400.0, 820.0, 460.0];

/// One slide of five clicks: `Zebra enters` on the first, `Zebra leaves` on the second, `Plain`
/// then `Zebra built` a paragraph a click on the third and the fourth, and `Zebra moves` half the
/// slide's width right on the fifth.
fn zebra_steps() -> Vec<u8> {
    let mut p = presentation(&[String::new()], 960.0, 540.0);
    let (enters, leaves, built, moves) = (
        boxed(&mut p, ENTERS, "Zebra enters"),
        boxed(&mut p, LEAVES, "Zebra leaves"),
        boxed(&mut p, BUILT, "Plain\nZebra built"),
        boxed(&mut p, MOVES, "Zebra moves"),
    );
    let animation = |shape: &Shape, class| Animation { shape: shape.id, class, ..Default::default() };
    let slide = Arc::make_mut(&mut p.slides[0]);
    slide.animations = vec![
        animation(&enters, AnimClass::Entrance),
        animation(&leaves, AnimClass::Exit),
        Animation { text_build: TextBuild::ByParagraph, ..animation(&built, AnimClass::Entrance) },
        Animation { effect: "customPath".into(), path: Some("M 0 0 L 0.5 0 E".into()), ..animation(&moves, AnimClass::Path) },
    ];
    slide.shapes = vec![enters, leaves, built, moves];
    deckcraft_pptx::export(&p).unwrap()
}

/// With steps as pages, `/` searches what each page draws: a word matches on each page that shows
/// it, not on a page before its entrance nor after its exit, nor in a paragraph a build hasn't shown
/// yet; 2, 3, 2, 2, 3 and 3 matches on the six pages. A word that a motion path moved is tinted
/// where it is drawn, and nowhere it was.
#[test]
fn pager_steps_search_finds_what_each_page_draws() {
    use crate::view_pager::{PLACED, Session, drawn, ids_after, last_bar, next_image, pngs, pty_works};
    if !pty_works() {
        return;
    }
    let path = write(tmp("slides-steps-search", "zebras.pptx"), &zebra_steps());
    let mut view = Session::start(&path, &["--protocol", "kitty", "--per-row", "1", "--steps-as-pages", "on"], 160, 60);
    view.wait_until("the first step", |t| drawn(t, "page 1/6 · slide 1, step 1 of 6"));
    view.press("/zebra\r");
    view.wait_until("every match counted", |t| last_bar(t).contains(" /zebra 1/15 "));
    // Each match in turn, page by page: as many on each page as it draws.
    let mut pages = Vec::new();
    for _ in 0..15 {
        let at = last_bar(&view.text());
        pages.push(at.split(" page ").nth(1).and_then(|rest| rest.split('/').next()).unwrap().to_owned());
        let before = view.text().len();
        view.press("n");
        view.wait_until("the next match", |t| t.get(before..).is_some_and(|t| last_bar(t) != at && last_bar(t).contains(" /zebra ")));
    }
    let counts: Vec<usize> = (1..=6).map(|page| pages.iter().filter(|at| **at == page.to_string()).count()).collect();
    assert_eq!(counts, [2, 3, 2, 2, 3, 3], "{pages:?}");
    view.press("\x7f");
    // The last page: Zebra moved is tinted where it is drawn.
    let before = view.text().len();
    view.press("G");
    view.wait_until("the last step", |t| t.get(before..).is_some_and(|t| drawn(t, "page 6/6 · slide 1, step 6 of 6")));
    let plain_id = ids_after(&view.text(), PLACED).last().copied().unwrap();
    let plain = pngs(&view.text()).into_iter().rfind(|(id, _)| *id == plain_id).unwrap().1;
    view.press("/moves\r");
    view.wait_until("the moved word, on each page", |t| {
        last_bar(t).contains(" /moves ") && last_bar(t).contains("/6 ") && last_bar(t).contains(" page 6/6 ")
    });
    let (_, tinted) = next_image(&view, "the slide tinted", plain_id);
    let scale = plain.width() as f32 / 960.0;
    let changed: Vec<(f32, f32)> = tinted
        .enumerate_pixels()
        .zip(plain.pixels())
        .filter(|((_, _, is), was)| is != was)
        .map(|((x, y, _), _)| (x as f32 / scale, y as f32 / scale))
        .collect();
    let within = |(x, y): (f32, f32), [left, top, right, bottom]: [f32; 4]| (left..right).contains(&x) && (top..bottom).contains(&y);
    assert!(changed.iter().filter(|at| within(**at, MOVED)).count() > 50, "no tint where the word is drawn");
    assert!(!changed.iter().any(|at| within(*at, MOVES)), "tinted where the word was");
    view.press("\x7fq");
    assert!(view.finish().success());
}

/// Three slides: the first with a shape whose action leads to the third slide, which enters on its
/// click, and a hyperlink on text to the next slide, which leaves on the same click; the second
/// plain; the third with a click of its own.
fn linked_steps() -> Vec<u8> {
    let mut p = presentation(&[String::new(), "Two".into(), "Three".into()], 960.0, 540.0);
    let third = p.slides[2].id;
    let go = Shape { click: Some(hyperlink(Action::Slide { slide: third })), ..boxed(&mut p, [40.0, 40.0, 340.0, 100.0], "Go") };
    let run = Run::with("Leaves", RunProps { link: Some(hyperlink(Action::NextSlide)), ..Default::default() });
    let body = TextBody { paragraphs: vec![Paragraph { runs: vec![run], ..Default::default() }], ..Default::default() };
    let leaves = Shape { text: Some(body), ..boxed(&mut p, [40.0, 200.0, 340.0, 260.0], "") };
    let animation = |shape: &Shape, class, start| Animation { shape: shape.id, class, start, ..Default::default() };
    let first = Arc::make_mut(&mut p.slides[0]);
    first.animations = vec![animation(&go, AnimClass::Entrance, AnimStart::OnClick), animation(&leaves, AnimClass::Exit, AnimStart::WithPrevious)];
    first.shapes = vec![go, leaves];
    let three = p.slides[2].shapes[0].clone();
    Arc::make_mut(&mut p.slides[2]).animations = vec![animation(&three, AnimClass::Emphasis, AnimStart::OnClick)];
    deckcraft_pptx::export(&p).unwrap()
}

/// With steps as pages, `f` labels only the links that a page draws: before the click, the text's
/// hyperlink and not the shape that hasn't entered; after it, the shape and not the text that left.
/// A link to a slide goes to the page of its first step.
#[test]
fn pager_steps_links_are_those_each_page_draws() {
    use crate::view_pager::{Session, drawn, letters, pty_works};
    if !pty_works() {
        return;
    }
    let path = write(tmp("slides-steps-links", "linked.pptx"), &linked_steps());
    let mut view = Session::start(&path, &["--protocol", "kitty", "--per-row", "1", "--steps-as-pages", "on"], 160, 60);
    view.wait_until("the first step", |t| drawn(t, "page 1/5 · slide 1, step 1 of 2"));
    let follow = |view: &mut Session, then: &dyn Fn(&str) -> bool, what: &str| {
        let before = view.text().len();
        view.press("f");
        view.wait_until("one label", |t| letters(&t[before..]).len() == 1);
        let before = view.text().len();
        view.press("s");
        view.wait_until(what, |t| t.get(before..).is_some_and(then));
    };
    follow(&mut view, &|t| drawn(t, "page 3/5 · slide 2"), "the next slide, by the text's link");
    let before = view.text().len();
    view.press("\x7f");
    view.wait_until("back", |t| t.get(before..).is_some_and(|t| drawn(t, "page 1/5 · slide 1, step 1 of 2")));
    let before = view.text().len();
    view.press("n");
    view.wait_until("after the click", |t| t.get(before..).is_some_and(|t| drawn(t, "page 2/5 · slide 1, step 2 of 2")));
    follow(&mut view, &|t| drawn(t, "page 4/5 · slide 3, step 1 of 2"), "the third slide's first step, by the shape's action");
    view.press("q");
    assert!(view.finish().success());
}

// Notes beside the slide (Spec-0020).

/// Where the notes' column of a slide of 960 × 540 points is on its page.
const COLUMN: [f32; 4] = [960.0 * (1.0 + GAP), 0.0, PAGE, 540.0];

/// The gap between a slide and its notes' column, a share of the slide's width: a 400th.
const GAP: f32 = 1.0 / 400.0;

/// A page with its notes, as wide again as its slide by this share: the gap and the column, half
/// of it. A slide of 960 points makes a page of 1,442.4, the gap from 960 to 962.4.
const NOTED: f32 = 1.5 + GAP;
const PAGE: f32 = 960.0 * NOTED;

/// Three slides of 960 × 540 points: the first with notes, `Speak of zebras` again and again, whose
/// first line runs the column's width; the second without; the third with notes longer than their
/// column.
fn noted() -> Presentation {
    let mut p = presentation(&["One".into(), "Two".into(), "Three".into()], 960.0, 540.0);
    let long: Vec<String> = (1..=80).map(|n| format!("Line {n} of the notes")).collect();
    for (slide, notes) in [(0, "Speak of zebras, ".repeat(12)), (2, long.join("\n"))] {
        let slide = Arc::make_mut(&mut p.slides[slide]);
        slide.notes = TextBody::from_text(&notes);
        slide.has_notes_slide = true;
    }
    p
}

/// With `--show-notes beside`, each page is its slide with a column on the right, half as wide,
/// white, its notes drawn in it, and a clear gap between the two, a 400th of the slide wide. The
/// column has a small gray title at its top right, `PRESENTATION NOTES`, on every page, laid over
/// the notes, which start at the column's top and show faintly through its backing: a slide without
/// notes has a column with the title alone, and notes taller than it are cut at its bottom, said.
/// Without it, the pages are the slides alone.
#[test]
fn notes_beside_a_slide_widen_its_page_and_are_drawn_in_their_column() {
    let path = exported("slides-notes", "noted.pptx", &noted());
    let (pages, said) = printed(&path, &["--show-notes", "beside"]);
    assert_eq!(said, "warning: page 3: notes cut short\n");
    let sizes: Vec<(u32, u32)> = pages.iter().map(|page| page.dimensions()).collect();
    assert!(pages.len() == 3 && shaped(&sizes, PAGE.into(), 540.0), "{sizes:?}");
    let column: Vec<usize> = pages.iter().map(|page| ink_on(page, PAGE, COLUMN)).collect();
    assert!(column[0] > 50 && column[1] == 0 && column[2] > column[0], "the notes' ink: {column:?}");
    assert!(ink_on(&pages[1], PAGE, [0.0, 0.0, 960.0, 540.0]) > 20, "the slide beside it");
    // The gap, clear from top to bottom, so the terminal's own colour shows; the slide and the
    // column on each side of it, not.
    let out = view(&path, &["--protocol", "kitty", "--show-notes", "beside"]);
    let page = ::image::load_from_memory(&images(&out.stdout)[1].png).unwrap().to_rgba8();
    let clear = |x: u32| (0..page.height()).all(|y| page.get_pixel(x, y).0[3] == 0);
    // Above the bottom row, which deckcraft covers in part where the slide's height rounds up.
    let opaque = |x: u32| (0..page.height() - 1).all(|y| page.get_pixel(x, y).0[3] > 240);
    let gap: Vec<u32> = (0..page.width()).filter(|x| clear(*x)).collect();
    let (first, last) = (gap[0], gap[gap.len() - 1]);
    let slide = page.width() as f32 * 960.0 / PAGE;
    assert!(last - first + 1 == gap.len() as u32 && (1..=4).contains(&gap.len()), "one gap, of a pixel or a few: {gap:?}");
    assert!((first as f32 - slide).abs() <= 1.0, "right after the slide, at {slide}: {gap:?}");
    assert!(opaque(first - 1) && opaque(last + 1), "the slide and the column beside it, opaque");
    let white = |page: &::image::RgbImage| {
        let x = page.width() * 3 / 4;
        (0..page.height()).all(|y| page.get_pixel(x, y).0 == [255, 255, 255])
    };
    assert!(white(&pages[1]), "an empty column is white");
    // The title, gray, at the top right of every column; nothing below it in an empty column.
    let drawn_on = |page: &::image::RgbImage, [left, top, right, bottom]: [f32; 4]| {
        let scale = page.width() as f32 / PAGE;
        page.enumerate_pixels()
            .filter(|(x, y, pixel)| {
                let (x, y) = (*x as f32 / scale, *y as f32 / scale);
                (left..right).contains(&x) && (top..bottom).contains(&y) && pixel.0 != [255, 255, 255]
            })
            .count()
    };
    let title = [PAGE - 160.0, 0.0, PAGE, 18.0];
    assert!(pages.iter().all(|page| drawn_on(page, title) > 20), "the title on every page");
    assert_eq!(drawn_on(&pages[1], [COLUMN[0], 18.0, PAGE, 540.0]), 0, "nothing under the title of an empty column");
    // The notes start at the column's top, under the title, not below it.
    let notes = [COLUMN[0], 0.0, PAGE - 160.0, 540.0];
    let top = (0..540).find(|y| ink_on(&pages[0], PAGE, [notes[0], *y as f32, notes[2], *y as f32 + 1.0]) > 0);
    assert!(top.is_some_and(|top| top < 12), "the notes' first ink at {top:?} points down");
    // Under the title's backing, the notes' first line shows faintly: darker there than in an
    // empty column, where the title is alone, and lighter than where the line has no backing.
    let darkness = |page: &::image::RgbImage, [left, top, right, bottom]: [f32; 4]| {
        let scale = page.width() as f32 / PAGE;
        page.enumerate_pixels()
            .filter(|(x, y, _)| (left..right).contains(&(*x as f32 / scale)) && (top..bottom).contains(&(*y as f32 / scale)))
            .map(|(_, _, pixel)| u64::from(255 - pixel.0.iter().min().copied().unwrap_or(255)))
            .sum::<u64>()
    };
    // Within the title's backing, which reaches some 99 points in, over the end of the notes' first
    // line, some 57 points in.
    let (backed, bare) = ([PAGE - 92.0, 2.0, PAGE - 62.0, 12.0], [COLUMN[0] + 60.0, 2.0, COLUMN[0] + 90.0, 12.0]);
    let (under, alone, open) = (darkness(&pages[0], backed), darkness(&pages[1], backed), darkness(&pages[0], bare));
    assert!(under > alone + 100 && under - alone < open, "the notes faint under the title: {under}, {alone} with the title alone, {open} unbacked");
    let (pages, said) = printed(&path, &[]);
    let sizes: Vec<(u32, u32)> = pages.iter().map(|page| page.dimensions()).collect();
    assert!(said.is_empty() && shaped(&sizes, 960.0, 540.0), "{said} {sizes:?}");
}

/// A PowerPoint 97-2003 presentation's notes, `Say hello` and `Then wave` (deckcraft's builders put
/// them in `old-talk.pps`), drawn in the column and found by `/`; `a` says that the format doesn't
/// show animation steps.
#[test]
fn notes_ppt_are_drawn_and_searched() {
    use crate::view_pager::{Session, drawn, last_bar, pty_works};
    let path = write(tmp("slides-notes-ppt", "noted-talk.ppt"), &old_talk());
    let (pages, said) = printed(&path, &["--show-notes", "beside"]);
    assert!(said.is_empty() && pages.len() == 1, "{said}");
    let (bare, _) = printed(&path, &[]);
    let ratio = pages[0].width() as f32 / bare[0].width() as f32 * bare[0].height() as f32 / pages[0].height() as f32;
    assert!((ratio - NOTED).abs() < 0.01, "a gap and a column half as wide: {ratio}");
    let wide = NOTED * bare[0].width() as f32 * 540.0 / bare[0].height() as f32;
    let column = wide / NOTED * (1.0 + GAP);
    assert!(ink_on(&pages[0], wide, [column, 0.0, wide, 540.0]) > 50, "the notes in their column");
    if !pty_works() {
        return;
    }
    let mut view = Session::start(&path, &["--protocol", "kitty", "--pager", "--show-notes", "beside"], 160, 60);
    view.wait_until("the slide", |t| drawn(t, "page 1/1"));
    view.press("/wave\r");
    view.wait_until("found in the notes", |t| last_bar(t).contains(" /wave 1/1 "));
    let before = view.text().len();
    view.press("\x7fa");
    view.wait_until("said", |t| t.get(before..).is_some_and(|t| last_bar(t).contains("this format doesn't show animation steps (PowerPoint does)")));
    view.press("q");
    assert!(view.finish().success());
}

/// In the pager, `m` puts the notes beside the slide and takes them away on the same page, its
/// width as wide again by half and a gap; `/` finds a word of the notes after the slide's words, tinted in
/// the column; and with the steps on, on each page of the slide.
#[test]
fn pager_notes_m_keeps_the_page_and_slash_finds_the_notes_after_the_slide() {
    use crate::view_pager::{Session, drawn, last_bar, pngs, pty_works};
    if !pty_works() {
        return;
    }
    let mut p = presentation(&["Opening".into(), "Zebra slide".into()], 960.0, 540.0);
    let shape = p.slides[1].shapes[0].id;
    let second = Arc::make_mut(&mut p.slides[1]);
    second.notes = TextBody::from_text("Zebra notes");
    second.has_notes_slide = true;
    second.animations = vec![Animation { shape, ..Default::default() }];
    let path = exported("slides-notes-pager", "noted.pptx", &p);
    let mut view = Session::start(&path, &["--protocol", "kitty", "--per-row", "1"], 160, 60);
    view.wait_until("the first slide", |t| drawn(t, "page 1/2"));
    let before = view.text().len();
    view.press("\x1b[C");
    view.wait_until("the second slide", |t| t.get(before..).is_some_and(|t| drawn(t, "page 2/2")));
    let shape_of = |t: &str| pngs(t).last().map(|(_, page)| page.width() as f32 / page.height() as f32).unwrap();
    let alone = shape_of(&view.text());
    let before = view.text().len();
    view.press("m");
    let wider = |t: &str| pngs(t).iter().any(|(_, page)| (page.width() as f32 / page.height() as f32 / alone - NOTED).abs() < 0.01);
    view.wait_until("the notes beside, the page as wide again by half", |t| t.get(before..).is_some_and(|t| drawn(t, "page 2/2") && wider(t)));
    view.press("/zebra\r");
    view.wait_until("the slide's word first", |t| last_bar(t).contains(" /zebra 1/2 ") && last_bar(t).contains(" page 2/2 "));
    let before = view.text().len();
    view.press("n");
    view.wait_until("the notes' word", |t| t.get(before..).is_some_and(|t| last_bar(t).contains(" /zebra 2/2 ")));
    let before = view.text().len();
    view.press("\x7fa");
    view.wait_until("the steps", |t| t.get(before..).is_some_and(|t| drawn(t, "page 3/3 · slide 2, step 2 of 2")));
    view.press("/zebra\r");
    view.wait_until("the notes on each page of the slide", |t| last_bar(t).contains("/3 ") && last_bar(t).contains(" /zebra "));
    let before = view.text().len();
    view.press("\x7fm");
    view.wait_until("the notes gone, the page kept", |t| t.get(before..).is_some_and(|t| drawn(t, "page 3/3 · slide 2, step 2 of 2")));
    view.press("q");
    assert!(view.finish().success());
}

/// `a`, then `m`, then `a` again, on a slide with 2 clicks and notes: the page as wide again by
/// half with the notes, named `slide 1, step 3 of 3` with the steps and `slide 1` without, the same
/// slide each time.
#[test]
fn pager_steps_and_notes_turn_together_on_the_same_slide() {
    use crate::view_pager::{Session, drawn, last_bar, pngs, pty_works};
    if !pty_works() {
        return;
    }
    let mut p = presentation(&["Clicked".into(), "Next".into()], 960.0, 540.0);
    let shape = p.slides[0].shapes[0].id;
    let first = Arc::make_mut(&mut p.slides[0]);
    first.notes = TextBody::from_text("Notes of the first slide");
    first.has_notes_slide = true;
    first.animations = vec![
        Animation { shape, ..Default::default() },
        Animation { shape, class: AnimClass::Emphasis, effect: "pulse".into(), ..Default::default() },
    ];
    let path = exported("slides-steps-notes", "both.pptx", &p);
    let mut view = Session::start(&path, &["--protocol", "kitty", "--per-row", "1"], 160, 60);
    view.wait_until("the first slide", |t| drawn(t, "page 1/2"));
    let shape_of = |t: &str| pngs(t).last().map(|(_, page)| page.width() as f32 / page.height() as f32).unwrap();
    let alone = shape_of(&view.text());
    let before = view.text().len();
    view.press("a");
    view.wait_until("its last step", |t| t.get(before..).is_some_and(|t| drawn(t, "page 3/4 · slide 1, step 3 of 3")));
    let before = view.text().len();
    view.press("m");
    let wider = |t: &str| pngs(t).iter().any(|(_, page)| (page.width() as f32 / page.height() as f32 / alone - NOTED).abs() < 0.01);
    view.wait_until("the notes beside, the page as wide again by half", |t| {
        t.get(before..).is_some_and(|t| drawn(t, "page 3/4 · slide 1, step 3 of 3") && wider(t))
    });
    let before = view.text().len();
    view.press("a");
    view.wait_until("the slide at rest", |t| t.get(before..).is_some_and(|t| drawn(t, "page 1/2") && !last_bar(t).contains("slide 1")));
    view.press("q");
    assert!(view.finish().success());
}

// Review fixes (Spec-0020).

/// A presentation's steps lay it out again at a value, never for the window: `--per-row width`
/// shows a page as wide as the window, with the steps on or off, and `a` keeps that zoom.
#[test]
fn pager_steps_keep_a_zoom_to_the_windows_width() {
    use crate::view_pager::{Session, drawn, last_bar, pty_works};
    if !pty_works() {
        return;
    }
    let path = exported("slides-steps-width", "steps.pptx", &steps());
    let mut view = Session::start(&path, &["--protocol", "kitty", "--per-row", "width"], 160, 40);
    view.wait_until("the first slide, as wide as the window", |t| drawn(t, "page 1/3") && last_bar(t).contains(" · width · "));
    let before = view.text().len();
    view.press("a");
    view.wait_until("its steps, still as wide", |t| {
        t.get(before..).is_some_and(|t| drawn(t, "page 6/9 · slide 1, step 6 of 6") && last_bar(t).contains(" · width · "))
    });
    view.press("q");
    assert!(view.finish().success());
}

/// A presentation gone into from a list, with its steps on, starts on its first page, as one opened
/// by itself does: it is opened, not turned.
#[test]
fn pager_steps_a_presentation_gone_into_from_a_list_starts_on_its_first_page() {
    use crate::view_pager::{Session, drawn, pty_works};
    if !pty_works() {
        return;
    }
    let dir = tmp("slides-steps-list", "shelf");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.pptx"), deckcraft_pptx::export(&steps()).unwrap()).unwrap();
    std::fs::write(dir.join("b.pptx"), deck(1, 960.0, 540.0)).unwrap();
    let mut view = Session::start(&dir, &["--protocol", "kitty", "--steps-as-pages", "on"], 160, 40);
    view.wait_until("the list", |t| drawn(t, "1/2"));
    let before = view.text().len();
    view.press("\r");
    view.wait_until("its first page", |t| t.get(before..).is_some_and(|t| drawn(t, "page 1/9 · slide 1, step 1 of 6")));
    view.press("q");
    assert!(view.finish().success());
}

/// In a list, a presentation through a pipe is a tile of its first slide at rest, whatever the
/// steps: `Alpha`, which enters on the first click, is there.
#[test]
fn steps_a_piped_presentation_in_a_list_is_a_tile_at_rest() {
    let other = write(tmp("slides-steps-piped", "other.pptx"), &deck(1, 960.0, 540.0));
    let mut child = piped().args([other.to_str().unwrap(), "--steps-as-pages", "on"]).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let bytes = deckcraft_pptx::export(&steps()).unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(&bytes));
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let tiles = images(&out.stdout);
    assert_eq!(tiles.len(), 2, "{}", text(&out.stderr));
    let first = ::image::load_from_memory(&tiles[0].png).unwrap().to_rgb8();
    assert!(ink(&first, ALPHA) > 5, "the slide at rest, Alpha there");
}
