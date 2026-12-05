//! What a presentation costs deckcraft at clv's pin: time, and heap as the allocator counts it. For
//! ADR-0047.
//!
//! `measure read [--slides N] [--width W] [--stack MIB] <file>…` reads each presentation as clv's
//! backend does (a `.pptx` and its group through `deckcraft_pptx::import_report`, a compound file
//! through `deckcraft_ppt::import_checked`), then for each of its first `N` slides (all, by
//! default): draws it at rest `W` pixels wide (1440 by default), places its text and links, and
//! counts its animation's clicks. It prints a line a file: its size, its slides, and for each part
//! the time and the most heap held over what was held before it (and for the read, what the
//! presentation holds once its file's bytes are let go), the slowest slide's for the
//! slides; then the time that placing every slide took, counting every slide's clicks (what the
//! worker's `STEPS_OF` answers, Spec-0020), the slide with the most clicks drawn at its last step
//! as the worker draws a page of steps, and the first slide's pixels that aren't white. The work
//! runs on a thread with a stack of `MIB` MiB (2 by default: a thread's own in Rust), so a
//! recursion that overflows it aborts the run.
//!
//! `measure gen <kind> <n> <out.pptx>` writes a hostile presentation, synthetic: `slides` (`n`
//! slides, a text box each), `refs` (one slide of 200 shapes, listed `n` times), `bomb` (a slide
//! padded with `n` MiB of spaces, which deflate to almost nothing), `nested` (groups nested `n`
//! deep), `deep` (`n` unknown elements nested in a shape), `picture` (a picture `n` pixels square,
//! of one colour), `pictures` (8 of them, each of its own colour), `shapes` (`n` shapes with text
//! on a slide), `text` (one paragraph of `n` KiB of words), `anims` (`n` animations that each wait
//! for a click), `clicks` (`n` slides, each a shape with 1,000 animations that each wait for a
//! click), `cut` (a slide's XML cut short, `n` ignored), `unclosed` (a slide whose
//! elements never close, `n` of them), `bombs` (`n` slides, each padded with 90 MiB of spaces)
//! `crowded` (`n` slides of 20,000 shapes with text each), `empty` (`n` shapes on a slide, each
//! an empty element), `path` (a shape of `n` points), `blur` (`n` shapes, each with a glow, a
//! shadow and a soft edge of the widest radius), `table` (`n` × `n` cells) and `autofit` (`n` KiB
//! of words in a text box that shrinks its text to fit) and `media` (`n` MiB of a clip that
//! doesn't compress, stored).

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::{Cursor, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use deckcraft_model::{AnimClass, AnimStart, Animation};
use deckcraft_model::text::TextBody;
use deckcraft_model::{LayoutType, Shape, ShapeId, ShapeKind, Xfrm, defaults};
use deckcraft_render::{ParaState, RenderOpts, ShapeState};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// The system's allocator, counting what is held and the most that was.
struct Counted;

static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let now = NOW.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(now, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        NOW.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if new_size >= layout.size() {
            let now = NOW.fetch_add(new_size - layout.size(), Ordering::Relaxed) + new_size - layout.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        } else {
            NOW.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static HEAP: Counted = Counted;

/// `work` timed, with the most heap it held over what was held before it: its result, its
/// milliseconds and its MiB.
fn measured<T>(work: impl FnOnce() -> T) -> (T, f64, f64) {
    let before = NOW.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let start = Instant::now();
    let out = work();
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(before);
    (out, ms, peak as f64 / (1 << 20) as f64)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("read") => read(&args[1..]),
        Some("gen") if args.len() == 4 => {
            let n: usize = args[2].parse().expect("n");
            let bytes = generated(&args[1], n);
            std::fs::write(&args[3], &bytes).expect("write");
            println!("{}: {} bytes", args[3], bytes.len());
        }
        _ => eprintln!("measure read [--slides N] [--width W] [--stack MIB] <file>… | measure gen <kind> <n> <out.pptx>"),
    }
}

/// `measure read`'s options and files.
fn read(args: &[String]) {
    let (mut slides, mut width, mut stack, mut files) = (usize::MAX, 1440.0, 2usize, Vec::new());
    let mut at = args.iter();
    while let Some(arg) = at.next() {
        match arg.as_str() {
            "--slides" => slides = at.next().and_then(|n| n.parse().ok()).expect("--slides N"),
            "--width" => width = at.next().and_then(|n| n.parse().ok()).expect("--width W"),
            "--stack" => stack = at.next().and_then(|n| n.parse().ok()).expect("--stack MIB"),
            file => files.push(file.to_owned()),
        }
    }
    // The fonts, found and read once for the process, as clv's would be: a blank slide drawn.
    let fonts = std::thread::Builder::new()
        .stack_size(stack << 20)
        .spawn(|| {
            let blank = defaults::new_presentation(None);
            measured(|| deckcraft_render::render_slide(&blank, 0, &RenderOpts { scale: 1.0, ..Default::default() }))
        })
        .expect("thread")
        .join()
        .expect("the fonts");
    println!("fonts: first slide drawn in {:.0} ms, {:.1} MiB", fonts.1, fonts.2);
    for file in files {
        let line = std::thread::Builder::new()
            .stack_size(stack << 20)
            .spawn(move || one(&file, slides, width))
            .expect("thread")
            .join()
            .unwrap_or_else(|_| "panicked".into());
        println!("{line}");
    }
}

/// One presentation read, and its first `slides` slides drawn `width` pixels wide, placed and
/// counted: its line.
fn one(file: &str, slides: usize, width: f64) -> String {
    let start = NOW.load(Ordering::Relaxed);
    let bytes = std::fs::read(file).expect("read");
    let name = std::path::Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let compound = bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    let (read, read_ms, read_mib) = measured(|| match compound {
        true => deckcraft_ppt::import_checked(&bytes).map(|(p, lost)| (p, lost.len(), 0)).map_err(|e| e.to_string()),
        false => deckcraft_pptx::import_report(&bytes).map(|(p, lost, said)| (p, lost.len(), said.len())).map_err(|e| e.to_string()),
    });
    let head = format!("{name}: {} KiB", bytes.len() >> 10);
    let (pres, lost, said) = match read {
        Ok(read) => read,
        Err(e) => return format!("{head}, refused in {read_ms:.0} ms, {read_mib:.1} MiB: {e}"),
    };
    drop(bytes);
    let held = NOW.load(Ordering::Relaxed).saturating_sub(start) as f64 / (1 << 20) as f64;
    let pres = Arc::new(pres);
    let count = pres.slides.len();
    let scale = width / pres.slide_size.width.max(1.0);
    let opts = RenderOpts { scale, ..Default::default() };
    let panics = deckcraft_render::panics_caught();
    let (mut render, mut place, mut anim) = ((0.0f64, 0.0f64, 0usize), (0.0f64, 0.0f64, 0usize), (0.0f64, 0.0f64, 0usize));
    let (mut texts, mut links, mut clicks) = (0usize, 0usize, 0usize);
    // The slide with the most clicks, and how many: the first such.
    let mut most = (0usize, 0usize);
    // Every slide placed and its clicks counted, one after another, as a count of the search's
    // chunks and the page warnings would have them.
    let (mut placing, mut counting) = (0.0f64, 0.0f64);
    // The first slide's ink: its pixels that aren't white, which shows whether its text was drawn
    // where no font of the system's is found.
    let mut ink = 0usize;
    let worst = |part: &mut (f64, f64, usize), ms: f64, mib: f64, i: usize| {
        if ms > part.0 {
            (part.0, part.2) = (ms, i);
        }
        part.1 = part.1.max(mib);
    };
    for i in 0..count.min(slides) {
        let (image, ms, mib) = measured(|| deckcraft_render::render_slide(&pres, i, &opts));
        worst(&mut render, ms, mib, i);
        if i == 0 {
            ink = image.pixels.chunks_exact(4).filter(|p| p[..3] != [255, 255, 255]).count();
        }
        drop(image);
        let (placed, ms, mib) = measured(|| deckcraft_render::place_slide_with(&pres, i, &opts));
        worst(&mut place, ms, mib, i);
        placing += ms;
        texts += placed.texts.iter().map(|t| t.body.paragraphs.len()).sum::<usize>();
        links += placed.links.len();
        drop(placed);
        let (n, ms, mib) = measured(|| {
            let timeline = deckcraft_anim::ShowState::timeline(&pres, i);
            (0..timeline.steps()).filter(|s| !timeline.step_is_auto(*s)).count()
        });
        worst(&mut anim, ms, mib, i);
        counting += ms;
        clicks += n;
        if n > most.1 {
            most = (i, n);
        }
    }
    // The slide with the most clicks, drawn at its last step: its timeline made, and every shape's
    // state asked of it, as the worker draws a page of steps.
    let most = most.0;
    let (_, stepped_ms, stepped_mib) = measured(|| {
        let timeline = deckcraft_anim::ShowState::timeline(&pres, most);
        let step = timeline.steps();
        let state = |id: ShapeId| shape_state(&timeline, id, step);
        deckcraft_render::render_slide(&pres, most, &RenderOpts { scale, state: Some(&state), ..Default::default() })
    });
    let panics = deckcraft_render::panics_caught() - panics;
    format!(
        "{head}, {count} slides ({lost} lost, {said} warnings), {:.0} × {:.0} pt; read {read_ms:.0} ms {read_mib:.1} MiB, held {held:.1} MiB; \
         render {:.0} ms (slide {}) {:.1} MiB; place {:.1} ms (slide {}) {:.1} MiB, {texts} paragraphs, {links} links; \
         animations {:.2} ms {:.1} MiB, {clicks} clicks; {panics} panics; all placed in {placing:.0} ms, all counted in {counting:.1} ms; \
         slide {} at its last step drawn in {stepped_ms:.0} ms {stepped_mib:.1} MiB; ink {ink} pixels",
        pres.slide_size.width, pres.slide_size.height, render.0, render.2 + 1, render.1, place.0, place.2 + 1, place.1, anim.0, anim.1, most + 1
    )
}

/// The state the renderer draws shape `id` in, `step` main steps of `timeline` played: as clv's
/// backend maps it (`shape_state` in `src/source/deckcraft.rs`).
fn shape_state(timeline: &deckcraft_anim::Timeline, id: ShapeId, step: usize) -> ShapeState {
    let a = timeline.state(id, None, step, 0.0);
    let mut state = ShapeState { visible: a.visible, opacity: a.opacity, scale: (a.scale_x, a.scale_y), rotate: a.rotate, clip: a.clip, tint: a.tint, ..ShapeState::default() };
    (state.offset.x, state.offset.y) = (a.offset_x, a.offset_y);
    state.paras = timeline
        .paragraph_targets(id)
        .into_iter()
        .map(|para| {
            let a = timeline.state(id, Some(para), step, 0.0);
            let mut p = ParaState { visible: a.visible, opacity: a.opacity, ..ParaState::default() };
            (p.offset.x, p.offset.y) = (a.offset_x, a.offset_y);
            (para, p)
        })
        .collect();
    state
}

/// The namespaces of a slide's XML.
const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

/// A slide whose shape tree holds `shapes`, as XML.
fn slide_xml(shapes: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sld {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{shapes}</p:spTree></p:cSld></p:sld>"#
    )
}

/// A text box `id` at `x`, `y` (EMU), 4 × 1 inch, reading `text`.
fn text_box(id: usize, x: u64, y: u64, text: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="T{id}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="3657600" cy="914400"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr wrap="square"/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" sz="1800"/><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"#
    )
}

/// A presentation of one blank 16:9 slide, written by deckcraft, with `slide` as its first slide's XML
/// instead, `rels` among that slide's relationships, `files` added, and its presentation's slide
/// list rewritten by `list` if given.
fn patched(slide: &str, rels: &str, files: &[(&str, Vec<u8>)], list: Option<usize>) -> Vec<u8> {
    let mut p = defaults::new_presentation(None);
    p.slides.clear();
    let blank = defaults::layout_of_kind(&p, LayoutType::Blank).expect("a blank layout");
    let s = defaults::new_slide(&mut p, blank).expect("a slide");
    p.slides.push(Arc::new(s));
    let base = deckcraft_pptx::export(&p).expect("export");
    let mut zip = ZipArchive::new(Cursor::new(base)).expect("zip");
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).large_file(true);
    let names: Vec<String> = zip.file_names().map(|n| n.map(|n| n.into_owned())).collect::<Result<_, _>>().expect("names");
    assert!(names.iter().any(|n| n == "ppt/slides/slide1.xml"), "{names:?}");
    for name in &names {
        let mut data = Vec::new();
        zip.by_name(name).expect("part").read_to_end(&mut data).expect("read");
        let data = match name.as_str() {
            "ppt/slides/slide1.xml" => slide.as_bytes().to_vec(),
            "ppt/slides/_rels/slide1.xml.rels" => String::from_utf8(data).expect("utf-8").replace("</Relationships>", &format!("{rels}</Relationships>")).into_bytes(),
            "[Content_Types].xml" => String::from_utf8(data).expect("utf-8").replace("<Default ", r#"<Default Extension="png" ContentType="image/png"/><Default "#).into_bytes(),
            "ppt/presentation.xml" if list.is_some() => listed(&String::from_utf8(data).expect("utf-8"), list.unwrap_or(0)),
            "ppt/_rels/presentation.xml.rels" if list.is_some() => {
                let slides: String = (0..list.unwrap_or(0))
                    .map(|i| format!(r#"<Relationship Id="rIdS{i}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/>"#))
                    .collect();
                String::from_utf8(data).expect("utf-8").replace("</Relationships>", &format!("{slides}</Relationships>")).into_bytes()
            }
            _ => data,
        };
        out.start_file(name.as_str(), deflated).expect("start");
        out.write_all(&data).expect("write");
    }
    for (name, data) in files {
        out.start_file(*name, SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).large_file(true)).expect("start");
        out.write_all(data).expect("write");
    }
    out.finish().expect("finish").into_inner()
}

/// Whether the part `name` is a slide's XML.
fn slide_part(name: &str) -> bool {
    name.starts_with("ppt/slides/slide") && name.ends_with(".xml")
}

/// The presentation `pptx`, each XML part that `change` gives new text for written with it.
fn rewritten(pptx: &[u8], change: impl Fn(&str, &str) -> Option<String>) -> Vec<u8> {
    let mut zip = ZipArchive::new(Cursor::new(pptx)).expect("zip");
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).large_file(true);
    let names: Vec<String> = zip.file_names().map(|n| n.map(|n| n.into_owned())).collect::<Result<_, _>>().expect("names");
    for name in &names {
        let mut data = Vec::new();
        zip.by_name(name).expect("part").read_to_end(&mut data).expect("read");
        let data = match std::str::from_utf8(&data).ok().and_then(|xml| change(name, xml)) {
            Some(xml) => xml.into_bytes(),
            None => data,
        };
        out.start_file(name.as_str(), deflated).expect("start");
        out.write_all(&data).expect("write");
    }
    out.finish().expect("finish").into_inner()
}

/// `presentation`, its slide list made of `n` entries, each its own relationship to the first slide.
fn listed(presentation: &str, n: usize) -> Vec<u8> {
    let start = presentation.find("<p:sldIdLst>").expect("a slide list");
    let end = presentation.find("</p:sldIdLst>").expect("its end") + "</p:sldIdLst>".len();
    let ids: String = (0..n).map(|i| format!(r#"<p:sldId id="{}" r:id="rIdS{i}"/>"#, 256 + i)).collect();
    format!("{}<p:sldIdLst>{ids}</p:sldIdLst>{}", &presentation[..start], &presentation[end..]).into_bytes()
}

/// A PNG `side` pixels square, of one colour, written a row at a time.
fn square(side: u32, colour: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, side, side);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_compression(png::Compression::High);
    let mut writer = encoder.write_header().expect("header");
    let mut stream = writer.stream_writer().expect("stream");
    let row: Vec<u8> = (0..side).flat_map(|_| colour).collect();
    for _ in 0..side {
        stream.write_all(&row).expect("row");
    }
    stream.finish().expect("finish");
    drop(writer);
    out
}

/// A picture shape `id` of the picture related as `rel`, `x` EMU from the left.
fn picture(id: usize, rel: &str, x: u64) -> String {
    format!(
        r#"<p:pic><p:nvPicPr><p:cNvPr id="{id}" name="P{id}"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="{rel}"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm><a:off x="{x}" y="0"/><a:ext cx="1143000" cy="1143000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic>"#
    )
}

/// The hostile presentation `kind`, of size `n`.
fn generated(kind: &str, n: usize) -> Vec<u8> {
    match kind {
        "slides" => {
            let mut p = defaults::new_presentation(None);
            p.slides.clear();
            let blank = defaults::layout_of_kind(&p, LayoutType::Blank).expect("a blank layout");
            for i in 0..n {
                let mut s = defaults::new_slide(&mut p, blank).expect("a slide");
                let id = ShapeId(p.alloc_id().expect("an id"));
                s.shapes.push(Shape {
                    id,
                    xfrm: Some(Xfrm { x: 72.0, y: 72.0, w: 400.0, h: 72.0, ..Default::default() }),
                    text: Some(TextBody::from_text(&format!("Slide {}", i + 1))),
                    text_box: true,
                    ..Default::default()
                });
                p.slides.push(Arc::new(s));
            }
            deckcraft_pptx::export(&p).expect("export")
        }
        "anims" => {
            let mut p = defaults::new_presentation(None);
            p.slides.clear();
            let blank = defaults::layout_of_kind(&p, LayoutType::Blank).expect("a blank layout");
            let mut s = defaults::new_slide(&mut p, blank).expect("a slide");
            let id = ShapeId(p.alloc_id().expect("an id"));
            s.shapes.push(Shape {
                id,
                xfrm: Some(Xfrm { x: 72.0, y: 72.0, w: 400.0, h: 72.0, ..Default::default() }),
                text: Some(TextBody::from_text("Animated")),
                kind: ShapeKind::Shape,
                ..Default::default()
            });
            for _ in 0..n {
                s.animations.push(Animation { shape: id, class: AnimClass::Emphasis, effect: "pulse".into(), start: AnimStart::OnClick, ..Default::default() });
            }
            p.slides.push(Arc::new(s));
            deckcraft_pptx::export(&p).expect("export")
        }
        "clicks" => {
            let mut p = defaults::new_presentation(None);
            p.slides.clear();
            let blank = defaults::layout_of_kind(&p, LayoutType::Blank).expect("a blank layout");
            for i in 0..n {
                let mut s = defaults::new_slide(&mut p, blank).expect("a slide");
                let id = ShapeId(p.alloc_id().expect("an id"));
                s.shapes.push(Shape {
                    id,
                    xfrm: Some(Xfrm { x: 72.0, y: 72.0, w: 400.0, h: 72.0, ..Default::default() }),
                    text: Some(TextBody::from_text(&format!("Slide {}", i + 1))),
                    kind: ShapeKind::Shape,
                    ..Default::default()
                });
                for _ in 0..1_000 {
                    s.animations.push(Animation { shape: id, class: AnimClass::Emphasis, effect: "pulse".into(), start: AnimStart::OnClick, ..Default::default() });
                }
                p.slides.push(Arc::new(s));
            }
            deckcraft_pptx::export(&p).expect("export")
        }
        "refs" => {
            let shapes: String = (0..200).map(|i| text_box(i + 2, (i as u64 % 20) * 400_000, (i as u64 / 20) * 400_000, "Listed again")).collect();
            patched(&slide_xml(&shapes), "", &[], Some(n))
        }
        "bomb" => {
            let pad = " ".repeat(n << 20);
            patched(&slide_xml(&format!("{pad}{}", text_box(2, 914_400, 914_400, "Padded"))), "", &[], None)
        }
        "nested" => {
            let open = |i: usize| {
                format!(
                    r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="{}" name="G{i}"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="9144000" cy="5143500"/><a:chOff x="0" y="0"/><a:chExt cx="9144000" cy="5143500"/></a:xfrm></p:grpSpPr>"#,
                    i + 10
                )
            };
            let groups: String = (0..n).map(open).collect();
            patched(&slide_xml(&format!("{groups}{}{}", text_box(2, 914_400, 914_400, "Deep"), "</p:grpSp>".repeat(n))), "", &[], None)
        }
        "deep" => {
            let shape = text_box(2, 914_400, 914_400, "Deep").replace("</p:spPr>", &format!("{}{}</p:spPr>", "<a:extLst><a:ext uri=\"x\">".repeat(n), "</a:ext></a:extLst>".repeat(n)));
            patched(&slide_xml(&shape), "", &[], None)
        }
        "picture" | "pictures" => {
            let count = if kind == "picture" { 1 } else { 8 };
            let side = u32::try_from(n).expect("side");
            let files: Vec<(String, Vec<u8>)> = (0..count).map(|i| (format!("ppt/media/big{i}.png"), square(side, [i as u8 * 30, 120, 200]))).collect();
            let rels: String = (0..count)
                .map(|i| format!(r#"<Relationship Id="rIdBig{i}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/big{i}.png"/>"#))
                .collect();
            let shapes: String = (0..count).map(|i| picture(i + 2, &format!("rIdBig{i}"), i as u64 * 1_143_000)).collect();
            let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(name, data)| (name.as_str(), data.clone())).collect();
            patched(&slide_xml(&shapes), &rels, &files, None)
        }
        "shapes" => {
            let shapes: String = (0..n).map(|i| text_box(i + 2, (i as u64 % 40) * 200_000, (i as u64 / 40 % 25) * 200_000, "Shape")).collect();
            patched(&slide_xml(&shapes), "", &[], None)
        }
        "text" => {
            let words = "lorem ipsum dolor sit amet consectetur ".repeat((n << 10) / 39 + 1);
            patched(&slide_xml(&text_box(2, 914_400, 914_400, &words)), "", &[], None)
        }
        "cut" => {
            let shapes: String = (0..20).map(|i| text_box(i + 2, (i as u64 % 5) * 1_000_000, (i as u64 / 5) * 1_000_000, "Cut")).collect();
            let whole = slide_xml(&shapes);
            patched(&whole[..whole.len() / 2], "", &[], None)
        }
        "unclosed" => patched(&slide_xml(&"<p:sp><p:nvSpPr>".repeat(n)), "", &[], None),
        "empty" => patched(&slide_xml(&"<p:sp/>".repeat(n)), "", &[], None),
        "path" => {
            let points: String = (0..n).map(|i| format!(r#"<a:lnTo><a:pt x="{}" y="{}"/></a:lnTo>"#, (i * 7919) % 100_000, (i * 104_729) % 100_000)).collect();
            let shape = format!(
                r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="Path"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="914400" y="914400"/><a:ext cx="6400800" cy="3657600"/></a:xfrm><a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="0" t="0" r="r" b="b"/><a:pathLst><a:path w="100000" h="100000"><a:moveTo><a:pt x="0" y="0"/></a:moveTo>{points}<a:close/></a:path></a:pathLst></a:custGeom><a:solidFill><a:srgbClr val="3366CC"/></a:solidFill><a:ln w="12700"><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:ln></p:spPr></p:sp>"#
            );
            patched(&slide_xml(&shape), "", &[], None)
        }
        "blur" => {
            let shapes: String = (0..n)
                .map(|i| {
                    text_box(i + 2, (i as u64 % 10) * 900_000, (i as u64 / 10 % 5) * 1_000_000, "Blurred").replace(
                        "</a:prstGeom>",
                        r#"</a:prstGeom><a:solidFill><a:srgbClr val="CC3333"/></a:solidFill><a:effectLst><a:glow rad="2540000"><a:srgbClr val="FFCC00"/></a:glow><a:outerShdw blurRad="2540000" dist="508000" dir="2700000"><a:srgbClr val="000000"/></a:outerShdw><a:softEdge rad="1270000"/></a:effectLst>"#,
                    )
                })
                .collect();
            patched(&slide_xml(&shapes), "", &[], None)
        }
        "table" => {
            let cell = r#"<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" sz="800"/><a:t>cell</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>"#;
            let grid: String = (0..n).map(|_| r#"<a:gridCol w="9144"/>"#).collect();
            let rows: String = (0..n).map(|_| format!(r#"<a:tr h="5143">{}</a:tr>"#, cell.repeat(n))).collect();
            let frame = format!(
                r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="2" name="Table"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="9144000" cy="5143500"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr/><a:tblGrid>{grid}</a:tblGrid>{rows}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#
            );
            patched(&slide_xml(&frame), "", &[], None)
        }
        "autofit" => {
            let words = "lorem ipsum dolor sit amet consectetur ".repeat((n << 10) / 39 + 1);
            patched(&slide_xml(&text_box(2, 914_400, 914_400, &words).replace(r#"<a:bodyPr wrap="square"/>"#, r#"<a:bodyPr wrap="square"><a:normAutofit/></a:bodyPr>"#)), "", &[], None)
        }
        "media" => {
            // `n` MiB that don't compress, stored, as a video's would be.
            let mut state = 0x2545_F491_4F6C_DD1Du64;
            let noise: Vec<u8> = (0..n << 20)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    state as u8
                })
                .collect();
            let rel = r#"<Relationship Id="rIdClip" Type="http://schemas.microsoft.com/office/2007/relationships/media" Target="../media/clip.mp4"/>"#;
            let mut pptx = patched(&slide_xml(&text_box(2, 914_400, 914_400, "With a clip")), rel, &[], None);
            let mut zip = ZipWriter::new_append(Cursor::new(&mut pptx)).expect("append");
            zip.start_file("ppt/media/clip.mp4", SimpleFileOptions::default().compression_method(CompressionMethod::Stored).large_file(true)).expect("start");
            zip.write_all(&noise).expect("write");
            zip.finish().expect("finish");
            pptx
        }
        "bombs" => {
            let pad = " ".repeat(90 << 20);
            rewritten(&generated("slides", n), |name, xml| slide_part(name).then(|| xml.replace("</p:spTree>", &format!("{pad}</p:spTree>"))))
        }
        "crowded" => {
            let shapes: String = (0..20_000).map(|i| text_box(i + 100, (i as u64 % 40) * 200_000, (i as u64 / 40 % 25) * 200_000, "Shape")).collect();
            rewritten(&generated("slides", n), |name, xml| slide_part(name).then(|| xml.replace("</p:spTree>", &format!("{shapes}</p:spTree>"))))
        }
        _ => panic!("no kind {kind}"),
    }
}
