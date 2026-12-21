//! The tar backend, through the viewer: a tar, plain or compressed with gzip, bzip2 or xz, is a
//! list as a directory is, and a folder, with a plate saying its kind, to go into, read on a thread of its
//! own while the pager says how far it has got; a file compressed alone is what it unpacks to. Its
//! own tests (`src/source/tar.rs`) read archives directly.
#![cfg(all(unix, feature = "tar", feature = "image"))]

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::view::{images, names, png_size, text, tmp, view};
use crate::view_pager::{Session, bar, chosen, last_bar, pty_works};

/// A `width` × `height` PNG.
pub(crate) fn png(width: u32, height: u32) -> Vec<u8> {
    let picture = image::RgbaImage::from_fn(width, height, |x, y| image::Rgba([(x % 251) as u8, (y % 251) as u8, 64, 255]));
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// A POSIX tar header for `name`, of `size` bytes: a directory when the name ends with `/`.
fn header(name: &str, size: u64) -> [u8; 512] {
    let mut block = [0u8; 512];
    block[..name.len()].copy_from_slice(name.as_bytes());
    block[100..108].copy_from_slice(b"0000644\0");
    block[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
    block[156] = if name.ends_with('/') { b'5' } else { b'0' };
    block[257..265].copy_from_slice(b"ustar\x0000");
    block[148..156].fill(b' ');
    let sum: u32 = block.iter().map(|b| u32::from(*b)).sum();
    block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    block
}

/// A tar of `files`, by name and contents.
pub(crate) fn tar(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, data) in files {
        out.extend(header(name, data.len() as u64));
        out.extend(data);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }
    out.extend([0; 1024]);
    out
}

pub(crate) fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn bzip2(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn xz(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1)).unwrap();
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn write(path: PathBuf, bytes: &[u8]) -> PathBuf {
    std::fs::write(&path, bytes).unwrap();
    path
}

/// What `clv` drew for `path` with `args`: each image's size, and the names under the tiles.
fn shown(path: &Path, args: &[&str]) -> (Vec<(u32, u32)>, Vec<String>) {
    let out = view(path, &[&["--protocol", "kitty"], args].concat());
    assert!(out.status.success() && out.stderr.is_empty(), "{args:?}: {}", text(&out.stderr));
    (images(&out.stdout).iter().map(|d| png_size(&d.png)).collect(), names(&out.stdout))
}

/// Plain, or compressed with gzip, bzip2 or xz, a tar given is a list as a directory is: each file
/// a backend opens by its first page, each directory a folder; with `-r`, the directories' files.
#[test]
fn a_tar_is_a_list_of_its_files_however_it_is_compressed() {
    let plain = tar(&[("b.png", png(300, 200)), ("notes.txt", b"plain text\n".to_vec()), ("2024/", Vec::new()), ("2024/c.png", png(30, 20))]);
    for (name, bytes) in [("t.tar", plain.clone()), ("t.tar.gz", gzip(&plain)), ("t.tar.bz2", bzip2(&plain)), ("t.txz", xz(&plain))] {
        let path = write(tmp("tar-list", name), &bytes);
        let (sizes, labels) = shown(&path, &[]);
        assert_eq!((sizes.len(), sizes[1], labels), (2, (300, 200), vec![" 2024/ b.png".to_string()]), "{name}: {sizes:?}");
        assert!(sizes[0].0 > sizes[0].1, "{name}: a folder: {:?}", sizes[0]);
        assert_eq!(shown(&path, &["-r"]).1, [" 2024/c.png b.png"], "{name}");
    }
}

/// A compressed tar's PDFs are opened as their tiles are wanted, from the archive, and that goes on
/// working however the reader goes out of the archive and back into it.
#[test]
fn files_opened_on_demand_are_read_from_the_archive_again_after_leaving_it() {
    if !crate::view_pager::pty_works() {
        return;
    }
    let (one, two) = (crate::fixtures::letter("One", 1), crate::fixtures::letter("Two", 1));
    let packed = gzip(&tar(&[("sub/", Vec::new()), ("sub/a.pdf", one.clone()), ("sub/b.pdf", two.clone()), ("c.pdf", one)]));
    let path = write(tmp("tar-later", "t.tar.gz"), &packed);
    let (sizes, labels) = shown(&path, &["-r"]);
    assert_eq!((sizes.len(), labels), (3, vec![" c.pdf sub/a.pdf sub/b.pdf".to_string()]));
    let beside = tmp("tar-later", "shelf");
    std::fs::create_dir_all(&beside).unwrap();
    std::fs::write(beside.join("t.tar.gz"), &packed).unwrap();
    std::fs::write(beside.join("z.pdf"), two).unwrap();
    let mut view = crate::view_pager::Session::start(&beside, &["--protocol", "kitty"], 100, 60);
    view.wait_until("the list", |t| t.contains(" z.pdf"));
    for _ in 0..3 {
        let before = view.text().len();
        view.press("\r");
        view.wait_until("in the archive", |t| t.get(before..).is_some_and(|t| t.contains(" c.pdf")));
        // Straight back out, with a tile maybe still being opened, then in again. Backspace, not
        // Esc: the next key may be read with it, and an ESC and `q` together are Alt and `q`.
        view.press("\x7f");
        view.wait_until("back", |t| t.get(before..).is_some_and(|t| t.rfind("t.tar.gz").is_some()));
    }
    view.press("q");
    assert!(view.finish().success());
}

/// A file compressed alone shows as the file it unpacks to: a picture, a PDF's pages. One that
/// unpacks to what nothing shows is the error.
#[test]
fn a_file_compressed_alone_is_shown_as_what_it_unpacks_to() {
    let picture = write(tmp("tar-alone", "picture.png.gz"), &gzip(&png(300, 200)));
    assert_eq!(shown(&picture, &[]).0, [(300, 200)]);
    let letter = write(tmp("tar-alone", "letter.pdf.xz"), &xz(&crate::fixtures::letter("Packed", 2)));
    assert_eq!(shown(&letter, &[]).0.len(), 2, "both pages");
    // What it unpacks to goes to a backend as any file does: by a mark too, a PDF's header past
    // its first bytes.
    let late = [&b"bytes before the header\n"[..], &crate::fixtures::letter("Late", 1)].concat();
    let late = write(tmp("tar-alone", "late.pdf.gz"), &gzip(&late));
    assert_eq!(shown(&late, &[]).0.len(), 1, "a header past the start");
    let notes = write(tmp("tar-alone", "notes.txt.bz2"), &bzip2(b"plain text\n"));
    let out = view(&notes, &["--protocol", "kitty"]);
    assert_eq!(text(&out.stderr), format!("clv: {}: it unpacks to a file that clv doesn't show\n", notes.display()));
}

/// In a directory a tar is a folder with a plate saying its kind, as a zip is.
#[test]
fn in_a_directory_a_tar_is_a_folder_with_a_plate() {
    let dir = tmp("tar-dir", "shelf");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    write(dir.join("trip.tar.gz"), &gzip(&tar(&[("b.png", png(30, 20))])));
    let out = view(&dir, &["--protocol", "kitty"]);
    assert_eq!(names(&out.stdout), [" sub/ trip.tar.gz/"]);
    let plated = |at: usize| {
        let folder = image::load_from_memory(&images(&out.stdout)[at].png).unwrap().to_rgba8();
        // On the plate, under its letters: orange on an archive, the folder's blue on a plain one.
        let [r, _, b, _] = folder.get_pixel(folder.width() * 56 / 100, folder.height() * 9 / 10).0;
        r > b
    };
    assert_eq!((plated(0), plated(1)), (false, true));
}

/// A tar.gz of `zeros` GiB of zeros (fewer than 8, as an octal size goes), then a picture: small
/// on disk, a while to read through. Gzip streams one after another read as one, so each GiB is
/// the same stream again.
pub(crate) fn slow(zeros: u64) -> Vec<u8> {
    let gib = gzip(&vec![0; 1 << 30]);
    let mut bytes = gzip(&header("zeros.bin", zeros << 30));
    for _ in 0..zeros {
        bytes.extend(&gib);
    }
    bytes.extend(gzip(&tar(&[("last.png", png(80, 60))])));
    bytes
}

/// In the pager, a tar gone into is read on a thread of its own, the status line saying how far
/// it has got, and Esc stops it; one that reads quickly opens at once, and Backspace comes back up.
#[test]
fn a_tar_being_read_says_how_far_it_has_got_and_esc_stops_it() {
    if !pty_works() {
        return;
    }
    let dir = tmp("tar-pager", "shelf");
    std::fs::create_dir_all(&dir).unwrap();
    write(dir.join("big.tar.gz"), &slow(7));
    write(dir.join("small.tar.gz"), &gzip(&tar(&[("b.png", png(800, 600)), ("c.png", png(400, 300))])));
    let mut view = Session::start(&dir, &["--protocol", "kitty"], 80, 48);
    view.wait_until("the list", |t| bar(t).contains(" big.tar.gz/ ") && bar(t).contains(" 1/2 "));
    view.press("\r");
    view.wait_until("reading", |t| bar(t).contains(" reading big.tar.gz/… "));
    view.press("\x1b");
    view.wait_until("stopped", |t| bar(t).contains(" stopped opening big.tar.gz/ "));
    view.press("l\r");
    view.wait_until("in small", |t| bar(t).contains(" small.tar.gz/b.png 1/2 ") && chosen(t).as_deref() == Some("b.png"));
    view.press("\x7f");
    view.wait_until("back", |t| bar(t).contains(" small.tar.gz/ 2/2 ") && chosen(t).as_deref() == Some("small.tar.gz/"));
    view.press("q");
    assert!(view.finish().success());
}

/// A tar gone into before it is all there, as one still being downloaded, says why it can't be
/// listed, and is read again when it is gone into again: whole by then, it lists.
#[test]
fn a_tar_that_could_not_be_read_is_read_again_when_gone_into_again() {
    if !pty_works() {
        return;
    }
    let dir = tmp("tar-half", "shelf");
    std::fs::create_dir_all(&dir).unwrap();
    // Pixels that don't compress, so that half the archive stops within its first file.
    let mut noise = 1u32;
    let mut next = || {
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (noise >> 24) as u8
    };
    let noisy = image::RgbaImage::from_fn(200, 200, |_, _| image::Rgba([next(), next(), next(), 255]));
    let mut picture = Cursor::new(Vec::new());
    noisy.write_to(&mut picture, image::ImageFormat::Png).unwrap();
    let whole = gzip(&tar(&[("b.png", picture.into_inner()), ("c.png", png(40, 30))]));
    let archive = write(dir.join("photos.tar.gz"), &whole[..whole.len() / 2]);
    write(dir.join("z.png"), &png(60, 80));
    let mut view = Session::start(&dir, &["--protocol", "kitty"], 100, 48);
    view.wait_until("the list", |t| bar(t).contains(" photos.tar.gz/ ") && bar(t).contains(" 1/2 "));
    view.press("\r");
    view.wait_until("not listed", |t| bar(t).contains("photos.tar.gz") && !last_bar(t).contains("opening") && !last_bar(t).contains("reading"));
    std::thread::sleep(Duration::from_millis(500));
    let said = last_bar(&view.text());
    write(archive, &whole);
    let before = view.text().len();
    view.press("\r");
    let deadline = Instant::now() + Duration::from_secs(10);
    let listed = |t: &str| bar(t.get(before..).unwrap_or_default()).contains(" photos.tar.gz/b.png 1/2 ");
    while !listed(&view.text()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(listed(&view.text()), "whole now, and still not listed: {}", last_bar(&view.text()));
    assert!(!said.contains("nothing in"), "said to be empty: {said}");
    view.press("q");
    assert!(view.finish().success());
}

/// While auto-reload makes a list again, the reader's keys are for the list: here a tar given with
/// `-r` that takes a while to read. `/q` types a filter and doesn't quit, and Esc puts the filter
/// away. Enter goes into a file, and the list is made again once the reader is back. The next Esc
/// stops that, for as long as nothing else changes on disk.
#[test]
fn auto_reload_leaves_the_keys_to_the_reader_while_it_makes_a_list_again() {
    if !pty_works() {
        return;
    }
    let dir = tmp("tar-auto-keys", "given");
    std::fs::create_dir_all(&dir).unwrap();
    let archive = write(dir.join("photos.tar.gz"), &gzip(&tar(&[("b.png", png(80, 60))])));
    let picture = write(dir.join("a.png"), &png(60, 80));
    let mut view = Session::start(&archive, &[picture.to_str().unwrap(), "-r", "--auto-reload", "--protocol", "kitty"], 80, 48);
    view.wait_until("the list", |t| bar(t).contains(" 1/2 "));
    write(dir.join("photos.tar.gz"), &slow(7));
    write(dir.join("a.png"), &png(70, 70));
    view.wait_until("reloading", |t| bar(t).contains(" reloading… "));
    view.press("/q");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !bar(&view.text()).contains(" /q ⏎ keep") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(bar(&view.text()).contains(" /q ⏎ keep"), "the keys went nowhere, or quit: {}", last_bar(&view.text()));
    view.press("\x1b");
    view.wait_until("the filter put away, reloading still", |t| last_bar(t).contains(" reloading… "));
    view.press("l");
    view.wait_until("the next tile", |t| last_bar(t).contains(" 2/2 "));
    view.press("\r");
    view.wait_until("in the picture", |t| last_bar(t).contains(" page 1/1 "));
    let before = view.text().len();
    view.press("\x7f");
    view.wait_until("reloading again", |t| bar(t.get(before..).unwrap_or_default()).contains(" reloading… "));
    view.press("\x1b");
    view.wait_until("stopped", |t| bar(t).contains(" stopped reloading "));
    let stopped = view.text().len();
    std::thread::sleep(Duration::from_millis(3000));
    let since = bar(view.text().get(stopped..).unwrap_or_default());
    assert!(!since.contains("reloading… "), "started again by itself: {since:?}");
    assert!(last_bar(&view.text()).contains("changed on disk"), "{}", last_bar(&view.text()));
    view.press("q");
    assert!(view.finish().success());
}

/// A list made again waits to show while the reader types a filter, and shows once the filter is
/// kept, with the filter on it.
#[test]
fn a_list_made_again_waits_for_the_filter_being_typed() {
    if !pty_works() {
        return;
    }
    let dir = tmp("tar-auto-typing", "given");
    std::fs::create_dir_all(&dir).unwrap();
    let archive = write(dir.join("photos.tar.gz"), &gzip(&tar(&[("b.png", png(80, 60))])));
    let picture = write(dir.join("a.png"), &png(60, 80));
    let mut view = Session::start(&archive, &[picture.to_str().unwrap(), "-r", "--protocol", "kitty"], 140, 48);
    view.wait_until("the list", |t| bar(t).contains(" 1/2 "));
    // Read in a moment, but not at once.
    let mut again = gzip(&header("zeros.bin", 256 << 20));
    again.extend(gzip(&vec![0; 256 << 20]));
    again.extend(gzip(&tar(&[("b.png", png(80, 60)), ("last.png", png(80, 60))])));
    write(dir.join("photos.tar.gz"), &again);
    write(dir.join("a.png"), &png(70, 70));
    view.wait_until("the change said", |t| t.contains("changed on disk, r reloads"));
    let before = view.text().len();
    view.press("r/PN");
    view.wait_until("typing", |t| bar(t.get(before..).unwrap_or_default()).contains(" /PN ⏎ keep"));
    std::thread::sleep(Duration::from_secs(4));
    view.press("G");
    view.wait_until("typing still", |t| bar(t.get(before..).unwrap_or_default()).contains(" /PNG ⏎ keep · esc cancel 1/2 "));
    view.press("\r");
    view.wait_until("made again, the filter kept", |t| last_bar(t).contains(" /PNG ") && bar(&last_bar(t)).contains("/3 "));
    view.press("q");
    assert!(view.finish().success());
}

/// With auto-reload on, Esc stops a list that the reader's own `r` makes again as it stops one that
/// auto-reload makes: it doesn't start again by itself.
#[test]
fn esc_stops_a_list_made_again_by_r_with_auto_reload_on_too() {
    if !pty_works() {
        return;
    }
    let dir = tmp("tar-auto-esc", "given");
    std::fs::create_dir_all(&dir).unwrap();
    let archive = write(dir.join("photos.tar.gz"), &gzip(&tar(&[("b.png", png(80, 60))])));
    let picture = write(dir.join("a.png"), &png(60, 80));
    let again = slow(7);
    let mut view = Session::start(&archive, &[picture.to_str().unwrap(), "-r", "--auto-reload", "--protocol", "kitty"], 80, 48);
    view.wait_until("the list", |t| bar(t).contains(" 1/2 "));
    write(dir.join("a.png"), &png(70, 70));
    write(dir.join("photos.tar.gz"), &again);
    // Before auto-reload has waited for the writes to pause.
    view.press("r");
    view.wait_until("reloading", |t| bar(t).contains(" reloading… "));
    view.press("\x1b");
    view.wait_until("stopped", |t| bar(t).contains(" stopped reloading "));
    let stopped = view.text().len();
    std::thread::sleep(Duration::from_millis(3000));
    let since = bar(view.text().get(stopped..).unwrap_or_default());
    assert!(!since.contains("reloading… "), "started again by itself: {since:?}");
    view.press("q");
    assert!(view.finish().success());
}

/// What a key says while a list is made again stays on the status line once the list shows.
#[test]
fn what_a_key_says_while_a_list_is_made_again_stays() {
    if !pty_works() {
        return;
    }
    let dir = tmp("tar-said", "given");
    std::fs::create_dir_all(&dir).unwrap();
    let archive = write(dir.join("photos.tar.gz"), &gzip(&tar(&[("b.png", png(80, 60))])));
    let picture = write(dir.join("a.png"), &png(60, 80));
    let mut view = Session::start(&archive, &[picture.to_str().unwrap(), "-r", "--protocol", "kitty"], 140, 48);
    view.wait_until("the list", |t| bar(t).contains(" 1/2 "));
    let mut again = gzip(&header("zeros.bin", 1 << 30));
    again.extend(gzip(&vec![0; 1 << 30]));
    again.extend(gzip(&tar(&[("b.png", png(80, 60)), ("last.png", png(80, 60))])));
    write(dir.join("photos.tar.gz"), &again);
    write(dir.join("a.png"), &png(70, 70));
    view.wait_until("the change said", |t| t.contains("changed on disk, r reloads"));
    view.press("r");
    view.wait_until("reloading", |t| bar(t).contains(" reloading… "));
    view.press("R");
    view.wait_until("said", |t| last_bar(t).contains(" auto-reload on ") && last_bar(t).contains(" 1/2 "));
    view.wait_until("made again", |t| last_bar(t).contains(" 1/3 "));
    assert!(last_bar(&view.text()).contains(" auto-reload on "), "{}", last_bar(&view.text()));
    view.press("q");
    assert!(view.finish().success());
}

/// Esc stops a list being made again (`r`), and keeps the list as it was: here, a tar given with
/// `-r` that now takes a while to read.
#[test]
fn esc_stops_a_list_made_again() {
    if !pty_works() {
        return;
    }
    let dir = tmp("tar-relist", "given");
    std::fs::create_dir_all(&dir).unwrap();
    let archive = write(dir.join("photos.tar.gz"), &gzip(&tar(&[("b.png", png(80, 60))])));
    let picture = write(dir.join("a.png"), &png(60, 80));
    let mut view = Session::start(&archive, &[picture.to_str().unwrap(), "-r", "--protocol", "kitty"], 80, 48);
    view.wait_until("the list", |t| bar(t).contains(" 1/2 "));
    write(dir.join("photos.tar.gz"), &slow(7));
    write(dir.join("a.png"), &png(70, 70));
    view.wait_until("the change said", |t| t.contains("changed on disk, r reloads"));
    view.press("r");
    view.wait_until("reloading", |t| bar(t).contains(" reloading… "));
    view.press("\x1b");
    view.wait_until("stopped", |t| bar(t).contains(" stopped reloading "));
    view.press("l");
    view.wait_until("the list as it was", |t| bar(t).contains(" a.png ") && bar(t).contains(" 2/2 "));
    view.press("q");
    assert!(view.finish().success());
}

/// An auto-reload that fails is held back for what it read, not for what changed while it ran: a
/// file written again during the list's slow remaking is tried again, and reloads.
#[test]
fn auto_reload_tries_again_a_file_changed_while_a_reload_that_failed_ran() {
    if !pty_works() {
        return;
    }
    let dir = tmp("tar-auto-tried", "given");
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = write(dir.join("a.pdf"), &crate::fixtures::letter("A", 1));
    let archive = write(dir.join("photos.tar.gz"), &gzip(&tar(&[("b.png", png(80, 60))])));
    let mut view = Session::start(&pdf, &[archive.to_str().unwrap(), "-r", "--auto-reload", "--protocol", "kitty"], 80, 48);
    view.wait_until("the list", |t| bar(t).contains(" 1/2 "));
    write(dir.join("photos.tar.gz"), &slow(4));
    write(dir.join("a.pdf"), b"not a PDF any more\n");
    // a.pdf is read, broken, first, as the list is made again; then the tar, for seconds.
    view.wait_until("reloading", |t| bar(t).contains(" reloading… "));
    std::thread::sleep(Duration::from_millis(1000));
    write(dir.join("a.pdf"), &crate::fixtures::letter("A again", 2));
    view.wait_until("the failure said", |t| bar(t).contains(" not reloaded: "));
    let failed = view.text().len();
    view.wait_until("tried again, and reloaded", |t| bar(t.get(failed..).unwrap_or_default()).contains(" reloaded "));
    view.press("q");
    assert!(view.finish().success());
}

/// What the tar backend decompresses bzip2 and xz with is named only by it and its tests
/// (`AGENTS.md`). (Gzip's flate2 is the SVG backend's too, for svgz.)
#[test]
fn nothing_but_this_backend_names_its_decompressors() {
    crate::fixtures::named_only_in(&["src/source/tar.rs", "tests/it/tar.rs"], &[], &["bzip2", "lzma"]);
}

/// A Markdown README in a tar, plain or compressed, shows the screenshots beside it.
#[cfg(all(feature = "word", feature = "zip"))]
#[test]
fn a_documents_pictures_are_drawn_from_its_tar() {
    crate::zip::a_documents_pictures_are_drawn_from_its_archive("tar-pictures", "repo.tar", tar);
    crate::zip::a_documents_pictures_are_drawn_from_its_archive("tar-gz-pictures", "repo.tar.gz", |files| gzip(&tar(files)));
}
