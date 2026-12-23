//! `view --pager`: pages on the alternate screen, like `less`. One at a time, or two side by side
//! when the window is wide enough, turning two at a time like a book's; zoomed out, rows of
//! them; zoomed in, one as wide as the window. Several files, or a directory, are a list of
//! tiles, one chosen at a time, which Enter opens: a [`Level`] of its own, which Esc leaves; `/`
//! filters the tiles by name ([`Filter`]).
//!
//! [`Nav`] is where the reader is and what each key does, with no IO. [`Pager`] renders and
//! draws what `Nav` says, and [`Screen`] puts the terminal back however the pager ends.
//!
//! Turning a page should be instant, so the pager works ahead. The pages on screen render first,
//! then the next screens and the one before, on the source's threads (keys keep working meanwhile,
//! and a backend may give up on a page that takes too long). Each page is sent to the
//! terminal as soon as it is ready, under an image id of its own, and stays there while it is
//! near: turning to it only places it. The pages on screen stay until the next ones are ready,
//! so the screen never goes blank in between.
//!
//! A terminal on this machine is handed pages through temporary files when it takes them
//! (`files.rs`): only a path goes through the stream, so a page turn never waits behind the
//! megabytes of pages sent ahead, and neither side spends time on PNG.
//!
//! What the terminal keeps can still go: kitty drops images past its storage quota, and tmux
//! throws away what it can't deliver. The pages kept stay well under the quota ([`BUDGET`]); a
//! placement of an image the terminal no longer has is answered, and the page is sent again; and
//! inside tmux, the pager asks tmux after writing whether everything reached the terminal.
//! `docs/architecture.md` has the details.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::cells::{self, Colours};
use super::clip;
use super::commands::{self, Command, Count, Keymap, Keymaps, Line, Mode, Turn};
use super::hints::{self, Aim, Hints, Typed};
use super::launch;
use super::link;
use crate::encode::{self, PngEffort};
use crate::source::{
    Anchor, Ask, Bounds, Consent, Container, Effect, Frame, Handle, Job, Keys, Landmark, Later, Link, Links, MAX_NAME, Named, Numbers, Openers, Pool,
    Request, Room, Setting, Source, Target, Texts, Told, Value, Values,
};

use super::files::{Files, Written};
use super::fit::{self, Area, Cell, FALLBACK_CELL, Fit, Grid, Layout, Zoom};
use super::keys::{self, Key};
use super::kitty::{self, IdColor, Rect};
use super::path;
use super::relayout::{self, Ended, Hold, Relayout};
use super::search::{self, Search, fold};
use super::tty::{RawMode, Tty, WindowSize};
use super::{
    FALLBACK_SIZE, Found, Item, Made, Making, OnDisk, Opener, Output, PROGRESS_AFTER, PROGRESS_EVERY, Pages, Place, Placed, QUIET, Recipe, Shown,
    Stamp, Terminal, Watched, cell_lines, chars, checked, cut, label, left_out_note, opened, page_layout, page_size, png, printable, reading,
    request, shown_of, tmux,
};

/// How often the window size is checked while no key comes.
const TICK: Duration = Duration::from_millis(200);
/// How often renders in progress are checked on.
const POLL: Duration = Duration::from_millis(10);
/// At the stop at a file's end, how long no key must come before the next key goes on into the next
/// file: longer than a held key takes to repeat, so a held key stays at the stop ([`at_end`]).
const PAUSE: Duration = Duration::from_millis(400);
/// How long a message that takes the whole status line has it, before the line comes back
/// ([`Nav::notice`]): long enough to read a line, short enough that the place isn't missed.
const NOTICE: Duration = Duration::from_secs(1);
/// How long a notice that starts with a warning has the status line ([`Nav::reason`]): a sentence
/// to read, not a key to note.
const WARNING: Duration = Duration::from_secs(3);
/// How long a lone ESC waits for more before it counts as the Esc key. A longer escape sequence
/// cut off waits for the rest up to [`PENDING_LIMIT`], and is never a key.
const ESCAPE_WAIT: Duration = Duration::from_millis(50);
/// Rows `j`, `k`, the arrows and Enter scroll.
const STEP: u16 = 3;
/// The most digits a typed page number keeps.
const MAX_TYPED: usize = 9;
/// The most characters a list's filter keeps.
const MAX_FILTER: usize = 256;
/// What the status line says after a filter being typed, when there is room.
const FILTER_KEYS: &str = "⏎ keep · esc cancel";
/// What the status line says after a search being typed, when there is room.
const SEARCH_KEYS: &str = "⏎ search · esc cancel";
/// What `/` says in the pages of a file with no text to search, and `N` without a search, the key
/// that starts one named from the keymap ([`Keymap::fill`]).
const NO_TEXT: &str = "no text to search";
const NO_SEARCH: &str = "no search: {search} starts one";
/// What the command that goes to the contents says of what declares no such place.
const NO_CONTENTS: &str = "no contents to go to here";
/// What `next-file` and `previous-file` say in a file that no list opened.
const NOT_FROM_A_LIST: &str = "not opened from a list";
/// The most places the reader comes back to with `back`, the links followed last: an older one is
/// forgotten.
const MAX_JUMPS: usize = 100;
/// How many files deep links are followed into, each a level of its own: past it, a link to
/// another file says so.
const MAX_DEPTH: usize = 16;
/// The most characters of a link's address the status line names it by: its start and its end.
const ADDRESS_SHOWN: usize = 60;
/// What a relayout setting's keys say in a list, and while `--pages` picks the pages.
const REFLOW_IN_LIST: &str = "open a document to reflow it";
const REFLOW_WITH_PAGES: &str = "--pages picks pages as laid out: no reflow";
/// What the status line says while the document is laid out again with nothing to say of its values
/// (a change of size at the defaults), `…` after it; and while a list's tile gone into is opened whole.
const LAYING_OUT: &str = "laying out";
const OPENING: &str = "opening";
/// Bytes kept from an escape sequence or a terminal's answer still arriving; past this many, or
/// [`PENDING_LIMIT`], they are dropped.
const MAX_PENDING: usize = keys::MAX_ANSWER * 2;
const PENDING_LIMIT: Duration = Duration::from_secs(1);
/// Screens rendered and sent ahead of the one on screen, and behind it.
const AHEAD: usize = 2;
const BEHIND: usize = 1;
/// Pages kept in the terminal, ready to show at once: the most recently shown stay. More when a
/// screen shows many pages, so the screens around it stay too.
const MAX_SENT: usize = 12;
/// The most bytes of pixels kept in the terminal. kitty keeps 320 MiB of images per screen, and
/// past that drops nearly every image not on screen at once. This leaves 64 MiB of it, a page of
/// the largest size, for what isn't counted here: inside tmux, other panes' images count against
/// the same 320 MiB
/// ([ADR-0029](../../docs/adr/0029-the-pager-keeps-256-mib-of-pages-in-the-terminal.md)).
const BUDGET: u64 = 256 << 20;
/// The least the budget comes down to when the terminal drops images all the same.
const MIN_BUDGET: u64 = 32 << 20;
/// Render threads: one can work ahead while the other renders what the reader asked for.
const THREADS: usize = 2;
/// Inside tmux, how long after the last write to ask tmux whether it reached the terminal.
const TMUX_AFTER_WRITE: Duration = Duration::from_millis(150);
/// Inside tmux, how often to ask anyway: whether the pane shows again, or another terminal came.
const TMUX_EVERY: Duration = Duration::from_secs(1);
/// How many times the pager sends its pages again after tmux or the terminal threw some away,
/// before it stops trying by itself (`r` still does).
const MAX_RESENDS: u32 = 8;
/// How long the pager waits at the end for the terminal's answers to its last placements, so
/// none of them lands on the command line.
const ANSWER_WAIT: Duration = Duration::from_millis(100);
/// The key for the keys, always on the status line.
const HELP: &str = "? help";
/// What the status line's right side says while auto-reload is on.
const AUTO: &str = "auto";
/// The widest the zoom is said: `8 per row`.
const ZOOM_WIDTH: usize = 9;
/// Page through what is `shown` until the user quits, `note` on the status line first. Image ids
/// are taken in turn from `first_id` on ([`super::kitty::IdColor::id`]). A container gone into
/// from a list is listed by `opener`, a few files at a time, saying how far it has got. `room` is
/// what a document on screen is laid out for: the room what is shown was opened for, its count to a
/// row `zoom`'s. Returns
/// what the reader should know once the screen is back: why the files those containers left out
/// were; and what the reader set, for the autosave file ([`Saved`]).
#[expect(clippy::too_many_arguments, reason = "each is a different part of what the pager shows, and how")]
pub(super) fn run(
    tty: &Tty,
    shown: Shown,
    note: Option<String>,
    terminal: &Terminal,
    zoom: Zoom,
    first_id: u64,
    opener: &Opener<'_, '_>,
    room: Room,
    keymaps: Keymaps,
    auto_reload: bool,
    next_at_end: bool,
    saves: bool,
) -> Result<(Vec<String>, Saved), String> {
    // Inside tmux: who shows the pane, before any image goes.
    let mut watch = None;
    let mut showing = 1;
    if let Output::Tmux(_) = terminal.output
        && let Some(report) = tmux::report()
    {
        let mut w = tmux::Watch::default();
        showing = w.update(&report, 0).showing;
        watch = Some(w);
    }
    let settings = Rc::new(Settings::with(keymaps, super::settings(opener.backends), super::having(opener.backends), terminal.values));
    settings.auto_reload.set(auto_reload);
    settings.stay_at_end.set(!next_at_end);
    settings.saves.set(saves);
    // The window's room; the count to a row a document is laid out in is the reader's ([`Nav::columns`]).
    let room = Room { per_row: None, ..room };
    let mut level = Level::new(0, shown, zoom, false, settings.clone(), room);
    // What opening said first; else what the level says of itself.
    level.nav.message = note.or(level.nav.message.take());
    let mut pager = Pager {
        screen: Screen::enter(tty)?,
        tty,
        level,
        parents: Vec::new(),
        room,
        reading: None,
        going_into: None,
        to_file: None,
        left: Vec::new(),
        levels: 1,
        later: Vec::new(),
        output: terminal.output,
        cell: terminal.cell,
        effort: terminal.effort,
        sent: Vec::new(),
        kept: MAX_SENT,
        wanted: Vec::new(),
        failed: Vec::new(),
        on_screen: Vec::new(),
        placed: Vec::new(),
        size: None,
        first_id,
        next_id: 0,
        tag: 0,
        settings,
        dark: terminal.dark,
        tmux_check: watch.as_ref().map(|_| Instant::now() + TMUX_EVERY),
        moment: Moment::default(),
        watch,
        hidden: false,
        transmitted: 0,
        resends: 0,
        budget: BUDGET,
        files: None,
        stalled_files: None,
        placed_at: None,
        on_glass: Vec::new(),
        copier: clip::Copier::new(terminal.local, terminal.effort, terminal.output.wrap()),
        launches: launch::Launches::new(terminal.local),
        openers: opener.openers(),
        relayout: Relayout::new(),
        hold: Hold::default(),
        bounds_for: None,
        ready: false,
        whole: None,
        seen: None,
        stop: None,
        last_key: None,
        replaced: false,
        spots: Vec::new(),
        labels: None,
        arriving: None,
        reloading: None,
        prompt: None,
        disk_seen: None,
        unreloaded: None,
        settle: None,
        auto_failed: None,
        auto_reloading: false,
        auto_tried: Vec::new(),
        reloaded_until: None,
    };
    // Files only where one terminal gets the escape codes: inside tmux, every terminal showing
    // the pane gets them, and the first to read a file deletes it before the others can. (Inside
    // a tmux that doesn't say, the pager can't know: no files.)
    if terminal.files && showing == 1 && (terminal.output == Output::Direct || pager.watch.is_some()) {
        let probe_id = pager.new_id();
        if let Some((files, probe)) = Files::start(probe_id, pager.output.wrap()) {
            pager.wrote(1);
            tty.write_all(&probe)?;
            pager.files = Some(files);
        }
    }
    pager.draw()?;
    let mut size = tty.size();
    let mut pending: Vec<u8> = Vec::new();
    let mut pending_since = Instant::now();
    loop {
        let wait = if !pending.is_empty() {
            ESCAPE_WAIT
        } else if pager.reading.as_ref().is_some_and(Reading::is_working) {
            // Opening a container's files: only a look for keys between them.
            Duration::ZERO
        } else if pager.reading.is_some() && !pager.relisting() {
            PROGRESS_EVERY.min(TICK)
        } else if pager.going_into.is_some() || pager.to_file.is_some() || pager.relayout.is_under_way() || pager.reloading.is_some() {
            POLL
        } else if let Some(wait) = pager.copier.wait() {
            wait
        } else if let Some(wait) = pager.launches.wait() {
            wait
        } else if !pager.wanted.is_empty() && !pager.hidden {
            POLL
        } else if pager.level.nav.search.as_ref().is_some_and(Search::expecting) {
            // A search's text being read or matched, or a match's place asked for: taken between keys.
            POLL
        } else if pager.level.nav.hints.as_ref().is_some_and(Hints::waiting) || pager.level.seeking.is_some() {
            // The links of the pages on screen, or the place a link named, asked for: taken between keys.
            POLL
        } else {
            TICK
        };
        // A list made again behind the one on screen, whose tiles and copies go on, is looked at too.
        let wait = if pager.relisting() { wait.min(PROGRESS_EVERY) } else { wait };
        // A room that changed is laid out for once it has held: wake then.
        let wait = pager.hold.due().map_or(wait, |at| wait.min(at.saturating_duration_since(Instant::now())));
        let wait = pager.tmux_check.map_or(wait, |at| wait.min(at.saturating_duration_since(Instant::now())));
        // A message that has the whole status line gives it back then.
        let wait = pager.moment.due().map_or(wait, |at| wait.min(at.saturating_duration_since(Instant::now())));
        // A change on disk held to see whether its writes pause, and `reloaded`, which goes.
        let due = [pager.settle.as_ref().map(|settle| settle.due), pager.reloaded_until];
        let wait = due.into_iter().flatten().fold(wait, |wait, at| wait.min(at.saturating_duration_since(Instant::now())));
        let read = tty.read_timeout(wait)?;
        if let Some(bytes) = &read {
            if pending.is_empty() {
                pending_since = Instant::now();
            }
            pending.extend_from_slice(bytes);
        }
        let mut redraw = false;
        if !pending.is_empty() {
            // When nothing more arrived, a lone ESC was the Esc key.
            let (keys, used) = keys::decode(&pending, read.is_none());
            pending.drain(..used.min(pending.len()));
            // What is left is the start of something cut off: it gets a while to complete.
            if used > 0 {
                pending_since = Instant::now();
            }
            if pending.len() > MAX_PENDING || pending_since.elapsed() > PENDING_LIMIT {
                pending.clear();
            }
            let mut quit = false;
            let now = Instant::now();
            for key in keys {
                if let Key::Missing(id) = key {
                    // The screen is drawn again: not the one the last draw drew.
                    if pager.missing(id) {
                        redraw = true;
                        pager.whole = None;
                    }
                    continue;
                }
                if let Key::Clipboard(_) | Key::Copied(..) = key {
                    redraw |= pager.copied(key);
                    continue;
                }
                redraw = true;
                // The terminal's answers aren't keys for the pause at a file's end; any other key
                // than the one that stays there ends the stop.
                let quiet = paused(pager.last_key, now);
                pager.last_key = Some(now);
                let stopped = pager.stop.take();
                // A key takes the status line back from a message that had it whole; one said by
                // this key has it from now.
                pager.moment.key();
                // A key says where the reader wants to be: the place a link named is no longer waited for.
                pager.stop_seeking();
                // Reading a container gone into, or waiting for a file to open: the keys that leave
                // or go back stop it, and the keys that quit, quit. Nothing else moves meanwhile.
                let relisting = pager.relisting();
                if (pager.reading.is_some() && !relisting) || pager.going_into.is_some() || pager.to_file.is_some() {
                    match pager.level.nav.command(key) {
                        Some(Command::Quit) => quit = true,
                        Some(Command::Back | Command::Leave) => pager.stop_reading(),
                        _ => {}
                    }
                    if quit {
                        break;
                    }
                    continue;
                }
                // The list on screen made again meanwhile, maybe by itself: the keys are for the list as
                // it is. Esc stops that, unless it is for what the reader is in the middle of.
                if relisting && !pager.occupied() && pager.level.nav.command(key) == Some(Command::Leave) {
                    pager.stop_reading();
                    continue;
                }
                let mut step = pager.level.nav.key(key);
                // A setting's bounds may depend on another's value (the width's on the font size) and on
                // the pages to a row: asked again before the next key.
                pager.refresh_bounds();
                if let Step::Again(command) = step {
                    step = pager.level.nav.run(command);
                    pager.refresh_bounds();
                }
                match step {
                    Step::Continue | Step::Again(_) => {}
                    // Esc at the top, where there is nothing to go back to, quits.
                    Step::Quit => quit = true,
                    Step::Leave if pager.parents.is_empty() => quit = true,
                    Step::Leave | Step::Back => pager.back()?,
                    Step::Allow(tile) => pager.allow(tile, opener),
                    Step::Open(at) => pager.open(at, opener)?,
                    Step::File(forward) => pager.go_to_file(forward, false, opener)?,
                    Step::Past(forward) => pager.past(forward, key, stopped, quiet, opener)?,
                    Step::ToClipboard(page) => pager.copy(page)?,
                    Step::CopyPath(page) => pager.copy_path(page)?,
                    Step::Launch(page) => pager.launch(page),
                    // Its text is read from here on, by the source, and let go of with the search.
                    Step::Search => {
                        let texts = pager.level.source.texts();
                        pager.level.nav.start_search(texts);
                    }
                    Step::Hints(aim) => pager.start_hints(aim),
                    Step::Follow => pager.follow(opener)?,
                    Step::Contents => pager.go_to_contents(),
                    Step::Return => pager.jump_back(),
                    Step::Reload => {
                        pager.retry(None);
                        pager.reload(opener);
                    }
                    Step::AutoReload => pager.toggle_auto_reload(),
                }
                // A key may change the screen (the zoom, `?`) with no draw yet: the last draw isn't
                // what the next key would leave from. A key past the end changes nothing on screen.
                if !matches!(step, Step::Past(_)) {
                    pager.whole = None;
                }
                if quit {
                    break;
                }
            }
            if quit {
                pager.stop_reading();
                pager.await_answers();
                break;
            }
        } else if read.is_none() {
            // Nothing typed: redraw if the window changed size.
            let now = tty.size();
            redraw = now != size;
            size = now;
        }
        if pager.reading.is_some() {
            redraw |= pager.read_on(opener)?;
        }
        redraw |= pager.go_on_into()?;
        redraw |= pager.refused_on(opener);
        redraw |= pager.file_on(opener)?;
        redraw |= pager.notice_on(Instant::now());
        redraw |= pager.watch_room();
        redraw |= pager.watch_disk(Instant::now());
        redraw |= pager.settle_on(Instant::now(), opener);
        redraw |= pager.reloaded_on(Instant::now());
        redraw |= pager.reload_on()?;
        pager.refresh_bounds();
        redraw |= pager.relayout(opener)?;
        redraw |= pager.allowed_on(opener)?;
        // A layout that failed put the count to a row back: the bounds follow it before the draw.
        pager.refresh_bounds();
        redraw |= pager.copy_on()?;
        redraw |= pager.launch_on();
        let (searched, moved) = pager.search_on();
        redraw |= moved;
        redraw |= pager.links_on();
        let lost = pager.lost_files()?;
        // Nothing goes through tmux while the pane is hidden: it would be thrown away.
        let arrived = !pager.hidden && pager.receive()?;
        if arrived || redraw || lost {
            pager.draw()?;
        } else if searched {
            pager.status_line()?;
        }
        if pager.tmux_check.is_some_and(|at| Instant::now() >= at) && pager.ask_tmux() {
            pager.draw()?;
        }
    }
    Ok((std::mem::take(&mut pager.later), pager.settings.saved()))
}

/// What a key asks of the pager, beyond where the reader is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Continue,
    Quit,
    /// Esc: back, or, with nowhere to go back to, quit.
    Leave,
    /// `back` (Backspace): back, if there is somewhere to go back to; at the top, nothing.
    Back,
    /// Open the list's item at this place.
    Open(usize),
    /// In a file opened from a list, the list's next file (`true`), or its previous one
    /// ([`Pager::go_to_file`]).
    File(bool),
    /// A page key at the end of a file opened from a list (`true`), or at its start ([`Pager::past`]).
    Past(bool),
    /// Copy this page of the source to the clipboard: in a list, this tile's picture.
    ToClipboard(usize),
    /// Copy the path of the file to the clipboard, the reader on this page: in a list, this tile's.
    CopyPath(usize),
    /// Open the file in another app, the one the desktop opens it with, the reader on this page.
    Launch(usize),
    /// This command again, once the bounds are asked again: it set the pages to a row back to `auto`
    /// first, and steps from the bounds of the room at `auto` ([`Nav::turn`]).
    Again(Command),
    /// `/` in a file's pages: a search of the source's text, if it has any ([`Nav::start_search`]).
    Search,
    /// `f` in a file's pages: labels for the links on screen, if the source has links
    /// ([`Pager::start_hints`]).
    Hints(Aim),
    /// A label typed whole: the link chosen ([`Nav::chosen`]) is followed.
    Follow,
    /// `contents`, where the source says where its contents are ([`Pager::go_to_contents`]).
    Contents,
    /// `back` with a link followed: back to where the reader was before the last one
    /// ([`Nav::jumps`]).
    Return,
    /// `r`: the pages rendered again, and in a file's pages the file opened again if it changed on
    /// disk ([`Pager::reload`]).
    Reload,
    /// `R`: auto-reload on or off ([`Pager::toggle_auto_reload`]).
    AutoReload,
    /// Allow what the file asks for, or the tile at this index asks for ([`Pager::allow`]).
    Allow(Option<usize>),
}

/// How the file shown stands on disk against what was read of it ([`super::Stamp`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Disk {
    /// As it was read, or no file of its own to look at (a pipe, an archive's).
    Same,
    /// Written since it was read.
    Changed,
    /// Not there any more: deleted, or moved.
    Gone,
}

/// The file that the path a file was opened by leads to, and its stamp ([`OnDisk::now`]).
type LeadsTo = (Option<PathBuf>, Option<Stamp>);

/// How the file of `on_disk` stands now against what was read of it, with where the path it was
/// opened by leads now: the same; changed, written or with a link that leads to another file; or
/// gone, with nothing where that path leads.
fn standing(on_disk: &OnDisk) -> (Disk, LeadsTo) {
    let now = on_disk.now();
    let disk = match &now {
        (Some(real), stamp) if *real == on_disk.path && *stamp == on_disk.stamp => Disk::Same,
        (None, None) if on_disk.stamp.is_none() => Disk::Same,
        (_, None) => Disk::Gone,
        (_, Some(_)) => Disk::Changed,
    };
    (disk, now)
}

/// How often the pager looks at the file shown on disk ([`Pager::watch_disk`]): a stat each time.
const DISK_EVERY: Duration = Duration::from_secs(1);

/// What the status line says while the file on screen is opened again (`r`).
const RELOADING: &str = "reloading…";

/// How long auto-reload waits for the stamps of what changed on disk to hold still before it
/// reloads ([`Pager::settle_on`]): the writes paused.
const SETTLE: Duration = Duration::from_millis(500);

/// What the status line says once auto-reload has reloaded what is on screen, for [`RELOADED_FOR`].
const RELOADED: &str = "reloaded";
const RELOADED_FOR: Duration = Duration::from_millis(1500);

/// A change on disk that auto-reload saw, held until the stamps of what is on screen hold still:
/// stat-ed again at `due`, the wait starting over if they moved ([`Pager::settle_on`]).
struct Settle {
    due: Instant,
    stamps: Vec<Option<Stamp>>,
}

/// Where the reader was when a link was followed, to come back to (`back`): the page and how far down
/// it, in the page's unit, which is where to come back to while the layout is the one it was
/// (`level`); and the paragraph at the top of the screen, for a source that knows its paragraphs
/// ([`Source::anchor`]), which finds it again once the document is laid out otherwise. A paragraph
/// is found where it starts, so within a layout the page counts: a paragraph may run over several.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Jump {
    /// The level it was made in: another by now means the document was laid out again.
    level: u64,
    anchor: Option<Anchor>,
    page: usize,
    y: f32,
}

/// Where the reader is, and what keys do to it: in a file's pages, or in a list, where the reader
/// is on one of its tiles.
#[derive(Debug)]
struct Nav {
    /// The pages to page through, in order: `--pages`, or the whole document; a list's tiles.
    pages: Vec<usize>,
    /// Where in `pages` the reader is: in a list, the tile chosen.
    at: usize,
    /// Pages in the document; tiles in the list.
    count: usize,
    /// Whether this is a list.
    list: bool,
    /// Whether this was gone into from a list, which Esc goes back to.
    nested: bool,
    /// In a file opened from a list: the tile it was opened from, in the whole list, and how many
    /// tiles the list has. None for a file given alone, or one that a link led to.
    in_list: Option<(usize, usize)>,
    /// Gone into from its end, by a page key at the start of the file after it in the list: shown
    /// at its last screen, which a relayout keeps until a key ([`Pager::replace_with`]).
    from_end: bool,
    /// In a list, the first tile on screen, as the last move left it: the screen moves only when
    /// the tile chosen leaves it.
    top: usize,
    /// As asked: `--per-row` (`--tile-width` in a list), then `+` `-` and `,` `.`.
    zoom: Zoom,
    /// In a list, whether a zoom key set a count since the last draw: the draw keeps the width it
    /// gives the tiles from then on ([`Nav::keep_tiles`]), so a resize keeps their size.
    retile: bool,
    /// From the last draw: the columns the pages or tiles went into, what a count a key sets in a
    /// list makes the tiles' width ([`Nav::zoom_to`]).
    window_cols: u16,
    /// From the last draw: pages to a row, rows of pages, and the most pages to a row the window
    /// takes. A zoom key sets the first two at once, so keys before the next draw step by them.
    per_row: u16,
    grid_rows: u16,
    most_per_row: u16,
    /// From the last draw: the first page's image rows on screen, and the most `scroll` can be.
    visible: u16,
    max_scroll: u16,
    /// Image rows scrolled off the top. Past the bottom until the next draw clamps it.
    scroll: u16,
    /// Where to scroll to once the page's rows are known, as a share of its height: the paragraph the
    /// reader was at, after the document is laid out again.
    scroll_to: Option<f32>,
    /// A page number being typed.
    typed: String,
    /// Shown in the status line until the next key.
    message: Option<String>,
    /// A message that is all the status line says, for a moment: one too long for its place beside
    /// the rest, said once and then taken back by the pager ([`Pager::notice_on`]), or by the next
    /// key, whichever comes first. Apart from [`Nav::message`], which may come meanwhile from
    /// elsewhere (a page's warning) and is there when this goes.
    notice: Option<String>,
    /// Why the file shown went to its backend, where its name said another format, after the
    /// file's name ([`crate::source::why`]). A [`Nav::notice`] that starts with it starts with a
    /// warning: black on yellow, and for [`WARNING`].
    reason: Option<String>,
    /// Where what is shown lists its contents, if it says ([`Source::contents`]): where the
    /// `contents` command goes, offered only with one.
    contents: Option<Landmark>,
    /// The message the status line was last drawn with, until a key comes ([`Nav::painted`]), and
    /// what the line showed of it, which may be cut.
    drawn: std::cell::RefCell<Option<Said>>,
    /// The message drawn on the status line when the last key came: what `A` goes by for a
    /// refusal ([`Pager::allow`]). None where a key came after it, or it was set and not yet drawn.
    was: Option<Said>,
    /// Whether something here asks the reader to allow it ([`Source::consent`], [`Opener::refused`]):
    /// `?` lists `allow-converter` only then.
    asks: bool,
    /// Whether the status line still reminds of the keys: until the first key.
    hint: bool,
    /// Whether the keys are on screen, in place of the pages (`?`).
    help: bool,
    /// Render the pages again even if nothing changed (`r`, Ctrl-L).
    rerender: bool,
    /// How the file shown stands on disk against what was read of it: the status line warns when
    /// it changed or is gone ([`Pager::watch_disk`]).
    disk: Disk,
    /// The settings this build declares, and their values, shared by every level.
    settings: Rc<Settings>,
    /// The settings what is shown has, by name: a key of another says so, and changes nothing.
    has: Vec<&'static str>,
    /// Whether what is shown is laid out once for any room, whatever its relayout settings (a
    /// presentation's steps): its source says it was laid out for no room ([`Source::laid_at`]).
    roomless: bool,
    /// Where a setting's values sit for the document shown in its room, by the setting's name, as
    /// the source says ([`Source::bounds`]): asked when the level is made.
    bounds: Vec<(&'static str, Bounds)>,
    /// A list's tiles' names, by tile, as a filter matches them ([`fold`]); none for a file's
    /// pages.
    names: Vec<String>,
    /// The pages' names, by page, as the status line says them after the page ([`Source::label`]):
    /// made printable and cut to [`MAX_LABEL`] characters; empty for a page without one, and none at
    /// all for a source that names no page, or a list.
    labels: Vec<String>,
    /// A list's filter by name (`/`), while it has one: `pages` are then the tiles that match.
    filter: Option<Filter>,
    /// Whether `pages` were picked by `--pages`: then no relayout, which would lay out other pages.
    picked: bool,
    /// What the document on screen is laid out at, for the status line (`width 72`): a relayout
    /// setting's value, said as its key says it, when it isn't the default. None in a list.
    laid: Option<String>,
    /// The value a relayout under way is for, said the same way, while it is.
    relaying: Option<String>,
    /// A file's search of its text (`/`), while it has one: typed, then kept.
    search: Option<Search>,
    /// Where to scroll to once the page's rows are known, if it isn't on screen: the match the reader
    /// went to, from its top to its bottom as shares of the page's height.
    reveal: Option<(f32, f32)>,
    /// The labels of the links on screen (`f`), while they are waited for or shown: they take the keys.
    hints: Option<Hints>,
    /// The link whose label was typed, and what for, until the pager takes it ([`Step::Follow`]).
    chosen: Option<(Link, Aim)>,
    /// Where the reader was before each link followed in this file, the last one last: `back` goes back
    /// through them, at most [`MAX_JUMPS`].
    jumps: Vec<Jump>,
    /// Where to scroll to once the page's rows are known: the place a link led to, as a share of the
    /// page's height, which comes a third of the way down the screen.
    land: Option<f32>,
}

/// A list narrowed to the tiles whose names hold some text, typed after `/`. The list is whole
/// when it shows (a container's files are all opened first), so no tile arrives later.
#[derive(Debug)]
struct Filter {
    /// What the names must hold, as typed: upper and lower case alike.
    text: String,
    /// Whether it is still being typed: then every key that types a character is part of it.
    typing: bool,
    /// The tiles it filters, in order: the list's, or those given (`--pages`).
    given: Vec<usize>,
    /// The tile chosen last, which while none matches is the one to come back near.
    last: Option<usize>,
    /// What Esc while typing puts back: the text kept before this `/`, if one was, and the tile
    /// chosen then.
    before: Option<String>,
    chosen_before: Option<usize>,
}

/// The settings this build declares ([`super::settings`]), and their values: they hold for the whole
/// run, a list and every file opened from it alike, so every level shares them.
#[derive(Debug, Default)]
struct Settings {
    declared: Vec<&'static Setting>,
    /// The formats whose files have each, by its name ([`super::having`]): what is said of a setting
    /// names them, the viewer knowing no format itself.
    having: Vec<(&'static str, Vec<&'static str>)>,
    values: std::cell::Cell<Values>,
    /// A value changed since the last draw: every page sent goes, whichever level draws next. Kept
    /// here, not in a level's `Nav`, so that leaving the level it changed in before the draw (`D`
    /// then Backspace, read together) doesn't lose it.
    changed: std::cell::Cell<bool>,
    /// The keys, in a file's pages and in a list: the viewer's defaults, and those the settings
    /// declared suggest for their commands ([`Keymaps`]). Built once, with the settings.
    keymaps: Keymaps,
    /// Whether what changes on disk is reloaded by itself (`--auto-reload`, `R`), in every level:
    /// the status line says `auto` while it is.
    auto_reload: std::cell::Cell<bool>,
    /// Whether the keys that turn pages stay at the end of a file opened from a list
    /// (`--at-file-end stay`), rather than go on into the list's next file.
    stay_at_end: std::cell::Cell<bool>,
    /// What the reader set in this run, for the autosave file ([`Saved`]): each setting's value that
    /// its own command set last, and of those the values that held; the list's zoom that a key set
    /// last, in any list; whether `R` turned auto-reload.
    set: std::cell::RefCell<Record>,
    tiles: std::cell::Cell<Option<Zoom>>,
    auto_turned: std::cell::Cell<bool>,
    /// What the reader allowed in this run (`A`): each option of names, with the name it took on.
    allowed: std::cell::RefCell<Vec<(&'static str, String)>>,
    /// How many times the reader allowed something in this run, for one file alone or not: what a
    /// level made before the last of them may be made again for ([`Pager::allowed_on`]).
    approvals: std::cell::Cell<usize>,
    /// Whether what the reader sets is saved at quit, to the autosave file.
    saves: std::cell::Cell<bool>,
    /// What a document's pictures were refused for, said once each on the status line, by name.
    refused: std::cell::RefCell<Vec<String>>,
}

/// The values that the reader set with a setting's own command, by the setting's name: the last
/// `asked`, and the last of those that `held`. A setting that only redraws holds at once; one whose
/// effect is a new layout holds once the document on screen is laid out at it ([`Settings::laid`]).
#[derive(Debug, Default)]
struct Record {
    asked: Vec<(&'static str, Value)>,
    held: Vec<(&'static str, Value)>,
}

/// In `values`, `name` at `value`, in place of the one there.
fn record(values: &mut Vec<(&'static str, Value)>, name: &'static str, value: Value) {
    values.retain(|(other, _)| *other != name);
    values.push((name, value));
}

/// What `item`'s file asks the reader to allow, where it is a page that asks ([`Source::consent`]):
/// a file opened, or a list's file once it is.
fn asking(item: &Item) -> Option<Consent> {
    match item {
        Item::File(pages) => pages.source.consent(),
        Item::Later { later, .. } => later.peek()?.ok()?.consent(),
        Item::Container { .. } => None,
    }
}

/// Whether the reader has allowed what `item` opened without ([`Source::allowed_since`]): what it
/// shows is no longer what its file shows.
pub(super) fn allowed_since(item: &Item) -> bool {
    match item {
        Item::File(pages) => pages.source.allowed_since(),
        Item::Later { later, .. } => later.peek().and_then(Result::ok).is_some_and(|source| source.allowed_since()),
        Item::Container { .. } => false,
    }
}

/// Whether `item` is a list's file being opened now, maybe from before the reader allowed something.
fn opening(item: &Item) -> bool {
    matches!(item, Item::Later { later, .. } if later.opening())
}

/// What a draw put on screen, for [`seen`]: whether every page on screen is ready, and placed with
/// none failed; whether help is over them; and whether they are a list's tiles, or the tile of a
/// file gone into, shown until the file is laid out again ([`Source::tile`]).
#[derive(Clone, Copy)]
struct Shows {
    ready: bool,
    placed: bool,
    help: bool,
    list: bool,
    tile: bool,
}

/// The level `level` if a draw that `shows` it put its file's card on screen whole, for a consent
/// for its file alone ([`Pager::seen`]): every page placed, none failed, no help over them, and its
/// file's own pages, never a tile's, whose card says less.
fn seen(level: u64, shows: Shows) -> Option<u64> {
    let Shows { ready, placed, help, list, tile } = shows;
    (ready && placed && !help && !list && !tile).then_some(level)
}

/// What `A` says where nothing asks to be allowed.
const NOTHING_TO_ALLOW: &str = "nothing here asks to be approved";

/// What the reader set in a run that the pager quit, for the autosave file: each setting's value
/// that its own command set last and that held, the list's zoom that a key set last, and auto-reload
/// as it was at quit, where `R` turned it. Nothing for what the reader didn't set.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Saved {
    pub(super) settings: Vec<(&'static str, Value)>,
    pub(super) tiles: Option<Zoom>,
    pub(super) auto_reload: Option<bool>,
    /// What `A` allowed: each option of names, with the name it took on.
    pub(super) allowed: Vec<(&'static str, String)>,
}

/// The moment a message has the whole status line for ([`Nav::notice`]): from when the pager first
/// sees it shown, for [`NOTICE`]. A key starts it over, for what that key says.
#[derive(Debug, Default)]
struct Moment(Option<Instant>);

impl Moment {
    /// A key was pressed: whatever it says has a moment of its own.
    fn key(&mut self) {
        self.0 = None;
    }

    /// When the moment under way is over, for the pager to wake then.
    fn due(&self) -> Option<Instant> {
        self.0
    }

    /// Whether the message shown, if one is, is to go at `now`: `shown`, how long it has, after it
    /// was first seen here. With none shown, there is no moment.
    fn over(&mut self, shown: Option<Duration>, now: Instant) -> bool {
        match (shown, self.0) {
            (None, _) => {
                self.0 = None;
                false
            }
            (Some(_), Some(until)) if now >= until => {
                self.0 = None;
                true
            }
            (Some(_), Some(_)) => false,
            (Some(lasts), None) => {
                self.0 = now.checked_add(lasts);
                false
            }
        }
    }
}

/// What a setting's keys say on a file that hasn't it, where no format is said to have it: the
/// backends' own tests keep a build from getting here.
const NOT_HERE: &str = "not for this file";

impl Settings {
    /// The settings `declared`, the formats `having` each, at `values`, and the keymaps their keys
    /// make with the viewer's.
    #[cfg(test)]
    fn of(declared: Vec<&'static Setting>, having: Vec<(&'static str, Vec<&'static str>)>, values: Values) -> Self {
        Self::with(Keymaps::new(&declared), declared, having, values)
    }

    /// The settings `declared`, the formats `having` each, at `values`, with `keymaps`: the keys of
    /// the run, the reader's config's among them.
    fn with(keymaps: Keymaps, declared: Vec<&'static Setting>, having: Vec<(&'static str, Vec<&'static str>)>, values: Values) -> Self {
        Self { keymaps, declared, having, values: std::cell::Cell::new(values), ..Self::default() }
    }

    /// The reader set `setting` to `value` with its own command: it holds at once when it only
    /// redraws.
    fn asked(&self, setting: &Setting, value: Value) {
        let mut set = self.set.borrow_mut();
        record(&mut set.asked, setting.name, value);
        if setting.effect != Effect::Relayout {
            record(&mut set.held, setting.name, value);
        }
    }

    /// The document on screen, which `has` these settings, is laid out at `laid`: a value the reader
    /// asked of one whose effect is a new layout holds once it is laid out at it.
    fn laid(&self, has: &[&'static str], laid: Values) {
        let mut set = self.set.borrow_mut();
        let Record { asked, held } = &mut *set;
        for setting in self.declared.iter().filter(|setting| setting.effect == Effect::Relayout && has.contains(&setting.name)) {
            let at = laid.get(setting.name).unwrap_or(setting.default);
            if asked.iter().any(|(name, value)| *name == setting.name && *value == at) {
                record(held, setting.name, at);
            }
        }
    }

    /// A layout failed, and the values went back to `laid`'s: what the reader asked of a setting that
    /// is laid out did not hold, and the value that held before it is the one asked.
    fn put_back(&self, has: &[&'static str]) {
        let mut set = self.set.borrow_mut();
        let Record { asked, held } = &mut *set;
        for setting in self.declared.iter().filter(|setting| setting.effect == Effect::Relayout && has.contains(&setting.name)) {
            asked.retain(|(name, _)| *name != setting.name);
            if let Some(before) = held.iter().find(|(name, _)| *name == setting.name) {
                asked.push(*before);
            }
        }
    }

    /// What the reader set in this run, as the pager quits.
    fn saved(&self) -> Saved {
        let auto_reload = self.auto_turned.get().then(|| self.auto_reload.get());
        Saved { settings: self.set.borrow().held.clone(), tiles: self.tiles.get(), auto_reload, allowed: self.allowed.borrow().clone() }
    }

    /// The formats whose files have `setting`, if any lists it.
    fn formats(&self, setting: &Setting) -> Option<&[&'static str]> {
        self.having.iter().find(|(name, _)| *name == setting.name).map(|(_, formats)| formats.as_slice())
    }

    /// What `setting`'s keys say on a file that hasn't it, or in a `list` none of whose files has:
    /// that it doesn't do what the files that have it do ([`Setting::does`]), and the first two of
    /// the formats that do, `this format doesn't go dark (Markdown, HTML and others do)`. Short, and
    /// still more than the status line has room for beside the rest: it is said on the whole line,
    /// for a moment ([`Nav::notice`]).
    fn not_here(&self, setting: &Setting, list: bool) -> String {
        let these = if list { "these files don't" } else { "this format doesn't" };
        self.formats(setting).map_or_else(|| NOT_HERE.to_owned(), |formats| format!("{these} {} ({})", setting.does, super::some_do(formats)))
    }

    /// `setting`'s line in `?`: what its keys do ([`Setting::help`]), the commands it names turned
    /// into the keys `keymap` binds to them ([`Keymap::fill`]), then the formats they do it to, the
    /// first two of them ([`super::shortly`]): `light on dark, or dark on light (Markdown, HTML and
    /// others)`.
    fn help(&self, setting: &Setting, keymap: &Keymap) -> String {
        let says = keymap.fill(setting.help);
        self.formats(setting).map_or_else(|| says.clone(), |formats| format!("{says} ({})", super::shortly(formats)))
    }
}

/// The relayout settings `source` has (`has`) and is laid out at a value of that isn't the default, or
/// that is past its most here: for the status line, said as the keys say the value, with what a number
/// past its most here is laid out at (`bounds`), `font 100% (80%)` too. None otherwise.
fn laid_at(settings: &Settings, source: &dyn Source, has: &[&str], bounds: &[(&'static str, Bounds)]) -> Option<String> {
    let (laid, _) = source.laid_at();
    let relayout = settings.declared.iter().filter(|setting| setting.effect == Effect::Relayout && has.contains(&setting.name));
    let shown = relayout.filter_map(|setting| {
        let bounds = bounds_of(bounds, setting.name);
        let past = |value: &Value| matches!((value, bounds.and_then(|bounds| bounds.most)), (Value::Number(n), Some(most)) if *n > most);
        let value = laid.get(setting.name).filter(|value| *value != setting.default || past(value))?;
        Some(said_in(setting, value, bounds))
    });
    shown.reduce(|all, one| format!("{all} · {one}"))
}

/// Where the settings `source` has (`has`) sit for it shown in `room` with `values`, by name, as the
/// source says ([`Source::bounds`]): those it has a say over.
fn bounds_in(settings: &Settings, source: &dyn Source, has: &[&'static str], room: Room, values: Values) -> Vec<(&'static str, Bounds)> {
    let declared = settings.declared.iter().filter(|setting| has.contains(&setting.name));
    declared.filter_map(|setting| Some((setting.name, source.bounds(setting.name, room, values)?))).collect()
}

/// Setting `name`'s bounds among `bounds`, if the source said any.
fn bounds_of(bounds: &[(&'static str, Bounds)], name: &str) -> Option<Bounds> {
    bounds.iter().find(|(setting, _)| *setting == name).map(|(_, bounds)| *bounds)
}

/// The widest `?`'s column of keys is. A command with more keys than fit it (a screen down has
/// four) has what it does after them, further right: its own line's, not every line's.
const KEYS_COLUMN: usize = 17;

/// A line of `?`: its keys, what they do, and whether they do nothing on what is shown.
type Listed = (String, String, bool);

/// How `?` writes the keys that do nothing on what is shown, and how it goes back to the rest:
/// faint (SGR 2), which a terminal makes of its own colours, so it reads on a light background
/// and on a dark one, in a pane of tmux and as text cells too, where the keys are text like any
/// other; a terminal that has no faint shows them as the rest.
const FAINT: (&str, &str) = ("\x1b[2m", "\x1b[22m");

/// `?` as it is written, under its title, in a window `width` characters wide with `rows` rows for
/// it: each of `help`'s lines, its keys and then what they do, in two columns, the first as wide as
/// the longest keys of [`KEYS_COLUMN`] characters or fewer; each row with whether it is one of keys
/// that do nothing here. What a line says goes on over as many rows as it takes, under its column,
/// so that none is cut; unless the keys then take more rows than there are, and then each line is
/// one row, to be cut where it is too long, so that every key is still listed.
fn keys_listed(help: &[Listed], width: usize, rows: usize) -> Vec<(String, bool)> {
    let column = help.iter().map(|(keys, ..)| chars(keys)).filter(|keys| *keys <= KEYS_COLUMN).max().unwrap_or(0);
    let title = || std::iter::once((String::from("Keys"), false));
    let indent = column.saturating_add(5);
    let wrapped: Vec<(String, bool)> = title()
        .chain(help.iter().flat_map(|(keys, what, idle)| {
            let start = format!("  {keys:<column$}   ");
            let over = wrap(what, width.saturating_sub(chars(&start)), width.saturating_sub(indent));
            let rows = over
                .into_iter()
                .enumerate()
                .map(move |(n, row)| if n == 0 { format!("{start}{row}") } else { format!("{}{row}", " ".repeat(indent)) });
            rows.map(|row| (row, *idle)).collect::<Vec<_>>()
        }))
        .collect();
    if wrapped.len() <= rows {
        return wrapped;
    }
    title().chain(help.iter().map(|(keys, what, idle)| (format!("  {keys:<column$}   {what}"), *idle))).collect()
}

/// `text` over as many rows as its words take, the first of `first` characters at most and the
/// others of `rest`: at least one row, the first empty where its first word doesn't fit it. A word
/// longer than a row has a row to itself.
fn wrap(text: &str, first: usize, rest: usize) -> Vec<String> {
    let mut rows = vec![String::new()];
    for word in text.split(' ') {
        let on_first = rows.len() == 1;
        let room = if on_first { first } else { rest };
        let Some(row) = rows.last_mut() else { break };
        let taken = if row.is_empty() { 0 } else { chars(row).saturating_add(1) };
        // On this row where it fits; and where it fits no row, or only this one is to be had, on a
        // row to itself. Nothing on the first row yet, and no room there: on from the next.
        let alone = row.is_empty() && !(on_first && chars(word) <= rest);
        if taken.saturating_add(chars(word)) <= room || alone {
            if !row.is_empty() {
                row.push(' ');
            }
            row.push_str(word);
        } else {
            rows.push(word.to_owned());
        }
    }
    rows
}

/// A setting's line in `?`, its keys as `keymap` binds its commands: the one that cycles it, or the
/// two that step it, and with numbers, one typed before the one that steps up (`[ ]  12]`). None for a
/// setting with no command of its own, which the zoom's reach ([`Keys::Zoom`]).
fn setting_keys(keymap: &Keymap, setting: &'static Setting) -> Option<String> {
    match setting.keys {
        Keys::Cycle(_) => Some(keymap.each(&[Command::Setting(setting, Turn::Next)])),
        Keys::Step(..) => {
            let (down, up) = (Command::Setting(setting, Turn::Down), Command::Setting(setting, Turn::Up));
            let keys = keymap.beside(&[down, up]);
            Some(if setting.numbers.is_some() { format!("{keys}  {}", keymap.numbered(12, up)) } else { keys })
        }
        Keys::Zoom => None,
    }
}

/// What `setting` at `value` is said as: a named value's own words, or `width 72`.
pub(super) fn said(setting: &Setting, value: Value) -> String {
    match value {
        Value::Named(name) => setting.named.iter().find(|named| named.name == name).map_or(name, |named| named.says).to_owned(),
        Value::Number(number) => format!("{} {number}{}", setting.name, setting.numbers.map_or("", |numbers| numbers.unit)),
    }
}

/// What `setting` at `value` is said as on a document shown in a room, where `bounds` say its values
/// sit there: as [`said`], and a number past the most a number is laid out at there says what it is
/// laid out at instead, `width 120 (window)`.
fn said_in(setting: &Setting, value: Value, bounds: Option<Bounds>) -> String {
    let said = said(setting, value);
    match (value, bounds.and_then(|bounds| bounds.most)) {
        (Value::Number(number), Some(most)) if number > most => match setting.named.first() {
            Some(named) => format!("{said} ({})", named.name),
            None => format!("{said} ({most}{})", setting.numbers.map_or("", |numbers| numbers.unit)),
        },
        _ => said,
    }
}

/// What turning `setting` one way (`turn`) does to its value `now`, with `count` typed before, on a
/// document whose values sit as `bounds` say in its room: the value it goes to, and what the reader is
/// told of it. A number typed sets a setting with numbers to it, within their range, and 0 to where the
/// setting says ([`Setting::zero`]). Otherwise a setting that cycles goes to the next named value, after
/// the last the first; one that steps to the next among the steps down or up ([`stepped`]), up to the
/// most the room holds. At an end the value stays, and the line says so; a number past the most here is
/// kept, and says so.
fn turned(setting: &Setting, bounds: Option<Bounds>, now: Value, turn: Turn, count: Option<&str>) -> (Value, String) {
    let says = |value: Value| said_in(setting, value, bounds);
    let at_end = |number: u32, end: &str| (Value::Number(number), format!("{}, the {end}", says(Value::Number(number))));
    if let (Some(numbers), Some(count)) = (setting.numbers, count) {
        // At most `MAX_TYPED` digits, so it fits; past the most, it is the most anyway.
        let wanted = count.parse::<u32>().unwrap_or(u32::MAX);
        if wanted == 0 {
            return (setting.zero, says(setting.zero));
        }
        let number = wanted.clamp(numbers.least, numbers.most.max(numbers.least));
        return if wanted > number {
            at_end(number, "most")
        } else if wanted < number {
            at_end(number, "least")
        } else {
            (Value::Number(number), says(Value::Number(number)))
        };
    }
    let value = match (setting.keys, setting.numbers, now) {
        (Keys::Cycle(_), ..) => {
            let at = setting.named.iter().position(|named| Value::Named(named.name) == now);
            let next = at.map_or(0, |at| at.saturating_add(1)).checked_rem(setting.named.len()).and_then(|next| setting.named.get(next));
            next.map_or(now, |named| Value::Named(named.name))
        }
        (Keys::Step(..) | Keys::Zoom, None, _) => now,
        (Keys::Step(..) | Keys::Zoom, Some(numbers), _) => {
            let up = turn != Turn::Down;
            // The most here: the room's, where it is under the setting's own.
            let (most, here) = match bounds.and_then(|bounds| bounds.most).filter(|most| *most < numbers.most) {
                Some(most) => (most.max(numbers.least), " here"),
                None => (numbers.most.max(numbers.least), ""),
            };
            let (end, name) = if up { (most, format!("most{here}")) } else { (numbers.least, "least".to_owned()) };
            match (stepped(setting.named, bounds.and_then(|bounds| bounds.named_at), Numbers { most, ..numbers }, now, up), now) {
                (Some(value), _) => value,
                (None, Value::Number(number)) if number > most => return (now, format!("{}, the {name}", says(now))),
                (None, Value::Number(_)) => return at_end(end, &name),
                (None, named) => return (named, format!("{}, the {name}", says(named))),
            }
        }
    };
    (value, says(value))
}

/// The value after `now` among a setting's steps, `up` or down, or `None` past the last: the multiples
/// of the step from the least to the most (the ends among them), and each of `named` set at `at` among
/// them, after the number equal to it, in their order. A number typed between two multiples steps to
/// either. A named value set nowhere steps to the least going up, the most going down.
fn stepped(named: &[Named], at: Option<u32>, numbers: Numbers, now: Value, up: bool) -> Option<Value> {
    let (least, most, step) = (numbers.least, numbers.most.max(numbers.least), numbers.step.max(1));
    // Where `now` sits: at which number, and for a named value, which among those set at it.
    let (number, here) = match now {
        Value::Number(number) => (number, None),
        Value::Named(name) => match (named.iter().position(|n| n.name == name), at) {
            (Some(i), Some(at)) => (at, Some(i)),
            _ => return Some(Value::Number(if up { least } else { most })),
        },
    };
    let set = || named.iter().enumerate().filter_map(|(i, _)| at.map(|at| (at, i)));
    let as_named = |(_, i): (u32, usize)| named.get(i).map(|n| Value::Named(n.name));
    if up {
        let next = (number < most).then(|| (number / step).saturating_add(1).saturating_mul(step).clamp(least, most));
        // Those set at this number after `now`, then those set before the next number, then it.
        let same = set().filter(|(at, i)| *at == number && here.is_none_or(|here| *i > here)).min();
        let between = set().filter(|(at, _)| *at > number && next.is_none_or(|next| *at < next)).min();
        same.or(between).and_then(as_named).or(next.map(Value::Number))
    } else {
        let previous = (number > least).then(|| (number.saturating_sub(1) / step).saturating_mul(step).clamp(least, most));
        // Those set at this number before `now`; the number itself, from a named value set at one of
        // the steps; those set since the previous number, the last first; then it.
        let same = here.and_then(|here| set().filter(|(at, i)| *at == number && *i < here).max());
        // Set past the most, a named value steps down to the most itself, never to a number out of range.
        let on_a_step = (least..=most).contains(&number) && (number == least || number == most || number % step == 0);
        let itself = (here.is_some() && on_a_step).then_some(Value::Number(number));
        let between = set().filter(|(at, _)| *at < number && previous.is_none_or(|previous| *at >= previous)).max();
        same.and_then(as_named).or(itself).or(between.and_then(as_named)).or(previous.map(Value::Number))
    }
}

impl Nav {
    fn new(pages: Vec<usize>, count: usize, zoom: Zoom) -> Self {
        Self {
            pages,
            at: 0,
            count,
            list: false,
            nested: false,
            in_list: None,
            from_end: false,
            top: 0,
            zoom,
            retile: false,
            window_cols: 0,
            // Until the first draw says how many it drew: as many as asked, so that a level made at a
            // count (a relayout's) is laid out and bounded in it from the start.
            per_row: if let Zoom::PerRow(n) = zoom { n.max(1) } else { 1 },
            grid_rows: 1,
            most_per_row: fit::MAX_PER_ROW,
            visible: 1,
            max_scroll: 0,
            scroll: 0,
            scroll_to: None,
            typed: String::new(),
            message: None,
            notice: None,
            reason: None,
            contents: None,
            drawn: std::cell::RefCell::default(),
            was: None,
            asks: false,
            hint: true,
            help: false,
            rerender: false,
            disk: Disk::Same,
            settings: Rc::default(),
            has: Vec::new(),
            roomless: false,
            bounds: Vec::new(),
            names: Vec::new(),
            labels: Vec::new(),
            filter: None,
            picked: false,
            laid: None,
            relaying: None,
            search: None,
            reveal: None,
            hints: None,
            chosen: None,
            jumps: Vec::new(),
            land: None,
        }
    }

    /// Whether the pages are to be made again: asked for here (`r`), or a setting's value changed,
    /// here or in a level left since. Taken: the next ask says no until either happens again.
    fn wants_rerender(&mut self) -> bool {
        let asked = std::mem::take(&mut self.rerender);
        self.settings.changed.take() || asked
    }

    /// What `pages` are called here: a list's are its tiles.
    fn unit(&self) -> &'static str {
        if self.list { "tile" } else { "page" }
    }

    /// What `?` shows here: the viewer's commands, each with the keys bound to it here, then the
    /// settings' this build declares, whatever is shown, then how to leave. One line for the zoom: its
    /// own, or on a document that has a setting on those keys ([`Keys::Zoom`]), that setting's in its
    /// place. A command no key is bound to isn't listed. With each, whether its keys do nothing on
    /// what is shown, by what the source says of itself and never by what kind of file it is: a
    /// setting it hasn't, or that isn't turned here ([`Nav::idle`]), and the contents of a file that
    /// declares no place for them.
    fn help_rows(&self) -> Vec<Listed> {
        let keymap = self.keymap();
        let lines = if self.list { commands::LIST_LINES } else { commands::PAGE_LINES };
        let leave = if self.nested { commands::BACK_LINES } else { commands::QUIT_LINES };
        let (zoomed, reflows) = (self.zoom_setting(), self.reflows());
        let said = |line: &Line| (keymap.shown(line), keymap.fill(line.says), false);
        let asked = |line: &&Line| self.asks || line.commands != commands::ALLOW_LINE.commands;
        let own = lines.iter().filter(asked).map(|line| match zoomed {
            Some(setting) if line.commands == commands::ZOOM => {
                (format!("{}  {}", keymap.beside(&commands::ZOOM), keymap.numbered(150, Command::ZoomIn)), self.settings.help(setting, keymap), false)
            }
            _ if reflows && line.commands == commands::PER_ROW => said(&commands::COLUMNS_LINE),
            _ if line.commands == commands::CONTENTS_LINE.commands => (keymap.shown(line), keymap.fill(line.says), self.contents.is_none()),
            _ => said(line),
        });
        let settings = self.settings.declared.iter().copied();
        let settings = settings.filter_map(|setting| Some((setting_keys(keymap, setting)?, self.settings.help(setting, keymap), self.idle(setting))));
        // The next file's line is idle in a file that no list opened.
        let leave = leave.iter().map(|line| match said(line) {
            (keys, says, _) if line.commands == commands::FILES_LINE.commands => (keys, says, self.in_list.is_none()),
            row => row,
        });
        let all = own.chain(settings).chain(leave).chain([said(&commands::HELP_LINE)]);
        all.filter(|(keys, ..)| !keys.is_empty()).collect()
    }

    /// [`Nav::help_rows`], each line's keys and what they do.
    #[cfg(test)]
    fn help_lines(&self) -> Vec<(String, String)> {
        self.help_rows().into_iter().map(|(keys, what, _)| (keys, what)).collect()
    }

    /// Whether `setting`'s commands change nothing here: what is shown hasn't the setting, or it
    /// is one a document is laid out again for, in a list or among pages picked, where its keys
    /// only say so ([`Nav::turn`]).
    fn idle(&self, setting: &Setting) -> bool {
        !self.has.contains(&setting.name) || (setting.effect == Effect::Relayout && (self.list || self.picked))
    }

    /// The setting the zoom keys go to here, if one does ([`Keys::Zoom`]): one this build declares,
    /// which what is shown has, on a document shown by itself (not a list, and not pages picked by
    /// `--pages`, as laid out).
    fn zoom_setting(&self) -> Option<&'static Setting> {
        if self.list || self.picked {
            return None;
        }
        self.settings.declared.iter().copied().find(|setting| setting.keys == Keys::Zoom && self.has.contains(&setting.name))
    }

    /// Pages to a row.
    fn row(&self) -> usize {
        usize::from(self.per_row.max(1))
    }

    /// Pages on screen: every row of them.
    fn per_screen(&self) -> usize {
        self.row().saturating_mul(usize::from(self.grid_rows.max(1)))
    }

    /// Where in `pages` the screen starts: at the start of the reader's row of pages (so two side
    /// by side are an even place and the odd one after it, the way a book's spreads pair them).
    /// Near the end, higher up, so the last row of pages is at the bottom of the screen, as `less`
    /// keeps the last line there. Either way the reader's page is on screen.
    fn first(&self) -> usize {
        if self.list {
            return self.list_first();
        }
        let row = self.row();
        let last = self.pages.len().saturating_sub(1);
        let last_screen = last.saturating_sub(last % row).saturating_sub(self.per_screen().saturating_sub(row));
        self.at.saturating_sub(self.at % row).min(last_screen)
    }

    /// In a list, where the screen starts: where it was, unless the tile chosen left it, and then
    /// as little further on or back as brings that tile's row on screen; near the end, higher up,
    /// so the last row is at the bottom.
    fn list_first(&self) -> usize {
        let (row, per) = (self.row(), self.per_screen());
        let row_of = |i: usize| i.saturating_sub(i % row);
        let last = self.pages.len().saturating_sub(1);
        let (at, top) = (row_of(self.at.min(last)), row_of(self.top.min(last)));
        let top = if at < top {
            at
        } else if at >= top.saturating_add(per) {
            at.saturating_add(row).saturating_sub(per)
        } else {
            top
        };
        top.min(row_of(last).saturating_add(row).saturating_sub(per))
    }

    /// The pages on screen, row by row (missing past the end).
    fn on_screen(&self) -> Vec<Option<usize>> {
        let first = self.first();
        (first..first.saturating_add(self.per_screen())).map(|i| self.pages.get(i).copied()).collect()
    }

    /// The pages worth having ready around the screen, nearest first: the next `ahead` screens,
    /// then the `behind` screens before.
    fn around(&self, ahead: usize, behind: usize) -> Vec<usize> {
        let per = self.per_screen();
        let first = self.first();
        let screen = |start: usize| (start..start.saturating_add(per)).filter_map(|i| self.pages.get(i).copied());
        // Both stop at the ends of the list, however many screens are asked for.
        let next = (1..=ahead).map(|k| first.saturating_add(k.saturating_mul(per))).take_while(|start| *start < self.pages.len()).flat_map(screen);
        let before = (1..=behind).map_while(|k| first.checked_sub(k.saturating_mul(per))).flat_map(screen);
        next.chain(before).collect()
    }

    fn key(&mut self, key: Key) -> Step {
        self.message = None;
        self.was = self.drawn.take();
        self.notice = None;
        self.hint = false;
        if let Some(search) = self.search.as_mut() {
            search.heard();
        }
        // Any key leaves the keys, but Ctrl-C, which still quits.
        if std::mem::take(&mut self.help) && key != Key::Interrupt {
            return Step::Continue;
        }
        // The links' labels take every key, waited for or shown.
        if self.hints.is_some() {
            return self.hints_key(key);
        }
        // A filter being typed takes every key that types a character.
        if self.filter.as_ref().is_some_and(|filter| filter.typing) {
            return self.filter_key(key);
        }
        // And so does a search.
        if self.search.as_ref().is_some_and(Search::typing) {
            return self.search_key(key);
        }
        // The number typed before a key is no keymap's: its digits, and while there is one, Esc,
        // which drops it, and Backspace, which takes its last digit back.
        let typing = !self.typed.is_empty();
        match key {
            // Past MAX_TYPED digits, more are ignored.
            Key::Char(digit @ '0'..='9') => {
                if self.typed.len() < MAX_TYPED {
                    self.typed.push(digit);
                }
                Step::Continue
            }
            Key::Escape if typing => {
                self.typed.clear();
                Step::Continue
            }
            Key::Backspace if typing => {
                self.typed.pop();
                Step::Continue
            }
            // A key bound to nothing does nothing.
            key => self.command(key).map_or(Step::Continue, |command| self.run(command)),
        }
    }

    /// Whether the reader is among a list's tiles or a file's pages: whose keymap the keys are looked
    /// up in.
    fn mode(&self) -> Mode {
        if self.list { Mode::List } else { Mode::Pages }
    }

    /// The keys here.
    fn keymap(&self) -> &Keymap {
        self.settings.keymaps.of(self.mode())
    }

    /// The command `key` asks for here, with the number typed before it if there is one: none for a
    /// key bound to nothing.
    fn command(&self, key: Key) -> Option<Command> {
        self.keymap().command(key, !self.typed.is_empty())
    }

    /// Do `command`, whichever key asked: what it does with the number typed before it and without
    /// is the command's ([`Command::count`]). One that means nothing here does nothing. A number it
    /// had no use for goes with it: it never waits for a key further on, nor joins digits typed after
    /// it. Only a command to be run again ([`Step::Again`]) keeps it, for that run.
    fn run(&mut self, command: Command) -> Step {
        // A key past the file's end or its start hasn't moved the reader: the file stays at its end
        // through the relayout to come.
        let from_end = std::mem::take(&mut self.from_end);
        let step = self.run_command(command);
        if let Step::Past(_) = step {
            self.from_end = from_end;
        }
        if !matches!(step, Step::Again(_)) {
            self.typed.clear();
        }
        step
    }

    /// [`Nav::run`], but for what is left of the number typed.
    fn run_command(&mut self, command: Command) -> Step {
        if !command.applies(self.mode()) {
            return Step::Continue;
        }
        if command.count() == Count::Dropped {
            self.typed.clear();
        }
        // A document's font size, where it has one; the zoom everywhere else.
        if let (Command::ZoomIn | Command::ZoomOut, Some(setting)) = (command, self.zoom_setting()) {
            return self.turn(setting, if command == Command::ZoomIn { Turn::Up } else { Turn::Down }, command);
        }
        let typing = !self.typed.is_empty();
        let (row, per) = (self.row(), self.per_screen());
        let last = self.pages.len().saturating_sub(1);
        match command {
            Command::Help => self.help = true,
            Command::Quit => return Step::Quit,
            // A filter kept goes before the list does, and a search kept before the file does.
            Command::Back | Command::Leave if self.filter.is_some() => self.unfilter(self.chosen()),
            Command::Back | Command::Leave if self.search.is_some() => self.search = None,
            Command::Leave => return Step::Leave,
            Command::NextFile | Command::PreviousFile if self.in_list.is_some() => return Step::File(command == Command::NextFile),
            Command::NextFile | Command::PreviousFile => self.message = Some(NOT_FROM_A_LIST.into()),
            // The links followed are gone back through before the file is left.
            Command::Back => return self.back_step(),
            Command::GoTo if typing => self.go_typed(),
            Command::Copy => return self.pages.get(self.at).map_or(Step::Continue, |page| Step::ToClipboard(*page)),
            Command::CopyPath => return self.pages.get(self.at).map_or(Step::Continue, |page| Step::CopyPath(*page)),
            Command::OpenInApp => return self.pages.get(self.at).map_or(Step::Continue, |page| Step::Launch(*page)),
            Command::MorePerRow => self.per_row_key(true),
            Command::FewerPerRow => self.per_row_key(false),
            Command::Rerender => {
                self.rerender = true;
                return Step::Reload;
            }
            Command::ToggleAutoReload => return Step::AutoReload,
            Command::Allow => return Step::Allow(self.list.then(|| self.pages.get(self.at).copied()).flatten()),
            Command::Setting(setting, turn) => return self.turn(setting, turn, command),
            // In a list: from tile to tile, the screen following.
            Command::Open => return self.pages.get(self.at).map_or(Step::Continue, |tile| Step::Open(*tile)),
            Command::TileLeft => self.select(self.at.saturating_sub(1)),
            Command::TileRight => self.select(self.at.saturating_add(1)),
            Command::TileUp if self.at >= row => self.select(self.at.saturating_sub(row)),
            // Below, or on the last row, the last tile.
            Command::TileDown if self.at.saturating_add(row) <= last => self.select(self.at.saturating_add(row)),
            Command::TileDown if last / row > self.at / row => self.select(last),
            Command::TileUp | Command::TileDown => {}
            Command::ScreenDown if self.list => {
                self.top = self.first().saturating_add(per);
                self.select(self.at.saturating_add(per));
            }
            Command::ScreenUp if self.list => {
                self.top = self.first().saturating_sub(per);
                self.select(self.at.saturating_sub(per));
            }
            Command::GoTo if self.list => self.select(0),
            Command::Last if self.list => self.select(last),
            Command::ZoomIn if self.list => self.step_per_row(false),
            Command::ZoomOut if self.list => self.step_per_row(true),
            Command::Filter => self.start_filter(),
            // In a file's pages.
            Command::Follow => return Step::Hints(Aim::Follow),
            Command::CopyLink => return Step::Hints(Aim::Copy),
            Command::Contents if self.contents.is_some() => return Step::Contents,
            Command::Contents => self.message = Some(NO_CONTENTS.into()),
            // At a file's end or start, a page key goes on into the list's next file or its previous one.
            Command::ScreenDown | Command::Next | Command::NextPage if self.leaves(true, command == Command::ScreenDown) => return Step::Past(true),
            Command::ScreenUp | Command::Previous | Command::PreviousPage if self.leaves(false, command == Command::ScreenUp) => {
                return Step::Past(false);
            }
            Command::ScreenDown => self.forward(self.visible.max(1), per),
            Command::ScreenUp => self.back(self.visible.max(1), per),
            Command::ScrollDown => self.forward(STEP, row),
            Command::ScrollUp => self.back(STEP, row),
            // With a search kept, from match to match; the commands that turn pages still do.
            Command::Next if self.search.is_some() => self.step_match(true),
            Command::Previous | Command::PreviousMatch if self.search.is_some() => self.step_match(false),
            Command::PreviousMatch => self.message = Some(self.keymap().fill(NO_SEARCH)),
            Command::Next | Command::NextPage => self.go(self.first().saturating_add(per)),
            Command::Previous | Command::PreviousPage => self.go(self.first().saturating_sub(per)),
            Command::GoTo => self.go(0),
            Command::Last => self.go(usize::MAX),
            Command::ZoomIn => self.zoom_to(self.zoom.zoomed_in(self.per_row), "fully zoomed in"),
            Command::ZoomOut => self.zoom_to(self.zoom.zoomed_out(self.per_row, self.most_per_row), "fully zoomed out"),
            // A new query is typed, the text read for the search kept kept for it; with none, the
            // pager asks the source for its text.
            Command::Search => match self.search.as_mut() {
                Some(search) => search.edit(),
                None => return Step::Search,
            },
        }
        Step::Continue
    }

    /// What the status line says when a page that asks for `consent` opens: the key bound to
    /// `approve-tool`, and what it allows (`Press "A" to allow clv to use "dot"`). Nothing where no
    /// key is bound to it.
    fn allows(&self, consent: &Consent) -> Option<String> {
        let key = self.keymap().first(Command::Allow);
        let here = if consent.once { " for this file" } else { "" };
        (!key.is_empty()).then(|| format!("Press \"{key}\" to allow {} to use {}{here}", crate::NAME, printable(&consent.subject)))
    }

    /// What the status line says, whole and for a moment, when what is shown has a place where its
    /// contents are listed: what the source calls the place, and the key that goes there (`Contents:
    /// T`). Nothing where it has none, or no key is bound to the command here, as in a list.
    fn offer(&self) -> Option<String> {
        let (place, key) = (self.contents.as_ref()?, self.keymap().first(Command::Contents));
        (!key.is_empty()).then(|| format!("{}: {key}", place.called))
    }

    /// `back` with no search kept: back through the links followed, then out of the file.
    fn back_step(&self) -> Step {
        if self.jumps.is_empty() { Step::Back } else { Step::Return }
    }

    /// What `key` does while the links' labels are waited for or shown: a label's next letter
    /// narrows them, and the last one's chooses its link ([`Step::Follow`]); Backspace takes a letter
    /// back; Ctrl-C still quits; and Esc, or any key in no label, drops them and does nothing else,
    /// as any key does while they are waited for.
    fn hints_key(&mut self, key: Key) -> Step {
        let Some(hints) = self.hints.as_mut() else { return Step::Continue };
        match key {
            Key::Interrupt => return Step::Quit,
            Key::Char(c) if !hints.waiting() => match hints.letter(c) {
                Typed::More => {}
                Typed::Dropped => self.hints = None,
                Typed::Chosen(link) => {
                    self.chosen = Some((*link, hints.aim()));
                    self.hints = None;
                    return Step::Follow;
                }
            },
            Key::Backspace if hints.backspace() => {}
            _ => self.hints = None,
        }
        Step::Continue
    }

    /// The reader follows a link to the page at `index` in `pages`, `share` of the way down it, from
    /// `from`, which `back` comes back to: the place comes a third of the way down the screen, where the
    /// page scrolls. Of the places to come back to, the last [`MAX_JUMPS`] are kept.
    fn jump(&mut self, index: usize, share: Option<f32>, from: Jump) {
        if self.jumps.len() >= MAX_JUMPS {
            self.jumps.remove(0);
        }
        self.jumps.push(from);
        self.go(index);
        // Only a page alone on screen scrolls.
        self.land = share.filter(|_| self.first() == index);
    }

    /// `/` in a file's pages: a search to type, of `texts`, the source's text; or with none, a word
    /// that there is none to search.
    /// The search, taken for the document laid out again ([`Search::relaid`]), and whether the match
    /// the reader is on is on screen, for the view to follow it there.
    fn take_search(&mut self) -> Option<(Search, bool)> {
        let on_screen: Vec<usize> = self.on_screen().into_iter().flatten().collect();
        let screen = search::Screen { top: on_screen.first().copied().unwrap_or(0), pages: &on_screen, near: &[], visible: self.part_shown() };
        let follow = self.search.as_ref().is_some_and(|search| search.showing(&screen));
        self.search.take().map(|search| (search, follow))
    }

    fn start_search(&mut self, texts: Option<Box<dyn Texts>>) {
        match texts {
            Some(texts) => self.search = Some(Search::new(texts, &self.pages, self.count)),
            None => self.message = Some(NO_TEXT.into()),
        }
    }

    /// What `key` does while a search is typed: a character is part of it, the matches counted as
    /// it is typed, the view where it was; Backspace takes the last one back; Enter keeps the
    /// search, and goes to the first match from the top of the screen; Esc puts back the search kept
    /// before `/`, if one was, or leaves no search, as Backspace and Enter do with nothing typed.
    /// Ctrl-C still quits, and no other key does anything.
    fn search_key(&mut self, key: Key) -> Step {
        let Some(search) = self.search.as_mut() else { return Step::Continue };
        let empty = search.query().is_empty();
        match key {
            Key::Interrupt => return Step::Quit,
            // Past MAX_FILTER characters, more are ignored.
            Key::Char(c) if !c.is_control() && search.query().chars().count() < MAX_FILTER => search.typed(c),
            Key::Backspace if !empty => search.backspace(),
            Key::Enter if !empty => {
                let on_screen: Vec<usize> = self.on_screen().into_iter().flatten().collect();
                let screen =
                    search::Screen { top: on_screen.first().copied().unwrap_or(0), pages: &on_screen, near: &[], visible: self.part_shown() };
                let go = self.search.as_mut().and_then(|search| search.enter(&screen));
                self.go_to_match(go);
            }
            Key::Escape if search.cancel() => {}
            Key::Backspace | Key::Enter | Key::Escape => self.search = None,
            _ => {}
        }
        Step::Continue
    }

    /// `n` (`forward`) or `N` with a search kept: to the next match or the one before, or as many on
    /// as the number typed before it.
    fn step_match(&mut self, forward: bool) {
        // At most `MAX_TYPED` digits: it fits.
        let count = std::mem::take(&mut self.typed).parse::<usize>().unwrap_or(1);
        let on_screen: Vec<usize> = self.on_screen().into_iter().flatten().collect();
        let screen = search::Screen { top: on_screen.first().copied().unwrap_or(0), pages: &on_screen, near: &[], visible: self.part_shown() };
        let go = self.search.as_mut().and_then(|search| search.step(forward, count, &screen));
        self.go_to_match(go);
    }

    /// The view where a match is, if `go` says where: its page brought on screen if it isn't, and,
    /// where the page scrolls, the match scrolled into view once the page's rows are known.
    fn go_to_match(&mut self, go: Option<search::Go>) {
        let Some(go) = go else { return };
        let Some(index) = self.pages.iter().position(|page| *page == go.page) else { return };
        let first = self.first();
        if !(first..first.saturating_add(self.per_screen())).contains(&index) {
            self.go(index);
        }
        // Only a page alone on screen scrolls.
        self.reveal = go.span.filter(|_| self.first() == index);
    }

    /// Take what the search's source has read, and match it, a little at a time: whether the status
    /// line has news, and whether the pages do (the view went to a match, or a page's tint changed).
    /// `size_of` is a page's size, as the source says it.
    fn search_on(&mut self, size_of: &dyn Fn(usize) -> Option<(f32, f32)>) -> (bool, bool) {
        if self.search.is_none() {
            return (false, false);
        }
        let on_screen: Vec<usize> = self.on_screen().into_iter().flatten().collect();
        let near = self.around(AHEAD, BEHIND);
        let screen = search::Screen { top: on_screen.first().copied().unwrap_or(0), pages: &on_screen, near: &near, visible: self.part_shown() };
        let Some(polled) = self.search.as_mut().map(|search| search.poll(&screen, size_of)) else { return (false, false) };
        let moved = polled.go.is_some();
        self.go_to_match(polled.go);
        let said = polled.said.is_some();
        if let Some(said) = polled.said {
            self.message = Some(said);
        }
        (polled.changed || said, moved || polled.tinted)
    }

    /// The part of the first page on screen that shows, where it is taller than the window: from
    /// where it starts to where it ends, as shares of the page's height, by the last draw's rows.
    /// `None` for a page all on screen.
    fn part_shown(&self) -> Option<(f32, f32)> {
        if self.max_scroll == 0 {
            return None;
        }
        let rows = f32::from(self.visible) + f32::from(self.max_scroll);
        let top = f32::from(self.scroll.min(self.max_scroll));
        Some((top / rows, (top + f32::from(self.visible)) / rows))
    }

    /// Page `page`'s tint, where a search kept has matches on it, and whether it is the one the page
    /// holds now ([`Search::tint`]). None without a search.
    fn tint(&self, page: usize) -> (Option<Rc<search::Tint>>, bool) {
        self.search.as_ref().map_or((None, true), |search| search.tint(page))
    }

    /// A setting's command: turn it one way. A number typed before it is used up by a setting with
    /// numbers, whatever happens, and left as it is by one without. On what hasn't the setting, which
    /// formats have it is said ([`Settings::only`]) and nothing changes; a relayout setting's in a list,
    /// or with `--pages`, says why nothing changes either. Otherwise its value changes and the reader is
    /// told what it is now: a redraw setting's pages are made again, and a document whose layout isn't
    /// at a relayout setting's value is laid out again when it is on screen ([`Pager::relayout`]).
    ///
    /// On a document laid out in columns, turning a setting that says how wide a page is
    /// ([`Setting::sets_width`]) sets the pages to a row back to `auto` first, and `command`, which
    /// asked, is run again once the bounds are those of the room at `auto` ([`Step::Again`]); `0`
    /// before it changes only its own.
    fn turn(&mut self, setting: &'static Setting, turn: Turn, command: Command) -> Step {
        let settings = self.settings.clone();
        let zero = self.typed.parse::<u32>().ok() == Some(0);
        if setting.sets_width && self.has.contains(&setting.name) && self.columns().is_some() && !zero {
            self.zoom_to(Some(Zoom::Auto), "");
            return Step::Again(command);
        }
        let count = setting.numbers.and_then(|_| (!self.typed.is_empty()).then(|| std::mem::take(&mut self.typed)));
        if !self.has.contains(&setting.name) {
            self.notice = Some(settings.not_here(setting, self.list));
            return Step::Continue;
        }
        if self.idle(setting) {
            self.message = Some(if self.list { REFLOW_IN_LIST } else { REFLOW_WITH_PAGES }.into());
            return Step::Continue;
        }
        let mut values = settings.values.get();
        let now = values.get(setting.name).unwrap_or(setting.default);
        let (value, said) = turned(setting, bounds_of(&self.bounds, setting.name), now, turn, count.as_deref());
        if value != now && values.set(setting.name, value) {
            settings.values.set(values);
            settings.asked(setting, value);
            if setting.effect == Effect::Redraw {
                settings.changed.set(true);
            }
        }
        self.message = Some(said);
        Step::Continue
    }

    /// Whether a page key, `forward` or back, goes past this file's end or its start: in a file opened
    /// from a list with `--at-file-end next`, no search kept, on the last screen of pages (the first),
    /// and for a key that `scrolls` (`screen-down`, `screen-up`) with nothing left to scroll that way.
    /// `scroll` may be past `max_scroll` until a draw takes it back ([`Nav::back`]).
    fn leaves(&self, forward: bool, scrolls: bool) -> bool {
        if self.list || self.search.is_some() || self.in_list.is_none() || self.settings.stay_at_end.get() {
            return false;
        }
        if forward {
            (!scrolls || self.scroll >= self.max_scroll) && self.first().saturating_add(self.per_screen()) >= self.pages.len()
        } else {
            (!scrolls || self.scroll == 0) && self.first() == 0
        }
    }

    /// Whether all the file's pages fit on one screen, with nothing to scroll, by the last draw.
    fn one_screen(&self) -> bool {
        self.max_scroll == 0 && self.first() == 0 && self.per_screen() >= self.pages.len()
    }

    /// In a list, choose the tile at `index`, or the last: the screen follows it.
    fn select(&mut self, index: usize) {
        self.at = index.min(self.pages.len().saturating_sub(1));
        self.top = self.first();
    }

    /// Down `rows` image rows; from the bottom of the screen's pages, on `pages` pages.
    fn forward(&mut self, rows: u16, pages: usize) {
        let next = self.first().saturating_add(pages);
        if self.scroll < self.max_scroll {
            self.scroll = self.scroll.saturating_add(rows).min(self.max_scroll);
        } else if next < self.pages.len() {
            self.at = next;
            self.scroll = 0;
        }
    }

    /// Up `rows` image rows; from the top of the screen's pages, back `pages` pages, to the
    /// bottom of the first.
    fn back(&mut self, rows: u16, pages: usize) {
        let first = self.first();
        if self.scroll > 0 {
            self.scroll = self.scroll.saturating_sub(rows);
        } else if first > 0 {
            self.at = first.saturating_sub(pages);
            self.scroll = u16::MAX;
        }
    }

    /// `,` (`more`) or `.`: one page more to a row, or one fewer, as the zoom does (`-` and `+`): from
    /// one page, the width; in a list, one tile to a row at the least, never the width. A number typed
    /// before it sets that many, as far as the window takes, and 0 goes back to `auto`.
    fn per_row_key(&mut self, more: bool) {
        if !self.typed.is_empty() {
            let typed = std::mem::take(&mut self.typed);
            // At most `MAX_TYPED` digits: past u32, it is past the most anyway.
            let wanted = typed.parse::<u32>().unwrap_or(u32::MAX);
            let most = self.most_per_row.max(1);
            let n = u16::try_from(wanted).unwrap_or(u16::MAX).min(most);
            if n == 0 {
                // `0.` changes only the count.
                self.zoom_to(Some(Zoom::Auto), "");
                return;
            }
            self.zoom_to(Some(Zoom::PerRow(n)), "");
            if wanted > u32::from(most) {
                self.message = Some("fully zoomed out".into());
            }
            self.width_gives_way();
            return;
        }
        if !more && self.reflows() && self.per_row <= 1 {
            // A reflowed page is never wider than the window: one to a row is as far in as it goes.
            self.message = Some("1 per row, the least".into());
            return;
        }
        let zoom = self.zoom;
        self.step_per_row(more);
        if self.zoom != zoom {
            self.width_gives_way();
        }
    }

    /// Whether what is shown is a document laid out for its room, by itself: one that has a relayout
    /// setting and says it is laid out for a room, not in a list, and not pages picked by `--pages` (as
    /// laid out, never laid out again).
    fn reflows(&self) -> bool {
        !self.list
            && !self.picked
            && !self.roomless
            && self.settings.declared.iter().any(|setting| setting.effect == Effect::Relayout && self.has.contains(&setting.name))
    }

    /// How many pages to a row a document laid out for its room is asked to be laid out in: the count
    /// asked; `None` at `auto`, or for anything else.
    fn columns(&self) -> Option<u16> {
        match self.zoom {
            _ if !self.reflows() => None,
            // A list's alone, never a document's.
            Zoom::Auto | Zoom::Tiles(_) => None,
            Zoom::Width => Some(1),
            Zoom::PerRow(n) => Some(n.max(1)),
        }
    }

    /// [`Nav::columns`] in `room`, the room the document is laid out for ([`Room::per_row`]): as many as it
    /// takes ([`fit::max_per_row`]), the count the grid draws once the window holds that room. Not the
    /// last draw's: a window that changes size changes the count laid out in as it changes the room, once
    /// it has held ([`Pager::watch_room`]), not at once and in the old room.
    fn columns_in(&self, room: &Room) -> Option<u16> {
        self.columns().map(|n| n.clamp(1, fit::max_per_row(room.cols)))
    }

    /// A count to a row was set, on a document laid out in columns: the settings that say how wide a
    /// page is ([`Setting::sets_width`]) go back to their default, as the last key wins.
    fn width_gives_way(&mut self) {
        if !self.reflows() {
            return;
        }
        let mut values = self.settings.values.get();
        let widths = self.settings.declared.iter().filter(|setting| setting.sets_width && self.has.contains(&setting.name));
        let mut changed = false;
        for setting in widths {
            if values.get(setting.name).is_some_and(|value| value != setting.default) {
                changed |= values.set(setting.name, setting.default);
                // The reader sees the width go: it is theirs, as the last key wins, and holds once
                // the count is laid out, as a width's key does ([`Settings::asked`]).
                self.settings.asked(setting, setting.default);
            }
        }
        if changed {
            self.settings.values.set(values);
        }
    }

    /// The count to a row back to `per_row`, what the document on screen is laid out in, after a layout
    /// that failed: the next step starts from what is on screen.
    fn put_back_columns(&mut self, per_row: Option<u16>) {
        let zoom = per_row.map_or(Zoom::Auto, Zoom::PerRow);
        if self.reflows() && self.columns() != per_row {
            self.zoom_to(Some(zoom), "");
        }
    }

    /// One page (or tile) more to a row (`more`), or one fewer: `-` and `+`, and `,` and `.`.
    fn step_per_row(&mut self, more: bool) {
        if more {
            self.zoom_to(self.zoom.zoomed_out(self.per_row, self.most_per_row), "fully zoomed out");
        } else if self.list {
            // As wide as the window is one to a row: a tile never scrolls.
            let zoom = (self.per_row > 1).then(|| Zoom::PerRow(self.per_row.saturating_sub(1)));
            self.zoom_to(zoom, "fully zoomed in");
        } else {
            self.zoom_to(self.zoom.zoomed_in(self.per_row), "fully zoomed in");
        }
    }

    /// Zoom to `zoom`, or, when there is no further to go, say so with `limit`. Keys before the
    /// next draw step by the new row of pages; the draw finds how many rows fit.
    fn zoom_to(&mut self, zoom: Option<Zoom>, limit: &str) {
        let Some(zoom) = zoom else {
            self.message = Some(limit.into());
            return;
        };
        self.zoom = zoom;
        self.scroll = 0;
        self.per_row = if let Zoom::PerRow(n) = zoom { n.max(1) } else { 1 };
        self.grid_rows = 1;
        // A list's count, set by a key, becomes the width it draws; `auto` stays `auto`. Saved as
        // that width at once, as the last draw's window gives it: a quit before the next draw saves
        // it too, and the draw keeps it again as it draws it ([`Nav::keep_tiles`]).
        self.retile = self.list && matches!(zoom, Zoom::PerRow(_));
        match zoom {
            Zoom::Auto if self.list => self.settings.tiles.set(Some(zoom)),
            Zoom::PerRow(n) if self.list => {
                let cols = self.window_cols;
                let width = fit::per_row_cols(cols, n.clamp(1, fit::max_per_row(cols))).max(1);
                self.settings.tiles.set(Some(Zoom::tiles(width)));
            }
            _ => {}
        }
    }

    /// The zoom of `from`, a level this one takes the place of or is gone into from, as it stands: a
    /// count that a key set in a list and that no draw has kept as a width yet is still to be kept
    /// ([`Nav::retile`]), at the window `from` last drew.
    fn zoomed_as(&mut self, from: &Nav) {
        self.zoom = from.zoom;
        self.retile = self.list && from.retile;
        self.window_cols = from.window_cols;
    }

    /// In a list, once the draw has made its tiles `cols` wide: a count a key set is kept as that
    /// width from now on ([`Nav::retile`]).
    fn keep_tiles(&mut self, cols: u16) {
        if self.list && std::mem::take(&mut self.retile) {
            self.zoom = Zoom::tiles(cols);
            self.settings.tiles.set(Some(self.zoom));
        }
    }

    /// To the top of the page at `index` in `pages`, or of the last one when past it.
    fn go(&mut self, index: usize) {
        self.at = index.min(self.pages.len().saturating_sub(1));
        self.scroll = 0;
    }

    /// To the page whose number was typed, if it is one being paged through; in a list, to that
    /// tile, if it matches the filter.
    fn go_typed(&mut self) {
        let wanted = self.typed.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
        let unit = self.unit();
        match wanted.map(|page| (page, self.pages.iter().position(|p| *p == page))) {
            Some((_, Some(index))) if self.list => self.select(index),
            Some((_, Some(index))) => self.go(index),
            Some((page, None)) if self.unmatched(page).is_some() => {
                self.message = self.unmatched(page).map(|filter| format!("{unit} {} doesn't match {filter}", self.typed));
            }
            Some((page, None)) if page < self.count => self.message = Some(format!("{unit} {} isn't one of the {unit}s given", self.typed)),
            _ => self.message = Some(format!("no {unit} {} (1–{})", self.typed, self.count)),
        }
        self.typed.clear();
    }

    /// How many tiles there are to filter, matching or not: the list's, or those given. The
    /// tiles keep the size these give them while filtered.
    fn listed(&self) -> usize {
        self.filter.as_ref().map_or(self.pages.len(), |filter| filter.given.len())
    }

    /// The filter, as the status line shows it, if `tile` is one of those given that it leaves out.
    fn unmatched(&self, tile: usize) -> Option<String> {
        let filter = self.filter.as_ref().filter(|filter| filter.given.contains(&tile) && !self.pages.contains(&tile))?;
        Some(format!("/{}", filter.text))
    }

    /// The tile chosen; while none matches the filter, the one chosen last.
    fn chosen(&self) -> Option<usize> {
        self.pages.get(self.at).copied().or_else(|| self.filter.as_ref().and_then(|filter| filter.last))
    }

    /// `/` in a list: a filter to type, from nothing, and the one kept, if there is one, for Esc.
    fn start_filter(&mut self) {
        self.typed.clear();
        let chosen = self.chosen();
        match self.filter.as_mut() {
            // A new filter, from nothing; Esc puts back the one kept.
            Some(filter) => {
                filter.before = Some(std::mem::take(&mut filter.text));
                filter.chosen_before = chosen;
                filter.typing = true;
                self.refilter(chosen);
            }
            None => {
                let given = self.pages.clone();
                self.filter = Some(Filter { text: String::new(), typing: true, given, last: chosen, before: None, chosen_before: chosen });
            }
        }
    }

    /// What `key` does while a filter is typed: a character is part of it, as the tiles narrow to
    /// those that match; Backspace takes the last one back; Enter keeps it; Esc puts back what was
    /// there before `/`. With nothing typed, Backspace and Enter leave no filter. The keys that move
    /// still move, among the tiles that match, and Ctrl-C still quits.
    fn filter_key(&mut self, key: Key) -> Step {
        let Some(filter) = self.filter.as_mut() else { return Step::Continue };
        let empty = filter.text.is_empty();
        match key {
            Key::Interrupt => return Step::Quit,
            // Past MAX_FILTER characters, more are ignored.
            Key::Char(c) if !c.is_control() && filter.text.chars().count() < MAX_FILTER => filter.text.push(c),
            Key::Char(c) if !c.is_control() => {}
            Key::Backspace if !empty => {
                filter.text.pop();
            }
            Key::Enter if !empty => filter.typing = false,
            Key::Backspace | Key::Enter => self.unfilter(self.chosen()),
            Key::Escape => self.cancel_filter(),
            // A key that types nothing: what it is bound to, if that moves among the tiles or
            // renders them again.
            _ => {
                let moves = |command: &Command| {
                    let tile = matches!(command, Command::TileLeft | Command::TileRight | Command::TileUp | Command::TileDown);
                    tile || matches!(command, Command::ScreenDown | Command::ScreenUp | Command::GoTo | Command::Last | Command::Rerender)
                };
                return self.command(key).filter(moves).map_or(Step::Continue, |command| self.run(command));
            }
        }
        self.refilter(self.chosen());
        Step::Continue
    }

    /// Esc while a filter is typed: the list as it was before `/`, with the filter kept then, if
    /// one was, and the tile chosen then.
    fn cancel_filter(&mut self) {
        let Some(filter) = self.filter.as_mut() else { return };
        let chosen = filter.chosen_before;
        match filter.before.take() {
            Some(text) => {
                filter.text = text;
                filter.typing = false;
                self.refilter(chosen);
            }
            None => self.unfilter(chosen),
        }
    }

    /// No filter: all the tiles given again, `chosen` chosen.
    fn unfilter(&mut self, chosen: Option<usize>) {
        if let Some(filter) = self.filter.as_mut() {
            filter.text.clear();
        }
        self.refilter(chosen);
        self.filter = None;
    }

    /// The tiles given that match the filter, in their order, in place of those before (all of
    /// them, with nothing typed): `chosen` stays chosen if it is one of them; otherwise the first
    /// after it among the tiles given, or the last before it. Its row stays where it was on
    /// screen, as far as the list allows.
    fn refilter(&mut self, chosen: Option<usize>) {
        let row = self.row();
        let rows_down = (self.at / row).saturating_sub(self.first() / row);
        let Some(filter) = self.filter.as_mut() else { return };
        let needle = fold(&filter.text);
        let from = chosen.and_then(|tile| filter.given.iter().position(|t| *t == tile)).unwrap_or(0);
        let (mut pages, mut at) = (Vec::new(), None);
        for (i, &tile) in filter.given.iter().enumerate() {
            if self.names.get(tile).map_or("", String::as_str).contains(&needle) {
                if at.is_none() && i >= from {
                    at = Some(pages.len());
                }
                pages.push(tile);
            }
        }
        filter.last = chosen;
        self.pages = pages;
        self.at = at.unwrap_or(usize::MAX).min(self.pages.len().saturating_sub(1));
        self.top = (self.at / row).saturating_sub(rows_down).saturating_mul(row);
        self.top = self.first();
    }

    /// For a draw: `per_row` pages to a row in `grid_rows` rows, of at most `most_per_row` to a
    /// row in this window.
    fn grid(&mut self, per_row: u16, grid_rows: u16, most_per_row: u16) {
        self.per_row = per_row.max(1);
        self.grid_rows = grid_rows.max(1);
        self.most_per_row = most_per_row.max(1);
        self.top = self.first();
    }

    /// After a draw: `visible` of the first page's `rows` image rows are on screen. Keeps `scroll`
    /// in range, after taking it where `scroll_to` asked, now that the rows are known.
    fn shown(&mut self, visible: u16, rows: u16) {
        self.visible = visible;
        self.max_scroll = rows.saturating_sub(visible);
        if let Some(share) = self.scroll_to.take() {
            // A share of the rows, so within them.
            self.scroll = (share.clamp(0.0, 1.0) * f32::from(rows)).round() as u16;
        }
        if let Some(share) = self.land.take() {
            // A share of the rows, so within them: the place a link led to, a third of the way down
            // the screen, as far as the page scrolls.
            let top = (share.clamp(0.0, 1.0) * f32::from(rows)) as u16;
            self.scroll = top.saturating_sub(visible / 3);
        }
        if let Some((top, bottom)) = self.reveal.take() {
            // Shares of the rows, so within them. A match off screen comes a third of the way down it,
            // as far as the page scrolls; one on screen leaves the view where it is.
            // Its first row, and the row after its last (a hundredth of a row is the arithmetic's).
            let rows_down = |share: f32| share.clamp(0.0, 1.0) * f32::from(rows);
            let (top, bottom) = (rows_down(top) as u16, (rows_down(bottom) - 0.01).ceil().max(0.0) as u16);
            if top < self.scroll || bottom > self.scroll.saturating_add(visible) {
                self.scroll = top.saturating_sub(visible / 3);
            }
        }
        self.scroll = self.scroll.min(self.max_scroll);
    }

    /// The status line for a window `cols` wide: exactly that many characters, none of them a
    /// control character (the name and the messages may come from anywhere). The right side is
    /// at the same place whatever the reader does: where the reader is, padded to the widest it
    /// gets in this document, what the document is laid out at when that isn't the default
    /// (`width 72`, with `…` after it while it is laid out again), the zoom, and the key for the
    /// keys; `…` before them while pages render. A narrow window drops the layout, then the zoom,
    /// then the key. On the left, the name, cut short in its middle to leave room for a message,
    /// which ends two spaces before the right side. Until the first key, the message is the
    /// reminder of the keys, as much of it as fits. A list's filter takes the message's place:
    /// always while it is typed, otherwise when there is no message. A file's search does while it is
    /// typed (`/word 17…`), and kept, comes before the message (`/word 3/17`). A file changed on
    /// disk since it was read is said before all of them ([`Nav::warnings`]). The tests read it as
    /// text; the terminal gets it painted ([`Nav::painted`]).
    #[cfg(test)]
    fn status(&self, name: &str, cols: u16, rendering: bool) -> String {
        self.status_warned(name, cols, rendering).0
    }

    /// The status line as the terminal gets it, its colours with it: in reverse video, and the
    /// warning that the file changed on disk, if there is one, black on yellow.
    /// The message it holds is taken as drawn ([`Nav::drawn`]).
    fn painted(&self, name: &str, cols: u16, rendering: bool) -> Vec<u8> {
        let (line, warning, shown) = self.status_warned(name, cols, rendering);
        self.drawn.replace(self.message.clone().map(|message| Said { message, shown: shown.unwrap_or_default() }));
        let byte = |at: usize| line.char_indices().nth(at).map_or(line.len(), |(byte, _)| byte);
        let mut out = b"\x1b[7m".to_vec();
        match warning {
            Some((start, end)) => {
                let (start, end) = (byte(start), byte(end));
                out.extend_from_slice(line.get(..start).unwrap_or_default().as_bytes());
                out.extend_from_slice(b"\x1b[0;1;30;43m");
                out.extend_from_slice(line.get(start..end).unwrap_or_default().as_bytes());
                out.extend_from_slice(b"\x1b[0;7m");
                out.extend_from_slice(line.get(end..).unwrap_or_default().as_bytes());
            }
            None => out.extend_from_slice(line.as_bytes()),
        }
        out.extend_from_slice(b"\x1b[0m");
        out
    }

    /// The warning that the notice shown starts with, if it does: why the file went to its backend
    /// ([`Nav::reason`]).
    fn warned(&self) -> Option<&str> {
        let reason = self.reason.as_deref()?;
        self.notice.as_deref().is_some_and(|notice| notice.starts_with(reason)).then_some(reason)
    }

    /// How long the notice shown has the status line, if one is shown: longer for a warning.
    fn notice_lasts(&self) -> Option<Duration> {
        self.notice.as_ref().map(|_| if self.warned().is_some() { WARNING } else { NOTICE })
    }

    /// What the status line says when the file changed on disk, the longest first: with the key
    /// that reloads it, if one is bound, then shorter. None for a file as it was read.
    fn warnings(&self) -> Vec<String> {
        let (said, short) = match self.disk {
            Disk::Same => return Vec::new(),
            Disk::Changed => ("changed on disk", "changed"),
            Disk::Gone => ("gone from disk", "gone"),
        };
        let key = self.keymap().first(Command::Rerender);
        let reloads = (self.disk == Disk::Changed && !key.is_empty()).then(|| format!("{said}, {key} reloads"));
        reloads.into_iter().chain([said.to_owned(), short.to_owned()]).collect()
    }

    /// [`Nav::status`], where in it the warning that the file changed on disk is, in characters
    /// from its start to its end, if it is there, and what it shows of the message, if anything.
    fn status_warned(&self, name: &str, cols: u16, rendering: bool) -> (String, Option<(usize, usize)>, Option<String>) {
        let width = usize::from(cols);
        // A number being typed is all the line says: the number, and the keys that take it here.
        if !self.typed.is_empty() {
            return (self.typing(width), None, None);
        }
        // A message that takes the whole line is all it says, as much of it as fits, and a warning
        // it starts with is painted as one.
        if let Some(notice) = &self.notice {
            let line = format!(" {}", cut(notice, width.saturating_sub(2)));
            let span = self.warned().map(|reason| (1, chars(reason).saturating_add(1).min(chars(&line))));
            return (printable(&line.chars().chain(std::iter::repeat(' ')).take(width).collect::<String>()), span, None);
        }
        let zoom = if self.zoom == Zoom::Width { "width".to_owned() } else { format!("{} per row", self.per_row) };
        let slot = if rendering { '…' } else { ' ' };
        let laid = self.relaying.as_ref().map(|wanted| format!("{wanted}…")).or_else(|| self.laid.clone());
        let laid = laid.map(|laid| format!("{laid:<width$} · ", width = self.laid_width()));
        let forms = |(place, widest): (String, usize)| {
            let mut rights = Vec::new();
            // The file's place in its list after the page's, dropped right after auto-reload.
            let alone = format!("{place:<widest$}");
            let filed = self.file_place().map(|file| format!("{alone} · {file}"));
            let first = filed.as_deref().unwrap_or(&alone);
            // Auto-reload on is said first of all, and dropped first.
            if self.settings.auto_reload.get() {
                let laid = laid.as_deref().unwrap_or_default();
                rights.push(format!("{slot} {first} · {laid}{zoom:<ZOOM_WIDTH$} · {AUTO} · {HELP} "));
            }
            if let Some(filed) = &filed {
                let laid = laid.as_deref().unwrap_or_default();
                rights.push(format!("{slot} {filed} · {laid}{zoom:<ZOOM_WIDTH$} · {HELP} "));
            }
            if let Some(laid) = &laid {
                rights.push(format!("{slot} {alone} · {laid}{zoom:<ZOOM_WIDTH$} · {HELP} "));
            }
            rights.push(format!("{slot} {alone} · {zoom:<ZOOM_WIDTH$} · {HELP} "));
            rights.push(format!("{slot} {alone} · {HELP} "));
            rights.push(format!("{slot} {place} "));
            rights
        };
        let labelled = forms(self.place());
        // The page's name, the first to go where something else is to be said: a message, a
        // search, the links' labels, a filter, a warning. It keeps half the line for them.
        let unlabelled = if self.labels.is_empty() { Vec::new() } else { forms(self.place_with(false)) };
        let saying = self.message.is_some() || self.search.is_some() || self.hints.is_some() || self.filter.is_some() || !self.warnings().is_empty();
        let left = if saying && !unlabelled.is_empty() { width / 2 } else { 0 };
        let shortest = unlabelled.last().or(labelled.last()).cloned().unwrap_or_default();
        // A form that leaves the left side room to say all it says, but for the name, is taken
        // before one that would cut it, without the name if need be: as the line is written below,
        // the warning and two spaces, then what is said, and three spaces about the name.
        let warnings = self.warnings();
        let leaves_whole = |r: &&String| {
            let room = width.saturating_sub(chars(r));
            let warning = warnings.iter().find(|warning| chars(warning) <= room.saturating_sub(3));
            let warned = warning.map_or(0, |warning| chars(warning).saturating_add(2));
            (warnings.is_empty() || warning.is_some()) && chars(&self.said_in(name, room).0) <= room.saturating_sub(3).saturating_sub(warned)
        };
        let leaves = |r: &&String| chars(r).saturating_add(left) <= width;
        let fits = |r: &&String| chars(r) <= width;
        let right = labelled
            .iter()
            .filter(|_| saying && !unlabelled.is_empty())
            .find(leaves_whole)
            .or_else(|| unlabelled.iter().filter(|_| saying).find(leaves_whole))
            .or_else(|| labelled.iter().find(leaves))
            .or_else(|| unlabelled.iter().find(leaves))
            .or_else(|| unlabelled.iter().find(fits))
            .or_else(|| labelled.iter().find(fits))
            .cloned()
            .unwrap_or_else(|| shortest.chars().take(width).collect());
        let room = width.saturating_sub(chars(&right));
        let (said, at) = self.said_in(name, room);
        // A space at the start; the message, then two spaces; and at least two spaces between the
        // name and the message, or one after the name alone. The warning comes first, and is cut last.
        let warning = self.warnings().into_iter().find(|warning| chars(warning) <= room.saturating_sub(3));
        let warned = warning.as_ref().map_or(0, |warning| chars(warning).saturating_add(2));
        let fits = room.saturating_sub(3).saturating_sub(warned);
        let shown = at.zip(self.message.as_ref()).map(|(at, message)| shown_of(&said, fits, at, at.saturating_add(chars(message))));
        let said = cut(&said, fits);
        let said = match &warning {
            Some(warning) if said.is_empty() => warning.clone(),
            Some(warning) => format!("{warning}  {said}"),
            None => said,
        };
        let tail = if said.is_empty() { String::new() } else { format!("{said}  ") };
        let name = cut(name, room.saturating_sub(chars(&tail)).saturating_sub(if said.is_empty() { 2 } else { 3 }));
        let gap = room.saturating_sub(1usize.saturating_add(chars(&name)).saturating_add(chars(&tail)));
        let left: String = format!(" {name}{}{tail}", " ".repeat(gap)).chars().chain(std::iter::repeat(' ')).take(room).collect();
        // The tail ends the left side, which it fits: the warning starts it.
        let span = warning.map(|warning| {
            let start = room.saturating_sub(chars(&tail));
            (start, start.saturating_add(chars(&warning)))
        });
        (printable(&format!("{left}{right}")), span, shown)
    }

    /// What the left side of the status line says, its name aside, `room` characters wide: the
    /// message or the keys' reminder, the links' labels, a filter, a search. As much as fits of it
    /// is said ([`Nav::status_warned`]), after the warning. With it, where the message starts in
    /// what is said, while it is there.
    fn said_in(&self, name: &str, room: usize) -> (String, Option<usize>) {
        let mut at = self.message.as_ref().map(|_| 0usize);
        let said = match &self.message {
            Some(message) => message.clone(),
            // The keys leave the name room for its first characters at least.
            None if self.hint => {
                let fits = |keys: &String| chars(keys).saturating_add(chars(name).min(16)).saturating_add(5) <= room;
                let hints: &[&[commands::Hint]] = match (self.list, self.nested) {
                    (true, _) => &commands::LIST_HINTS,
                    (false, true) if self.in_list.is_some() => &commands::LISTED_HINTS,
                    (false, true) => &commands::OPENED_HINTS,
                    (false, false) => &commands::PAGE_HINTS,
                };
                // The zoom keys are a setting's here: the hint says which.
                let zoom = self.zoom_setting().map_or("zoom", |setting| setting.name);
                hints.iter().map(|hints| self.keymap().reminder(hints, zoom)).find(fits).unwrap_or_default()
            }
            None => String::new(),
        };
        // The links' labels, waited for or shown, are what the line says.
        if self.hints.is_some() {
            at = None;
        }
        let said = self.hints.as_ref().map_or(said, Hints::status);
        // A filter being typed is what the line says, with how to keep it or not when there is
        // room; one kept, when there is nothing else to say.
        let said = match &self.filter {
            Some(filter) if filter.typing => {
                at = None;
                let (typed, keys) = (format!("/{}", filter.text), format!("/{}  {FILTER_KEYS}", filter.text));
                let fits = chars(&keys).saturating_add(chars(name).min(16)).saturating_add(5) <= room;
                if fits { keys } else { typed }
            }
            Some(filter) if said.is_empty() => format!("/{}", filter.text),
            _ => said,
        };
        // A search likewise while it is typed, but for why some of its text was left unread, which
        // comes as it is typed; one kept is always said, with its matches, before anything else
        // there is to say.
        let said = match self.search.as_ref().map(|search| (search.typing(), search.status())) {
            Some((true, typed)) if !said.is_empty() => {
                at = at.map(|at| at.saturating_add(chars(&typed)).saturating_add(2));
                format!("{typed}  {said}")
            }
            Some((true, typed)) => {
                at = None;
                let keys = format!("{typed}  {SEARCH_KEYS}");
                let fits = chars(&keys).saturating_add(chars(name).min(16)).saturating_add(5) <= room;
                if fits { keys } else { typed }
            }
            Some((false, kept)) if said.is_empty() => {
                at = None;
                kept
            }
            Some((false, kept)) => {
                at = at.map(|at| at.saturating_add(chars(&kept)).saturating_add(2));
                format!("{kept}  {said}")
            }
            None => said,
        };
        (said, at)
    }

    /// The status line while a number is typed, exactly `width` characters, none a control character:
    /// the number and the keys that take it here ([`Nav::takes_a_number`]), as many of them as fit, the
    /// first first; or as much of the number as fits.
    fn typing(&self, width: usize) -> String {
        let room = width.saturating_sub(1);
        let keys = self.takes_a_number();
        let mut fitted = None;
        for n in (1..=keys.len()).rev() {
            let line = format!("{}: {}", self.typed, keys.get(..n).unwrap_or_default().join(" · "));
            if chars(&line) <= room {
                fitted = Some(line);
                break;
            }
        }
        let line = fitted.unwrap_or_else(|| cut(&format!("{}: ", self.typed), room));
        printable(&format!(" {line}").chars().chain(std::iter::repeat(' ')).take(width).collect::<String>())
    }

    /// The keys a number typed here goes to, as the status line names them, each the first bound to its
    /// command: to a page (`g`), or in a list a tile, by the key that goes to one only with a number
    /// (`Enter`); to the pages to a row (`.`); with a search kept, that many matches on or back (`n`,
    /// `p`); and to each setting with numbers what is
    /// shown has and lets change here (not one that lays out again, in a list or with `--pages`), by its
    /// up key and its name, the one on the zoom keys first.
    fn takes_a_number(&self) -> Vec<String> {
        let keymap = self.keymap();
        let first = if self.list { format!("{} tile", keymap.first_counted(Command::GoTo)) } else { format!("{} page", keymap.first(Command::GoTo)) };
        let mut keys = vec![first, format!("{} per row", keymap.first(Command::FewerPerRow))];
        if self.search.is_some() {
            keys.push(format!("{} {} match", keymap.first(Command::Next), keymap.first(Command::Previous)));
        }
        let here = |setting: &&&Setting| {
            setting.numbers.is_some() && self.has.contains(&setting.name) && !(setting.effect == Effect::Relayout && (self.list || self.picked))
        };
        let zoomed = self.settings.declared.iter().filter(here).filter(|setting| setting.keys == Keys::Zoom);
        let rest = self.settings.declared.iter().filter(here).filter(|setting| setting.keys != Keys::Zoom);
        for setting in zoomed.chain(rest) {
            let up = match setting.keys {
                Keys::Zoom => Some(Command::ZoomIn),
                Keys::Step(..) => Some(Command::Setting(setting, Turn::Up)),
                Keys::Cycle(_) => None,
            };
            if let Some(up) = up {
                keys.push(format!("{} {}", keymap.first(up), setting.name));
            }
        }
        keys
    }

    /// The widest a relayout setting's value is said on the status line, `…` included (`width 200…`), so
    /// the right side stays put as it steps.
    fn laid_width(&self) -> usize {
        let digits = |n: u32| n.to_string().len();
        let widest = |setting: &&Setting| {
            let numbers = setting.numbers.map_or(0, |numbers| digits(numbers.most).max(digits(numbers.least)).saturating_add(chars(numbers.unit)));
            let named = setting.named.iter().map(|named| chars(named.says)).max().unwrap_or(0);
            // A number past the most here says what it is laid out at too (`said_in`). A setting
            // without numbers says a named value alone.
            let past = setting.named.first().map_or(numbers, |named| chars(named.name)).saturating_add(3);
            let numbered = setting.numbers.map_or(0, |_| chars(setting.name).saturating_add(1).saturating_add(numbers).saturating_add(past));
            named.max(numbered).saturating_add(1)
        };
        self.settings.declared.iter().filter(|setting| setting.effect == Effect::Relayout).map(widest).max().unwrap_or(0)
    }

    /// In a file opened from a list, where it is in the list, for the status line: the tile's number
    /// in the whole list, as the list's status line gives it, and how many tiles the list has
    /// (`file 5/12`), as wide as the widest the list makes it, so the rest stays put.
    fn file_place(&self) -> Option<String> {
        let (tile, count) = self.in_list?;
        let widest = count.to_string().len().saturating_mul(2).saturating_add(6);
        Some(format!("{:<widest$}", format!("file {}/{count}", tile.saturating_add(1))))
    }

    /// Where the reader is, for the status line, and the most characters it takes in this
    /// document: the pages on screen, in a list the tile chosen, of how many; and where among the
    /// pages given when they are not all, or among the tiles that match a filter (`no match`).
    fn place(&self) -> (String, usize) {
        self.place_with(true)
    }

    /// [`Nav::place`], with the page's name ([`Nav::labels`]) if `labelled`.
    fn place_with(&self, labelled: bool) -> (String, usize) {
        let labels: &[String] = if labelled { &self.labels } else { &[] };
        let digits = |n: usize| n.to_string().len();
        let count = self.count;
        let (mut place, mut widest, at) = if self.list {
            let tile = self.pages.get(self.at).map_or(0, |tile| tile.saturating_add(1));
            (format!("{tile}/{count}"), digits(count).saturating_mul(2).saturating_add(1), self.at)
        } else {
            let on_screen: Vec<usize> = self.on_screen().into_iter().flatten().collect();
            let place = match on_screen.as_slice() {
                [a, .., b] => format!("pages {}–{}/{count}", a.saturating_add(1), b.saturating_add(1)),
                [a] => match labels.get(*a).filter(|label| !label.is_empty()) {
                    Some(label) => format!("page {}/{count} · {label}", a.saturating_add(1)),
                    None => format!("page {}/{count}", a.saturating_add(1)),
                },
                [] => "no page".into(),
            };
            // `pages a–b/count`, both numbers as long as the count; or `page a/count · ` and the
            // longest label, so the right side stays put from page to page.
            let labelled = labels.iter().map(|label| chars(label)).max().filter(|most| *most > 0);
            let labelled = labelled.map_or(0, |most| digits(count).saturating_mul(2).saturating_add(9).saturating_add(most));
            (place, digits(count).saturating_mul(3).saturating_add(8).max(labelled), self.first())
        };
        let given = self.pages.len();
        if given != count || self.filter.is_some() {
            // Filtered, among the tiles that match, as wide as when they all do: the right side
            // stays put while a filter is typed.
            widest = widest.saturating_add(digits(self.listed()).saturating_mul(2).saturating_add(7));
            match given {
                0 if self.filter.is_some() => place = "no match".into(),
                _ => place.push_str(&format!(" · {} of {given}", at.saturating_add(1))),
            }
        }
        (place, widest)
    }
}

/// The most characters a page's name takes on the status line ([`Source::label`]).
const MAX_LABEL: usize = 40;

/// The names `source` gives its pages ([`Source::label`]), by page, each made printable and cut to
/// [`MAX_LABEL`] characters, empty for a page without one: none at all when it names no page.
fn labels_of(source: &dyn Source) -> Vec<String> {
    let mut labels = Vec::new();
    for page in 0..source.pages() {
        if let Some(label) = source.label(page) {
            labels.resize(page, String::new());
            labels.push(cut(&printable(&label), MAX_LABEL));
        }
    }
    labels
}

/// The alternate screen, raw mode, no cursor and no line wrap, all undone when this drops (on
/// return, on an error through `?` and while a panic unwinds).
struct Screen<'a> {
    tty: &'a Tty,
    _raw: RawMode<'a>,
}

impl<'a> Screen<'a> {
    fn enter(tty: &'a Tty) -> Result<Self, String> {
        // The guard comes first, so a write that fails halfway is undone too.
        let screen = Self { tty, _raw: tty.raw()? };
        QUIET.store(true, Ordering::Relaxed);
        tty.write_all(b"\x1b[?1049h\x1b[?25l\x1b[?7l")?;
        Ok(screen)
    }
}

impl Drop for Screen<'_> {
    fn drop(&mut self) {
        // End synchronized output and reset the colours too, in case a redraw stopped halfway.
        let _ = self.tty.write_all(b"\x1b[?2026l\x1b[0m\x1b[?7h\x1b[?25h\x1b[?1049l");
        QUIET.store(false, Ordering::Relaxed);
    }
}

/// A page as drawn: of which level's source, which page, fitted how, into how many columns and
/// rows of what window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    level: u64,
    page: usize,
    fit: Fit,
    cols: u16,
    rows: u16,
    size: WindowSize,
}

/// A page rendered for the window and sent to the terminal under an image id of its own; or drawn
/// as text, which stays here until it goes on screen.
struct Sent {
    view: View,
    id: u32,
    /// The cells it covers and its size in pixels.
    cols: u16,
    rows: u16,
    width: u32,
    height: u32,
    /// What the reader should know about it while it is on screen (content skipped).
    warning: Option<String>,
    /// Its text, a line for each row of cells, when pages are drawn as text.
    text: Vec<Vec<u8>>,
    /// The tint it was sent with, a search's matches ([`search::Tint::key`]): 0 for none. A page
    /// whose tint is another by now is rendered and sent again, and this one deleted once that one
    /// is placed.
    tint: u64,
}

impl Sent {
    /// What it takes up, in the terminal: its pixels, four bytes each; or here: its text.
    fn bytes(&self) -> u64 {
        match self.text.is_empty() {
            true => u64::from(self.width).saturating_mul(u64::from(self.height)).saturating_mul(4),
            false => text_bytes(&self.text),
        }
    }
}

/// The bytes of `text`.
fn text_bytes(text: &[Vec<u8>]) -> u64 {
    text.iter().map(|line| u64::try_from(line.len()).unwrap_or(u64::MAX)).fold(0, u64::saturating_add)
}

/// Take image `id` out of the terminal. Text leaves nothing there to take.
fn delete(out: &mut Vec<u8>, id: u32, output: Output) {
    if !matches!(output, Output::Text(_)) {
        kitty::delete(out, id, output.wrap());
    }
}

/// A render asked for and not back yet.
struct Wanted {
    view: View,
    layout: Layout,
    tag: u64,
}

/// What the pager shows at a time, and where the reader is in it: a file's pages, or a list's
/// tiles. Each has its own source and render threads.
struct Level {
    /// Tells this level's pages apart from another's in the terminal.
    id: u64,
    source: Rc<dyn Source>,
    pool: Box<dyn Pool>,
    nav: Nav,
    /// A list's items, which its tiles open to; none for a file's pages.
    items: Vec<Item>,
    /// A file's name; for a list, what its items' names follow: the directories gone into from
    /// the first list.
    name: String,
    /// The container it lists, gone into from a list: told when the reader leaves it.
    from: Option<Rc<dyn Container>>,
    /// For a file's pages, the file on disk, for another app to open (`o`), or why there is none.
    on_disk: Place,
    /// The source's links, asked for the first time the reader asks for them (`f`), then kept with
    /// the file: `None` until then (`linked`), and for a source with none.
    links: Option<Box<dyn Links>>,
    linked: bool,
    /// The place a link into this file named (its `#fragment`), or the place of its contents, asked
    /// of the source and not yet answered: gone to once it is.
    seeking: Option<String>,
    /// Where the reader was when the place sought was asked for from within the file (`contents`),
    /// to come back to: none for a place a link into the file named.
    leaving: Option<Jump>,
    /// How many links to other files were followed to get here: at most [`MAX_DEPTH`].
    depth: usize,
    /// For a list, the directories on disk it was read from, with their stamps: looked at with the
    /// files of its tiles on screen ([`Pager::list_on_disk_now`]).
    directories: Watched,
    /// For a list, how it was made, to make it again (`r`, [`Pager::reload`]).
    recipe: Option<Recipe>,
    /// For a file opened from a list's tile that was opened later, that tile's file: how a file
    /// held in another is opened again ([`Pager::reopen`]).
    later: Option<Rc<Later>>,
    /// How many approvals the reader had given ([`Settings::approvals`]) when what it shows was last
    /// opened to take them in: at the count now, there is nothing to make it again for.
    as_of: usize,
}

impl Level {
    /// What is `shown`, at `zoom`, in `room` (the window's, at `auto` to a row); `nested` when opened
    /// from a list. A list gone into from a list needs no reminder of the keys: they are the list's. A
    /// document laid out for its room is never wider than it: the width is one to a row there.
    fn new(id: u64, shown: Shown, zoom: Zoom, nested: bool, settings: Rc<Settings>, room: Room) -> Self {
        let list = shown.is_list();
        let Shown { pages: Pages { source, name, pages, picked, on_disk, why }, items, directories, recipe } = shown;
        let names = items.iter().map(|item| fold(item.name())).collect();
        let has = source.settings();
        // A place it can't be asked by, as a name is asked, is none.
        let contents = source.contents().filter(|place| !list && !place.name.is_empty() && place.name.len() <= MAX_NAME);
        let asks = source.consent().is_some() || items.iter().any(|item| asking(item).is_some());
        let labels = if list { Vec::new() } else { labels_of(&*source) };
        let roomless = source.laid_at().1.is_none();
        let mut nav = Nav {
            list,
            nested,
            hint: !(list && nested),
            names,
            labels,
            settings,
            has,
            roomless,
            picked,
            contents,
            asks,
            ..Nav::new(pages, source.pages(), zoom)
        };
        // Why its backend opens it, where its name said another, and then where its contents are.
        nav.reason = why.map(|why| format!("{name}: {why}"));
        nav.notice = match (nav.reason.clone(), nav.offer()) {
            (Some(why), Some(offer)) => Some(format!("{why} · {offer}")),
            (why, offer) => why.or(offer),
        };
        // A page that asks says what its key allows, where a key is bound to it.
        if let Some(consent) = source.consent().filter(|_| !list) {
            nav.message = nav.allows(&consent);
        }
        if nav.reflows() && nav.zoom == Zoom::Width {
            nav.zoom_to(Some(Zoom::PerRow(1)), "");
        }
        let room = Room { per_row: nav.columns_in(&room), ..room };
        nav.bounds = bounds_in(&nav.settings, &*source, &nav.has, room, nav.settings.values.get());
        nav.laid = (!list).then(|| laid_at(&nav.settings, &*source, &nav.has, &nav.bounds)).flatten();
        Self {
            id,
            pool: source.pool(THREADS),
            source,
            nav,
            items,
            name,
            from: None,
            on_disk,
            links: None,
            linked: false,
            seeking: None,
            leaving: None,
            depth: 0,
            directories,
            recipe,
            later: None,
            as_of: 0,
        }
    }

    /// What the status line calls what the reader is on: the file, or the tile chosen.
    fn name(&self) -> String {
        match self.nav.pages.get(self.nav.at).and_then(|tile| self.items.get(*tile)) {
            Some(item) if self.nav.list => format!("{}{}", self.name, item.name()),
            _ => self.name.clone(),
        }
    }
}

struct Pager<'a> {
    /// Dropped after the pager's own `drop` has deleted its images.
    screen: Screen<'a>,
    tty: &'a Tty,
    /// What is on screen, and what it was opened from, the first list first.
    level: Level,
    parents: Vec<Level>,
    /// The room a document on screen is laid out for: the window's pages area, as the files were
    /// opened for it, then as the window has held since it changed size ([`Pager::watch_room`]); at
    /// `auto` to a row, the reader's count added where it is used ([`Pager::room_for`]).
    room: Room,
    /// A container gone into, being read or its files opened before it shows.
    reading: Option<Reading>,
    /// A file of a list chosen, waited for until it is opened.
    going_into: Option<GoingInto>,
    /// The list's next file or its previous one, from a file opened from the list, waited for until
    /// it is opened, over the file on screen ([`Pager::file_on`]).
    to_file: Option<ToFile>,
    /// The levels gone whose pages are still placed on screen: they stay there until the first draw
    /// that places what took their place, which takes them from the terminal ([`Pager::let_go`]).
    left: Vec<u64>,
    /// Levels made so far, for their ids.
    levels: u64,
    /// What the reader should know once the screen is back.
    later: Vec<String>,
    output: Output,
    /// The cell size tmux or the terminal reports, for a tty that reports no pixel size.
    cell: Option<Cell>,
    effort: PngEffort,
    /// Pages in the terminal, ready to place, the most recently shown last.
    sent: Vec<Sent>,
    /// The most pages kept in `sent`, and the most failures in `failed`: [`MAX_SENT`], or the screen
    /// and the screens around it.
    kept: usize,
    /// Renders asked for, the most urgent first: the pages on screen, then the ones around them.
    wanted: Vec<Wanted>,
    /// Views that failed and why: not asked for again until the window changes or `r`.
    failed: Vec<(View, String)>,
    /// The views the reader wants on screen, row by row, from the last draw.
    on_screen: Vec<Option<View>>,
    /// The images placed on screen by the last full redraw, and under which placement.
    placed: Vec<(u32, u32)>,
    /// The window the pages in `sent` were made for.
    size: Option<WindowSize>,
    first_id: u64,
    next_id: u64,
    tag: u64,
    /// The settings this build declares and their values, which every level shares; and the colour
    /// of dark paper.
    settings: Rc<Settings>,
    dark: [u8; 3],
    /// Inside tmux: which terminals show the pane and what they missed, and when to ask again.
    watch: Option<tmux::Watch>,
    tmux_check: Option<Instant>,
    /// When a message that has the whole status line gives it back ([`Nav::notice`]).
    moment: Moment,
    /// Inside tmux: no terminal shows the pane, so nothing is sent (tmux would throw it away).
    hidden: bool,
    /// Images sent so far.
    transmitted: u64,
    /// Times the pages were sent again because tmux or the terminal threw some away.
    resends: u32,
    /// The most bytes of pages kept in the terminal: [`BUDGET`], less once it drops images.
    budget: u64,
    /// Temporary files, while the terminal may take pages through them.
    files: Option<Files>,
    /// Temporary files whose thread stopped answering, kept to the end: dropping them waits for
    /// the thread to remove its files, which is only worth it once the terminal is put back
    /// (`screen` drops first).
    stalled_files: Option<Files>,
    /// When the last placements went out: their errors are answered.
    placed_at: Option<Instant>,
    /// Pages drawn as text or as tmux's placeholder cells: what each row of the screen holds, so
    /// that a redraw writes only the rows that change. Empty once something else may have written
    /// to them.
    on_glass: Vec<Vec<u8>>,
    /// Copies to the clipboard (`c`), and what the terminal said of its clipboard.
    copier: clip::Copier,
    /// Files being opened in other apps (`o`).
    launches: launch::Launches,
    /// The threads a list's files open on, which lay a document out again too.
    openers: Rc<Openers>,
    /// The document on screen being laid out again, if it is ([`Pager::relayout`]).
    relayout: Relayout<Handle>,
    /// The room the window has had since it changed size, until it has held long enough to lay out for.
    hold: Hold,
    /// What the level's bounds were asked for: the level, the values and the room ([`Pager::refresh_bounds`]).
    bounds_for: Option<(u64, Values, Room)>,
    /// Whether the last draw had every page on screen ready: what the status line says of it.
    ready: bool,
    /// The screen the last draw placed with every page ready, if it did: the level, and where its
    /// screen starts ([`Nav::first`]) and is scrolled to. A key leaves a file only from there.
    whole: Option<(u64, usize, u16)>,
    /// The level whose every page on screen the last draw placed, none of them failed, its file's
    /// own and not its tile's ([`Source::tile`]): where a consent for its file alone may be given,
    /// since its card is on screen whole ([`Consent::once`]).
    seen: Option<u64>,
    /// The stop at a file's end, where a page key has stopped: the level, and whether at its end
    /// (`true`) or its start. Any other key ends it ([`Pager::past`]).
    stop: Option<(u64, bool)>,
    /// When the last key came: a key at the stop goes on only after [`PAUSE`] without one.
    last_key: Option<Instant>,
    /// Whether the last placements took a page's old copy out of the terminal ([`Pager::place`]).
    replaced: bool,
    /// The pages as the last placements put them on screen ([`Pager::place`]): where the links'
    /// labels go. None while the keys are up in their place.
    spots: Vec<hints::Shown>,
    /// The links' labels as drawn, while they show ([`Pager::draw_labels`]).
    labels: Option<Labels>,
    /// A link to another file being followed, until its level shows: where in that file it leads.
    arriving: Option<Arrival>,
    /// The file on screen being opened again.
    reloading: Option<Reloading>,
    /// The refusal the status line said last ([`Pager::refused_on`]), as it said it: what `A`
    /// allows while that is drawn on screen ([`Nav::was`]).
    prompt: Option<(String, Consent)>,
    /// When the file on screen was last looked at on disk ([`Pager::watch_disk`]).
    disk_seen: Option<Instant>,
    /// The file whose reload failed last, with its stamp: a relayout reloads that file no more
    /// ([`Pager::relayout`]), so that a broken file is not opened again on every turn.
    unreloaded: Option<LeadsTo>,
    /// Auto-reload: a change seen, held until its writes pause ([`Pager::settle_on`]).
    settle: Option<Settle>,
    /// Auto-reload: what had changed on disk when its reload failed, by path, with its stamp then.
    /// It doesn't try again while every change is one of these ([`Pager::failed_before`]).
    auto_failed: Option<Vec<(PathBuf, Option<Stamp>)>>,
    /// Whether the reload under way is auto-reload's: once done, the status line says `reloaded`.
    auto_reloading: bool,
    /// What had changed on disk when auto-reload's reload under way started, by path, with its
    /// stamp: what it works from, kept in [`Pager::auto_failed`] if it fails.
    auto_tried: Vec<(PathBuf, Option<Stamp>)>,
    /// When `reloaded` goes from the status line.
    reloaded_until: Option<Instant>,
}

/// Each tile of the `old` list, by its place, to its tile among the `new` items, if it is still
/// there: by the real path of its file and the path it was opened by, where it has one, and its
/// name, the second of two tiles alike in all of them to the second. Each new tile is taken once.
fn retiled(old: &[Item], new: &[Item]) -> Vec<Option<usize>> {
    /// A tile's file, by its real path and the path it was opened by, and its name.
    type Key<'a> = (Option<(&'a Path, &'a Path)>, &'a str);
    fn key(item: &Item) -> Key<'_> {
        (item.on_disk().map(|on_disk| (on_disk.path.as_path(), on_disk.opened.as_path())), item.name())
    }
    let mut tiles: HashMap<Key<'_>, VecDeque<usize>> = HashMap::new();
    for (tile, item) in new.iter().enumerate() {
        tiles.entry(key(item)).or_default().push_back(tile);
    }
    old.iter().map(|item| tiles.get_mut(&key(item))?.pop_front()).collect()
}

/// Where in the file a link leads into the reader arrives: at the place its `#fragment` names, or
/// at a page; at its start with neither.
struct Arrival {
    fragment: Option<String>,
    page: Option<usize>,
}

/// The links' labels on screen: what they were made for, and what the terminal holds of them.
struct Labels {
    /// The level whose links they are, and the pages on screen as they were when the labels were
    /// made: on any other screen they go.
    level: u64,
    screen: Vec<hints::Shown>,
    /// The image of their letters in the terminal, once sent, and a letter's box in it.
    sheet: Option<(u32, hints::Sheet)>,
    /// What was typed of a label when they were last placed: placed again when it is another.
    drawn: Option<String>,
}

/// A list being made ([`Pager::read_on`]): a container gone into from the list, being read or its
/// files opened, or the list on screen made again (`r`), for the level `relist`. Its name from the
/// first list, and since when.
struct Reading {
    name: String,
    making: Making,
    since: Instant,
    relist: Option<u64>,
    /// How many approvals the reader had given as it began ([`Level::as_of`]).
    as_of: usize,
    /// A list made again, whole, that waits to show until the reader is done ([`Pager::read_on`]).
    held: bool,
}

impl Reading {
    /// Whether it has work to do now: files of a container to open, or for a list made again, the next
    /// path given. Not while it waits for a container that reads itself, or for the reader.
    fn is_working(&self) -> bool {
        self.making.is_opening() || (self.relist.is_some() && !self.held && !self.making.is_waiting())
    }
}

/// The file on screen being opened again ([`Pager::reload`], [`Pager::reopen`]).
struct Reloading {
    /// The level it is for.
    level: u64,
    handle: Handle,
    /// Where the path it was opened by led before the job read it.
    target: LeadsTo,
    /// Where the job found it on disk, for the level that shows it ([`Opener::reload`]): none for a
    /// file opened from its holder.
    placed: Option<Placed>,
    /// How many approvals the reader had given as the job began ([`Level::as_of`]).
    as_of: usize,
}

/// A file of a list the reader chose to go into, waited for until it is opened.
struct GoingInto {
    /// From the first list.
    name: String,
    later: Rc<Later>,
    /// The file on disk, which its pages keep.
    on_disk: Place,
    /// Why its backend opens it ([`Pages::why`]).
    why: Option<String>,
}

/// The file of a list that `next-file` or `previous-file` goes to, waited for until it is opened
/// ([`Pager::file_on`]): which way it went, its tile's place among those the list shows, its name from
/// the first list, and the files passed over before it.
struct ToFile {
    to: To,
    index: usize,
    name: String,
    later: Rc<Later>,
    on_disk: Place,
    why: Option<String>,
    skipped: Skipped,
}

/// Where the reader goes among a list's files: on (`forward`) or back, and into the file at its
/// `end`, its last screen, or at its start.
#[derive(Clone, Copy, Debug)]
struct To {
    forward: bool,
    end: bool,
}

/// What a page key at a file's end does ([`Pager::past`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AtEnd {
    /// Nothing: the screen isn't drawn whole yet, or the document is still laid out.
    Stay,
    /// The stop: the status line says where the key leads.
    Stop,
    /// On into the next file.
    Go,
}

/// What a page key at a file's end does, on a screen drawn `whole` (laid out for the window too): it
/// goes on at once from a file all on `one_screen`; from another, only `stopped` at the stop already,
/// and `quiet`, after [`PAUSE`] with no key ([`paused`]). A held key repeats faster, so it stays.
fn at_end(whole: bool, one_screen: bool, stopped: bool, quiet: bool) -> AtEnd {
    if !whole {
        AtEnd::Stay
    } else if one_screen || (stopped && quiet) {
        AtEnd::Go
    } else {
        AtEnd::Stop
    }
}

/// Whether a key at `now` comes after [`PAUSE`] with no key since the `last` one.
fn paused(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|last| now.saturating_duration_since(last) >= PAUSE)
}

/// The files of a list that `next-file` or `previous-file` passed over as they did not open: how
/// many, and the last, with why.
#[derive(Debug, Default)]
struct Skipped {
    count: usize,
    last: Option<(String, String)>,
}

impl Skipped {
    /// `name` passed over too, as it did not open, for `why`.
    fn add(&mut self, name: String, why: String) {
        self.count = self.count.saturating_add(1);
        self.last = Some((name, why));
    }

    /// What the status line says of them: `skipped notes.pdf: why`, or `skipped 3 files, the last
    /// notes.pdf: why`. Nothing for none.
    fn said(&self) -> Option<String> {
        let (name, why) = self.last.as_ref()?;
        Some(match self.count {
            1 => format!("skipped {name}: {why}"),
            count => format!("skipped {count} files, the last {name}: {why}"),
        })
    }
}

/// A page ready to send.
enum Payload {
    Png(Vec<u8>),
    /// Straight RGBA pixels in a temporary file.
    File(PathBuf),
    /// A line of text for each row of cells, kept here until it goes on screen.
    Text(Vec<Vec<u8>>),
}

impl Drop for Pager<'_> {
    fn drop(&mut self) {
        let mut out = Vec::new();
        for sent in &self.sent {
            delete(&mut out, sent.id, self.output);
        }
        if let Some((id, _)) = self.labels.as_ref().and_then(|labels| labels.sheet.as_ref()) {
            delete(&mut out, *id, self.output);
        }
        let _ = self.screen.tty.write_all(&out);
    }
}

impl Pager<'_> {
    /// Redraw: decide what is on screen and what to work on ahead, then place the pages on
    /// screen once they are all in the terminal (until then the pages before stay up), and write
    /// the status line.
    fn draw(&mut self) -> Result<(), String> {
        let size = self.tty.size().unwrap_or(FALLBACK_SIZE);
        let cell = Cell::from_window(size.cols, size.rows, size.xpixel, size.ypixel).or(self.cell).unwrap_or(FALLBACK_CELL);
        let cell = self.output.fitting(cell);
        // The last row is the status line.
        let area_rows = size.rows.saturating_sub(1).max(1);
        let (max_cols, max_rows) = self.output.limits(size.cols);
        let mut out = Vec::new();
        // Pages made for another window or another value of a setting, or asked to be made again, go.
        if self.level.nav.wants_rerender() || self.size != Some(size) {
            for sent in self.sent.drain(..) {
                delete(&mut out, sent.id, self.output);
            }
            self.wanted.clear();
            self.failed.clear();
            self.placed.clear();
            self.on_glass.clear();
            self.left.clear();
            self.size = Some(size);
        }
        let grid = self.grid(Area { cols: max_cols, rows: area_rows, cell, max_rows });
        let (level, source) = (self.level.id, self.level.source.clone());
        let view = |page| View { level, page, fit: grid.fit, cols: grid.cols, rows: grid.page_rows, size };
        let on_screen: Vec<Option<View>> = self.level.nav.on_screen().into_iter().map(|page| page.map(view)).collect();
        self.on_screen.clone_from(&on_screen);
        self.kept = MAX_SENT.max(on_screen.len().saturating_mul(1 + AHEAD + BEHIND));

        // What to have ready, most urgent first: the pages on screen, then the next screens, then
        // the one before, as far as they stay in the terminal together (`budget`). Renders already
        // under way for any of them carry on; the rest stop.
        let mut wanted = Vec::new();
        // What the terminal holds of the screen, to begin with: every copy of every page on it, since
        // nothing makes room among those ([`make_room`]). A page sent again is held beside all of it.
        let mut near = self.sent.iter().filter(|s| on_screen.contains(&Some(s.view))).map(Sent::bytes).fold(0, u64::saturating_add);
        // Whether a page to send again was left as it is for now, for want of room beside what is on
        // screen; and what the screen holds that goes once a copy already asked for, or already here,
        // is placed: the room such a page waits for.
        let mut held_back = false;
        let mut freeing = 0u64;
        self.replaced = false;
        for v in on_screen.iter().flatten().copied().chain(self.level.nav.around(AHEAD, BEHIND).into_iter().map(view)) {
            if self.failed.iter().any(|(f, _)| *f == v) || wanted.iter().any(|w: &Wanted| w.view == v) {
                continue;
            }
            // In the terminal already, with the tint its matches give it now: nothing to do. While
            // that tint isn't known yet (the matches' places still asked for), with any.
            let (tint, settled) = self.level.nav.tint(v.page);
            let key = tint.as_ref().map_or(0, |tint| tint.key);
            let shown = on_screen.contains(&Some(v));
            let copies = self.sent.iter().filter(|s| s.view == v).map(Sent::bytes).fold(0, u64::saturating_add);
            if self.sent.iter().any(|s| s.view == v && (s.tint == key || !settled)) {
                // All the terminal holds of it, which the screen's pages were counted with. Its
                // copies with another tint go as the one to show is placed.
                near = near.saturating_add(if shown { 0 } else { copies });
                if shown {
                    let stays = self::shown(&self.sent, v, key).map_or(0, Sent::bytes);
                    freeing = freeing.saturating_add(copies.saturating_sub(stays));
                }
                continue;
            }
            // Laid out each time, since a file's size may have come to be known meanwhile: then what
            // was asked for it is no longer wanted. A render under way is the same page whatever its
            // tint: it carries on, and gets the tint of the moment it arrives ([`Pager::receive`]).
            let kept = self.wanted.iter().position(|w| w.view == v).map(|at| self.wanted.swap_remove(at));
            let next =
                page_layout(&*source, v.page, v.fit, Area { cols: v.cols, rows: v.rows, cell, max_rows }, self.output).map(|layout| match kept {
                    Some(w) if w.layout == layout => w,
                    _ => {
                        self.tag = self.tag.wrapping_add(1);
                        Wanted { view: v, layout, tag: self.tag }
                    }
                });
            match next {
                Ok(w) => {
                    let size = source.size(v.page).unwrap_or_default();
                    let new = pixel_bytes(size, w.layout.scale);
                    // The page as it is in the terminal, with another tint, and placed on screen: it
                    // stays until this one is placed over it, so the two are held together, with all
                    // the screen holds. Its copies nobody sees go as this one is sent.
                    let old = displayed(&self.sent, v, &self.placed);
                    let held = if shown { near.saturating_sub(copies.saturating_sub(old)) } else { near.saturating_add(old) };
                    match replacing(old, new, held, freeing, self.budget) {
                        Replace::Beside => {
                            near = held.saturating_add(new);
                            freeing = freeing.saturating_add(if shown { old } else { 0 });
                        }
                        // No room beside what is on screen until an old copy on its way out has gone:
                        // the page stays as it is until then, and the others go on. So does a page
                        // that left the screen at this draw: nobody is looking at it.
                        Replace::Wait => {
                            held_back = true;
                            near = near.saturating_add(if shown { 0 } else { copies });
                            continue;
                        }
                        Replace::Instead if !shown => {
                            near = near.saturating_add(copies);
                            continue;
                        }
                        // No room, and none to come: the page goes first, and its place is empty
                        // until this one comes, rather than showing another search's matches, or the
                        // reader's match where it no longer is.
                        Replace::Instead => {
                            for gone in superseded(&mut self.sent, v) {
                                delete(&mut out, gone, self.output);
                                self.placed.retain(|(placed, _)| *placed != gone);
                            }
                            near = held.saturating_sub(old).saturating_add(new);
                        }
                    }
                    if near > self.budget && !shown {
                        break;
                    }
                    wanted.push(w);
                }
                Err(e) => self.fail(v, e),
            }
        }
        self.wanted = wanted;
        self.requeue();

        // What is wrong with a page on screen; in a list, with the tile chosen.
        if self.level.nav.message.is_none() {
            let nav = &self.level.nav;
            let noted = if nav.list { vec![nav.pages.get(nav.at).copied().map(view)] } else { on_screen.clone() };
            self.level.nav.message = note(&noted, &self.sent, &self.failed);
        }
        // Scrolling follows the first page on screen: only one as wide as the window is ever
        // taller than the window.
        let first_rows = on_screen.first().copied().flatten().and_then(|v| self.rows(&v)).unwrap_or(area_rows);
        self.level.nav.shown(first_rows.min(area_rows), first_rows);

        // Synchronized output, where the terminal has it, shows the redraw all at once.
        out.extend_from_slice(b"\x1b[?2026h");
        let ready = on_screen.iter().flatten().all(|v| self.sent.iter().any(|s| s.view == *v) || self.failed.iter().any(|(f, _)| f == v));
        self.ready = ready;
        // A list's tiles go on screen as they come, as a gallery's do.
        if self.level.nav.help {
            self.help(&mut out, size);
        } else if ready || self.placed.is_empty() || self.level.nav.list {
            self.place(&mut out, size, area_rows, grid);
            self.drop_left(&mut out);
        }
        let nav = &self.level.nav;
        self.whole = (ready && !nav.help).then(|| (self.level.id, nav.first(), nav.scroll));
        let placed = on_screen.iter().flatten().next().is_some() && on_screen.iter().flatten().all(|v| self.sent.iter().any(|s| s.view == *v));
        let shows = Shows { ready, placed, help: nav.help, list: nav.list, tile: self.level.source.tile() };
        self.seen = seen(self.level.id, shows);
        let labels_sent = self.draw_labels(&mut out, cell, size.cols, area_rows);
        cursor(&mut out, size.rows.saturating_sub(1), 0);
        out.extend_from_slice(b"\x1b[2K");
        out.extend_from_slice(&self.level.nav.painted(&self.level.name(), size.cols, !ready));
        out.extend_from_slice(b"\x1b[?2026l");
        self.wrote(labels_sent);
        self.tty.write_all(&out)?;
        // A page left as it was, and an old copy gone with this draw's placements: there is room for
        // it now, or it goes first. Each time round one copy fewer is held twice, so it ends.
        if held_back && std::mem::take(&mut self.replaced) {
            return self.draw();
        }
        Ok(())
    }

    /// The status line written again, the rest of the screen as it is: a search's count as its text
    /// is read.
    fn status_line(&mut self) -> Result<(), String> {
        let size = self.tty.size().unwrap_or(FALLBACK_SIZE);
        let mut out = Vec::new();
        cursor(&mut out, size.rows.saturating_sub(1), 0);
        out.extend_from_slice(b"\x1b[2K");
        out.extend_from_slice(&self.level.nav.painted(&self.level.name(), size.cols, !self.ready));
        self.wrote(0);
        self.tty.write_all(&out)
    }

    /// Take the search on, if the file on screen has one ([`Nav::search_on`]): whether the status
    /// line has news, and whether the pages are to be drawn again: the view went to a match, or a
    /// page's tint changed.
    fn search_on(&mut self) -> (bool, bool) {
        let source = self.level.source.clone();
        self.level.nav.search_on(&|page| source.size(page))
    }

    /// `f`: labels for the links of the pages on screen, asked of the source, which is asked for its
    /// links the first time. A source with none, or a screen with no page, says so.
    fn start_hints(&mut self, aim: Aim) {
        let pages: Vec<usize> = self.level.nav.on_screen().into_iter().flatten().collect();
        self.hints_on(aim, &pages);
    }

    /// Labels for the links of `pages`, as [`Pager::start_hints`] asks for them.
    fn hints_on(&mut self, aim: Aim, pages: &[usize]) {
        if !self.level.linked {
            self.level.links = self.level.source.links();
            self.level.linked = true;
        }
        match &self.level.links {
            Some(links) if !pages.is_empty() => {
                let hints = Hints::new(aim, pages, Instant::now());
                links.set_queue(hints.wanted());
                self.level.nav.hints = Some(hints);
            }
            _ => self.level.nav.message = Some(hints::NONE.into()),
        }
    }

    /// Take what the source gives of the links asked for, checked ([`link::checked`]), and make the
    /// labels once every page on screen has answered and is on screen, or the wait is over
    /// ([`Hints::settle`]): whether the screen is to be drawn again. With no link to label, the
    /// status line says so.
    fn links_on(&mut self) -> bool {
        if self.level.seeking.is_some() {
            return self.seek_on();
        }
        let Some(hints) = self.level.nav.hints.as_mut().filter(|hints| hints.waiting()) else { return false };
        // A tile being opened whole may lack the links the file has: they are asked of the file.
        if self.level.source.tile() && self.relayout.is_under_way() {
            return false;
        }
        let Some(links) = self.level.links.as_ref() else {
            self.level.nav.hints = None;
            return true;
        };
        let source = self.level.source.clone();
        let pages = source.pages();
        // One answer for each page asked, at most: the source gives none twice.
        while let Some(told) = links.try_recv() {
            let Told::Page { page, links, more } = told else { continue };
            match links {
                Ok(links) => {
                    let (links, over) = link::checked(links, page, pages, &|page| source.size(page));
                    hints.told(page, Ok(links), more.saturating_add(over));
                }
                Err(why) => hints.told(page, Err(why), more),
            }
        }
        let now = Instant::now();
        if !(hints.due(now) && (self.ready || hints.late(now))) {
            links.set_queue(hints.wanted());
            return false;
        }
        links.set_queue(Vec::new());
        let size = self.tty.size().unwrap_or(FALLBACK_SIZE);
        let cell = Cell::from_window(size.cols, size.rows, size.xpixel, size.ypixel).or(self.cell).unwrap_or(FALLBACK_CELL);
        let cell = self.output.fitting(cell);
        if hints.settle(&self.spots, (cell.w, cell.h)) == 0 {
            let said = std::iter::once(hints::NONE.to_owned()).chain(hints.notes().iter().cloned()).collect::<Vec<_>>().join(" · ");
            self.level.nav.hints = None;
            self.level.nav.message = Some(said);
            return true;
        }
        self.labels = Some(Labels { level: self.level.id, screen: self.spots.clone(), sheet: None, drawn: None });
        true
    }

    /// The links' labels, in a draw: placed where they are to show and haven't been, or as what is
    /// typed of one leaves them; and gone, the image of their letters with them, once the reader
    /// has dropped them, chosen one, or the screen is no longer the one they were made for (a
    /// resize, a relayout, the keys). Each letter of a label is a placement of its part of one image
    /// ([`hints::Sheet`]), sent the first time, `cell` pixels to a cell, within the `cols` columns
    /// and `area_rows` rows of the pages. How many images went into `out`.
    fn draw_labels(&mut self, out: &mut Vec<u8>, cell: Cell, cols: u16, area_rows: u16) -> u64 {
        let wrap = self.output.wrap();
        if !self.labels_fit() {
            if let Some((id, _)) = self.labels.take().and_then(|labels| labels.sheet) {
                delete(out, id, self.output);
            }
            return 0;
        }
        // Where pages are cells, the rows carry them ([`Pager::place`]).
        if self.output != Output::Direct {
            return 0;
        }
        let (Some(hints), Some(labels)) = (self.level.nav.hints.as_ref(), self.labels.as_mut()) else { return 0 };
        if labels.drawn.as_deref() == Some(hints.typed()) {
            return 0;
        }
        let mut images = 0;
        if labels.sheet.is_none() {
            let sheet = hints::Sheet::new(cell.h);
            // Opaque, so premultiplied as it is. One image more in the terminal, within what it keeps.
            let Ok(png) = encode::encode_png(sheet.width, sheet.height, &sheet.rgba, self.effort) else { return 0 };
            let bytes = u64::try_from(sheet.rgba.len()).unwrap_or(u64::MAX);
            for gone in make_room(&mut self.sent, bytes, self.budget, self.kept.saturating_sub(1).max(1), &self.on_screen) {
                delete(out, gone, self.output);
                self.placed.retain(|(placed, _)| *placed != gone);
            }
            let id = self.output.ids().id(self.first_id.wrapping_add(self.next_id));
            self.next_id = self.next_id.wrapping_add(1);
            kitty::transmit(out, id, &png, wrap);
            labels.sheet = Some((id, sheet));
            images = 1;
        }
        let Some((id, sheet)) = labels.sheet.as_ref() else { return images };
        // Every placement of it goes, and those that still match come back, a letter typed greyed.
        kitty::hide_all(out, *id, wrap);
        let (cell_w, cell_h) = (cell.w.max(1.0), cell.h.max(1.0));
        let (box_w, box_h, edge) = (f32::from(sheet.box_w), f32::from(sheet.box_h), f32::from(sheet.edge));
        let mut placement = 0u32;
        // A part of the image `across` and `down` the screen, in pixels: at whole cells, and what is
        // left of a cell, both finite and within u16.
        let mut put = |out: &mut Vec<u8>, across: f32, down: f32, (x, y, w, h): (u32, u32, u32, u32)| {
            let (col, row) = ((across / cell_w).floor(), (down / cell_h).floor());
            let offset = ((across - col * cell_w).clamp(0.0, cell_w - 1.0) as u16, (down - row * cell_h).clamp(0.0, cell_h - 1.0) as u16);
            placement = placement.saturating_add(1);
            cursor(out, row as u16, col as u16);
            kitty::place_part(out, *id, placement, Rect { x, y, w, h }, offset, wrap);
        };
        for (label, typed) in hints.visible() {
            // In pixels from the screen's top left, within the pages' cells: never over the status
            // line, nor past the window's edge. Its corner at its link's, its letters past the strip
            // of padding at its start.
            let letters = label.code.chars().count() as f32;
            let width = letters * box_w + 2.0 * edge;
            let across = (f32::from(label.at.col) * cell_w + f32::from(label.at.x)).min(f32::from(cols) * cell_w - width).max(0.0);
            let down = (f32::from(label.at.row) * cell_h + f32::from(label.at.y)).min(f32::from(area_rows) * cell_h - box_h).max(0.0);
            put(out, across, down, sheet.end());
            for (nth, letter) in label.code.chars().enumerate() {
                let Some(part) = sheet.letter(letter, nth < typed) else { continue };
                put(out, across + edge + nth as f32 * box_w, down, part);
            }
            put(out, across + edge + letters * box_w, down, sheet.end());
        }
        labels.drawn = Some(hints.typed().to_owned());
        self.placed_at = Some(Instant::now());
        images
    }

    /// Whether the links' labels show, on the screen they were made for: the reader hasn't dropped
    /// them nor chosen one, and the pages are where they were, of the same level. Labels shown on a
    /// screen that changed are dropped here, as the reader drops them. While a page on screen is
    /// still to come (sent again: tmux lost it, another terminal attached), where the pages are isn't
    /// known yet, and the labels stay for when it is.
    fn labels_fit(&mut self) -> bool {
        let shown = self.level.nav.hints.as_ref().is_some_and(|hints| !hints.waiting());
        let placed = |labels: &Labels| !self.ready || labels.screen == self.spots;
        let fits = self.labels.as_ref().is_some_and(|labels| labels.level == self.level.id && placed(labels));
        if shown && !fits {
            self.level.nav.hints = None;
        }
        shown && fits
    }

    /// The link whose label the reader typed, followed (`f`): to its place in the document, the
    /// reader's place kept to come back to; into the file it names, a level of its own; to the
    /// desktop's opener, for a web address; or what it is, said, when it leads nowhere the pager
    /// goes. Or its address copied (`F`).
    fn follow(&mut self, opener: &Opener<'_, '_>) -> Result<(), String> {
        let Some((link, aim)) = self.level.nav.chosen.take() else { return Ok(()) };
        if aim == Aim::Copy {
            return self.copy_address(link);
        }
        match link.target {
            Target::Place { page, y } => self.go_to_place(page, y),
            Target::Other(says) => self.level.nav.message = Some(says),
            Target::File { path, fragment, page } => return self.follow_file(&path, Arrival { fragment, page }, opener),
            Target::Web(address) => return self.follow_web(address),
        }
        Ok(())
    }

    /// `F`: the address of `link` copied to the clipboard, as the document writes it: a web
    /// address, a file's path with its `#fragment`, a place's `#name`. A link the document gives no
    /// address (a PDF's to a page) says where it goes instead, and one that is never followed what
    /// it is; neither is copied.
    fn copy_address(&mut self, link: Link) -> Result<(), String> {
        let address = match (link.target, link.address) {
            (Target::Other(says), _) => {
                self.level.nav.message = Some(says);
                return Ok(());
            }
            (_, Some(address)) | (Target::Web(address), None) => address,
            (Target::Place { page, .. }, None) => {
                self.level.nav.message = Some(format!("goes to page {}", page.saturating_add(1)));
                return Ok(());
            }
            (Target::File { path, .. }, None) => path,
        };
        let mut out = Vec::new();
        self.level.nav.message = Some(self.copier.start_text(cut(&address, ADDRESS_SHOWN), address, Command::CopyLink, Instant::now(), &mut out));
        self.write_copy(&out)
    }

    /// A web address a link leads to, checked ([`link::web`]) and handed to the desktop's opener,
    /// the status line naming it; where no opener may be run here (over SSH, with no desktop), copied
    /// to the clipboard instead. One that isn't `http`, `https` or `mailto`, or hides something, is
    /// said, and goes nowhere.
    fn follow_web(&mut self, address: String) -> Result<(), String> {
        if let Err(why) = link::web(&address) {
            self.level.nav.message = Some(why);
            return Ok(());
        }
        let (now, shown) = (Instant::now(), cut(&address, ADDRESS_SHOWN));
        match self.launches.start_address(&shown, &address, now) {
            Ok(said) => self.level.nav.message = Some(said),
            Err(why) => {
                let mut out = Vec::new();
                let said = self.copier.start_text(shown, address, Command::CopyLink, now, &mut out);
                self.level.nav.message = Some(format!("not opened ({why}): {said}"));
                self.write_copy(&out)?;
            }
        }
        Ok(())
    }

    /// A link to another file followed: the file its `path` leads to beside this document, checked
    /// ([`link::local`]: a regular file or a directory, made real), opened as a level of its own, as
    /// a list's tile is gone into, the reader arriving where `arrival` says. A document with no
    /// file of its own (from stdin, in an archive) has nothing to look beside, and says so, as does a
    /// path that leads to nothing `clv` opens, and a link past [`MAX_DEPTH`] files deep.
    fn follow_file(&mut self, path: &str, arrival: Arrival, opener: &Opener<'_, '_>) -> Result<(), String> {
        let shown = cut(path, ADDRESS_SHOWN);
        let Ok(OnDisk { path: document, .. }) = &self.level.on_disk else {
            self.level.nav.message = Some(format!("{shown}: not followed, as this document is no file on disk to look beside"));
            return Ok(());
        };
        if self.level.depth >= MAX_DEPTH {
            // The key that goes back, as the keymap binds it here; nothing said of one, if none is.
            let back = self.level.nav.keymap().first(Command::Back);
            let back = if back.is_empty() { String::new() } else { format!("; {back} goes back") };
            self.level.nav.message = Some(format!("{shown}: not followed, {MAX_DEPTH} files deep in links already{back}"));
            return Ok(());
        }
        let item = match link::local(document, path).and_then(|local| opener.link(&local)) {
            Ok(item) => item,
            Err(why) => {
                self.level.nav.message = Some(format!("{shown}: {why}"));
                return Ok(());
            }
        };
        self.arriving = Some(arrival);
        match item {
            Item::File(pages) => {
                let level = Level::new(self.levels, Shown::file(pages), Zoom::Auto, true, self.settings.clone(), self.room);
                self.enter(level);
                self.arrive();
            }
            // Opened on the openers' threads, as a tile's is: waited for without the keys waiting.
            Item::Later { name, later, on_disk, why } => {
                self.going_into = Some(GoingInto { name, later, on_disk, why });
                self.go_on_into()?;
            }
            Item::Container { name, container } => {
                self.level.nav.message = Some(format!("opening {name}…"));
                self.draw()?;
                let making = opener.make(Recipe::Container(container), HashMap::new());
                self.reading = Some(Reading { name, making, since: Instant::now(), relist: None, as_of: self.settings.approvals.get(), held: false });
                self.read_on(opener)?;
            }
        }
        Ok(())
    }

    /// The level a link led into has just shown: go where the link says in it. A page, at once, or
    /// said not to be there; the place a `#fragment` names, asked of the file's links and gone to
    /// when they answer ([`Pager::seek_on`]). A list has no such place.
    fn arrive(&mut self) {
        let Some(Arrival { fragment, page }) = self.arriving.take() else { return };
        if self.level.nav.list {
            return;
        }
        if let Some(page) = page {
            match self.level.nav.pages.iter().position(|given| *given == page) {
                Some(index) => self.level.nav.go(index),
                None => self.level.nav.message = Some(format!("no page {} in {}", page.saturating_add(1), self.level.name)),
            }
        } else if let Some(name) = fragment {
            self.level.links = self.level.source.links();
            self.level.linked = true;
            match &self.level.links {
                Some(links) => {
                    links.set_queue(vec![Ask::Name(name.clone())]);
                    self.level.seeking = Some(name);
                }
                None => self.level.nav.message = Some(format!("no #{name} in this document")),
            }
        }
    }

    /// Take the source's answer about the place a link named, if it has come: the reader goes
    /// there, the place a third of the way down the screen where the page scrolls; a name the
    /// document hasn't is said. Whether the screen is to be drawn again.
    fn seek_on(&mut self) -> bool {
        // A document just opened is laid out again for the window: the place is where that layout
        // puts it, which is asked when it shows ([`Pager::replace`]).
        if self.relayout.is_under_way() {
            return false;
        }
        let (Some(wanted), Some(links)) = (self.level.seeking.as_ref(), self.level.links.as_ref()) else {
            self.level.seeking = None;
            return false;
        };
        let mut found = None;
        while let Some(told) = links.try_recv() {
            if let Told::Name { name, at } = told
                && name == *wanted
            {
                found = Some(at);
                break;
            }
        }
        let Some(at) = found else {
            links.set_queue(vec![Ask::Name(wanted.clone())]);
            return false;
        };
        links.set_queue(Vec::new());
        let name = self.level.seeking.take().unwrap_or_default();
        let leaving = self.level.leaving.take();
        let nav = &mut self.level.nav;
        let place = at.map(|at| at.and_then(|(page, y)| Some((nav.pages.iter().position(|given| *given == page)?, page, y))));
        match place {
            Ok(Some((index, page, y))) => {
                let height = self.level.source.size(page).map_or(0.0, |(_, height)| height);
                let share = (height > 0.0 && y.is_finite()).then(|| y / height);
                match leaving {
                    // From within the file: the place left is kept, for `back`.
                    Some(from) => nav.jump(index, share, from),
                    None => {
                        nav.go(index);
                        nav.land = share.filter(|_| nav.first() == index);
                    }
                }
            }
            // The contents, where the file says they are and they aren't: among `--pages`, or at all.
            Ok(None) if nav.contents.as_ref().is_some_and(|place| place.name == name) => nav.message = Some(NO_CONTENTS.into()),
            Ok(None) => nav.message = Some(format!("no #{name} in this document")),
            Err(why) => nav.message = Some(why),
        }
        true
    }

    /// `contents`: to where the source says its contents are, a place its links know by name, asked
    /// of them and gone to when they answer ([`Pager::seek_on`]), the place the reader leaves kept,
    /// for `back`.
    fn go_to_contents(&mut self) {
        let Some(place) = self.level.nav.contents.clone() else { return };
        let from = self.here();
        if !self.level.linked {
            self.level.links = self.level.source.links();
            self.level.linked = true;
        }
        match &self.level.links {
            Some(links) => {
                links.set_queue(vec![Ask::Name(place.name.clone())]);
                self.level.seeking = Some(place.name);
                self.level.leaving = from;
            }
            None => self.level.nav.message = Some(NO_CONTENTS.into()),
        }
    }

    /// The reader pressed a key: the place a link named is no longer waited for.
    fn stop_seeking(&mut self) {
        self.level.leaving = None;
        if self.level.seeking.take().is_some()
            && let Some(links) = &self.level.links
        {
            links.set_queue(Vec::new());
        }
    }

    /// To page `page` of the document, `y` of its unit down it, as a link leads there: where it is
    /// first among the pages paged through, the place a third of the way down the screen where the
    /// page scrolls; the place the reader leaves is kept, for `back`. A page that isn't among those
    /// given (`--pages`) is said, and not gone to.
    fn go_to_place(&mut self, page: usize, y: f32) {
        let number = page.saturating_add(1);
        let Some(index) = self.level.nav.pages.iter().position(|given| *given == page) else {
            let picked = self.level.nav.picked;
            self.level.nav.message = Some(if picked { format!("page {number} isn't among --pages") } else { format!("no page {number} to go to") });
            return;
        };
        let Some(from) = self.here() else { return };
        let height = self.level.source.size(page).map_or(0.0, |(_, height)| height);
        self.level.nav.jump(index, (height > 0.0).then(|| y / height), from);
    }

    /// Where the reader is, to come back to: the first page on screen and how far down it the screen
    /// starts, and the paragraph there, where the source knows it.
    fn here(&self) -> Option<Jump> {
        let drawn = self.on_screen.first().copied().flatten().and_then(|view| Some((view, self.rows(&view)?)));
        let (page, y) = place(&self.level.nav, self.level.id, drawn, |page| self.level.source.size(page).map_or(0.0, |(_, h)| h))?;
        Some(Jump { level: self.level.id, anchor: self.level.source.anchor(page, y), page, y })
    }

    /// `back` with a link followed: back to where the reader was before the last one: the
    /// page and the place on it, while the document is laid out as it was then; once it has been
    /// laid out again, its paragraph where the source finds it now ([`Source::find`]), or else its
    /// page. Scrolled as it was.
    fn jump_back(&mut self) {
        let Some(jump) = self.level.nav.jumps.pop() else { return };
        let found = jump.anchor.filter(|_| jump.level != self.level.id).and_then(|anchor| self.level.source.find(&anchor));
        let (page, y) = found.unwrap_or((jump.page, jump.y));
        let nav = &mut self.level.nav;
        let Some(index) = nav.pages.iter().position(|given| *given == page) else { return };
        nav.go(index);
        let height = self.level.source.size(page).map_or(0.0, |(_, height)| height);
        nav.scroll_to = (height > 0.0 && nav.first() == index).then(|| y / height);
    }

    /// How the pages share the window's `area`: as the reader zoomed, from where the reader is,
    /// as far as the window takes ([`fit::grid`]).
    fn grid(&mut self, area: Area) -> Grid {
        let (nav, source) = (&self.level.nav, &*self.level.source);
        let grid = match nav.list {
            // Filtered, the tiles keep the size the whole list gives them, so what is in the
            // terminal shows at once (ADR-0010).
            true => fit::tiles(nav.zoom, nav.listed(), area),
            false => fit::grid(nav.zoom, nav.pages.len(), nav.at, |i| nav.pages.get(i).and_then(|p| page_size(source, *p)), area),
        };
        self.level.nav.grid(grid.per_row, grid.rows, grid.most);
        self.level.nav.window_cols = area.cols;
        self.level.nav.keep_tiles(grid.cols);
        grid
    }

    /// Open the list's item at `at`: a file to its pages, or a container, listed by `opener`, to a
    /// list of its own, once read ([`Pager::read_on`]). What was on screen stops rendering, and
    /// waits to be gone back to.
    fn open(&mut self, at: usize, opener: &Opener<'_, '_>) -> Result<(), String> {
        self.drop_relist();
        // One that did not open is tried again, in the list too.
        self.retry(Some(at));
        // A file changed on disk since the list opened it is opened again first, and so is one that
        // asked for what is allowed now.
        let again = self.level.items.get(at).and_then(|item| opener.again(item));
        let level = match again.as_ref().or_else(|| self.level.items.get(at)) {
            Some(Item::File(pages)) => {
                let pages = Pages { name: format!("{}{}", self.level.name, pages.name), ..pages.clone() };
                Level::new(self.levels, Shown::file(pages), Zoom::Auto, true, self.settings.clone(), self.room)
            }
            // It may not be open yet, or be the file that turns out not to open.
            Some(Item::Later { name, later, on_disk, why }) => {
                let name = format!("{}{name}", self.level.name);
                self.going_into = Some(GoingInto { name, later: later.clone(), on_disk: on_disk.clone(), why: why.clone() });
                self.go_on_into()?;
                return Ok(());
            }
            Some(Item::Container { name, container }) => {
                // Read, and its files opened, which takes a while for large ones: said first.
                let (name, container) = (format!("{}{name}", self.level.name), container.clone());
                self.level.nav.message = Some(format!("opening {name}…"));
                self.draw()?;
                let making = opener.make(Recipe::Container(container), HashMap::new());
                self.reading = Some(Reading { name, making, since: Instant::now(), relist: None, as_of: self.settings.approvals.get(), held: false });
                self.read_on(opener)?;
                return Ok(());
            }
            None => return Ok(()),
        };
        self.enter(level);
        Ok(())
    }

    /// Read on the container gone into, or the list made again: how far it has got on the status
    /// line, until its files are opened and it shows, as a level of its own or in place of the list
    /// made again ([`Pager::relist`]). A list made again for a level no longer on screen is dropped.
    /// Whether the screen changed.
    fn read_on(&mut self, opener: &Opener<'_, '_>) -> Result<bool, String> {
        // In the middle of something, or with a tile being rendered to be copied, which the new list
        // would stop.
        let occupied = self.occupied() || self.copier.request(self.level.id).is_some();
        let Some(gone_into) = self.reading.as_mut() else { return Ok(false) };
        if gone_into.relist.is_some_and(|level| level != self.level.id) {
            self.drop_relist();
            return Ok(false);
        }
        let relisting = gone_into.relist.is_some();
        // A list made again leaves the keys to the reader: past a first look, a moment at a time.
        let slice = if relisting && gone_into.since.elapsed() >= PROGRESS_EVERY { POLL } else { PROGRESS_EVERY };
        let said = match opener.make_on(&mut gone_into.making, Some(Instant::now() + slice)) {
            // Made again while the reader types, or reads the keys: it shows once they are done.
            Made::Done if relisting && occupied => {
                gone_into.held = true;
                return Ok(false);
            }
            Made::Done => None,
            // What a key said meanwhile stays, until the next one.
            _ if relisting && self.level.nav.message.is_some() => return Ok(false),
            _ if relisting => Some(RELOADING.to_owned()),
            Made::Reading { read, of } => Some(reading(&gone_into.name, read, of)),
            Made::Opening(done) if gone_into.since.elapsed() >= PROGRESS_AFTER => Some(opened(&gone_into.name, done)),
            Made::Opening(_) => Some(format!("opening {}…", gone_into.name)),
        };
        if let Some(said) = said {
            return self.say(said).map(|()| false);
        }
        let Some(Reading { name, making, relist, as_of, .. }) = self.reading.take() else { return Ok(false) };
        let (found, recipe) = opener.made(making);
        if relist.is_some() {
            let changed = self.relist(found, recipe)?;
            self.level.as_of = as_of;
            return Ok(changed);
        }
        let Found { items, left_out, warnings, directories, unlisted, .. } = found;
        self.say_later(warnings, &left_out);
        if items.is_empty() {
            self.arriving = None;
            // Not gone into: it lets go of what it read, and is read again the next time.
            let mut path = String::new();
            if let Recipe::Container(container) = &recipe {
                container.release();
                path = format!("{}: ", container.path());
            }
            self.level.nav.message = Some(match unlisted {
                Some(why) => format!("{name}: {}", printable(why.strip_prefix(&path).unwrap_or(&why))),
                None => format!("nothing in {name} that {} shows", crate::NAME),
            });
            return Ok(true);
        }
        self.level.nav.message = None;
        let from = match &recipe {
            Recipe::Container(container) => Some(container.clone()),
            Recipe::Given { .. } => None,
        };
        let shown = Shown { recipe: Some(recipe), ..Shown::list(items, name, directories) };
        let mut level = Level::new(self.levels, shown, self.level.nav.zoom, true, self.settings.clone(), self.room);
        level.nav.zoomed_as(&self.level.nav);
        level.nav.message = left_out_note(&left_out);
        level.from = from;
        self.enter(level);
        self.arrive();
        Ok(true)
    }

    /// `warnings`, and why each of the files `left_out` was, to say once the screen is back: each once,
    /// however many times a list is made again.
    fn say_later(&mut self, warnings: Vec<String>, left_out: &[(String, String)]) {
        let mut known: HashSet<String> = self.later.iter().cloned().collect();
        let said = warnings.into_iter().chain(left_out.iter().map(|(_, why)| why.clone()));
        self.later.extend(said.filter(|said| known.insert(said.clone())));
    }

    /// The list on screen made again (`r`), from what `found`, in place of this one: its tiles sent
    /// again. The tile the reader is on, the filter and the tiles `--pages` picked are kept by their
    /// names; a tile gone leaves the reader on the one now at its place, or the last. The zoom and the
    /// count to a row stay. A list with nothing left in it keeps this one, and says so. Whether the
    /// screen changed.
    fn relist(&mut self, found: Found, recipe: Recipe) -> Result<bool, String> {
        // What a key said while it was made stays, but not what the draw says of a tile, which it says
        // again if it is still so.
        let noted =
            |said: &String| self.failed.iter().any(|(_, why)| why == said) || self.sent.iter().any(|sent| sent.warning.as_ref() == Some(said));
        let said = self.level.nav.message.take().filter(|said| said != RELOADING && !noted(said));
        let Found { items, left_out, warnings, directories, unreopened, .. } = found;
        self.say_later(warnings, &left_out);
        if items.is_empty() {
            self.level.nav.message = Some(format!("nothing left in {} that {} shows", recipe.name(), crate::NAME));
            self.auto_reloaded(false);
            return Ok(true);
        }
        let old = &self.level;
        // Each old tile's tile in the new list, once: by its file's path, or by its name.
        let retiled = retiled(&old.items, &items);
        let place = |tile: Option<usize>| retiled.get(tile?).copied().flatten();
        let picked: Option<Vec<usize>> = old.nav.picked.then(|| {
            let given = old.nav.filter.as_ref().map_or(&old.nav.pages, |filter| &filter.given);
            given.iter().filter_map(|tile| place(Some(*tile))).collect::<Vec<_>>()
        });
        let picked = picked.filter(|picked| !picked.is_empty());
        let last = items.len().saturating_sub(1);
        // Where the screen starts: at the same tile, or if it is gone, at the one now at its place.
        let (top, top_at) = (place(old.nav.pages.get(old.nav.top).copied()), old.nav.top);
        // Gone, the tile now at its place.
        let chosen = old.nav.chosen().map(|tile| place(Some(tile)).unwrap_or(tile.min(last)));
        let filter = old
            .nav
            .filter
            .as_ref()
            .map(|filter| (filter.text.clone(), filter.typing, filter.before.clone(), place(filter.last), place(filter.chosen_before)));
        let (zoom, nested, hint, from, name, depth, at) =
            (old.nav.zoom, old.nav.nested, old.nav.hint, old.from.clone(), old.name.clone(), old.depth, old.nav.at);
        let mut shown = Shown { recipe: Some(recipe), ..Shown::list(items, name, directories) };
        if let Some(picked) = picked {
            shown.pages = Pages { pages: picked, picked: true, ..shown.pages };
        }
        let mut level = Level::new(self.levels, shown, zoom, nested, self.settings.clone(), self.room);
        level.nav.zoomed_as(&self.level.nav);
        self.levels = self.levels.wrapping_add(1);
        level.from = from;
        level.depth = depth;
        level.nav.hint = hint;
        level.nav.message = said.or_else(|| left_out_note(&left_out));
        level.nav.notice = self.level.nav.notice.take();
        // `r` not drawn yet, for a list made within its pass: all of the screen is still to be written.
        level.nav.rerender = self.level.nav.rerender;
        let nav = &mut level.nav;
        match filter {
            Some((text, typing, before, last, chosen_before)) => {
                let given = nav.pages.clone();
                nav.filter = Some(Filter { text, typing, given, last, before, chosen_before });
                nav.refilter(chosen.or(last));
            }
            None => {
                let position = chosen.and_then(|tile| nav.pages.iter().position(|t| *t == tile));
                nav.at = position.unwrap_or(at).min(nav.pages.len().saturating_sub(1));
            }
        }
        nav.top = top.and_then(|top| nav.pages.iter().position(|tile| *tile == top)).unwrap_or(top_at);
        self.relayout.forget();
        let gone = std::mem::replace(&mut self.level, level);
        let id = gone.id;
        drop(gone);
        self.let_go(id)?;
        // A file given that couldn't be opened again kept its tile: the reload failed, and says why.
        match unreopened.first() {
            Some(why) => {
                self.level.nav.message = Some(format!("not reloaded: {}", printable(why)));
                self.auto_reloaded(false);
            }
            None => self.auto_reloaded(true),
        }
        Ok(true)
    }

    /// Go on into the file the reader chose in a list, if there is one: into it, or no further and
    /// why, once it is opened. Whether either happened.
    fn go_on_into(&mut self) -> Result<bool, String> {
        let Some(going) = &self.going_into else { return Ok(false) };
        let Some(outcome) = going.later.outcome() else {
            let said = format!("opening {}…", going.name);
            return self.say(said).map(|()| false);
        };
        let Some(GoingInto { name, on_disk, later, why }) = self.going_into.take() else { return Ok(false) };
        match outcome {
            Ok(source) => {
                self.level.nav.message = None;
                let shown = Shown::file(Pages { why, ..Pages::all(source, name, on_disk) });
                let mut level = Level::new(self.levels, shown, Zoom::Auto, true, self.settings.clone(), self.room);
                level.later = Some(later);
                self.enter(level);
                self.arrive();
            }
            Err(why) => {
                self.arriving = None;
                self.level.nav.message = Some(format!("{name}: {why}"));
            }
        }
        Ok(true)
    }

    /// `next-file` (`forward`) or `previous-file`, in a file opened from a list: the file after or
    /// before the tile it was opened from, among the tiles the list shows ([`Pager::go_to_file_from`]).
    fn go_to_file(&mut self, forward: bool, end: bool, opener: &Opener<'_, '_>) -> Result<(), String> {
        let Some(from) = self.parents.last().filter(|parent| parent.nav.list).map(|parent| parent.nav.at) else {
            self.level.nav.message = Some(NOT_FROM_A_LIST.into());
            return Ok(());
        };
        self.go_to_file_from(To { forward, end }, from, Skipped::default(), opener)
    }

    /// A page key at the end of a file opened from a list (`forward`), or at its start: `key`, which
    /// came `quiet`, after [`PAUSE`] without a key, at the stop if it was `stopped` there. It goes on
    /// into the list's next file, or its previous one at its last screen, as `next-file` and
    /// `previous-file` go, past the same files and saying the same ends ([`at_end`]): at once from a
    /// file all on one screen; from another, once it has stopped there and the key is pressed again.
    /// Never from a screen not drawn whole, nor from a document not yet laid out for the window.
    fn past(&mut self, forward: bool, key: Key, stopped: Option<(u64, bool)>, quiet: bool, opener: &Opener<'_, '_>) -> Result<(), String> {
        let nav = &self.level.nav;
        let whole = self.whole == Some((self.level.id, nav.first(), nav.scroll)) && self.laid_for_window();
        let (name, next, place) = match self.peek_file(forward) {
            Ok(next) => next,
            // None to go to: what the list's ends say, from a screen the reader has seen. Nothing is
            // gone into: a file that may open is a file to go to, after the stop.
            Err(skipped) => {
                if whole {
                    let end = if forward { "last file" } else { "first file" };
                    self.level.nav.message = Some(skipped.said().map_or_else(|| end.to_owned(), |said| format!("{said} · {end}")));
                }
                return Ok(());
            }
        };
        let stopped = stopped == Some((self.level.id, forward));
        match at_end(whole, self.level.nav.one_screen(), stopped, quiet) {
            AtEnd::Stay => {
                // Not yet seen whole: still at the stop, if it was.
                if stopped {
                    self.stop = Some((self.level.id, forward));
                }
                Ok(())
            }
            AtEnd::Stop => {
                self.stop = Some((self.level.id, forward));
                let (tile, count) = place;
                let end = if forward { "end" } else { "start" };
                let key = keys::name(key);
                self.level.nav.message =
                    Some(format!("{end} of {} · {key}: {} ({}/{count})", printable(&name), printable(&next), tile.saturating_add(1)));
                Ok(())
            }
            AtEnd::Go => self.go_to_file(forward, !forward, opener),
        }
    }

    /// The name of the file on screen, and the next file that `next-file` (`forward`) or
    /// `previous-file` would go to, with its place in the list: its tile in the whole list, and the
    /// list's count. Past folders and the files known not to open, as [`Pager::go_to_file_from`]
    /// passes them; a file that did not open but changed on disk since may open now
    /// ([`Opener::changed`]), so it is one to go to. Past the list's end, the files passed over.
    fn peek_file(&self, forward: bool) -> Result<(String, String, (usize, usize)), Skipped> {
        let mut skipped = Skipped::default();
        let Some(parent) = self.parents.last().filter(|parent| parent.nav.list) else { return Err(skipped) };
        let tile_name = |at: usize| parent.nav.pages.get(at).and_then(|tile| Some((*tile, parent.items.get(*tile)?)));
        let Some((_, here)) = tile_name(parent.nav.at) else { return Err(skipped) };
        let mut index = parent.nav.at;
        loop {
            let next = if forward { index.checked_add(1) } else { index.checked_sub(1) };
            let Some((at, (tile, item))) = next.and_then(|at| Some((at, tile_name(at)?))) else { return Err(skipped) };
            index = at;
            let opens = match item {
                Item::Container { .. } => false,
                Item::File(_) => true,
                Item::Later { .. } if Opener::changed(item) => true,
                // A file not yet opened may open: one to go to. Only a look, which starts nothing: the
                // reader may never go on.
                Item::Later { later, .. } => match later.peek() {
                    Some(Err(why)) => {
                        skipped.add(format!("{}{}", parent.name, item.name()), why);
                        false
                    }
                    _ => true,
                },
            };
            if opens {
                return Ok((here.name().to_owned(), item.name().to_owned(), (tile, parent.nav.count)));
            }
        }
    }

    /// Whether the document on screen is laid out for the window: no relayout under way, and none
    /// wanted that hasn't failed already ([`Pager::relayout`]). A list's tile opened for its tile
    /// alone ([`Source::tile`]), or a document laid out for a list's preview, isn't yet.
    fn laid_for_window(&self) -> bool {
        if self.relayout.is_under_way() {
            return false;
        }
        if self.level.nav.list || self.level.nav.picked {
            return true;
        }
        let (laid, laid_room) = self.level.source.laid_at();
        let tile = self.level.source.tile();
        let values = self.settings.values.get();
        let wanted = |room| relayout::wanted(&self.settings.declared, &self.level.nav.has, values, laid, room, laid_room, tile);
        let unwanted = |wanted: Option<(Values, Room)>| wanted.is_none_or(|wanted| self.relayout.refused(&wanted));
        // A window that changed and hasn't held yet ([`Pager::watch_room`]): the draw fits the old
        // layout to it, but a document laid out for its room will be laid out again.
        let pending = self.hold.pending().map(|room| Room { per_row: self.level.nav.columns_in(&room), ..room });
        unwanted(wanted(self.room_for())) && pending.is_none_or(|room| unwanted(wanted(room)))
    }

    /// On from the tile at `from` among those the list shows, `forward` or back, past its folders and
    /// the files that did not open (`skipped`): into the first file that is open, opened again first
    /// if it changed on disk or asked for what is allowed now, as Enter opens it; or waiting for one still opening, over the file on
    /// screen ([`Pager::file_on`]). Past the end of the list, the reader stays where they are, and the
    /// status line says what was skipped, and `last file` or `first file`.
    fn go_to_file_from(&mut self, to: To, from: usize, mut skipped: Skipped, opener: &Opener<'_, '_>) -> Result<(), String> {
        let To { forward, end } = to;
        let mut index = from;
        loop {
            let next = if forward { index.checked_add(1) } else { index.checked_sub(1) };
            let Some(parent) = self.parents.last() else { return Ok(()) };
            let tile = next.and_then(|at| parent.nav.pages.get(at)).and_then(|tile| parent.items.get(*tile));
            let (Some(at), Some(item)) = (next, tile.cloned()) else {
                let end = if forward { "last file" } else { "first file" };
                self.level.nav.message = Some(skipped.said().map_or_else(|| end.to_owned(), |said| format!("{said} · {end}")));
                return Ok(());
            };
            index = at;
            let name = format!("{}{}", parent.name, item.name());
            let again = opener.again(&item);
            match again.unwrap_or(item) {
                Item::Container { .. } => {}
                Item::File(pages) => return self.go_into_file(at, Shown::file(Pages { name, ..pages }), &skipped, end),
                Item::Later { later, on_disk, why, .. } => match later.outcome() {
                    Some(Ok(source)) => {
                        self.go_into_file(at, Shown::file(Pages { why, ..Pages::all(source, name, on_disk) }), &skipped, end)?;
                        self.level.later = Some(later);
                        return Ok(());
                    }
                    Some(Err(why)) => skipped.add(name, why),
                    None => {
                        let said = format!("opening {name}…");
                        self.to_file = Some(ToFile { to, index: at, name, later, on_disk, why, skipped });
                        return self.say(said);
                    }
                },
            }
        }
    }

    /// Show `shown`, the file of the tile at `index` among those the list shows, in place of the file
    /// on screen: back to the list, that tile chosen there, and into it, with no draw between, as Esc
    /// and Enter would. The next file says what the left file's copy said, if it was still running,
    /// and the files `skipped`. Its keys aren't reminded of: the reader has pressed some. At its `end`,
    /// it shows its last screen, scrolled to the bottom.
    fn go_into_file(&mut self, index: usize, shown: Shown, skipped: &Skipped, end: bool) -> Result<(), String> {
        if let Some(parent) = self.parents.last_mut() {
            parent.nav.message = None;
        }
        self.back()?;
        let copied = self.level.nav.message.take();
        self.level.nav.select(index);
        let mut level = Level::new(self.levels, shown, Zoom::Auto, true, self.settings.clone(), self.room);
        level.nav.hint = false;
        if end {
            level.nav.at = level.nav.pages.len().saturating_sub(1);
            level.nav.scroll = u16::MAX;
            level.nav.from_end = true;
        }
        let said: Vec<String> = [skipped.said(), copied].into_iter().flatten().collect();
        // Else what the file itself says as it opens stays: the key that allows what it asks for.
        if !said.is_empty() {
            level.nav.message = Some(said.join(" · "));
        }
        self.enter(level);
        Ok(())
    }

    /// Go on to the file that `next-file` or `previous-file` waits for, if one does: into it once it
    /// is opened, or past it if it did not open, to the one after it. Whether that happened.
    fn file_on(&mut self, opener: &Opener<'_, '_>) -> Result<bool, String> {
        let Some(to) = &self.to_file else { return Ok(false) };
        let Some(outcome) = to.later.outcome() else {
            let said = format!("opening {}…", to.name);
            if self.level.nav.message.as_deref() == Some(said.as_str()) {
                return Ok(false);
            }
            return self.say(said).map(|()| false);
        };
        let Some(ToFile { to, index, name, later, on_disk, why, mut skipped }) = self.to_file.take() else { return Ok(false) };
        match outcome {
            Ok(source) => {
                self.go_into_file(index, Shown::file(Pages { why, ..Pages::all(source, name, on_disk) }), &skipped, to.end)?;
                self.level.later = Some(later);
            }
            Err(why) => {
                skipped.add(name, why);
                self.go_to_file_from(to, index, skipped, opener)?;
            }
        }
        Ok(true)
    }

    /// Stop reading the container gone into, if one is: it lets go of what it read. Or waiting for a
    /// file to go into, which, begun, goes on opening for its tile.
    fn stop_reading(&mut self) {
        self.arriving = None;
        let auto = std::mem::take(&mut self.auto_reloading);
        if let Some(GoingInto { name, .. }) = self.going_into.take() {
            self.level.nav.message = Some(format!("stopped opening {name}"));
        }
        if let Some(ToFile { name, .. }) = self.to_file.take() {
            self.level.nav.message = Some(format!("stopped opening {name}"));
        }
        if let Some(Reading { name, making, relist, as_of, .. }) = self.reading.take() {
            making.release();
            self.level.nav.message = match relist {
                Some(_) => {
                    // Stopped by the reader: not made again until something else is allowed, since it
                    // began too, or for auto-reload, until something changes on disk, as after a reload
                    // that failed.
                    self.level.as_of = as_of;
                    if self.settings.auto_reload.get() {
                        let tried = if auto { std::mem::take(&mut self.auto_tried) } else { self.changes(true) };
                        self.auto_failed = Some(tried);
                        self.settle = None;
                    }
                    Some("stopped reloading".into())
                }
                None => {
                    if let Recipe::Container(container) = making.recipe() {
                        container.release();
                    }
                    Some(format!("stopped opening {name}"))
                }
            };
        }
    }

    /// Whether the list on screen is being made again ([`Pager::relist_by`]).
    fn relisting(&self) -> bool {
        self.reading.as_ref().is_some_and(|reading| reading.relist.is_some())
    }

    /// The list being made again, if one is, let go of: the reader leaves the list. What it was made
    /// again for is seen again once they come back to it.
    fn drop_relist(&mut self) {
        let Some(Reading { making, .. }) = self.reading.take_if(|reading| reading.relist.is_some()) else { return };
        making.release();
        self.auto_reloading = false;
        if self.level.nav.message.as_deref() == Some(RELOADING) {
            self.level.nav.message = None;
        }
    }

    /// `said` on the status line, the rest of the screen as it is.
    /// A message that has the whole status line ([`Nav::notice`]) goes once its moment is over
    /// ([`Moment`]), and the line comes back: whether it went, at `now`. A key takes the line back
    /// sooner, by itself ([`Nav::key`]).
    fn notice_on(&mut self, now: Instant) -> bool {
        let over = self.moment.over(self.level.nav.notice_lasts(), now);
        if over {
            self.level.nav.notice = None;
        }
        over
    }

    fn say(&mut self, said: String) -> Result<(), String> {
        let size = self.tty.size().unwrap_or(FALLBACK_SIZE);
        self.level.nav.message = Some(said);
        let mut out = Vec::new();
        cursor(&mut out, size.rows.saturating_sub(1), 0);
        out.extend_from_slice(b"\x1b[2K");
        out.extend_from_slice(&self.level.nav.painted(&self.level.name(), size.cols, true));
        self.wrote(0);
        self.tty.write_all(&out)
    }

    /// Show `level`, opened from this one, which waits to be gone back to. A file opened from a list
    /// knows the tile it was opened from ([`Nav::in_list`]).
    fn enter(&mut self, mut level: Level) {
        self.levels = self.levels.wrapping_add(1);
        let list = &self.level.nav;
        if list.list && !level.nav.list {
            level.nav.in_list = list.pages.get(list.at).map(|tile| (*tile, list.count));
        }
        // One deeper, for a level a link led into ([`Pager::arrive`] takes where it leads).
        level.depth = self.level.depth.saturating_add(usize::from(self.arriving.is_some()));
        // A fresh pool, holding nothing: the old one lets go of what its files rendered with,
        // which for a PDF is the document parsed again.
        self.level.pool = self.level.source.pool(THREADS);
        self.wanted.clear();
        self.relayout.forget();
        let parent = std::mem::replace(&mut self.level, level);
        if let Some(said) = self.copier.left(parent.id) {
            self.level.nav.message.get_or_insert(said);
        }
        self.parents.push(parent);
    }

    /// Back to what the reader opened this from, as they left it. What this showed goes from the
    /// terminal: going back to it opens it anew.
    fn back(&mut self) -> Result<(), String> {
        let Some(parent) = self.parents.pop() else { return Ok(()) };
        self.drop_relist();
        self.relayout.forget();
        let left = std::mem::replace(&mut self.level, parent);
        // What it read its files with goes; what they render with, with its pool.
        if let Some(container) = &left.from {
            container.release();
        }
        let gone = left.id;
        drop(left);
        self.let_go(gone)
    }

    /// The level `gone` is no more: a copy still rendering on its pool stops, and says so, and its
    /// pages go from the terminal. Those placed on screen stay until the first draw that places
    /// what took its place ([`Pager::drop_left`]): until the next file's first screen is ready, the
    /// screen shows the file left, never a blank.
    fn let_go(&mut self, gone: u64) -> Result<(), String> {
        if let Some(said) = self.copier.left(gone) {
            self.level.nav.message = Some(said);
        }
        let placed = |s: &Sent| self.placed.iter().any(|(id, _)| *id == s.id);
        let deleted: Vec<u32> = self.sent.iter().filter(|s| s.view.level == gone && !placed(s)).map(|s| s.id).collect();
        let mut out = Vec::new();
        for id in &deleted {
            delete(&mut out, *id, self.output);
        }
        self.sent.retain(|s| !deleted.contains(&s.id));
        if self.sent.iter().any(|s| s.view.level == gone) {
            self.left.push(gone);
        }
        self.wanted.clear();
        self.wrote(0);
        self.tty.write_all(&out)
    }

    /// The pages of the levels gone ([`Pager::left`]) go from the terminal, in the draw that has just
    /// placed what took their place over them.
    fn drop_left(&mut self, out: &mut Vec<u8>) {
        let left = std::mem::take(&mut self.left);
        let gone: Vec<u32> = self.sent.iter().filter(|s| left.contains(&s.view.level)).map(|s| s.id).collect();
        for id in &gone {
            delete(out, *id, self.output);
        }
        self.sent.retain(|s| !gone.contains(&s.id));
        self.placed.retain(|(id, _)| !gone.contains(id));
    }

    /// Lay the document on screen out again when a relayout setting it has is wanted at another value
    /// than its layout is at, or it is shown in another room than it was laid out for
    /// ([`relayout::wanted`]): after its keys, or on going into it after a change, or from a list, whose
    /// documents are laid out for a preview's room, and may hold only their first page
    /// ([`Source::tile`]); never in a list, whose tiles keep their layout, nor
    /// with `--pages`, which picks pages as laid out. The job runs on the openers' threads, polled here
    /// on each pass, the status line saying the value wanted with `…` meanwhile and the old pages on
    /// screen until the new ones are ready. At most one job is under way: a change meanwhile waits in
    /// the shared values and starts when it ends, and a result for values or a room no longer wanted is
    /// dropped. One for what is wanted makes a new level in place of this one ([`Pager::replace`]); a
    /// failure keeps this one, says why once, puts the values back to what is on screen, so the next
    /// step starts from it, and remembers the pair that failed, not asked for again until the values or
    /// the room change, or `r`. Whether the screen changed.
    fn relayout(&mut self, opener: &Opener<'_, '_>) -> Result<bool, String> {
        if self.level.nav.list || self.level.nav.picked {
            return Ok(false);
        }
        if self.level.nav.rerender {
            self.relayout.retry();
        }
        let (declared, has) = (self.settings.declared.clone(), self.level.nav.has.clone());
        let (laid, laid_room) = self.level.source.laid_at();
        // What the reader asked of a setting that is laid out holds once the document on screen is.
        if !self.level.source.tile() {
            self.settings.laid(&self.level.nav.has, laid);
        }
        let tile = self.level.source.tile();
        let mut wanted = relayout::wanted(&declared, &has, self.settings.values.get(), laid, self.room_for(), laid_room, tile);
        // What is being laid out that isn't the default, or that it is; or that a tile is being opened whole.
        let laying = if tile { OPENING } else { LAYING_OUT };
        let saying = |values: Values| Some(relayout::describe(&declared, &has, values)).filter(|said| !said.is_empty()).unwrap_or(laying.into());
        let mut changed = false;
        if let Some(handle) = self.relayout.handle() {
            let Some(done) = handle.try_take() else {
                // Still running: the status line says what is wanted now, which may have moved on.
                let saying = wanted.map(|(values, _)| saying(values));
                let changed = self.level.nav.relaying != saying;
                self.level.nav.relaying = saying;
                return Ok(changed);
            };
            if self.relayout.ended(wanted) == Ended::Taken {
                match done {
                    Ok(source) => {
                        self.replace(source)?;
                        // Held from now on, before any key: `q` at once saves what is on screen.
                        if !self.level.source.tile() {
                            self.settings.laid(&self.level.nav.has, self.level.source.laid_at().0);
                        }
                        return Ok(true);
                    }
                    Err(why) => {
                        self.level.nav.message = Some(printable(&why));
                        self.put_back(laid, laid_room);
                        if let Some((values, room)) = wanted {
                            self.relayout.fail(values, room);
                        }
                        wanted = None;
                        changed = true;
                    }
                }
            }
        }
        let Some((values, room)) = wanted.filter(|wanted| !self.relayout.refused(wanted)) else {
            self.relayout.settled();
            self.level.nav.relaying = None;
            return Ok(changed);
        };
        // A file changed on disk is opened again first, and laid out once it is: some backends read
        // their file again for a layout and some don't, and the reader gets the new file either way.
        // Once for each layout asked for: a file still being written has changed again by then.
        if self.reloading.is_some() {
            return Ok(changed);
        }
        if let Some((Disk::Changed, _, now)) = self.on_disk_now()
            && self.unreloaded.as_ref() != Some(&now)
            && !self.relayout.has_reread(values, room)
        {
            self.reload(opener);
            // Not if there was nothing to read after all: it is looked at again on the next pass.
            if self.reloading.is_some() {
                self.relayout.reread(values, room);
            }
            return Ok(true);
        }
        let Some(job) = self.level.source.relayout(values, room) else {
            self.level.nav.message = Some("it can't be laid out again".into());
            self.put_back(laid, laid_room);
            self.level.nav.relaying = None;
            return Ok(true);
        };
        self.relayout.start(values, room, self.openers.run(job));
        self.level.nav.relaying = Some(saying(values));
        Ok(true)
    }

    /// Follow the window: the room its pages area makes now, the same cells `draw` lays its grid out in
    /// ([`super::area`]), becomes the room a document is laid out for once it has differed from that and
    /// held still for [`relayout::HOLD`] (its columns and rows, or its cell where the tty reports pixels;
    /// a cell asked or told once holds for the run). Until then the old pages are fitted to the new window
    /// as any page is. Whether the room changed, for [`Pager::relayout`] to act on.
    fn watch_room(&mut self) -> bool {
        let size = self.tty.size().unwrap_or(FALLBACK_SIZE);
        let now = super::room(super::area(size, self.cell, self.output));
        match self.hold.seen(now, &self.room, Instant::now()) {
            Some(room) => {
                self.room = room;
                true
            }
            None => false,
        }
    }

    /// The level's bounds ([`Nav::bounds`]) asked of its source again when the values or the room have
    /// changed since they were, or the level is another: where a setting's values sit depends on both
    /// (the width's on the font size), and the keys step by them before any layout lands. What the
    /// status line says of the layout follows, as a number past the most is said with what it is laid
    /// out at.
    fn refresh_bounds(&mut self) {
        let (values, room) = (self.settings.values.get(), self.room_for());
        if self.bounds_for.is_some_and(|(level, asked, asked_in)| level == self.level.id && asked == values && asked_in.same(&room)) {
            return;
        }
        self.bounds_for = Some((self.level.id, values, room));
        let (source, nav) = (&*self.level.source, &mut self.level.nav);
        nav.bounds = bounds_in(&self.settings, source, &nav.has, room, values);
        if !nav.list {
            nav.laid = laid_at(&self.settings, source, &nav.has, &nav.bounds);
        }
    }

    /// The shared values of the relayout settings back to `laid`, and the count to a row back to
    /// `laid_room`'s, what the document on screen is laid out at: a key that changed both is one change.
    fn put_back(&mut self, laid: Values, laid_room: Option<Room>) {
        let values = relayout::put_back(&self.settings.declared, &self.level.nav.has, self.settings.values.get(), laid);
        self.settings.values.set(values);
        self.settings.put_back(&self.level.nav.has);
        if let Some(room) = laid_room {
            self.level.nav.put_back_columns(room.per_row);
        }
    }

    /// The room the document on screen is laid out for: the window's ([`Pager::room`]), in as many
    /// columns as the reader asked for, as far as that room takes them ([`Nav::columns_in`]).
    fn room_for(&self) -> Room {
        Room { per_row: self.level.nav.columns_in(&self.room), ..self.room }
    }

    /// How the file on screen stands on disk now against what was read of it ([`standing`]): the
    /// same, changed or gone; the path to open it again by, as it was opened, so that a link named
    /// for another format than its file's goes to the same backend; and where that path leads now.
    /// A link given a new target is changed: `r` opens the file it leads to. `None` for what has no
    /// file of its own (a list, a pipe, an archive's file).
    fn on_disk_now(&self) -> Option<(Disk, PathBuf, LeadsTo)> {
        let Ok(on_disk) = &self.level.on_disk else { return None };
        if self.level.nav.list {
            return None;
        }
        let (disk, now) = standing(on_disk);
        Some((disk, on_disk.opened.clone(), now))
    }

    /// How the list on screen stands on disk now: changed when a directory it was read from or the
    /// file of a tile on screen changed since it was read ([`standing`], a link given a new target
    /// too), else gone when one of them is gone, else the same. Only the tiles on screen are looked
    /// at, never every file of the list; a folder's tile is not. `None` for a file's pages.
    fn list_on_disk_now(&self) -> Option<Disk> {
        let level = &self.level;
        if !level.nav.list {
            return None;
        }
        let directories = level.directories.iter().map(|(path, stamp)| match Stamp::of(path) {
            now if now == *stamp => Disk::Same,
            None => Disk::Gone,
            Some(_) => Disk::Changed,
        });
        let tiles =
            level.nav.on_screen().into_iter().flatten().filter_map(|tile| level.items.get(tile)?.on_disk()).map(|on_disk| standing(on_disk).0);
        let mut gone = false;
        for disk in directories.chain(tiles) {
            match disk {
                Disk::Same => {}
                Disk::Gone => gone = true,
                Disk::Changed => return Some(Disk::Changed),
            }
        }
        Some(if gone { Disk::Gone } else { Disk::Same })
    }

    /// Look at what is on screen on disk, every [`DISK_EVERY`]: the file of a file's pages, or a
    /// list's directories and the files of its tiles on screen. The status line warns once it has
    /// changed or gone since it was read. Whether the warning changed.
    fn watch_disk(&mut self, now: Instant) -> bool {
        if self.disk_seen.is_some_and(|seen| now.saturating_duration_since(seen) < DISK_EVERY) {
            return false;
        }
        self.disk_seen = Some(now);
        let disk = match self.list_on_disk_now() {
            Some(disk) => disk,
            None => self.on_disk_now().map_or(Disk::Same, |(disk, ..)| disk),
        };
        // Auto-reload says nothing of a change: it holds it until its writes pause, then reloads. One
        // whose reload failed is said, until its stamps move.
        let disk = match disk {
            Disk::Changed if self.settings.auto_reload.get() && !self.failed_before() => {
                if self.settle.is_none() && self.reloading.is_none() && self.reading.is_none() {
                    self.settle = Some(Settle { due: now + SETTLE, stamps: self.stamps_now() });
                }
                Disk::Same
            }
            disk => disk,
        };
        std::mem::replace(&mut self.level.nav.disk, disk) != disk
    }

    /// What the status line says of `disk`: with auto-reload on, nothing of a change, which it
    /// reloads.
    fn said(&self, disk: Disk) -> Disk {
        match disk {
            Disk::Changed if self.settings.auto_reload.get() => Disk::Same,
            disk => disk,
        }
    }

    /// The stamps of what is looked at on disk now: the file of a file's pages, or a list's
    /// directories and the files of its tiles on screen.
    fn stamps_now(&self) -> Vec<Option<Stamp>> {
        let level = &self.level;
        if !level.nav.list {
            return level.on_disk.as_ref().map(|on_disk| on_disk.now().1).into_iter().collect();
        }
        let tiles = level.nav.on_screen().into_iter().flatten().filter_map(|tile| level.items.get(tile)?.on_disk());
        level.directories.iter().map(|(path, _)| Stamp::of(path)).chain(tiles.map(|on_disk| on_disk.now().1)).collect()
    }

    /// What changed on disk since it was read, by path, with its stamp now: the file of a file's
    /// pages, or a list's directories and the files of its tiles, those on screen or, with `all`,
    /// every one.
    fn changes(&self, all: bool) -> Vec<(PathBuf, Option<Stamp>)> {
        let level = &self.level;
        let changed = |path: &Path, stamp: Option<Stamp>| {
            let now = Stamp::of(path);
            (now != stamp).then(|| (path.to_path_buf(), now))
        };
        // A file by where the path it was opened by leads now: a link given a new target, by that.
        let file = |on_disk: &OnDisk| match standing(on_disk) {
            (Disk::Same, _) => None,
            (_, (real, now)) => Some((real.unwrap_or_else(|| on_disk.path.clone()), now)),
        };
        if !level.nav.list {
            return level.on_disk.as_ref().ok().and_then(file).into_iter().collect();
        }
        let tiles: Vec<usize> = match all {
            true => (0..level.items.len()).collect(),
            false => level.nav.on_screen().into_iter().flatten().collect(),
        };
        let files = tiles.into_iter().filter_map(|tile| level.items.get(tile)?.on_disk()).filter_map(file);
        level.directories.iter().filter_map(|(path, stamp)| changed(path, *stamp)).chain(files).collect()
    }

    /// Whether every change on screen now is one that auto-reload failed to reload, as it is
    /// still: it isn't tried again by itself until one of them moves, or another changes.
    fn failed_before(&self) -> bool {
        let Some(failed) = &self.auto_failed else { return false };
        let now = self.changes(false);
        !now.is_empty() && now.iter().all(|change| failed.contains(change))
    }

    /// Whether the reader is in the middle of something that takes their keys: the keys on screen, the
    /// links' labels, a number, a search or a filter being typed.
    fn occupied(&self) -> bool {
        let nav = &self.level.nav;
        let typing = nav.search.as_ref().is_some_and(Search::typing) || nav.filter.as_ref().is_some_and(|filter| filter.typing);
        nav.help || nav.hints.is_some() || !nav.typed.is_empty() || typing
    }

    /// Whether a reload would get in the way of something: of what the reader is in the middle of
    /// ([`Pager::occupied`]), or of a file or a list being opened.
    fn busy(&self) -> bool {
        self.occupied() || self.reading.is_some() || self.going_into.is_some() || self.to_file.is_some() || self.reloading.is_some()
    }

    /// Auto-reload, once the change it holds is due: the stamps looked at again, and if they held
    /// still, what is on screen reloaded as `r` does it. If they moved, the wait starts over. While
    /// the reader is busy ([`Pager::busy`]), it waits too. Whether the screen changed.
    fn settle_on(&mut self, now: Instant, opener: &Opener<'_, '_>) -> bool {
        let Some(settle) = &self.settle else { return false };
        if now < settle.due {
            return false;
        }
        if !self.settings.auto_reload.get() {
            self.settle = None;
            return false;
        }
        let stamps = self.stamps_now();
        if self.busy() || stamps != settle.stamps {
            self.settle = Some(Settle { due: now + SETTLE, stamps });
            return false;
        }
        self.settle = None;
        let tried = self.changes(true);
        self.reload(opener);
        self.auto_reloading = self.reloading.is_some() || self.reading.is_some();
        self.auto_tried = if self.auto_reloading { tried } else { Vec::new() };
        true
    }

    /// Auto-reload's reload done: `reloaded` said if it worked, for [`RELOADED_FOR`]; if not, the
    /// stamps kept, so that it isn't tried again by itself until they move.
    fn auto_reloaded(&mut self, worked: bool) {
        if !std::mem::take(&mut self.auto_reloading) {
            return;
        }
        match worked {
            true => {
                self.auto_tried.clear();
                self.level.nav.message.get_or_insert_with(|| RELOADED.into());
                self.reloaded_until = Some(Instant::now() + RELOADED_FOR);
                self.auto_failed = None;
            }
            // What it tried, not what is there now: a change since was never tried.
            false => self.auto_failed = Some(std::mem::take(&mut self.auto_tried)),
        }
    }

    /// `reloaded` goes from the status line once its time is up, if it is still what the line
    /// says. Whether it went.
    fn reloaded_on(&mut self, now: Instant) -> bool {
        if self.reloaded_until.is_none_or(|until| now < until) {
            return false;
        }
        self.reloaded_until = None;
        let said = self.level.nav.message.as_deref() == Some(RELOADED);
        if said {
            self.level.nav.message = None;
        }
        said
    }

    /// `R`: auto-reload on or off, said on the status line. What is on screen is looked at again at
    /// once, for its warning or for its reload.
    fn toggle_auto_reload(&mut self) {
        let on = !self.settings.auto_reload.get();
        self.settings.auto_reload.set(on);
        self.settings.auto_turned.set(true);
        self.settle = None;
        self.auto_failed = None;
        self.disk_seen = None;
        self.level.nav.message = Some(if on { "auto-reload on" } else { "auto-reload off" }.into());
    }

    /// `r` in a file's pages: the file opened again, on the openers' threads, if it changed on disk
    /// since it was read ([`Opener::reload`]), laid out for the room it is shown in. Its pages show in
    /// place of these once it is open ([`Pager::reload_on`]); until then these stay, the status line
    /// saying `reloading…`. A file not changed, or gone from disk, which the status line already
    /// says, is only rendered again.
    fn reload(&mut self, opener: &Opener<'_, '_>) {
        if self.reloading.is_some() || self.reading.is_some() {
            return;
        }
        if let Some(disk) = self.list_on_disk_now() {
            self.level.nav.disk = self.said(disk);
            self.relist_from_disk(disk, opener);
            return;
        }
        let stands_in = !self.level.nav.list && self.level.source.stands_in().is_some();
        let Some((disk, path, stamp)) = self.on_disk_now() else {
            // A page in place of a file held in another, such as an archive's: opened again from
            // its holder, as `A` opens it ([`Pager::reopen`]).
            if stands_in {
                self.reopen(opener);
            }
            return;
        };
        self.level.nav.disk = self.said(disk);
        match disk {
            // A page in place of the file says to install a program, then `r`: it is opened again.
            Disk::Same if stands_in => self.reopen(opener),
            Disk::Same | Disk::Gone => {}
            Disk::Changed => {
                let Some(path) = path.to_str().map(str::to_owned) else {
                    self.level.nav.message = Some("not reloaded: its path isn't UTF-8".into());
                    return;
                };
                let (job, placed) = opener.reload(path, self.room_for());
                self.reload_by(job, stamp, Some(placed));
                self.level.nav.message = Some(RELOADING.into());
            }
        }
    }

    /// `A`: what the file on screen asks the reader to allow, or the tile `tile`'s, or else what a
    /// document's pictures were refused for ([`Opener::refused`]), allowed, and kept for the
    /// autosave file, unless it is for its file alone ([`Consent::once`]); [`Pager::allowed_on`] then
    /// makes again what asked for it. The status line says what was allowed, and
    /// that it holds for this file, or for this run only where nothing is saved. A consent for its
    /// file alone is allowed only once the file's card is on screen ([`Pager::seen`]): never on a
    /// tile, which shows less than the card, nor on a file whose card the last draw didn't place, as
    /// after `L` and `A` typed at once. The status line says to read the card first.
    fn allow(&mut self, tile: Option<usize>, opener: &Opener<'_, '_>) {
        let own = match tile {
            Some(at) => self.level.items.get(at).and_then(asking),
            None if !self.level.nav.list => self.level.source.consent(),
            None => None,
        };
        let unseen = tile.is_some() || self.seen != Some(self.level.id);
        if let Some(consent) = own.as_ref().filter(|consent| unseen && consent.once && !(consent.given)()) {
            let key = self.level.nav.keymap().first(Command::Open);
            let opens = match tile {
                Some(_) if key.is_empty() => ": open the file".to_owned(),
                Some(_) => format!(": press \"{key}\""),
                None => String::new(),
            };
            self.level.nav.message = Some(format!("read its card before you approve {}{opens}", printable(&consent.subject)));
            return;
        }
        // Given already, and what asked for it not opened again: it is, on the next pass.
        if let Some(consent) = own.as_ref().filter(|consent| (consent.given)()) {
            self.level.nav.message = Some(self.approved(consent));
            self.level.as_of = 0;
            // After a list being made again too, which would take the count it began with.
            if let Some(reading) = &mut self.reading {
                reading.as_of = 0;
            }
            return;
        }
        // A refusal only as the status line said it when `A` came, so that `A` allows what the
        // reader saw named; where none was, the first not yet allowed is said, for `A` again.
        let was = self.level.nav.was.take();
        // Its name too, as the line showed it, where it was cut.
        let named = |said: &String, consent: &Consent| {
            was.as_ref().is_some_and(|was| was.message == *said && was.shown.contains(printable(&consent.name).as_str()))
        };
        let prompted = self.prompt.as_ref().filter(|(said, consent)| named(said, consent)).map(|(_, consent)| consent.clone());
        let Some(consent) = own.or(prompted).filter(|consent| !(consent.given)()) else {
            match opener.refused().into_iter().find(|consent| !(consent.given)()) {
                Some(consent) => self.say_refused(consent),
                None => self.level.nav.message = Some(NOTHING_TO_ALLOW.into()),
            }
            return;
        };
        (consent.allow)();
        let mut allowed = self.settings.allowed.borrow_mut();
        if !consent.once && !allowed.iter().any(|(option, value)| *option == consent.option && *value == consent.value) {
            allowed.push((consent.option, consent.value.clone()));
        }
        drop(allowed);
        self.settings.approvals.set(self.settings.approvals.get().saturating_add(1));
        self.level.nav.message = Some(self.approved(&consent));
    }

    /// What the status line says once `consent` is given: for its file alone, or not saved.
    fn approved(&self, consent: &Consent) -> String {
        let name = printable(&consent.name);
        match self.settings.saves.get() {
            _ if consent.once => format!("{name} approved for this file"),
            true => format!("{name} approved"),
            false => format!("{name} approved, not saved"),
        }
    }

    /// What is on screen, where it was opened without something that the reader has allowed since
    /// ([`Source::allowed_since`]), opened again: the file, or the list's tiles. Asked on every pass,
    /// and not by the keys that may call for it: `A` on this page, or on another one that the reader
    /// came back from, whatever the way back. What is under way ends first, since it may have been
    /// read before the key: a reload, a layout, a list, a file waited for. Once for each approval
    /// ([`Level::as_of`]), so that what can't be opened again isn't tried on every pass. Whether the
    /// screen changed.
    fn allowed_on(&mut self, opener: &Opener<'_, '_>) -> Result<bool, String> {
        let approvals = self.settings.approvals.get();
        let waiting = self.reading.is_some() || self.going_into.is_some() || self.to_file.is_some() || self.reloading.is_some();
        if self.level.as_of == approvals || waiting || self.relayout.is_under_way() {
            return Ok(false);
        }
        if self.level.nav.list {
            // Asked first: a tile that opens between the two questions is looked at on the next pass.
            let opening = self.level.items.iter().any(opening);
            if self.level.items.iter().any(allowed_since) {
                // Read on now, before the list is drawn, so that one quickly made shows at once.
                return Ok(self.relist_allowed(opener) && self.read_on(opener)?);
            }
            if !opening {
                self.level.as_of = approvals;
            }
            return Ok(false);
        }
        let since = self.level.source.allowed_since();
        if since {
            self.reopen(opener);
            if self.reloading.is_some() {
                self.level.nav.message.get_or_insert_with(|| RELOADING.into());
                return Ok(true);
            }
        }
        self.level.as_of = approvals;
        Ok(since)
    }

    /// The list on screen made again as `r` makes it ([`Pager::relist_from_disk`]), the tiles that
    /// ask, or that may have opened without what is allowed now, opened anew, and the others kept.
    /// Whether it is being made.
    fn relist_allowed(&mut self, opener: &Opener<'_, '_>) -> bool {
        let Some(recipe) = self.level.recipe.clone() else { return false };
        let mut old = super::old(&self.level.items);
        old.retain(|_, item| asking(item).is_none() && !allowed_since(item) && !opening(item));
        self.relist_by(opener.make(recipe, old));
        true
    }

    /// `making`, the list on screen made again, begun: it takes this one's place once it is made
    /// ([`Pager::read_on`]).
    fn relist_by(&mut self, making: Making) {
        let as_of = self.settings.approvals.get();
        self.reading =
            Some(Reading { name: self.level.name.clone(), making, since: Instant::now(), relist: Some(self.level.id), as_of, held: false });
    }

    /// `job`, which opens the file on screen again, begun: what it opens takes this one's place
    /// ([`Pager::reload_on`]). Where a page stands in for the file and `job` fails, the page that says
    /// why does ([`Source::unopened`]).
    fn reload_by(&mut self, job: Job, target: LeadsTo, placed: Option<Placed>) {
        let job: Job = match self.level.source.unopened(self.room_for()) {
            Some(unopened) => Box::new(move || job().or_else(|why| unopened(&why))),
            None => job,
        };
        let as_of = self.settings.approvals.get();
        self.reloading = Some(Reloading { level: self.level.id, handle: self.openers.run(job), target, placed, as_of });
    }

    /// The file on screen opened again, changed on disk or not, as `r` opens one that changed; one
    /// with no file on disk of its own is not, and the status line says to open it again.
    fn reopen(&mut self, opener: &Opener<'_, '_>) {
        if self.reloading.is_some() || self.reading.is_some() {
            return;
        }
        let Some((_, path, stamp)) = self.on_disk_now() else {
            // A file held in another, opened again from it.
            if let Some(again) = self.level.source.consent().and_then(|consent| consent.again) {
                self.reload_by(opener.reopen(again, self.room_for()), (None, None), None);
                return;
            }
            // Or from the list's tile it was opened from: a document's block refused.
            if let Some(later) = &self.level.later {
                self.reload_by(later.again(self.room_for()), (None, None), None);
                return;
            }
            let said = self.level.nav.message.take().filter(|said| !said.is_empty());
            self.level.nav.message =
                Some(said.map_or_else(|| "open the file again to see it".to_owned(), |said| format!("{said}: open the file again to see it")));
            return;
        };
        let Some(path) = path.to_str().map(str::to_owned) else { return };
        let (job, placed) = opener.reload(path, self.room_for());
        self.reload_by(job, stamp, Some(placed));
    }

    /// What a document's pictures were refused for since the last look, said once each on the
    /// status line with the key that allows it. Whether the screen changed.
    fn refused_on(&mut self, opener: &Opener<'_, '_>) -> bool {
        let refused = opener.refused();
        let mut said = self.settings.refused.borrow_mut();
        let Some(consent) = refused.into_iter().find(|consent| !said.contains(&consent.name)) else {
            // Then what they couldn't run for want of a program, said once each as it is.
            let Some(why) = opener.not_run().into_iter().find(|why| !said.contains(why)) else { return false };
            said.push(why.clone());
            drop(said);
            self.level.nav.message = Some(why);
            return true;
        };
        said.push(consent.name.clone());
        drop(said);
        self.say_refused(consent);
        true
    }

    /// `consent`'s refusal said on the status line, with the key that allows it: what `A` allows
    /// once it is drawn there.
    fn say_refused(&mut self, consent: Consent) {
        self.level.nav.asks = true;
        let key = self.level.nav.keymap().first(Command::Allow);
        let allows = if key.is_empty() { String::new() } else { format!(": press \"{key}\" to allow {}", printable(&consent.subject)) };
        // Its name first, which a narrow status line keeps.
        let said = format!("{} not run{allows}", printable(&consent.name));
        self.level.nav.message = Some(said.clone());
        self.prompt = Some((said, consent));
    }

    /// `r` in a list: the list made again from its recipe ([`Opener::make`]) if a directory it was
    /// read from, or a tile's file on screen, changed on disk, through the path a container gone into
    /// takes ([`Pager::read_on`]), the old list's items kept where their files are as they were. Until
    /// it is made, these tiles stay, the status line saying `reloading…`. A list as it was, or gone
    /// from disk, is only rendered again.
    fn relist_from_disk(&mut self, disk: Disk, opener: &Opener<'_, '_>) {
        let Some(recipe) = self.level.recipe.clone().filter(|_| disk == Disk::Changed) else { return };
        self.relist_by(opener.make(recipe, super::old(&self.level.items)));
        self.level.nav.message = Some(RELOADING.into());
    }

    /// The files of the list on screen that did not open, or the one at `only` if it did not, to be
    /// opened again once their tiles are wanted ([`crate::source::Later::retry`]), changed on disk or
    /// not. The reader asks for it (`r`, Enter), never auto-reload: a tool that fails may write beside
    /// its file each time, which is a change that auto-reload would run it again for.
    fn retry(&mut self, only: Option<usize>) {
        let items = &self.level.items;
        let mut retried = false;
        for (_, item) in items.iter().enumerate().filter(|(at, _)| only.is_none_or(|only| only == *at)) {
            retried |= matches!(item, Item::Later { later, .. } if later.retry());
        }
        if retried {
            // Every tile of a file retried, since a path given twice may have two.
            let anew = |tile: usize| matches!(items.get(tile), Some(Item::Later { later, .. }) if later.peek().is_none());
            self.failed.retain(|(view, _)| view.level != self.level.id || !anew(view.page));
        }
    }

    /// Take the file opened again by `r` ([`Pager::reload`]), once it is: its pages in place of these,
    /// where the reader was ([`Pager::replace`]), the pages `--pages` picked kept as far as it still
    /// has them. One that failed keeps these, and says why. A relayout in this level's place passes
    /// the job on to it ([`Pager::replace_with`]); leaving the level forgets the job, which runs to its
    /// end for nobody. Whether the screen changed.
    fn reload_on(&mut self) -> Result<bool, String> {
        let Some(Reloading { level, handle, .. }) = &self.reloading else { return Ok(false) };
        if *level != self.level.id {
            self.reloading = None;
            self.auto_reloading = false;
            return Ok(false);
        }
        let Some(done) = handle.try_take() else { return Ok(false) };
        let Some(Reloading { target, placed, as_of, .. }) = self.reloading.take() else { return Ok(false) };
        if self.level.nav.message.as_deref() == Some(RELOADING) {
            self.level.nav.message = None;
        }
        match done {
            Ok(source) => {
                // The file the job opened, as it found it: a link given a new target leads to a new
                // file, watched from now on, its path and its stamp together.
                if let Some(place) = placed.as_ref().and_then(|placed| placed.get()) {
                    self.level.on_disk = place.clone();
                }
                let picked = self.level.nav.picked.then(|| self.level.nav.pages.clone());
                self.replace_with(source, picked)?;
                self.level.nav.disk = self.on_disk_now().map_or(Disk::Same, |(disk, ..)| disk);
                self.unreloaded = None;
                self.auto_reloaded(true);
            }
            Err(why) => {
                self.level.nav.message = Some(format!("not reloaded: {}", printable(&why)));
                self.unreloaded = Some(target);
                self.auto_reloaded(false);
            }
        }
        self.level.as_of = as_of;
        Ok(true)
    }

    /// `source`, the document on screen laid out again, in a level of its own in place of this one: at
    /// the page where the paragraph at the top of the screen now is, scrolled to it where a page scrolls
    /// ([`Source::anchor`]), or at the reader's page where the sources don't say; at the same zoom, gone
    /// into from a list if this one was, with its search ([`Search::relaid`]). This one goes as a level
    /// gone back from does ([`Pager::let_go`]).
    fn replace(&mut self, source: Box<dyn Source + Send>) -> Result<(), String> {
        self.replace_with(source, None)
    }

    /// [`Pager::replace`], showing `picked` of the new source's pages where `--pages` picked them: those
    /// it still has, in their order, or all of them if it has none of them. The reader stays at the
    /// same place in the pages picked, as no paragraph is found among them.
    fn replace_with(&mut self, source: Box<dyn Source + Send>, picked: Option<Vec<usize>>) -> Result<(), String> {
        let count = source.pages();
        let picked = picked.map(|pages| pages.into_iter().filter(|page| *page < count).collect::<Vec<_>>()).filter(|pages| !pages.is_empty());
        let place = if picked.is_some() { None } else { self.place_on_screen().and_then(|anchor| source.find(&anchor)) };
        let search = self.level.nav.take_search();
        // A list's tile opened whole is the file opened, not laid out again: labels asked for while
        // it opened are asked of it, for the same pages.
        let opened = self.level.source.tile();
        let labels = self.level.nav.hints.as_ref().filter(|hints| opened && hints.waiting()).map(|hints| hints.aim());
        let on_screen: Vec<usize> = self.level.nav.on_screen().into_iter().flatten().collect();
        let source: Box<dyn Source> = source;
        let mut pages = Pages::all(Rc::from(source), self.level.name.clone(), self.level.on_disk.clone());
        if let Some(picked) = picked {
            pages = Pages { pages: picked, picked: true, ..pages };
        }
        let shown = Shown::file(pages);
        let mut level = Level::new(self.levels, shown, self.level.nav.zoom, self.level.nav.nested, self.settings.clone(), self.room);
        self.levels = self.levels.wrapping_add(1);
        level.nav.in_list = self.level.nav.in_list;
        // The same file, opened again from where it was.
        level.later.clone_from(&self.level.later);
        level.as_of = self.level.as_of;
        let last = level.nav.pages.len().saturating_sub(1);
        match place {
            // Gone into from its end, and no key since: its last screen, at the bottom, whatever the
            // first layout's end was.
            _ if self.level.nav.from_end => {
                level.nav.at = last;
                level.nav.scroll = u16::MAX;
                level.nav.from_end = true;
            }
            Some((page, y)) => {
                level.nav.at = page.min(last);
                let height = level.source.size(page).map_or(0.0, |(_, h)| h);
                level.nav.scroll_to = (height > 0.0).then(|| y / height);
            }
            None => level.nav.at = self.level.nav.at.min(last),
        }
        // The keys' reminder stays as the tile left it: it shows until a key.
        level.nav.hint = opened && self.level.nav.hint;
        level.nav.help = self.level.nav.help;
        // A number being typed is the reader's, and not the layout's.
        level.nav.typed = std::mem::take(&mut self.level.nav.typed);
        // What the line said goes on, unless the file now asks for a key where it didn't: then what
        // that key does ([`Nav::allows`]).
        if level.source.consent().is_none() || self.level.source.consent().is_some() {
            level.nav.message.clone_from(&self.level.nav.message);
        }
        // The places to come back to are the file's, whatever its layout: each by its paragraph.
        level.nav.jumps = std::mem::take(&mut self.level.nav.jumps);
        // As deep in links as it was; and the place a link into it named, if it is still waited
        // for, is asked of the new layout.
        level.depth = self.level.depth;
        level.seeking = self.level.seeking.take();
        level.leaving = self.level.leaving.take();
        // What the status line was saying whole, it goes on saying: a layout is no file opened. A tile
        // opened whole is: what the file says on opening is said, unless a key had the line said else.
        let notice = level.nav.notice.take().filter(|_| opened);
        level.nav.notice = self.level.nav.notice.take().or(notice);
        level.nav.reason = level.nav.reason.take().or_else(|| self.level.nav.reason.take());
        if let Some(name) = &level.seeking {
            level.links = level.source.links();
            level.linked = true;
            if let Some(links) = &level.links {
                links.set_queue(vec![Ask::Name(name.clone())]);
            }
        }
        // The search goes on in the new layout, on its text, the old one's let go of with it.
        if let Some((search, follow)) = search {
            let texts = level.source.texts();
            let nav = &mut level.nav;
            nav.search = texts.map(|texts| search.relaid(texts, &nav.pages, nav.count, follow));
        }
        self.relayout.replaced();
        // A reload asked for the level this replaces is for the new one, the same file.
        if let Some(reloading) = &mut self.reloading
            && reloading.level == self.level.id
        {
            reloading.level = level.id;
        }
        let gone = std::mem::replace(&mut self.level, level);
        let id = gone.id;
        drop(gone);
        if let Some(aim) = labels {
            self.hints_on(aim, &on_screen);
        }
        self.let_go(id)
    }

    /// Where the reader is, as the source on screen knows it: the paragraph at the top of the screen, on
    /// the first page there, as far down it as the page is scrolled ([`place`]).
    fn place_on_screen(&self) -> Option<crate::source::Anchor> {
        let drawn = self.on_screen.first().copied().flatten().and_then(|view| Some((view, self.rows(&view)?)));
        let (page, y) = place(&self.level.nav, self.level.id, drawn, |page| self.level.source.size(page).map_or(0.0, |(_, h)| h))?;
        self.level.source.anchor(page, y)
    }

    /// `c`: copy page `page` of this level's source to the clipboard: the page, or in a list the
    /// chosen tile's picture (a folder has none). It renders on the level's pool beside the pages
    /// ([`clip::Copier`]).
    fn copy(&mut self, page: usize) -> Result<(), String> {
        let what = match self.level.items.get(page) {
            Some(Item::Container { name, .. }) => {
                self.level.nav.message = Some(format!("{name} is a folder: no picture to copy"));
                return Ok(());
            }
            // Its picture depends on its size, which waits for it to open.
            Some(Item::Later { name, later, .. }) => {
                let (name, later) = (name.clone(), later.clone());
                match later.outcome() {
                    Some(Ok(_)) => {
                        // Laid out with its true size first, as what is listed must be.
                        self.draw()?;
                        name
                    }
                    Some(Err(why)) => {
                        self.level.nav.message = Some(format!("{name}: {why}"));
                        return Ok(());
                    }
                    None => {
                        self.level.nav.message = Some(format!("{name} is still opening: try again in a moment"));
                        return Ok(());
                    }
                }
            }
            Some(item) => item.name().to_owned(),
            // A picture, or a document of one page: by its name.
            None if self.level.source.pages() == 1 => self.level.name.clone(),
            None => format!("page {}", page.saturating_add(1)),
        };
        self.tag = self.tag.wrapping_add(1);
        let (mut out, size) = (Vec::new(), page_size(&*self.level.source, page));
        self.level.nav.message = Some(self.copier.start(what, self.level.id, page, size, self.tag, Instant::now(), &mut out));
        self.requeue();
        self.write_copy(&out)
    }

    /// Carry a copy on, if one is under way: says whether the status line has news.
    fn copy_on(&mut self) -> Result<bool, String> {
        // Nothing goes through tmux while the pane is hidden: it would be thrown away.
        if self.hidden {
            return Ok(false);
        }
        let mut out = Vec::new();
        let said = self.copier.on(Instant::now(), &mut out);
        self.write_copy(&out)?;
        Ok(said.map(|said| self.level.nav.message = Some(said)).is_some())
    }

    /// The terminal's answer about its clipboard: says whether the status line has news.
    fn copied(&mut self, answer: Key) -> bool {
        self.copier.answer(answer).map(|said| self.level.nav.message = Some(said)).is_some()
    }

    /// `o`: open the file whose pages these are in the app the desktop opens it with, the reader
    /// on page `page`; in a list, tile `page`'s file, opened or not, broken or not, since the app
    /// may read it, or its folder in the file manager ([`launch::Launches`]). Not a file with no
    /// file of its own on disk, nor one whose real name doesn't say what it was shown as, nor an
    /// archive's folder.
    fn launch(&mut self, page: usize) {
        let now = Instant::now();
        let (name, on_disk) = match self.level.items.get(page) {
            None => (self.level.name.clone(), &self.level.on_disk),
            Some(Item::Container { name, container }) => {
                let name = format!("{}{name}", self.level.name);
                self.level.nav.message = Some(match container.on_disk() {
                    Ok(path) => self.launches.start(&name, &path, true, now),
                    Err(why) => format!("{name}: {why}"),
                });
                return;
            }
            Some(Item::File(Pages { name, on_disk, .. }) | Item::Later { name, on_disk, .. }) => (format!("{}{name}", self.level.name), on_disk),
        };
        let said = match on_disk {
            Err(why) => format!("{name}: {why}"),
            // Its real name, which may not be the one it was given by.
            Ok(OnDisk { path, named: Err(why), .. }) => format!("{}: {why}", path.file_name().unwrap_or(path.as_os_str()).to_string_lossy()),
            Ok(OnDisk { path, named: Ok(()), .. }) => self.launches.start(&name, path, false, now),
        };
        self.level.nav.message = Some(said);
    }

    /// `P`: the path of the file whose pages these are copied to the clipboard as text, as the
    /// reader named it; in a list, tile `page`'s, a file's, opened or not, a folder's or an
    /// archive's. A file or a folder in an archive is copied by the archive's path and its own in
    /// it ([`path::copied`]). What has no path on disk says so.
    fn copy_path(&mut self, page: usize) -> Result<(), String> {
        let (name, opened) = match self.level.items.get(page) {
            None => (self.level.name.clone(), path::opened_by(&self.level.on_disk).to_path_buf()),
            Some(Item::Container { name, container }) => (format!("{}{name}", self.level.name), PathBuf::from(container.path())),
            Some(Item::File(Pages { name, on_disk, .. }) | Item::Later { name, on_disk, .. }) => {
                (format!("{}{name}", self.level.name), path::opened_by(on_disk).to_path_buf())
            }
        };
        let copied = match path::copied(&opened) {
            Ok(copied) => copied,
            Err(why) => {
                self.level.nav.message = Some(format!("{name}: {why}"));
                return Ok(());
            }
        };
        let mut out = Vec::new();
        self.level.nav.message = Some(self.copier.start_text(cut(&copied, ADDRESS_SHOWN), copied, Command::CopyPath, Instant::now(), &mut out));
        self.write_copy(&out)
    }

    /// Carry the launches on: says whether the status line has news.
    fn launch_on(&mut self) -> bool {
        self.launches.on(Instant::now()).map(|said| self.level.nav.message = Some(said)).is_some()
    }

    /// Write what a copy put in `out`, if anything.
    fn write_copy(&mut self, out: &[u8]) -> Result<(), String> {
        if out.is_empty() {
            return Ok(());
        }
        self.wrote(0);
        self.tty.write_all(out)
    }

    /// Note a write, with `images` transmissions in it: inside tmux, ask a moment later whether
    /// it reached the terminal.
    fn wrote(&mut self, images: u64) {
        self.transmitted = self.transmitted.saturating_add(images);
        if self.watch.is_some() {
            self.tmux_check = Some(Instant::now() + TMUX_AFTER_WRITE);
        }
    }

    /// Inside tmux: ask tmux what became of what was written, and act on it. Says whether the
    /// screen needs a redraw.
    ///
    /// - The pane is hidden: tmux throws passthrough away, so nothing is sent until it shows, and
    ///   files waiting for the terminal are given up on (without giving files up).
    /// - A terminal showing it may lack images (it is new, attached again, or back after images
    ///   went out without it): everything is sent again.
    /// - tmux threw output away (`#{client_discarded}` rose): images went with it (tmux redraws
    ///   its text, but not what went through passthrough), so everything is sent again, up to
    ///   [`MAX_RESENDS`] times.
    /// - More than one terminal shows it: files are over, as the first terminal to read one
    ///   deletes it.
    fn ask_tmux(&mut self) -> bool {
        self.tmux_check = Some(Instant::now() + TMUX_EVERY);
        let (Some(watch), Some(report)) = (self.watch.as_mut(), tmux::report()) else { return false };
        let news = watch.update(&report, self.transmitted);
        if news.showing > 1 {
            self.files = None;
        }
        let was_hidden = std::mem::replace(&mut self.hidden, news.showing == 0);
        if self.hidden {
            if !was_hidden && let Some(files) = self.files.as_mut() {
                files.forget();
            }
            return false;
        }
        if news.discarded {
            if let Some(said) = self.copier.lost(self.level.nav.keymap()) {
                self.level.nav.message = Some(said);
            }
            if self.resends >= MAX_RESENDS {
                self.level.nav.message = Some("tmux is dropping images: the terminal can't keep up; r sends them again".into());
                return true;
            }
            self.resends = self.resends.saturating_add(1);
        }
        if news.discarded || news.missed {
            self.level.nav.rerender = true;
            return true;
        }
        false
    }

    /// The terminal says it no longer has image `id`, which it was asked to place: it dropped it
    /// to stay under its quota. Forget it, so it is sent again, and keep less in the terminal from
    /// now on, up to [`MAX_RESENDS`] times (`r` still sends). Says whether the screen needs a
    /// redraw: past that, only to say so once, since a redraw places the image again and draws
    /// the same answer.
    fn missing(&mut self, id: u32) -> bool {
        const DROPPING: &str = "the terminal is dropping images; r sends them again";
        // The image of the labels' letters: sent again, under another id, by the next draw; an
        // answer to each of its placements comes, and only the first finds it under this id.
        if let Some(labels) = self.labels.as_mut().filter(|labels| labels.sheet.as_ref().is_some_and(|(sheet, _)| *sheet == id)) {
            labels.sheet = None;
            labels.drawn = None;
            if self.resends >= MAX_RESENDS {
                self.level.nav.hints = None;
                self.level.nav.message = Some(DROPPING.into());
            }
            self.resends = self.resends.saturating_add(1);
            return true;
        }
        if !self.sent.iter().any(|s| s.id == id) {
            return false;
        }
        // A page of a level gone, still on screen until the next one's are placed: nobody asks for
        // it again.
        if self.sent.iter().any(|s| s.id == id && self.left.contains(&s.view.level)) {
            self.sent.retain(|s| s.id != id);
            self.placed.retain(|(placed, _)| *placed != id);
            return false;
        }
        if self.resends >= MAX_RESENDS {
            let said = self.level.nav.message.as_deref() == Some(DROPPING);
            self.level.nav.message = Some(DROPPING.into());
            return !said;
        }
        self.resends = self.resends.saturating_add(1);
        self.budget = (self.budget / 2).max(MIN_BUDGET);
        self.sent.retain(|s| s.id != id);
        self.placed.retain(|(placed, _)| *placed != id);
        true
    }

    /// Before the screen is put back: wait a moment for the answers to the last placements, and
    /// to the clipboard's question or write, so none of them reaches the command line.
    fn await_answers(&self) {
        let placed = self.placed_at.map(|at| at + ANSWER_WAIT);
        let Some(deadline) = placed.max(self.copier.due().map(|at| at + clip::ANSWER_WAIT)) else { return };
        while let Some(left) = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
            if self.tty.read_timeout(left).is_err() {
                break;
            }
        }
    }

    /// The keys, in place of the pages: the pages leave the screen, and come back with the next
    /// draw after it.
    fn help(&mut self, out: &mut Vec<u8>, size: WindowSize) {
        for row in 1..=size.rows {
            out.extend_from_slice(format!("\x1b[{row};1H\x1b[2K").as_bytes());
        }
        // Inside tmux, erasing their placeholder cells already took them away.
        if self.output == Output::Direct {
            for (id, placement) in &self.placed {
                kitty::hide(out, *id, *placement, self.output.wrap());
            }
        }
        self.placed.clear();
        self.on_glass.clear();
        self.spots.clear();
        let width = usize::from(size.cols).saturating_sub(2);
        // Above the status line, as many as fit.
        let rows = 1..size.rows.saturating_sub(1);
        let lines = keys_listed(&self.level.nav.help_rows(), width, rows.len());
        for (row, (line, idle)) in rows.zip(lines) {
            cursor(out, row, 2);
            let (on, off) = if idle { FAINT } else { ("", "") };
            out.extend_from_slice(format!("{on}{}{off}", cut(&line, width)).as_bytes());
        }
    }

    /// Put the pages on screen in place of the ones before, laid out as `grid` says: the rows of
    /// pages centred, each page centred in its place, and a short last row keeping the places on
    /// the left, unless it is the only row there is (fewer pages than the zoom puts in a row).
    /// Each place on screen has a placement of its own, so a page given twice shows twice.
    fn place(&mut self, out: &mut Vec<u8>, size: WindowSize, area_rows: u16, grid: Grid) {
        let wrap = self.output.wrap();
        // Drawn as text, or as tmux's placeholder cells, each row is written whole, below, only when
        // it changes, and erased only as what replaces it comes: tmux paints the terminal between
        // the reads of a long draw, and a screen erased first and filled after showed there as a
        // blank between two pages. Inside tmux a row is written over, and only the cells nothing
        // covers now are erased ([`over`]), so a page in the cells of the one before never blanks:
        // `ends` is where what is written on each row ends so far.
        let mut ends = vec![0u16; usize::from(size.rows)];
        let mut text_rows = match self.output {
            Output::Text(_) | Output::Tmux(_) => vec![Vec::new(); usize::from(size.rows)],
            Output::Direct => {
                // Erasing text never erases images (only clearing the whole screen does, by the
                // protocol): placements are what show and move them.
                for row in 1..=size.rows {
                    out.extend_from_slice(format!("\x1b[{row};1H\x1b[2K").as_bytes());
                }
                Vec::new()
            }
        };
        let per_row = grid.per_row.max(1);
        let (across, down) = (grid.cols.saturating_add(fit::GAP), grid.page_rows.saturating_add(grid.label).saturating_add(fit::ROW_GAP));
        let filled = u16::try_from(self.level.nav.pages.len()).map_or(per_row, |n| n.clamp(1, per_row));
        let width = across.saturating_mul(filled).saturating_sub(fit::GAP);
        // Centred on the rows that have pages: a document shorter than the screen sits in the
        // middle of it, not at the top.
        let last = self.on_screen.iter().rposition(Option::is_some).unwrap_or(0);
        let rows = u16::try_from(last / usize::from(per_row)).map_or(grid.rows, |r| r.saturating_add(1).min(grid.rows));
        let height = down.saturating_mul(rows).saturating_sub(fit::ROW_GAP);
        let (left, top) = (size.cols.saturating_sub(width) / 2, area_rows.saturating_sub(height) / 2);
        // Only a page as wide as the window scrolls; the draw keeps the others' scroll at 0.
        let scroll = self.level.nav.scroll;
        let mut placed = Vec::new();
        self.spots.clear();
        // The image each page on screen is, beside where it is ([`Pager::spots`]).
        let mut images = Vec::new();
        for ((slot, view), placement) in (0u16..).zip(&self.on_screen).zip(1u32..) {
            // Of a page sent twice, the one with the tint of now; before that one has come, the last sent.
            let key = view.map_or(0, |v| self.level.nav.tint(v.page).0.map_or(0, |tint| tint.key));
            let Some(s) = view.and_then(|v| shown(&self.sent, v, key)) else { continue };
            let visible = s.rows.min(area_rows);
            let left = left.saturating_add((slot % per_row).saturating_mul(across)).saturating_add(grid.cols.saturating_sub(s.cols) / 2);
            let top = top.saturating_add((slot / per_row).saturating_mul(down)).saturating_add(grid.page_rows.saturating_sub(visible) / 2);
            // Where the page is, for its links' labels: only one taller than the window is scrolled.
            if let Some(size) = self.level.source.size(s.view.page) {
                let scroll = if visible < s.rows { scroll } else { 0 };
                self.spots.push(hints::Shown { page: s.view.page, left, top, cols: s.cols, rows: visible, scroll, of: s.rows, size });
                images.push(s.id);
            }
            match self.output {
                Output::Direct => {
                    cursor(out, top, left);
                    let src = (visible < s.rows).then(|| source_rows(s, scroll, visible));
                    kitty::place(out, s.id, placement, s.cols, visible, src, wrap);
                    self.placed_at = Some(Instant::now());
                }
                Output::Tmux(colour) => {
                    for row in 0..visible {
                        let at = top.saturating_add(row);
                        if let (Some(line), Some(end)) = (text_rows.get_mut(usize::from(at)), ends.get_mut(usize::from(at))) {
                            over(line, end, at, left, s.cols);
                            // Within the placeholders' table: the layout keeps it so.
                            let _ = kitty::placeholder_row(line, s.id, colour, scroll.saturating_add(row), s.cols);
                        }
                    }
                }
                Output::Text(_) => {
                    for row in 0..visible {
                        let at = top.saturating_add(row);
                        let text = s.text.get(usize::from(scroll.saturating_add(row)));
                        if let (Some(line), Some(text)) = (text_rows.get_mut(usize::from(at)), text) {
                            cursor(line, at, left);
                            line.extend_from_slice(text);
                        }
                    }
                }
            }
            placed.push((s.id, placement));
        }
        // A tile's name under it, the chosen one's highlighted, whether its tile is there yet or not.
        let nav = &self.level.nav;
        let chosen = nav.pages.get(nav.at).copied();
        let labelled = if grid.label > 0 { self.on_screen.as_slice() } else { &[] };
        for (slot, view) in (0u16..).zip(labelled) {
            let Some((v, item)) = view.and_then(|v| Some((v, self.level.items.get(v.page)?))) else { continue };
            let row = top.saturating_add((slot / per_row).saturating_mul(down)).saturating_add(grid.page_rows);
            let col = left.saturating_add((slot % per_row).saturating_mul(across));
            let into = text_rows.get_mut(usize::from(row)).unwrap_or(&mut *out);
            match (self.output, ends.get_mut(usize::from(row))) {
                (Output::Tmux(_), Some(end)) => {
                    // The name is spaces to its place's width, but a character may take two cells
                    // or none: the place is erased first, as it is text and not a page.
                    over(into, end, row, col, grid.cols);
                    if grid.cols > 0 {
                        into.extend_from_slice(format!("\x1b[{}X", grid.cols).as_bytes());
                    }
                }
                _ => cursor(into, row, col),
            }
            // A tile that failed is an empty place, as one not rendered yet is: this tells them apart.
            let broken = self.failed.iter().any(|(failed, _)| *failed == v);
            let name = if broken { format!("! {}", item.name()) } else { item.name().to_owned() };
            let name = printable(&label(&name, grid.cols));
            let (on, off) = if chosen == Some(v.page) { ("\x1b[7m", "\x1b[0m") } else { ("", "") };
            into.extend_from_slice(format!("{on}{name}{off}").as_bytes());
        }
        // The links' labels, where pages are cells: written over the page's cells, at the end of
        // their row's line, so the row is written again when its labels change, and again as it
        // was once they go. Inside tmux the placeholder cell after a label names its row and column
        // outright: the bare cells of a row take theirs from the cell to their left, which is a
        // letter there.
        if self.output != Output::Direct && self.labels_fit() {
            let runs = self.level.nav.hints.as_ref().map_or_else(Vec::new, |hints| hints.runs(&self.spots));
            for run in runs {
                let Some(line) = text_rows.get_mut(usize::from(run.row)) else { continue };
                cursor(line, run.row, run.col);
                match self.output {
                    Output::Text(style) => cells::label(line, &run.letters, style.colours),
                    Output::Tmux(colour) => {
                        let colours = if colour == IdColor::Rgb { Colours::Rgb } else { Colours::Palette };
                        cells::label(line, &run.letters, colours);
                        let after = run.col.saturating_add(u16::try_from(run.letters.len()).unwrap_or(u16::MAX));
                        let within = |page: &&hints::Shown| {
                            let (right, bottom) = (page.left.saturating_add(page.cols), page.top.saturating_add(page.rows));
                            (page.left..right).contains(&after) && (page.top..bottom).contains(&run.row)
                        };
                        if let Some((page, id)) = self.spots.iter().zip(&images).find(|(page, _)| within(page)) {
                            let row = page.scroll.saturating_add(run.row.saturating_sub(page.top));
                            // Within the placeholders' table: the layout keeps it so.
                            let _ = kitty::placeholder_at(line, *id, colour, row, after.saturating_sub(page.left));
                        }
                    }
                    Output::Direct => {}
                }
            }
        }
        // The rows of text that aren't as they already are. Inside tmux, a page that leaves the
        // screen goes with its placeholder cells, erased here or written over.
        if matches!(self.output, Output::Text(_) | Output::Tmux(_)) {
            if let Output::Tmux(_) = self.output {
                // The rest of each row, past what is written on it, erased: a cell at the window's
                // edge is the last, and erasing from it would erase it.
                for ((row, line), end) in (0u16..).zip(&mut text_rows).zip(&ends) {
                    if *end < size.cols {
                        cursor(line, row, *end);
                        line.extend_from_slice(b"\x1b[K");
                    }
                }
            }
            for (row, line) in (0u16..).zip(&text_rows) {
                if self.on_glass.get(usize::from(row)) != Some(line) {
                    if let Output::Text(_) = self.output {
                        cursor(out, row, 0);
                        out.extend_from_slice(b"\x1b[2K");
                    }
                    out.extend_from_slice(line);
                }
            }
            self.on_glass = text_rows;
        }
        // The pages before leave the screen; their data stays in the terminal for later. Inside
        // tmux, the rows written above already did it.
        if self.output == Output::Direct {
            for (id, placement) in self.placed.iter().filter(|p| !placed.contains(p)) {
                kitty::hide(out, *id, *placement, wrap);
            }
        }
        // The pages on screen are the most recently used: the last to be dropped.
        for (id, _) in &placed {
            if let Some(p) = self.sent.iter().position(|s| s.id == *id) {
                let s = self.sent.remove(p);
                self.sent.push(s);
            }
        }
        // A page placed in place of itself as it was sent before, with another tint: that one goes
        // from the terminal now that this one shows. So does the old copy of a page that left the
        // screen with it.
        for gone in outdated(&mut self.sent, &placed) {
            delete(out, gone, self.output);
            self.replaced = true;
        }
        self.placed = placed;
    }

    /// The image rows `view` covers, once its layout is known.
    fn rows(&self, view: &View) -> Option<u16> {
        let sent = self.sent.iter().find(|s| s.view == *view).map(|s| s.rows);
        sent.or_else(|| self.wanted.iter().find(|w| w.view == *view).map(|w| w.layout.rows))
    }

    /// Take finished renders and send them to the terminal. Says whether one of the pages on
    /// screen arrived (the screen needs a redraw).
    fn receive(&mut self) -> Result<bool, String> {
        let wrap = self.output.wrap();
        let (mut any, mut on_screen) = (false, false);
        while let Some(page) = self.level.pool.try_recv() {
            if self.copier.wants(page.request.tag) {
                self.copier.rendered(page);
                any = true;
                continue;
            }
            // Otherwise a late result for a page no longer wanted.
            let Some(at) = self.wanted.iter().position(|w| w.tag == page.request.tag) else { continue };
            let wanted = self.wanted.remove(at);
            any = true;
            // Made for a size no longer true: a draw lays it out with the true one, on screen or not.
            if page.again {
                on_screen = true;
                continue;
            }
            let shown = self.on_screen.contains(&Some(wanted.view));
            on_screen |= shown;
            // A search's matches, tinted into the pixels before they are encoded or made into cells:
            // as they are now, not as they were when the page was asked for, nor at the last draw. A key
            // read in this pass may have moved the reader's match since, and then the page the terminal
            // holds may be the right one again: this one isn't sent.
            let (matches, _) = self.level.nav.tint(wanted.view.page);
            let tint = matches.as_ref().map_or(0, |tint| tint.key);
            if self.sent.iter().any(|s| s.view == wanted.view && s.tint == tint) {
                continue;
            }
            let id = self.new_id();
            let (width, height) = (page.width, page.height);
            let page = match (&matches, self.level.source.size(wanted.view.page)) {
                (Some(tint), Some((w, h))) if page.error.is_none() && w > 0.0 && h > 0.0 => {
                    let mut rgba = page.rgba.to_vec();
                    // Pixels to the page's unit, each way: what it was rendered at, rounding included.
                    search::tint(&mut rgba, width, height, (width as f32 / w, height as f32 / h), &tint.marks);
                    Frame { rgba: crate::source::Pixels::new(rgba), ..page }
                }
                _ => page,
            };
            match checked(&page).and_then(|warning| Ok((warning, self.payload(id, page, &wanted.layout)?))) {
                Ok((warning, Some(payload))) => {
                    let mut out = Vec::new();
                    let bytes = match &payload {
                        Payload::Text(text) => text_bytes(text),
                        Payload::Png(_) | Payload::File(_) => u64::from(width).saturating_mul(u64::from(height)).saturating_mul(4),
                    };
                    // The page as it was sent before, with another tint, goes now unless it is placed
                    // on screen, where it stays until this one is placed over it ([`Pager::place`]).
                    // One that only would be on screen (the keys are up in its place, or the screen
                    // before is, until this one's is ready) is seen by nobody: it goes too.
                    for gone in unseen(&mut self.sent, wanted.view, &self.placed) {
                        delete(&mut out, gone, self.output);
                    }
                    for gone in make_room(&mut self.sent, bytes, self.budget, self.kept, &self.on_screen) {
                        delete(&mut out, gone, self.output);
                        self.placed.retain(|(placed, _)| *placed != gone);
                    }
                    let (cols, rows) = (wanted.layout.cols, wanted.layout.rows);
                    let text = match payload {
                        Payload::Png(png) => {
                            kitty::transmit(&mut out, id, &png, wrap);
                            Vec::new()
                        }
                        Payload::File(path) => {
                            kitty::transmit_file(&mut out, id, &path, width, height, wrap);
                            Vec::new()
                        }
                        Payload::Text(text) => text,
                    };
                    if let Output::Tmux(_) = self.output {
                        kitty::place_virtual(&mut out, id, cols, rows, wrap);
                    }
                    self.wrote(1);
                    self.tty.write_all(&out)?;
                    self.sent.push(Sent { view: wanted.view, id, cols, rows, width, height, warning, text, tint });
                }
                // The files' thread kept the page: the next draw asks for it again.
                Ok((_, None)) => on_screen = true,
                Err(e) => self.fail(wanted.view, e),
            }
            // A page the reader waits for goes on screen before any more work ahead is encoded;
            // the other finished renders wait in the pool for the next round.
            if on_screen {
                break;
            }
        }
        if any {
            self.requeue();
        }
        Ok(on_screen)
    }

    /// `page`'s pixels ready to send as image `id`: in a temporary file when the terminal takes
    /// them, otherwise as a PNG; or as text, in the cells `layout` gives it. A file that can't be
    /// written ends the files, and says why. `None` when the files' thread stopped answering with
    /// the page.
    fn payload(&mut self, id: u32, page: Frame, layout: &Layout) -> Result<Option<Payload>, String> {
        if let Output::Text(style) = self.output {
            return cell_lines(&page, layout, style).map(|text| Some(Payload::Text(text)));
        }
        let now = Instant::now();
        let mut page = page;
        if let Some(files) = self.files.as_mut()
            && files.ready(now)
        {
            match files.write(id, page, now) {
                Written::File(path) => return Ok(Some(Payload::File(path))),
                Written::Failed(e, back) => {
                    self.level.nav.message = Some(format!("{e}; sending pages in the terminal stream instead"));
                    page = *back;
                }
                Written::Stalled => return Ok(None),
            }
        }
        png(&page, self.effort).map(|png| Some(Payload::Png(png)))
    }

    /// Forget the pages whose files the terminal never took, so they are sent again when wanted,
    /// and end the files if their thread stopped answering. Says whether there were any (the
    /// screen needs a redraw).
    fn lost_files(&mut self) -> Result<bool, String> {
        let Some(files) = self.files.as_mut() else { return Ok(false) };
        let lost = files.check(Instant::now());
        if files.stalled() {
            self.level.nav.message = Some("the temporary directory stopped answering; sending pages in the terminal stream instead".into());
            self.stalled_files = self.files.take();
        }
        if lost.is_empty() {
            return Ok(false);
        }
        // The terminal may have taken one after all, late: none is left behind in it.
        let mut out = Vec::new();
        for id in &lost {
            delete(&mut out, *id, self.output);
        }
        self.wrote(0);
        self.tty.write_all(&out)?;
        self.sent.retain(|s| !lost.contains(&s.id));
        self.placed.retain(|(id, _)| !lost.contains(id));
        Ok(true)
    }

    /// `view` failed, for `why`: not asked for again while it is remembered. As many failures are
    /// remembered as the pages a draw asks for (`kept`), the last ones: with fewer, a screen of pages
    /// that all fail would push each other out, and be asked for again on every draw.
    fn fail(&mut self, view: View, why: String) {
        while self.failed.len() >= self.kept.max(1) {
            self.failed.remove(0);
        }
        self.failed.push((view, why));
    }

    /// The next image id: one never used in this run until the ids wrap (after 65,280 of them in
    /// the palette, far more than the pages kept).
    fn new_id(&mut self) -> u32 {
        let id = self.output.ids().id(self.first_id.wrapping_add(self.next_id));
        self.next_id = self.next_id.wrapping_add(1);
        id
    }

    /// Tell the pool which renders are still wanted, most urgent first (a page being copied, then
    /// the pages): it keeps those and cancels the rest. A page goes with the settings' values (on
    /// the paper it is shown on), and is copied as it is shown: a list's tile as a tile.
    fn requeue(&self) {
        let (values, dark, tile) = (self.settings.values.get(), self.dark, !self.level.items.is_empty());
        let copy = self.copier.request(self.level.id).map(|copy| Request { values, dark, tile, ..copy });
        let pages = self.wanted.iter().map(|w| Request { tile, ..request(w.view.page, &w.layout, w.tag, values, dark) });
        self.level.pool.set_queue(copy.into_iter().chain(pages).collect());
    }
}

/// The place to anchor a relayout on: the first page on screen as `nav` has it now, and how far down
/// it, in points, by the page's height from `height_of`. The rows come from the last draw (`drawn`:
/// the first view it placed, and its rows), and count only when it drew this page of level `level`: a
/// key read in the same pass may have moved the reader since, and then the place is that page's top.
/// A message as the status line was drawn with it: the message, and what the line showed of it, cut
/// in its middle where it didn't fit ([`cut`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Said {
    message: String,
    shown: String,
}

fn place(nav: &Nav, level: u64, drawn: Option<(View, u16)>, height_of: impl Fn(usize) -> f32) -> Option<(usize, f32)> {
    let page = nav.pages.get(nav.first()).copied()?;
    let rows = drawn.filter(|(view, rows)| view.level == level && view.page == page && *rows > 0).map(|(_, rows)| rows);
    let y = rows.map_or(0.0, |rows| f32::from(nav.scroll.min(rows)) / f32::from(rows) * height_of(page));
    Some((page, y))
}

/// The page of `view` to place, of those in `sent`: the one sent with the tint `key`, the tint of
/// now; while there is none yet, the last sent, which stays on screen until that one comes.
fn shown(sent: &[Sent], view: View, key: u64) -> Option<&Sent> {
    sent.iter().rfind(|s| s.view == view && s.tint == key).or_else(|| sent.iter().rfind(|s| s.view == view))
}

/// Every copy of `view` in `sent`, taken out, and their ids: for a page about to be sent again that
/// can't be held beside itself.
fn superseded(sent: &mut Vec<Sent>, view: View) -> Vec<u32> {
    let gone: Vec<u32> = sent.iter().filter(|s| s.view == view).map(|s| s.id).collect();
    sent.retain(|s| s.view != view);
    gone
}

/// The copies of `view` in `sent` that aren't among those `placed` on screen, taken out, and their
/// ids: nobody sees them, so one sent again needn't wait to take their place.
fn unseen(sent: &mut Vec<Sent>, view: View, placed: &[(u32, u32)]) -> Vec<u32> {
    let gone: Vec<u32> = sent.iter().filter(|s| s.view == view && !placed.iter().any(|(id, _)| *id == s.id)).map(|s| s.id).collect();
    sent.retain(|s| !gone.contains(&s.id));
    gone
}

/// The bytes the copies of `view` in `sent` take that are `placed` on screen: what one sent again
/// is held beside until it is placed over them.
fn displayed(sent: &[Sent], view: View, placed: &[(u32, u32)]) -> u64 {
    let copies = sent.iter().filter(|s| s.view == view && placed.iter().any(|(id, _)| *id == s.id));
    copies.map(Sent::bytes).fold(0, u64::saturating_add)
}

/// Of every page `sent` holds more than once, the copies another takes the place of, taken out,
/// and their ids: all but the one `placed` on screen now, or with none placed, all but the last
/// sent.
fn outdated(sent: &mut Vec<Sent>, placed: &[(u32, u32)]) -> Vec<u32> {
    let is_placed = |s: &Sent| placed.iter().any(|(id, _)| *id == s.id);
    let mut gone = Vec::new();
    for (at, s) in sent.iter().enumerate() {
        let later = sent.get(at.saturating_add(1)..).unwrap_or_default();
        let another_placed = sent.iter().any(|other| other.view == s.view && other.id != s.id && is_placed(other));
        let outlived = another_placed || later.iter().any(|other| other.view == s.view);
        if !is_placed(s) && outlived {
            gone.push(s.id);
        }
    }
    sent.retain(|s| !gone.contains(&s.id));
    gone
}

/// What becomes of a page to be sent again with another tint while the terminal holds it as it
/// was, placed on screen, where the old copy stays until the new one is placed over it
/// ([ADR-0028](../../docs/adr/0028-matches-tinted-into-the-pages-pixels.md)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Replace {
    /// Sent, and held beside the old copy until it is placed.
    Beside,
    /// Not yet: beside the old copy and the rest of the screen it would pass the budget, and
    /// wouldn't once the copies on their way out have gone. The page stays as it is until then.
    Wait,
    /// Sent once the old copy has been deleted: no room beside it, and none to come. The page's
    /// place is empty until the new one arrives: a blank for a moment, rather than a page left
    /// with the wrong matches.
    Instead,
}

/// [`Replace`] for a page of `new` bytes whose copy placed on screen takes `old` (0: none is, and
/// it is sent as any page is), in a terminal that holds `held` bytes of the screen's pages, that
/// copy among them, of which `freeing` go as copies already asked for are placed, and that is to
/// hold `budget` at most.
fn replacing(old: u64, new: u64, held: u64, freeing: u64, budget: u64) -> Replace {
    let both = held.saturating_add(new);
    if old == 0 || both <= budget {
        Replace::Beside
    } else if freeing > 0 && both.saturating_sub(freeing) <= budget {
        Replace::Wait
    } else {
        Replace::Instead
    }
}

/// Room in the terminal for a page of `incoming` bytes: the least recently shown pages not
/// `on_screen` go while keeping them would make more than `most` pages, or more than `budget`
/// bytes. The ids of the ones that go.
fn make_room(sent: &mut Vec<Sent>, incoming: u64, budget: u64, most: usize, on_screen: &[Option<View>]) -> Vec<u32> {
    let mut gone = Vec::new();
    loop {
        let bytes = sent.iter().map(Sent::bytes).fold(incoming, u64::saturating_add);
        if sent.len() < most && bytes <= budget {
            break;
        }
        let Some(at) = sent.iter().position(|s| !on_screen.contains(&Some(s.view))) else { break };
        gone.push(sent.remove(at).id);
    }
    gone
}

/// The bytes of pixels a page `size` points large renders to at `scale` pixels per point.
fn pixel_bytes((w, h): (f32, f32), scale: f32) -> u64 {
    // Finite and clamped to the largest side a layout allows, so the cast is exact.
    let side = |points: f32| {
        let pixels = (points * scale).ceil();
        if pixels.is_finite() { pixels.clamp(0.0, fit::MAX_PIXELS) as u64 } else { 0 }
    };
    side(w).saturating_mul(side(h)).saturating_mul(4)
}

/// What the status line says about the pages on screen, the first page's first: why one failed,
/// or what was skipped on one.
fn note(on_screen: &[Option<View>], sent: &[Sent], failed: &[(View, String)]) -> Option<String> {
    on_screen.iter().flatten().find_map(|v| {
        let failure = failed.iter().find(|(f, _)| f == v).map(|(_, e)| e.clone());
        failure.or_else(|| sent.iter().find(|s| s.view == *v).and_then(|s| s.warning.clone()))
    })
}

/// Move the cursor to 0-based `row` and `col`.
fn cursor(out: &mut Vec<u8>, row: u16, col: u16) {
    out.extend_from_slice(format!("\x1b[{};{}H", u32::from(row) + 1, u32::from(col) + 1).as_bytes());
}

/// Inside tmux, the cursor to `start` on `row`, for something `width` cells wide, the cells between
/// where the row's last such thing ended (`end`) and `start` erased (ECH, which leaves the cursor
/// where it is), and `end` moved past it. What is written there next goes over what the cells
/// held, without erasing them first.
fn over(line: &mut Vec<u8>, end: &mut u16, row: u16, start: u16, width: u16) {
    if start > *end {
        cursor(line, row, *end);
        line.extend_from_slice(format!("\x1b[{}X", start - *end).as_bytes());
    }
    cursor(line, row, start);
    *end = (*end).max(start.saturating_add(width));
}

/// The pixels of `shown` that `visible` cell rows starting at row `scroll` cover.
fn source_rows(shown: &Sent, scroll: u16, visible: u16) -> Rect {
    let per_row = f64::from(shown.height) / f64::from(shown.rows.max(1));
    let height = f64::from(shown.height);
    // Finite, and clamped to the image's height, so the casts are exact.
    let y = (f64::from(scroll) * per_row).round().clamp(0.0, height);
    let h = (f64::from(visible) * per_row).round().clamp(0.0, height - y);
    Rect { x: 0, y: y as u32, w: shown.width, h: h as u32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A consent for its file alone is given only on a level whose file's card a draw put on screen
    /// whole: never on a list's tiles, nor on the tile of a file gone into before it is laid out
    /// again, nor with a page not yet placed or failed, nor under help.
    #[test]
    fn a_card_counts_as_seen_only_whole_and_on_screen() {
        let whole = Shows { ready: true, placed: true, help: false, list: false, tile: false };
        assert_eq!(seen(7, whole), Some(7));
        for (shows, what) in [
            (Shows { tile: true, ..whole }, "the tile of a file gone into"),
            (Shows { list: true, ..whole }, "a list's tiles"),
            (Shows { help: true, ..whole }, "help over it"),
            (Shows { placed: false, ..whole }, "a page failed or not placed"),
            (Shows { ready: false, ..whole }, "a page not ready"),
        ] {
            assert_eq!(seen(7, shows), None, "{what}");
        }
    }

    /// A reader at `at` in a `count`-page document, after a draw that showed `visible` of a
    /// page's `rows` rows, one page to the screen.
    fn reader(at: usize, count: usize, visible: u16, rows: u16) -> Nav {
        let mut nav = Nav::new((0..count).collect(), count, Zoom::Auto);
        nav.go(at);
        nav.shown(visible, rows);
        nav
    }

    /// The page on screen (the first, when two are).
    fn page(nav: &Nav) -> usize {
        nav.on_screen()[0].unwrap()
    }

    /// What the status line's first reminders say, as they were when they were written by hand: in a
    /// list, in a file's pages gone into from one, and in a file's pages.
    const LIST_KEYS: [&str; 2] = ["arrows move · ⏎ open · + - zoom · , . per row · q quit", "arrows move · ⏎ open · + - zoom · q quit"];
    const OPENED_KEYS: [&str; 2] = ["esc back · space b · n p · + - zoom · , . per row · q quit", "esc back · space b · n p · + - zoom · q quit"];
    const KEYS: [&str; 4] = [
        "space b j k · n p · g G · 12⏎ · + - zoom · , . per row · q quit",
        "space b j k · n p · g G · 12⏎ · + - zoom · q quit",
        "n p · + - zoom · q quit",
        "n p · q quit",
    ];
    /// And what `?` says of the zoom, in a file's pages and in a list, and of the columns.
    const ZOOM_SAID: &str = "zoom in, up to the window's width; out, to rows of pages";
    const TILES_ZOOM_SAID: &str = "bigger, fewer to a row; smaller, more to a row";
    const COLUMNS_SAID: &str = "one more column, or one fewer, down to one; 3. sets 3, 0. auto";

    /// A setting the tests declare, as a backend would: two named values, cycled by `D`.
    const SHADE: Setting = Setting {
        name: "shade",
        named: &[Named { name: "pale", says: "pale now" }, Named { name: "deep", says: "deep now" }],
        numbers: None,
        default: Value::Named("pale"),
        zero: Value::Named("pale"),
        auto: None,
        keys: Keys::Cycle('D'),
        option: crate::args::OptionSpec {
            name: "--shade",
            short: None,
            value: Some("pale|deep"),
            help: "",
            alias: None,
            shape: crate::args::Shape::Setting,
            config: crate::args::Settable::Yes,
        },
        help: "pale or deep",
        does: "go deep",
        effect: Effect::Redraw,
        sets_width: false,
    };

    /// `nav`, in a build that declares [`SHADE`], showing what has it if `has`.
    fn declaring(nav: Nav, has: bool) -> Nav {
        let settings = Rc::new(Settings::of(vec![&SHADE], vec![(SHADE.name, vec!["Ink", "Wash", "Dye"])], Values::default()));
        Nav { settings, has: if has { vec![SHADE.name] } else { Vec::new() }, ..nav }
    }

    /// The value `nav` has for [`SHADE`], if it was set.
    fn shade(nav: &Nav) -> Option<Value> {
        nav.settings.values.get().get(SHADE.name)
    }

    /// A message that has the whole status line has it for a second from when the pager first sees
    /// it, and no longer; a key gives what it says a second of its own; and with none shown there is
    /// nothing to wake for.
    #[test]
    fn a_message_on_the_whole_line_has_it_for_a_moment() {
        let (start, ms) = (Instant::now(), Duration::from_millis);
        let mut moment = Moment::default();
        assert!(!moment.over(None, start) && moment.due().is_none());
        assert!(!moment.over(Some(NOTICE), start));
        assert_eq!(moment.due(), Some(start + NOTICE));
        assert!(!moment.over(Some(NOTICE), start + ms(999)));
        assert!(moment.over(Some(NOTICE), start + ms(1000)) && moment.due().is_none(), "over, once");
        // Said again by a key half way through: a moment from then.
        assert!(!moment.over(Some(NOTICE), start + ms(2000)));
        moment.key();
        assert!(!moment.over(Some(NOTICE), start + ms(2500)));
        assert!(!moment.over(Some(NOTICE), start + ms(3100)), "not the first one's end");
        assert!(moment.over(Some(NOTICE), start + ms(3500)));
        // Taken back by a key that says nothing: no moment left under way.
        assert!(!moment.over(Some(NOTICE), start + ms(4000)));
        moment.key();
        assert!(!moment.over(None, start + ms(4100)) && moment.due().is_none());
        // A warning has the line for longer.
        assert!(!moment.over(Some(WARNING), start + ms(5000)));
        assert_eq!(moment.due(), Some(start + ms(5000) + WARNING));
    }

    /// Why a file went to its backend is a warning on the whole status line: black on yellow, the
    /// offer of contents after it as the rest of the line is, and for [`WARNING`]. Another notice,
    /// with the reason still known, is no warning.
    #[test]
    fn a_files_reason_is_a_warning_on_the_whole_line_for_longer() {
        const YELLOW: &str = "\x1b[0;1;30;43m";
        let painted = |nav: &Nav| String::from_utf8(nav.painted("t.dot", 80, false)).unwrap();
        let mut nav = reader(0, 12, 40, 40);
        let reason = "t.dot: Word, by its container and name, over Graphviz";
        nav.reason = Some(reason.to_owned());
        nav.notice = Some(format!("{reason} · Contents: T"));
        assert!(painted(&nav).starts_with(&format!("\x1b[7m {YELLOW}{reason}\x1b[0;7m · Contents: T ")), "{:?}", painted(&nav));
        assert_eq!(nav.notice_lasts(), Some(WARNING));
        nav.notice = Some("Contents: T".to_owned());
        assert!(!painted(&nav).contains(YELLOW));
        assert_eq!(nav.notice_lasts(), Some(NOTICE));
        nav.notice = None;
        assert!(!painted(&nav).contains(YELLOW) && nav.notice_lasts().is_none());
    }

    /// A setting's key, the viewer's taking none: on what has it, it goes to the next named value
    /// and says what that is, the pages made again; on what hasn't, it says the setting's message
    /// and changes nothing. A number typed before a setting without numbers is left as it is.
    #[test]
    fn a_settings_key_cycles_its_values_where_what_is_shown_has_it() {
        for nav in [reader(0, 12, 40, 40), list(9)] {
            let mut nav = declaring(nav, true);
            assert_eq!(press(&mut nav, &[Key::Char('D')]), Step::Continue);
            assert_eq!((shade(&nav), nav.message.clone(), nav.wants_rerender()), (Some(Value::Named("deep")), Some("deep now".to_owned()), true));
            press(&mut nav, &[Key::Char('D')]);
            assert_eq!((shade(&nav), nav.message.clone(), nav.wants_rerender()), (Some(Value::Named("pale")), Some("pale now".to_owned()), true));
        }
        let mut nav = declaring(reader(0, 12, 40, 40), false);
        press(&mut nav, &[Key::Char('D')]);
        let said = "this format doesn't go deep (Ink, Wash and others do)";
        assert_eq!((shade(&nav), nav.notice.clone(), nav.message.clone(), nav.wants_rerender()), (None, Some(said.to_owned()), None, false));
        // It has the whole status line, whatever the window: nothing of where the reader is beside
        // it, and in a narrow one as much of it as fits. The next key gives the line back.
        assert_eq!(nav.status("a.pdf", 80, false), format!(" {said:<79}"));
        let narrow = nav.status("a.pdf", 40, true);
        assert!(chars(&narrow) == 40 && narrow.starts_with(" this format") && narrow.contains('…') && !narrow.contains("page"), "{narrow:?}");
        press(&mut nav, &[Key::Char('j')]);
        assert!(nav.notice.is_none() && nav.message.is_none() && nav.status("a.pdf", 80, false).ends_with(" · ? help "));
        // What is said meanwhile from elsewhere waits behind it, and is there when it goes.
        press(&mut nav, &[Key::Char('D')]);
        nav.message = Some("a page's warning".to_owned());
        assert_eq!(nav.status("a.pdf", 80, false), format!(" {said:<79}"));
        nav.notice = None;
        assert!(nav.status("a.pdf", 80, false).contains(" a page's warning "));
        // In a list none of whose files has it, it is said of them.
        let mut tiles = declaring(list(9), false);
        press(&mut tiles, &[Key::Char('D')]);
        assert_eq!(tiles.notice.as_deref(), Some("these files don't go deep (Ink, Wash and others do)"));
        // A setting no format is said to have: said without one.
        let mut nav = Nav { settings: Rc::new(Settings::of(vec![&SHADE], Vec::new(), Values::default())), ..reader(0, 12, 40, 40) };
        press(&mut nav, &[Key::Char('D')]);
        assert_eq!((shade(&nav), nav.notice.clone(), nav.wants_rerender()), (None, Some(NOT_HERE.to_owned()), false));
        assert!(nav.help_lines().contains(&("D".into(), "pale or deep".into())), "its line in `?` as it is: {:?}", nav.help_lines());
        let mut nav = declaring(reader(0, 12, 40, 40), true);
        press(&mut nav, &[Key::Char('4'), Key::Char('D')]);
        assert_eq!((nav.typed.as_str(), shade(&nav)), ("", Some(Value::Named("deep"))), "the number goes with the key");
        // Shared: a level opened from this one, and this one gone back to, have the same.
        let other = Nav { has: vec![SHADE.name], settings: nav.settings.clone(), ..reader(0, 3, 40, 40) };
        assert_eq!(shade(&other), Some(Value::Named("deep")));
        // Without the setting declared, the key is nobody's.
        let mut nav = reader(0, 12, 40, 40);
        press(&mut nav, &[Key::Char('D')]);
        assert_eq!((nav.message.clone(), nav.wants_rerender()), (None, false));
    }

    /// A value changed in a file opened from a list, and the file left before the next draw (`D`
    /// then Backspace, read together): the list, drawn next, still makes its tiles again with the new value,
    /// rather than keeping those made with the old. Once.
    #[test]
    fn a_value_changed_in_a_level_left_before_the_draw_still_renders_again() {
        let mut list = declaring(list(9), true);
        let mut opened = Nav { nested: true, has: vec![SHADE.name], settings: list.settings.clone(), ..reader(0, 3, 40, 40) };
        assert_eq!(press(&mut opened, &[Key::Char('D'), Key::Backspace]), Step::Back);
        drop(opened);
        assert_eq!(shade(&list), Some(Value::Named("deep")));
        assert!(list.wants_rerender(), "the list's tiles were made on the old value");
        assert!(!list.wants_rerender(), "once");
    }

    /// A setting with numbers the tests declare: `window`, or 20 to 200 in steps of 4, by `[` and `]`;
    /// a relayout setting. Where `window` sits is the document's to say ([`declaring_both`]).
    const WIDTH: Setting = Setting {
        name: "width",
        named: &[Named { name: "window", says: "width window" }],
        numbers: Some(Numbers { least: 20, most: 200, step: 4, unit: "" }),
        default: Value::Named("window"),
        zero: Value::Named("window"),
        keys: Keys::Step('[', ']'),
        help: "narrower or wider",
        does: "widen",
        effect: Effect::Relayout,
        sets_width: true,
        ..SHADE
    };

    /// `nav` in a build that declares [`SHADE`] and [`WIDTH`], showing what has `has` of them: a
    /// document whose room sets `window` at 83 characters, with nothing under the setting's own most.
    fn declaring_both(nav: Nav, has: &[&'static str]) -> Nav {
        declaring_in(nav, has, Bounds { named_at: Some(83), most: None })
    }

    /// [`declaring_both`], the width's values sitting as `bounds` say.
    fn declaring_in(nav: Nav, has: &[&'static str], bounds: Bounds) -> Nav {
        let settings = Rc::new(Settings::of(vec![&SHADE, &WIDTH], vec![(WIDTH.name, vec!["Some"])], Values::default()));
        let bounds = if has.contains(&WIDTH.name) { vec![(WIDTH.name, bounds)] } else { Vec::new() };
        Nav { settings, has: has.to_vec(), bounds, ..nav }
    }

    /// The width `nav` has, and what the status line says.
    fn width(nav: &Nav) -> (Option<Value>, Option<&str>) {
        (nav.settings.values.get().get(WIDTH.name), nav.message.as_deref())
    }

    /// On a document laid out for its room, `,` and `.` are columns: the count reaches the layout
    /// ([`Nav::columns`]), `.` stops at one to a row, and the width is one to a row. Between a count and a
    /// typed width the last key wins: a count sets `width` back to `window`, a width key sets the count
    /// back to `auto` first and is pressed again once the bounds are asked again; `0.` and `0]` change
    /// only their own. In a list, with `--pages` and on a PDF, the count is the zoom alone.
    /// A number typed goes with the next command, whether or not it takes it: it never waits for a
    /// key further on, nor joins digits typed after it. The commands that take one still do, and a
    /// command run again keeps it for that run.
    #[test]
    fn a_number_typed_goes_with_the_next_command() {
        let pressed = |keys: &str| {
            let mut nav = declaring_both(reader(0, 30, 40, 40), &["shade", "width"]);
            nav.grid(1, 1, 8);
            for key in keys.chars() {
                if let Step::Again(command) = nav.key(Key::Char(key)) {
                    nav.run(command);
                }
            }
            nav
        };
        // `]` steps from `window` where it sits (83), whatever was typed before the key between.
        for keys in ["20D]", "20j]"] {
            let nav = pressed(keys);
            assert_eq!((width(&nav).0, nav.typed.as_str()), (Some(Value::Number(84)), ""), "{keys}");
        }
        // `0]` alone, after `D` took the `2` away: the window's width, as it was.
        assert_eq!(width(&pressed("2D0]")).0, None);
        // `n` with no search turns a screen, without the number, and `72` after it is 72, not 572.
        let next = pressed("5n72]");
        assert_eq!((next.at, width(&next).0), (1, Some(Value::Number(72))));
        // Taken where it has a use: a width, a count to a row, a page.
        assert_eq!(width(&pressed("72]")).0, Some(Value::Number(72)));
        assert_eq!(pressed("3.").zoom, Zoom::PerRow(3));
        assert_eq!(pressed("12g").at, 11);
        // Run again after the count goes back to `auto`: the number waits for that run alone.
        let columns = pressed("3.72]");
        assert_eq!((width(&columns).0, columns.zoom, columns.typed.as_str()), (Some(Value::Number(72)), Zoom::Auto, ""));
    }

    /// A width that gives way to a count is the reader's, as the last key wins: its default is asked,
    /// and holds once the count is laid out, so the save follows what is on screen. Quit before
    /// that, the width that held before is what held.
    #[test]
    fn a_width_that_gives_way_is_asked_at_its_default_and_held_once_laid_out() {
        let mut nav = declaring_both(reader(0, 20, 40, 40), &["width"]);
        nav.grid(1, 1, 8);
        for key in "72]".chars() {
            nav.key(Key::Char(key));
        }
        let has = nav.has.clone();
        nav.settings.laid(&has, nav.settings.values.get());
        assert_eq!(nav.settings.saved().settings, [("width", Value::Number(72))], "72, laid out");
        for key in "3.".chars() {
            nav.key(Key::Char(key));
        }
        assert_eq!(width(&nav).0, Some(Value::Named("window")), "given way");
        assert_eq!(nav.settings.set.borrow().asked, [("width", Value::Named("window"))]);
        assert_eq!(nav.settings.saved().settings, [("width", Value::Number(72))], "not laid out yet: 72 is what held");
        nav.settings.laid(&has, nav.settings.values.get());
        assert_eq!(nav.settings.saved().settings, [("width", Value::Named("window"))], "laid out at the count: the window's");
        // A count on a width already at its default records nothing.
        let mut fresh = declaring_both(reader(0, 20, 40, 40), &["width"]);
        fresh.grid(1, 1, 8);
        fresh.key(Key::Char(','));
        assert!(fresh.settings.set.borrow().asked.is_empty());
    }

    #[test]
    fn on_a_reflowed_document_a_count_is_columns_and_the_last_key_wins() {
        let chars = |text: &str| text.chars().map(Key::Char).collect::<Vec<_>>();
        // As the pager does: a command that asks to be run again is, the bounds asked again between.
        let press = |nav: &mut Nav, keys: &[Key]| {
            for key in keys {
                if let Step::Again(command) = nav.key(*key) {
                    nav.run(command);
                }
            }
        };
        let mut nav = declaring_both(reader(0, 20, 40, 40), &["width"]);
        nav.grid(1, 1, 8);
        assert_eq!((nav.reflows(), nav.columns()), (true, None), "auto: the document's to say");
        press(&mut nav, &chars("3."));
        assert_eq!((nav.zoom, nav.columns()), (Zoom::PerRow(3), Some(3)));
        press(&mut nav, &chars(","));
        assert_eq!(nav.columns(), Some(4));
        // `.` down to one, and no further: never the width.
        press(&mut nav, &chars("..."));
        assert_eq!((nav.zoom, nav.message.as_deref()), (Zoom::PerRow(1), None));
        press(&mut nav, &chars("."));
        assert_eq!((nav.zoom, nav.columns(), nav.message.as_deref()), (Zoom::PerRow(1), Some(1), Some("1 per row, the least")));
        // From `auto` showing one: the least already.
        let mut one = declaring_both(reader(0, 20, 40, 40), &["width"]);
        one.grid(1, 1, 8);
        press(&mut one, &chars("."));
        assert_eq!((one.zoom, one.message.as_deref()), (Zoom::Auto, Some("1 per row, the least")));
        // A count sets the width back to `window`; `0.` leaves it.
        press(&mut nav, &chars("72"));
        assert_eq!(nav.key(Key::Char(']')), Step::Again(Command::Setting(&WIDTH, Turn::Up)), "the count goes to auto first");
        assert_eq!((nav.zoom, nav.typed.as_str()), (Zoom::Auto, "72"), "the number waits for the key again");
        assert_eq!(nav.key(Key::Char(']')), Step::Continue);
        assert_eq!((width(&nav), nav.columns()), ((Some(Value::Number(72)), Some("width 72")), None));
        press(&mut nav, &chars("0."));
        assert_eq!(width(&nav).0, Some(Value::Number(72)), "0. changes only the count");
        press(&mut nav, &chars("3."));
        assert_eq!((width(&nav).0, nav.columns()), (Some(Value::Named("window")), Some(3)));
        press(&mut nav, &chars("72]"));
        press(&mut nav, &chars(","));
        assert_eq!((width(&nav).0, nav.zoom), (Some(Value::Named("window")), Zoom::PerRow(2)), "`,` from auto showing one");
        // `[` steps from `window` as it sits at auto, once the count is back there.
        assert_eq!(nav.key(Key::Char('[')), Step::Again(Command::Setting(&WIDTH, Turn::Down)));
        assert_eq!(nav.zoom, Zoom::Auto);
        nav.key(Key::Char('['));
        // `0]` changes only the width.
        press(&mut nav, &chars("3."));
        nav.key(Key::Char('0'));
        assert_eq!(nav.key(Key::Char(']')), Step::Continue);
        assert_eq!((nav.columns(), width(&nav).0), (Some(3), Some(Value::Named("window"))));
        // Before any draw, a level made at a count (a relayout's, or the first) is laid out in that many.
        let fresh = declaring_both(Nav::new((0..20).collect(), 20, Zoom::PerRow(3)), &["width"]);
        assert_eq!((fresh.per_row, fresh.columns()), (3, Some(3)));
        // The room says how many it takes: a window that takes two lays out two, whatever was drawn.
        let room = Room { cols: 26, rows: 23, cell_w: 10.0, cell_h: 20.0, gap: 2, per_row: None };
        assert_eq!((fresh.columns_in(&room), fresh.columns_in(&Room { cols: 100, ..room })), (Some(2), Some(3)));
        // A layout that failed puts the count back to what the document is laid out in.
        nav.put_back_columns(None);
        assert_eq!((nav.zoom, nav.columns()), (Zoom::Auto, None));
        nav.put_back_columns(Some(2));
        assert_eq!(nav.zoom, Zoom::PerRow(2));
        // Elsewhere the count is the zoom alone: in a list, with `--pages`, on what has no relayout setting.
        for mut other in [
            declaring_both(Nav { list: true, ..reader(0, 20, 40, 40) }, &["width"]),
            Nav { picked: true, ..declaring_both(reader(0, 20, 40, 40), &["width"]) },
            declaring_both(reader(0, 20, 40, 40), &["shade"]),
        ] {
            press(&mut other, &chars("3."));
            assert_eq!((other.zoom, other.columns(), other.reflows()), (Zoom::PerRow(3), None, false));
            press(&mut other, &chars("72]"));
            assert_eq!(other.zoom, Zoom::PerRow(3), "a width key leaves the zoom");
        }
        assert!(nav.help_lines().contains(&(", .  3.".to_owned(), COLUMNS_SAID.to_owned())), "`?` says columns");
        let mut picked = Nav { picked: true, ..declaring_both(reader(0, 20, 40, 40), &["width"]) };
        assert!(!picked.help_lines().iter().any(|(_, what)| *what == COLUMNS_SAID), "with --pages, the zoom's");
        picked.grid(1, 1, 8);
        press(&mut picked, &chars("."));
        assert_eq!(picked.zoom, Zoom::Width, "with --pages, the width");
    }

    /// `Step` keys go to the next multiple of the step down or up, through the named value set among
    /// them where it sits; at the least or the most the value stays and the line says so. A relayout
    /// setting's change asks for no redraw.
    #[test]
    fn step_keys_go_to_the_next_multiple_and_stay_at_the_ends() {
        let mut nav = declaring_both(reader(0, 12, 40, 40), &["width"]);
        press(&mut nav, &[Key::Char(']')]);
        assert_eq!(width(&nav), (Some(Value::Number(84)), Some("width 84")), "from window, set at 83, up is 84");
        assert!(!nav.wants_rerender(), "laid out again, not drawn again");
        press(&mut nav, &[Key::Char('[')]);
        assert_eq!(width(&nav), (Some(Value::Named("window")), Some("width window")), "and back down to it");
        press(&mut nav, &[Key::Char('[')]);
        assert_eq!(width(&nav), (Some(Value::Number(80)), Some("width 80")), "from window, down is 80");
        press(&mut nav, &[Key::Char(']')]);
        assert_eq!(width(&nav).0, Some(Value::Named("window")), "and back up to it");
        press(&mut nav, &[Key::Char('2'), Key::Char('0'), Key::Char(']'), Key::Char('['), Key::Char('[')]);
        assert_eq!(width(&nav), (Some(Value::Number(20)), Some("width 20, the least")));
        press(&mut nav, &[Key::Char('7'), Key::Char('3'), Key::Char(']')]);
        assert_eq!(width(&nav), (Some(Value::Number(73)), Some("width 73")));
        press(&mut nav, &[Key::Char(']')]);
        assert_eq!(width(&nav), (Some(Value::Number(76)), Some("width 76")), "73 up: the next multiple of 4");
        press(&mut nav, &[Key::Char('7'), Key::Char('3'), Key::Char(']'), Key::Char('[')]);
        assert_eq!(width(&nav), (Some(Value::Number(72)), Some("width 72")), "73 down");
        press(&mut nav, &[Key::Char('[')]);
        assert_eq!(width(&nav).0, Some(Value::Number(68)), "from a multiple, the one before");
        press(&mut nav, &[Key::Char('8'), Key::Char('3'), Key::Char(']'), Key::Char(']')]);
        assert_eq!(width(&nav).0, Some(Value::Named("window")), "83 typed: the number comes before the value set at it");
        press(&mut nav, &[Key::Char('8'), Key::Char('3'), Key::Char(']'), Key::Char('[')]);
        assert_eq!(width(&nav).0, Some(Value::Number(80)));
        press(&mut nav, &[Key::Char('1'), Key::Char('9'), Key::Char('8'), Key::Char(']')]);
        press(&mut nav, &[Key::Char(']')]);
        assert_eq!(width(&nav), (Some(Value::Number(200)), Some("width 200")), "198 up: the most, not past it");
        press(&mut nav, &[Key::Char(']')]);
        assert_eq!(width(&nav), (Some(Value::Number(200)), Some("width 200, the most")));
        assert!(!nav.wants_rerender());
    }

    /// Where a named value sits among the steps: after the number equal to it, in the order declared;
    /// one set at no number steps to the least going up and the most going down; a value set past the
    /// ends stays, saying so.
    #[test]
    fn named_values_sit_among_the_steps_where_they_are_set() {
        let numbers = Numbers { least: 20, most: 200, step: 4, unit: "" };
        let named = |count: usize| -> Vec<Named> { ["a", "b", "c"][..count].iter().map(|name| Named { name, says: "" }).collect() };
        let step = |named: &[Named], at: Option<u32>, now: Value, up: bool| stepped(named, at, numbers, now, up);
        let (a, b, c) = (Value::Named("a"), Value::Named("b"), Value::Named("c"));
        let (n, up, down) = (Value::Number, true, false);
        // Set at a step, 84: 80, 84, a, 88.
        let one = named(1);
        assert_eq!(
            (step(&one, Some(84), n(84), up), step(&one, Some(84), a, up), step(&one, Some(84), a, down), step(&one, Some(84), n(88), down)),
            (Some(a), Some(n(88)), Some(n(84)), Some(a))
        );
        assert_eq!(
            (step(&one, Some(84), n(80), up), step(&one, Some(84), n(85), up), step(&one, Some(84), n(85), down)),
            (Some(n(84)), Some(n(88)), Some(a))
        );
        // Between steps, 83: 80, a, 84.
        assert_eq!(
            (step(&one, Some(83), n(80), up), step(&one, Some(83), a, up), step(&one, Some(83), n(84), down)),
            (Some(a), Some(n(84)), Some(a))
        );
        assert_eq!(step(&one, Some(83), a, down), Some(n(80)));
        // Three at one number, in their order; set nowhere, the ends.
        let three = named(3);
        assert_eq!(
            (step(&three, Some(100), n(100), up), step(&three, Some(100), a, up), step(&three, Some(100), c, up), step(&three, Some(100), b, down)),
            (Some(a), Some(b), Some(n(104)), Some(a))
        );
        assert_eq!(
            (step(&three, Some(100), a, down), step(&three, None, c, up), step(&three, None, c, down)),
            (Some(n(100)), Some(n(20)), Some(n(200)))
        );
        // At the ends: past the most, nothing more; under the least, nothing less.
        assert_eq!(
            (step(&one, Some(200), n(200), up), step(&one, Some(200), a, up), step(&one, Some(200), n(196), up)),
            (Some(a), None, Some(n(200)))
        );
        assert_eq!(
            (step(&one, Some(20), a, down), step(&one, Some(20), n(20), down), step(&one, Some(20), n(24), down)),
            (Some(n(20)), None, Some(a))
        );
        let setting = Setting { named: &[Named { name: "top", says: "at the top" }], ..WIDTH };
        let at = |at| Some(Bounds { named_at: Some(at), most: None });
        assert_eq!(turned(&setting, at(200), Value::Named("top"), Turn::Up, None), (Value::Named("top"), "at the top, the most".into()));
        assert_eq!(turned(&setting, at(200), Value::Number(200), Turn::Up, None), (Value::Named("top"), "at the top".into()));
        assert_eq!(turned(&setting, None, Value::Named("top"), Turn::Up, None), (Value::Number(20), "width 20".into()), "set nowhere");
    }

    /// The room bounds the steps: the most a width is laid out at there is the last step (`window`
    /// after it, where it sits there), and `]` from it says so, `the most here`. A number past it,
    /// typed, is kept and said with what it is laid out at, `width 120 (window)`; `[` from it goes to
    /// the last step under it. `0]` and `0[` go where the setting says a count of 0 goes.
    #[test]
    fn the_room_bounds_the_steps_and_a_number_past_its_most_is_kept() {
        // A window 100 columns wide: 96 characters a line, `window` set at 96.
        let bounds = Bounds { named_at: Some(96), most: Some(96) };
        let mut nav = declaring_in(reader(0, 12, 40, 40), &["width"], bounds);
        press(&mut nav, &[Key::Char('9'), Key::Char('2'), Key::Char(']'), Key::Char(']')]);
        assert_eq!(width(&nav), (Some(Value::Number(96)), Some("width 96")));
        press(&mut nav, &[Key::Char(']')]);
        assert_eq!(width(&nav), (Some(Value::Named("window")), Some("width window")), "set at the most, after it");
        press(&mut nav, &[Key::Char(']')]);
        assert_eq!(width(&nav), (Some(Value::Named("window")), Some("width window, the most here")));
        press(&mut nav, &[Key::Char('['), Key::Char('[')]);
        assert_eq!(width(&nav), (Some(Value::Number(92)), Some("width 92")));
        // Typed past the most here: kept, laid out at the window's.
        press(&mut nav, &[Key::Char('1'), Key::Char('2'), Key::Char('0'), Key::Char(']')]);
        assert_eq!(width(&nav), (Some(Value::Number(120)), Some("width 120 (window)")));
        press(&mut nav, &[Key::Char(']')]);
        assert_eq!(width(&nav), (Some(Value::Number(120)), Some("width 120 (window), the most here")), "kept");
        press(&mut nav, &[Key::Char('[')]);
        assert_eq!(width(&nav), (Some(Value::Named("window")), Some("width window")), "the last step under it");
        press(&mut nav, &[Key::Char('3'), Key::Char('0'), Key::Char('0'), Key::Char(']')]);
        assert_eq!(width(&nav), (Some(Value::Number(200)), Some("width 200 (window), the most")), "the setting's own most still");
        // A book: `window` sits under the most, at the half page's characters.
        let mut book = declaring_in(reader(0, 12, 40, 40), &["width"], Bounds { named_at: Some(61), most: Some(128) });
        press(&mut book, &[Key::Char('6'), Key::Char('0'), Key::Char(']'), Key::Char(']')]);
        assert_eq!(width(&book), (Some(Value::Named("window")), Some("width window")));
        press(&mut book, &[Key::Char(']')]);
        assert_eq!(width(&book).0, Some(Value::Number(64)));
        press(&mut book, &[Key::Char('1'), Key::Char('2'), Key::Char('8'), Key::Char(']'), Key::Char(']')]);
        assert_eq!(width(&book), (Some(Value::Number(128)), Some("width 128, the most here")));
        // A count of 0: where the setting says.
        press(&mut book, &[Key::Char('0'), Key::Char(']')]);
        assert_eq!(width(&book), (Some(Value::Named("window")), Some("width window")));
        press(&mut book, &[Key::Char('4'), Key::Char('0'), Key::Char('['), Key::Char('0'), Key::Char('[')]);
        assert_eq!((width(&book).0, book.typed.as_str()), (Some(Value::Named("window")), ""));
        // A room wider than the setting's most, 302 columns at 50%: `window` sits at 296, past 200, the
        // setting's own most. The steps stop at 200, `window` after it; down from `window` is 200, never
        // a number the setting doesn't take.
        let mut vast = declaring_in(reader(0, 12, 40, 40), &["width"], Bounds { named_at: Some(296), most: Some(298) });
        press(&mut vast, &[Key::Char('[')]);
        assert_eq!(width(&vast), (Some(Value::Number(200)), Some("width 200")));
        press(&mut vast, &[Key::Char(']')]);
        assert_eq!(width(&vast), (Some(Value::Named("window")), Some("width window")));
        press(&mut vast, &[Key::Char(']')]);
        assert_eq!(width(&vast), (Some(Value::Named("window")), Some("width window, the most")));
        press(&mut vast, &[Key::Char('1'), Key::Char('9'), Key::Char('6'), Key::Char(']'), Key::Char(']')]);
        assert_eq!(width(&vast).0, Some(Value::Number(200)));
        // A tiny room, its most under the least: the least is the most here.
        let mut tiny = declaring_in(reader(0, 12, 40, 40), &["width"], Bounds { named_at: Some(20), most: Some(20) });
        press(&mut tiny, &[Key::Char('4'), Key::Char('0'), Key::Char(']'), Key::Char('[')]);
        assert_eq!(width(&tiny), (Some(Value::Named("window")), Some("width window")));
        press(&mut tiny, &[Key::Char('[')]);
        assert_eq!(width(&tiny), (Some(Value::Number(20)), Some("width 20")));
        press(&mut tiny, &[Key::Char('[')]);
        assert_eq!(width(&tiny), (Some(Value::Number(20)), Some("width 20, the least")));
        // Without a named value, a number past the most says the most.
        let bare = Setting { named: &[], ..WIDTH };
        assert_eq!(said_in(&bare, Value::Number(120), Some(bounds)), "width 120 (96)");
        assert_eq!(said_in(&WIDTH, Value::Number(96), Some(bounds)), "width 96");
        assert_eq!(said_in(&WIDTH, Value::Number(120), None), "width 120");
    }

    /// A relayout setting's keys change nothing in a list, or while `--pages` picks the pages, and say
    /// why; on a document they change the value without asking for a redraw, so `]` then Backspace, read
    /// together, leaves the list as it is, the value set for the next document gone into.
    #[test]
    fn a_relayout_key_is_refused_in_a_list_and_with_pages_and_asks_for_no_redraw() {
        let mut tiles = declaring_both(list(9), &["width"]);
        press(&mut tiles, &[Key::Char('7'), Key::Char('2'), Key::Char(']')]);
        assert_eq!((width(&tiles), tiles.typed.as_str()), ((None, Some(REFLOW_IN_LIST)), ""));
        assert!(!tiles.wants_rerender());
        let mut none_has_it = declaring_both(list(9), &[]);
        press(&mut none_has_it, &[Key::Char(']')]);
        assert_eq!(
            (width(&none_has_it).0, none_has_it.notice.as_deref()),
            (None, Some("these files don't widen (Some does)")),
            "the setting's own message first"
        );
        let mut picked = Nav { picked: true, ..declaring_both(reader(0, 12, 40, 40), &["width"]) };
        press(&mut picked, &[Key::Char(']')]);
        assert_eq!(width(&picked), (None, Some(REFLOW_WITH_PAGES)));
        assert!(!picked.wants_rerender());
        let mut opened = Nav { nested: true, settings: tiles.settings.clone(), ..declaring_both(reader(0, 3, 40, 40), &["width"]) };
        assert_eq!(press(&mut opened, &[Key::Char(']'), Key::Backspace]), Step::Back);
        assert_eq!(width(&opened).0, Some(Value::Number(84)));
        drop(opened);
        assert!(!tiles.wants_rerender(), "the list's tiles keep their layout");
        // A redraw setting still asks for one.
        let mut both = declaring_both(reader(0, 12, 40, 40), &["shade", "width"]);
        press(&mut both, &[Key::Char('D')]);
        assert!(both.wants_rerender());
    }

    /// A setting on the zoom keys the tests declare, as the documents' font size is: 50 to 400 in steps
    /// of 10, said with `%`; a relayout setting.
    const FONT: Setting = Setting {
        name: "font",
        named: &[],
        numbers: Some(Numbers { least: 50, most: 400, step: 10, unit: "%" }),
        default: Value::Number(100),
        zero: Value::Number(100),
        keys: Keys::Zoom,
        help: "larger or smaller text",
        does: "have a font size",
        effect: Effect::Relayout,
        ..SHADE
    };

    /// `nav` in a build that declares [`SHADE`], [`WIDTH`] and [`FONT`], showing what has `has` of them,
    /// the font's most in the room `most`.
    fn declaring_font(nav: Nav, has: &[&'static str], most: Option<u32>) -> Nav {
        let settings = Rc::new(Settings::of(vec![&SHADE, &WIDTH, &FONT], Vec::new(), Values::default()));
        let bounds = if has.contains(&FONT.name) { vec![(FONT.name, Bounds { named_at: None, most })] } else { Vec::new() };
        Nav { settings, has: has.to_vec(), bounds, ..nav }
    }

    /// The font `nav` has, and what the status line says.
    fn font(nav: &Nav) -> (Option<Value>, Option<&str>) {
        (nav.settings.values.get().get(FONT.name), nav.message.as_deref())
    }

    /// On a document that has a setting on the zoom keys, `+`, `=`, `-` and `_` step it, said with its
    /// unit, a count sets it (`0+` back to 100) and the room's most holds it (`the most here`); the zoom
    /// doesn't move. In a list, on what hasn't the setting and with `--pages`, they are the zoom.
    #[test]
    fn the_zoom_keys_are_a_documents_font_size_where_it_has_one_and_the_zoom_elsewhere() {
        let mut nav = declaring_font(reader(0, 12, 40, 40), &["font"], Some(170));
        press(&mut nav, &[Key::Char('+')]);
        assert_eq!((font(&nav), nav.zoom), ((Some(Value::Number(110)), Some("font 110%")), Zoom::Auto));
        assert!(!nav.wants_rerender(), "laid out again, not drawn again");
        press(&mut nav, &[Key::Char('='), Key::Char('_')]);
        assert_eq!(font(&nav), (Some(Value::Number(110)), Some("font 110%")));
        press(&mut nav, &[Key::Char('1'), Key::Char('5'), Key::Char('0'), Key::Char('+')]);
        assert_eq!(font(&nav), (Some(Value::Number(150)), Some("font 150%")));
        press(&mut nav, &[Key::Char('+'), Key::Char('+')]);
        assert_eq!(font(&nav), (Some(Value::Number(170)), Some("font 170%")));
        press(&mut nav, &[Key::Char('+')]);
        assert_eq!(font(&nav), (Some(Value::Number(170)), Some("font 170%, the most here")));
        press(&mut nav, &[Key::Char('3'), Key::Char('0'), Key::Char('0'), Key::Char('-')]);
        assert_eq!(font(&nav), (Some(Value::Number(300)), Some("font 300% (170%)")), "typed past the most here: kept");
        press(&mut nav, &[Key::Char('0'), Key::Char('+')]);
        assert_eq!(font(&nav), (Some(Value::Number(100)), Some("font 100%")));
        press(&mut nav, &[Key::Char('5'), Key::Char('+'), Key::Char('-')]);
        assert_eq!(font(&nav), (Some(Value::Number(50)), Some("font 50%, the least")));
        press(&mut nav, &[Key::Char('9'), Key::Char('0'), Key::Char('0'), Key::Char('+')]);
        assert_eq!(font(&nav).1, Some("font 400% (170%), the most"));
        assert_eq!(nav.zoom, Zoom::Auto, "the zoom never moved");
        // The hint and `?` say so: one `+ -` line, the font's, and no second line for it.
        nav.hint = true;
        nav.message = None;
        assert!(nav.status("a.md", 120, false).contains("+ - font ·"), "{:?}", nav.status("a.md", 120, false));
        let lines = nav.help_lines();
        let plus: Vec<&(String, String)> = lines.iter().filter(|(keys, _)| keys.starts_with("+ -")).collect();
        assert_eq!(plus.len(), 1, "{lines:?}");
        assert_eq!((plus[0].0.as_str(), plus[0].1.as_str()), ("+ -  150+", "larger or smaller text"));
        assert!(!lines.iter().any(|(_, what)| *what == ZOOM_SAID), "the zoom's line is gone");
        // Elsewhere, the zoom: a list, a document without the setting, pages picked by `--pages`.
        for mut nav in [declaring_font(list(9), &["font"], Some(170)), declaring_font(reader(4, 20, 40, 40), &["shade"], None)] {
            nav.grid(2, 1, 8);
            press(&mut nav, &[Key::Char('-')]);
            assert_eq!((font(&nav).0, nav.zoom), (None, Zoom::PerRow(3)));
            assert!(nav.help_lines().iter().any(|(keys, what)| keys == "+ -" && (*what == ZOOM_SAID || *what == TILES_ZOOM_SAID)));
            assert!(!nav.help_lines().iter().any(|(_, what)| *what == FONT.help), "no line for the font elsewhere: {:?}", nav.help_lines());
            nav.hint = true;
            nav.message = None;
            assert!(nav.status("a.pdf", 120, false).contains("+ - zoom ·"));
        }
        let mut picked = Nav { picked: true, ..declaring_font(reader(4, 20, 40, 40), &["font"], Some(170)) };
        picked.grid(2, 1, 8);
        press(&mut picked, &[Key::Char('+')]);
        assert_eq!((font(&picked).0, picked.zoom), (None, Zoom::PerRow(1)));
        // Said with its unit on the status line, when it isn't the default.
        let mut values = Values::default();
        assert!(values.set("font", Value::Number(120)));
        let nav = declaring_font(reader(0, 3, 40, 40), &["font"], Some(170));
        assert_eq!(laid_at(&nav.settings, &LaidAt(values), &nav.has, &nav.bounds), Some("font 120%".into()));
        let mut values = Values::default();
        assert!(values.set("font", Value::Number(100)));
        assert_eq!(laid_at(&nav.settings, &LaidAt(values), &nav.has, &nav.bounds), None, "the default");
        // The default past the most here, as wide margins or a narrow column make it: said, with what it is
        // laid out at.
        let narrow = declaring_font(reader(0, 3, 40, 40), &["font"], Some(80));
        assert_eq!(laid_at(&narrow.settings, &LaidAt(values), &narrow.has, &narrow.bounds), Some("font 100% (80%)".into()));
    }

    /// A source laid out at something, for the status line's sake.
    struct LaidAt(Values);

    impl Source for LaidAt {
        fn pages(&self) -> usize {
            1
        }
        fn size(&self, _page: usize) -> Option<(f32, f32)> {
            Some((1.0, 1.0))
        }
        fn natural(&self, _page: usize) -> bool {
            false
        }
        fn renderer(&self) -> Result<Box<dyn crate::source::Render + '_>, String> {
            Err("none".into())
        }
        fn pool(&self, _threads: usize) -> Box<dyn Pool> {
            Box::new(Idle)
        }
        fn laid_at(&self) -> (Values, Option<Room>) {
            (self.0, None)
        }
    }

    /// A pool that renders nothing.
    struct Idle;

    impl Pool for Idle {
        fn set_queue(&self, _requests: Vec<Request>) {}
        fn try_recv(&self) -> Option<Frame> {
            None
        }
    }

    /// A document laid out again at its values but for no room (a presentation's steps) zooms as any
    /// page: `.` from one to a row goes on to the window's width, its count is no layout's, and a
    /// count leaves its values alone.
    #[test]
    fn a_document_laid_out_for_no_room_zooms_as_any_page() {
        let chars = |text: &str| text.chars().map(Key::Char).collect::<Vec<_>>();
        let press = |nav: &mut Nav, keys: &[Key]| {
            for key in keys {
                if let Step::Again(command) = nav.key(*key) {
                    nav.run(command);
                }
            }
        };
        let mut nav = Nav { roomless: true, ..declaring_both(reader(0, 20, 40, 40), &["width"]) };
        nav.grid(1, 1, 8);
        assert_eq!((nav.reflows(), nav.columns()), (false, None));
        press(&mut nav, &chars("3."));
        assert_eq!((nav.zoom, nav.columns()), (Zoom::PerRow(3), None), "no layout's count");
        press(&mut nav, &chars("..."));
        assert_eq!((nav.zoom, nav.message.as_deref()), (Zoom::Width, None), "on to the width");
        assert!(!nav.help_lines().iter().any(|(_, what)| *what == COLUMNS_SAID), "the zoom's line, not the columns'");
    }

    /// A relayout setting without numbers, of a long name: what it says is a named value alone.
    const LONG_NAMED: Setting = Setting { name: "a-setting-of-a-long-name", effect: Effect::Relayout, ..SHADE };

    /// The right side of the status line is padded to the widest value a relayout setting says: a
    /// setting without numbers says a named value alone, never its name and a number.
    #[test]
    fn a_setting_without_numbers_pads_the_status_line_to_its_named_values() {
        let settings = Rc::new(Settings::of(vec![&LONG_NAMED], Vec::new(), Values::default()));
        let nav = Nav { settings, ..reader(0, 3, 40, 40) };
        assert_eq!(nav.laid_width(), chars("deep now") + 1);
    }

    /// A source that names some of its pages ([`Source::label`]): `None` where `names` has none.
    struct Labelled(Vec<Option<String>>);

    impl Source for Labelled {
        fn pages(&self) -> usize {
            self.0.len()
        }
        fn size(&self, _page: usize) -> Option<(f32, f32)> {
            Some((1.0, 1.0))
        }
        fn natural(&self, _page: usize) -> bool {
            false
        }
        fn renderer(&self) -> Result<Box<dyn crate::source::Render + '_>, String> {
            Err("none".into())
        }
        fn pool(&self, _threads: usize) -> Box<dyn Pool> {
            Box::new(Idle)
        }
        fn label(&self, page: usize) -> Option<String> {
            self.0.get(page).cloned().flatten()
        }
    }

    /// The status line says a page's name after its number, made printable and cut to 40 characters;
    /// none with two pages on screen; and the place is as wide on every page as on the page with the
    /// longest name, so the right side stays put.
    #[test]
    fn the_status_line_says_the_label_of_the_page_on_screen() {
        let long = format!("slide 7, \x1b[31m{}", "x".repeat(60));
        let named = Labelled(vec![Some("slide 1".into()), None, Some(long), Some("slide 3, step 2 of 3".into())]);
        let mut nav = Nav { labels: labels_of(&named), hint: false, ..reader(0, 4, 40, 40) };
        assert_eq!(nav.place().0, "page 1/4 · slide 1");
        let widest = nav.place().1;
        assert_eq!(widest, chars("page 4/4 · ") + MAX_LABEL, "the longest label, cut, counted on every page");
        nav.go(1);
        assert_eq!(nav.place(), ("page 2/4".into(), widest), "no label, the same width");
        nav.go(2);
        let (place, _) = nav.place();
        let label = place.strip_prefix("page 3/4 · ").unwrap();
        assert_eq!(chars(label), MAX_LABEL, "{label:?}");
        assert!(!label.contains('\x1b') && label.contains('…'), "printable, cut: {label:?}");
        nav.go(3);
        let line = nav.status("deck.pptx", 100, false);
        assert!(line.contains("page 4/4 · slide 3, step 2 of 3"), "{line:?}");
        assert_eq!(
            column(&line, "?"),
            column(
                &{
                    nav.go(1);
                    nav.status("deck.pptx", 100, false)
                },
                "?"
            ),
            "the right side stays put"
        );
        // Two pages on screen: no label.
        nav.go(0);
        nav.grid(2, 1, 8);
        assert_eq!(nav.place().0, "pages 1–2/4");
        // A source that names no page has no labels, and a place as wide as before.
        let unnamed = Labelled(vec![None; 4]);
        assert!(labels_of(&unnamed).is_empty());
        assert_eq!(Nav { labels: labels_of(&unnamed), ..reader(0, 4, 40, 40) }.place(), ("page 1/4".into(), 11));
    }

    /// In a narrow window, the page's name goes before what else the status line says: a message
    /// keeps half the line, the place without the name; with nothing to say, the name stays.
    #[test]
    fn a_narrow_status_line_drops_the_pages_name_before_a_message() {
        let mut labels = vec![None; 15_000];
        labels[9_999] = Some("slide 1, step 10000 of 10001".to_string());
        let named = Labelled(labels);
        let mut nav = Nav { labels: labels_of(&named), hint: false, ..reader(9_999, 15_000, 40, 40) };
        assert!(nav.status("deck.pptx", 60, false).contains("slide 1, step 10000 of 10001"), "nothing else to say");
        nav.message = Some("--pages picks them as laid out".into());
        let line = nav.status("deck.pptx", 60, false);
        assert!(line.contains("--pages picks them as laid out") && !line.contains("slide 1") && line.contains("page 10000/15000"), "{line:?}");
        assert_eq!(chars(&line), 60);
    }

    /// A message that the page's name would cut, but that fits beside the place without it, is said
    /// whole: at 80 columns, a page's warning beside `page 1/4`, not `page 1/4 · slide 1, step 1 of 3`.
    /// (The words of the presentations' backend, but for its library's name, which the viewer never
    /// names.)
    #[test]
    fn a_status_line_drops_the_pages_name_for_a_message_that_then_fits() {
        let named = Labelled(vec![Some("slide 1, step 1 of 3".to_string()), None, None, None]);
        let mut nav = Nav { labels: labels_of(&named), hint: false, ..reader(0, 4, 40, 40) };
        let said = "page 1: notes not shown: the renderer failed on slide 1's notes";
        nav.message = Some(said.into());
        let line = nav.status("deck.pptx", 80, false);
        assert!(line.contains(said) && !line.contains("slide 1, step") && line.contains("page 1/4"), "{line:?}");
        nav.message = Some("short".into());
        assert!(nav.status("deck.pptx", 80, false).contains("page 1/4 · slide 1, step 1 of 3"), "the name stays where all fits");
    }

    /// The left side's room is counted from what the line says: the links' instructions with `f`,
    /// whole, beside a page's name where they fit; and a warning of 60 characters, whole, at 75
    /// columns beside the place without the name, its two spaces and the name's three counted.
    #[test]
    fn the_status_line_counts_what_its_left_side_says() {
        let named = Labelled(vec![Some("slide 1, step 1 of 3".to_string()), None, None, None]);
        let nav = Nav { labels: labels_of(&named), hint: false, ..reader(0, 4, 40, 40) };
        let with_links = labelled(Nav { labels: nav.labels.clone(), hint: false, ..reader(0, 4, 40, 40) }, Vec::new());
        let line = with_links.status("deck.pptx", 100, false);
        assert!(line.contains("f: type a label to follow its link · esc cancel"), "{line:?}");
        let mut warned = nav;
        let said = "page 1: notes not shown: the renderer took too long on these";
        assert_eq!(chars(said), 60);
        warned.message = Some(said.into());
        let line = warned.status("deck.pptx", 75, false);
        assert!(line.contains(said) && line.contains("page 1/4") && !line.contains("slide 1, step"), "{line:?}");
    }

    /// The status line says what the document is laid out at, when that isn't the default, before the
    /// zoom, with `…` after the value it is being laid out at again, and with what a number past the
    /// most here is laid out at; a narrow window drops it first.
    #[test]
    fn the_status_line_shows_what_the_document_is_laid_out_at() {
        let at = |value: Option<Value>| {
            let mut values = Values::default();
            if let Some(value) = value {
                assert!(values.set("width", value));
            }
            let nav = declaring_in(reader(0, 3, 40, 40), &["width"], Bounds { named_at: Some(96), most: Some(96) });
            laid_at(&nav.settings, &LaidAt(values), &nav.has, &nav.bounds)
        };
        assert_eq!(at(Some(Value::Number(72))), Some("width 72".into()));
        assert_eq!(at(Some(Value::Number(120))), Some("width 120 (window)".into()), "laid out at the window's");
        assert_eq!((at(Some(Value::Named("window"))), at(None)), (None, None), "the default");
        let mut nav = declaring_both(reader(0, 3, 40, 40), &["width"]);
        nav.laid = Some("width 72".into());
        nav.hint = false;
        assert_eq!(squeezed(&nav.status("a.md", 80, false)), " a.md page 1/3 · width 72 · 1 per row · ? help ");
        nav.relaying = Some("width 76".into());
        assert_eq!(squeezed(&nav.status("a.md", 80, true)), " a.md … page 1/3 · width 76… · 1 per row · ? help ");
        let padded = format!("{:<width$} · 1 per row", "width 76…", width = nav.laid_width());
        assert!(nav.laid_width() >= chars("width 200 (window)…"), "{}", nav.laid_width());
        assert!(nav.status("a.md", 80, true).contains(&padded), "padded to the widest, `width 200 (window)…`, so the right side stays put");
        nav.relaying = None;
        let (wide, narrow) = (nav.status("a.md", 70, false), nav.status("a.md", 46, false));
        assert!(wide.contains("width 72") && !narrow.contains("width 72") && narrow.contains("1 per row"), "{wide:?} {narrow:?}");
        let tiles = declaring_both(list(3), &["width"]);
        assert!(!tiles.status("shelf", 80, false).contains("width"));
    }

    /// Digits typed before a numbered setting's key set it to that number, within its range, and are
    /// used up whatever happens; before a setting without numbers they stay, and before `g` or Enter
    /// they still go to a page.
    #[test]
    fn a_count_sets_a_numbered_setting_and_is_used_up() {
        let mut nav = declaring_both(reader(0, 12, 40, 40), &["shade", "width"]);
        press(&mut nav, &[Key::Char('7'), Key::Char('2'), Key::Char(']')]);
        assert_eq!((width(&nav), nav.typed.as_str()), ((Some(Value::Number(72)), Some("width 72")), ""));
        press(&mut nav, &[Key::Char('4'), Key::Char('0'), Key::Char('[')]);
        assert_eq!(width(&nav).0, Some(Value::Number(40)), "either key sets it");
        press(&mut nav, &[Key::Char('3'), Key::Char('0'), Key::Char('0'), Key::Char(']')]);
        assert_eq!(width(&nav), (Some(Value::Number(200)), Some("width 200, the most")));
        press(&mut nav, &[Key::Char('5'), Key::Char('[')]);
        assert_eq!(width(&nav), (Some(Value::Number(20)), Some("width 20, the least")));
        press(&mut nav, &[Key::Char('9'); 12]);
        press(&mut nav, &[Key::Char(']')]);
        assert_eq!((width(&nav).0, nav.typed.as_str()), (Some(Value::Number(200)), ""), "as long as can be typed");
        // Before a setting without numbers, the count goes with it: `g` after it goes to the first page.
        press(&mut nav, &[Key::Char('3'), Key::Char('D')]);
        assert_eq!(nav.typed, "");
        press(&mut nav, &[Key::Char('g')]);
        assert_eq!((page(&nav), width(&nav).0), (0, Some(Value::Number(200))));
        press(&mut nav, &[Key::Char('5'), Key::Enter]);
        assert_eq!(page(&nav), 4, "Enter too");
        // On what hasn't the setting, the count is used up all the same, and nothing changes.
        let mut nav = declaring_both(reader(0, 12, 40, 40), &["shade"]);
        press(&mut nav, &[Key::Char('7'), Key::Char('2'), Key::Char(']')]);
        assert!(!nav.wants_rerender());
        assert_eq!((width(&nav).0, nav.notice.as_deref(), nav.typed.as_str()), (None, Some("this format doesn't widen (Some does)"), ""));
        // `?` gives a count's form too.
        assert!(nav.help_lines().contains(&("[ ]  12]".into(), "narrower or wider (Some)".into())));
    }

    /// `?` lists the keys of the settings this build declares, after the viewer's and before the
    /// way out, whatever is shown: what each does, then the formats it does it to, the first two.
    #[test]
    fn the_keys_list_the_settings_after_the_viewers() {
        const SAID: &str = "pale or deep (Ink, Wash and others)";
        for nav in [declaring(reader(0, 3, 40, 40), false), declaring(list(3), true)] {
            let lines = nav.help_lines();
            let at = |what: &str| lines.iter().position(|(_, said)| *said == what).unwrap();
            assert_eq!(lines.get(at(SAID)).map(|(keys, _)| keys.as_str()), Some("D"));
            assert!(at(SAID) > lines.iter().position(|(keys, _)| keys.starts_with("r  ctrl-l")).unwrap());
            assert!(at(SAID) < at("quit"));
        }
        assert!(!reader(0, 3, 40, 40).help_lines().iter().any(|(_, said)| said.contains("pale or deep")));
    }

    /// A key does something only through the command it is bound to: a character, or Ctrl or Alt with
    /// one, that is bound to nothing where the reader is does nothing there, in a file's pages or in
    /// a list (in particular, neither Ctrl nor Alt is Esc); and every key bound does something.
    #[test]
    fn a_key_does_what_it_is_bound_to_and_nothing_otherwise() {
        // Each somewhere it can move: a page and a tile in the middle.
        let tiles = |count, per_row, rows| {
            let mut nav = tiles(count, per_row, rows);
            nav.select(4);
            nav
        };
        let chords = ('a'..='z').map(Key::Ctrl).chain((' '..='~').map(Key::Alt));
        let named = [Key::Enter, Key::Escape, Key::Backspace, Key::Interrupt, Key::Up, Key::Down, Key::Left, Key::Right];
        let keys = (' '..='~').map(Key::Char).chain(chords).chain(named).chain([Key::PageUp, Key::PageDown, Key::Home, Key::End]);
        let (mut bound, mut unbound) = (0, 0);
        for key in keys {
            for nav in [reader(1, 12, 20, 40), tiles(10, 3, 2)] {
                let command = nav.command(key);
                let before = format!("{nav:?}");
                let mut nav = nav;
                let step = nav.key(key);
                nav.hint = true;
                let did = step != Step::Continue || format!("{nav:?}") != before;
                // A digit is the number typed, no keymap's.
                assert_eq!(did, command.is_some() || matches!(key, Key::Char('0'..='9')), "{key:?}, bound to {command:?}");
                bound += usize::from(command.is_some());
                unbound += usize::from(command.is_none());
            }
        }
        assert!(bound > 60 && unbound > 150, "{bound} bound, {unbound} not");
        for nav in [reader(1, 12, 20, 40), tiles(10, 3, 2)] {
            assert_eq!((nav.command(Key::Ctrl('l')), nav.command(Key::Alt('q')), nav.command(Key::Ctrl('x'))), (Some(Command::Rerender), None, None));
        }
        // A command that means nothing where the reader is does nothing, were it run there.
        let mut nav = reader(1, 12, 20, 40);
        let before = format!("{nav:?}");
        assert_eq!((nav.run(Command::TileRight), nav.run(Command::Open), nav.run(Command::Filter)), (Step::Continue, Step::Continue, Step::Continue));
        assert_eq!(format!("{nav:?}"), before);
        let mut nav = tiles(10, 3, 2);
        let before = format!("{nav:?}");
        assert_eq!(
            (nav.run(Command::Follow), nav.run(Command::Search), nav.run(Command::NextPage)),
            (Step::Continue, Step::Continue, Step::Continue)
        );
        assert_eq!(format!("{nav:?}"), before);
    }

    /// `d` and `u`, Ctrl-V and Alt-V go a screen down and up as Space and `b` do, in a file's pages and
    /// in a list; Ctrl-N and Ctrl-P are `j` and `k` in both, and in a list Ctrl-F and Ctrl-B are `l`
    /// and `h`: each leaves the reader where the key it stands beside does, pressed once and twice.
    #[test]
    fn d_u_and_emacss_keys_do_what_the_keys_they_stand_beside_do() {
        let (space, b, j, k) = (Key::Char(' '), Key::Char('b'), Key::Char('j'), Key::Char('k'));
        let both =
            [(Key::Char('d'), space), (Key::Ctrl('v'), space), (Key::Char('u'), b), (Key::Alt('v'), b), (Key::Ctrl('n'), j), (Key::Ctrl('p'), k)];
        let tiles_only = [(Key::Ctrl('f'), Key::Char('l')), (Key::Ctrl('b'), Key::Char('h'))];
        // A page taller than the window, pages side by side, and a tile in the middle of a list.
        let tall = || reader(1, 12, 20, 40);
        let grid = || {
            let mut nav = reader(4, 12, 40, 40);
            nav.grid(2, 1, 8);
            nav
        };
        let list = || {
            let mut nav = tiles(10, 3, 2);
            nav.select(4);
            nav
        };
        let after = |mut nav: Nav, keys: &[Key]| {
            assert_eq!(press(&mut nav, keys), Step::Continue, "{keys:?}");
            // Any key takes the first reminder away: not what is compared.
            nav.hint = true;
            format!("{nav:?}")
        };
        for (key, same) in both {
            for times in [1, 2] {
                let (keys, sames) = (vec![key; times], vec![same; times]);
                for (start, moves) in [(&tall as &dyn Fn() -> Nav, true), (&grid, true), (&list, true)] {
                    let got = after(start(), &keys);
                    assert_eq!(got, after(start(), &sames), "{key:?} {times} times, as {same:?}");
                    assert_eq!(got != after(start(), &[]), moves, "{key:?} moved");
                }
            }
        }
        for (key, same) in tiles_only {
            assert_eq!(after(list(), &[key]), after(list(), &[same]), "{key:?} as {same:?}");
            assert_ne!(after(list(), &[key]), after(list(), &[]), "{key:?} moved");
            // In a file's pages they are bound to nothing.
            assert_eq!(after(tall(), &[key]), after(tall(), &[]), "{key:?} in a file's pages");
        }
        // While a filter is typed, `d` and `u` are letters of it, and Emacs's keys still move.
        let mut nav = list();
        type_in(&mut nav, "/du");
        assert_eq!((filter_text(&nav), nav.pages.len()), (Some("du"), 0));
        let mut nav = list();
        type_in(&mut nav, "/");
        let at = nav.at;
        press(&mut nav, &[Key::Ctrl('f')]);
        assert_eq!((nav.at, filter_text(&nav), typing(&nav)), (at + 1, Some(""), true), "Ctrl-F moves, and types nothing");
    }

    /// `?` sets what the keys do in a column of its own, as far right as the longest keys of
    /// [`KEYS_COLUMN`] characters or fewer: a command with more keys than that, as a screen down has
    /// now, has its own line's text further right and leaves every other line's where it was.
    #[test]
    fn a_command_with_many_keys_doesnt_narrow_every_line_of_the_keys() {
        for nav in [reader(0, 3, 40, 40), Nav { nested: true, ..reader(0, 3, 40, 40) }, tiles(10, 3, 2), declaring(tiles(10, 3, 2), true)] {
            let help = nav.help_lines();
            // In a window as wide as any line, each line is a row.
            let lines: Vec<String> = keys_listed(&nav.help_rows(), 500, 500).into_iter().map(|(line, _)| line).collect();
            assert_eq!((lines.len(), lines[0].as_str()), (help.len() + 1, "Keys"));
            let column = help.iter().map(|(keys, _)| chars(keys)).filter(|keys| *keys <= KEYS_COLUMN).max().unwrap();
            // As wide as it was before a screen had four keys: a list's `o` still fits 100 columns.
            assert!((13..=15).contains(&column), "{column}: {help:?}");
            assert!(help.iter().any(|(keys, _)| chars(keys) > KEYS_COLUMN), "some line has more keys than the column: {help:?}");
            for ((keys, what), line) in help.iter().zip(&lines[1..]) {
                let at = 2 + chars(keys).max(column) + 3;
                assert_eq!(line.chars().skip(at).collect::<String>(), *what, "{line:?}");
                assert!(line.starts_with(&format!("  {keys} ")), "{line:?}");
                assert!(chars(line) <= 98 || chars(what) > 75, "fits a window of 100 columns: {line:?}");
            }
        }
    }

    /// `keys` pressed: what the first that asks more of the pager than a move asks.
    fn press(nav: &mut Nav, keys: &[Key]) -> Step {
        keys.iter().map(|k| nav.key(*k)).fold(Step::Continue, |first, step| if first == Step::Continue { step } else { first })
    }

    /// `next-file` and `previous-file` (`L`, `H`) ask the pager for the list's next file or its
    /// previous one, in a file opened from a list, a number typed before them dropped. In a file that
    /// no list opened they say why they do nothing, and in a list no key binds them.
    #[test]
    fn next_file_and_previous_file_go_to_the_list_only_from_a_file_opened_from_it() {
        let mut nav = Nav { nested: true, in_list: Some((4, 12)), ..reader(1, 3, 40, 40) };
        assert_eq!(press(&mut nav, &[Key::Char('L')]), Step::File(true));
        assert_eq!(press(&mut nav, &[Key::Char('H')]), Step::File(false));
        assert_eq!((press(&mut nav, &[Key::Char('3'), Key::Char('L')]), nav.typed.as_str()), (Step::File(true), ""));
        for mut nav in [reader(1, 3, 40, 40), Nav { nested: true, ..reader(1, 3, 40, 40) }] {
            assert_eq!(press(&mut nav, &[Key::Char('L')]), Step::Continue);
            assert_eq!((nav.message.as_deref(), page(&nav)), (Some(NOT_FROM_A_LIST), 1));
        }
        let tiles = tiles(10, 3, 2);
        assert_eq!((tiles.command(Key::Char('L')), tiles.command(Key::Char('H'))), (None, None));
    }

    /// `?` lists `L` and `H` among the ways back in a file gone into, idle in one that no list opened;
    /// a file given alone, and a list gone into, have no such line. The status line's reminder names
    /// them only in a file from a list.
    #[test]
    fn next_file_is_listed_among_the_ways_back_idle_where_no_list_opened_the_file() {
        let idle = |nav: &Nav| nav.help_rows().iter().find(|(keys, ..)| keys == "L H").map(|(.., idle)| *idle);
        let from_list = Nav { nested: true, in_list: Some((4, 12)), ..reader(0, 3, 40, 40) };
        let linked = Nav { nested: true, ..reader(0, 3, 40, 40) };
        let gone_into = Nav { nested: true, ..list(9) };
        assert_eq!((idle(&from_list), idle(&linked), idle(&reader(0, 3, 40, 40)), idle(&gone_into)), (Some(false), Some(true), None, None));
        let reminder = |nav: &Nav| nav.status("x.pdf", 120, false);
        assert!(reminder(&from_list).contains(" · L H file · "), "{}", reminder(&from_list));
        assert!(!reminder(&linked).contains("L H"), "{}", reminder(&linked));
    }

    /// The files passed over are said: the last, with why, and how many where there were more.
    #[test]
    fn next_file_says_the_files_it_skipped_the_last_with_why() {
        let mut skipped = Skipped::default();
        assert_eq!(skipped.said(), None);
        skipped.add("a.pdf".into(), "broken".into());
        assert_eq!(skipped.said().as_deref(), Some("skipped a.pdf: broken"));
        skipped.add("b.pdf".into(), "empty".into());
        skipped.add("trip/c.pdf".into(), "gone".into());
        assert_eq!(skipped.said().as_deref(), Some("skipped 3 files, the last trip/c.pdf: gone"));
    }

    /// In a file opened from a list, the keys that turn pages ask to go past its end on its last
    /// screen, once nothing is left to scroll (`screen-down`), or at once (`next`, `next-page`); and
    /// past its start on its first. The keys that scroll, `go-to` and `last` never do; nor does any
    /// with a search kept, with `--at-file-end stay`, or in a file that no list opened.
    #[test]
    fn at_file_end_the_page_keys_go_past_a_files_end_and_its_start() {
        let listed = |at, visible, rows| Nav { nested: true, in_list: Some((4, 12)), ..reader(at, 3, visible, rows) };
        let ch = Key::Char;
        let mut nav = listed(1, 40, 40);
        assert_eq!((press(&mut nav, &[ch(' ')]), page(&nav)), (Step::Continue, 2), "not yet at the end");
        for key in [ch(' '), Key::PageDown, ch('d'), ch('n'), Key::Right] {
            assert_eq!(press(&mut listed(2, 40, 40), &[key]), Step::Past(true), "{key:?}");
        }
        for key in [ch('b'), Key::PageUp, ch('u'), ch('p'), Key::Left] {
            assert_eq!(press(&mut listed(0, 40, 40), &[key]), Step::Past(false), "{key:?}");
        }
        for (at, key) in [(2, ch('j')), (2, Key::Down), (2, Key::Enter), (2, ch('G')), (0, ch('k')), (0, Key::Up), (0, ch('g'))] {
            assert_eq!(press(&mut listed(at, 40, 40), &[key]), Step::Continue, "{key:?}");
        }
        // A tall last page: Space scrolls it to its bottom first; `n` leaves at once.
        let mut nav = listed(2, 30, 100);
        assert_eq!(press(&mut nav, &[ch(' '), ch(' ')]), Step::Continue);
        nav.shown(30, 100);
        assert_eq!((nav.scroll, press(&mut nav, &[ch(' ')])), (60, Step::Continue));
        nav.shown(30, 100);
        assert_eq!((nav.scroll, press(&mut nav, &[ch(' ')])), (70, Step::Past(true)));
        assert_eq!(press(&mut listed(2, 30, 100), &[ch('n')]), Step::Past(true));
        // A tall first page scrolled down: `b` scrolls back up first; `p` leaves at once.
        let mut nav = listed(0, 30, 100);
        nav.scroll = 20;
        assert_eq!((press(&mut nav, &[ch('b')]), nav.scroll), (Step::Continue, 0));
        nav.scroll = 20;
        assert_eq!(press(&mut nav, &[ch('p')]), Step::Past(false));
        // A search kept: `n` goes to the next match, and no key leaves.
        let mut nav = listed(2, 40, 40);
        nav.search = Some(Search::new(Box::new(search::tests::Fake::of(&["text"])), &nav.pages, nav.count));
        assert!(![ch(' '), ch('n'), Key::Right].iter().any(|key| press(&mut nav, &[*key]) == Step::Past(true)));
        // `--at-file-end stay`, and a file given alone or that a link led to.
        let nav = listed(2, 40, 40);
        nav.settings.stay_at_end.set(true);
        assert_eq!(press(&mut { nav }, &[ch(' ')]), Step::Continue);
        for mut nav in [reader(2, 3, 40, 40), Nav { nested: true, ..reader(2, 3, 40, 40) }] {
            assert_eq!(press(&mut nav, &[ch(' ')]), Step::Continue);
        }
    }

    /// A file gone into from its end stays at its end through its relayout ([`Nav::from_end`]): a page
    /// key past its end doesn't move the reader, so it keeps that; any other key ends it.
    #[test]
    fn at_file_end_a_key_past_the_end_keeps_a_file_gone_into_from_its_end_there() {
        let mut nav = Nav { nested: true, in_list: Some((4, 12)), from_end: true, ..reader(2, 3, 40, 40) };
        assert_eq!((press(&mut nav, &[Key::Char(' ')]), nav.from_end), (Step::Past(true), true));
        assert_eq!((press(&mut nav, &[Key::Char('n')]), nav.from_end), (Step::Past(true), true));
        assert_eq!((press(&mut nav, &[Key::Char('k')]), nav.from_end), (Step::Continue, false));
    }

    /// A page key at a file's end goes on at once from a file all on one screen. From another, it
    /// stops there first, and goes on only from the stop, after a pause with no key: a held key,
    /// repeating faster, stays at the stop until it is let go and pressed again. From a screen not
    /// drawn whole, nothing.
    #[test]
    fn at_file_end_a_key_goes_on_from_one_screen_at_once_and_from_another_after_the_stop_and_a_pause() {
        assert!(reader(0, 1, 40, 40).one_screen());
        assert!(!reader(0, 3, 40, 40).one_screen(), "three screens");
        assert!(!reader(0, 1, 30, 100).one_screen(), "a page to scroll");
        let t = Instant::now();
        assert!(paused(None, t));
        assert!(!paused(Some(t), t + PAUSE - Duration::from_millis(1)));
        assert!(paused(Some(t), t + PAUSE));
        assert_eq!(at_end(false, true, true, true), AtEnd::Stay, "not drawn whole");
        assert_eq!(at_end(true, true, false, false), AtEnd::Go, "one screen");
        assert_eq!(at_end(true, false, false, true), AtEnd::Stop, "the first key at the end");
        assert_eq!(at_end(true, false, true, true), AtEnd::Go, "at the stop, after a pause");
        // A key held: every 30 ms, it stays at the stop, however long.
        let (mut last, mut stopped) = (Some(t), false);
        for repeat in 1..=50 {
            let now = t + Duration::from_millis(30 * repeat);
            let did = at_end(true, false, stopped, paused(last, now));
            assert_eq!(did, AtEnd::Stop, "repeat {repeat}");
            (last, stopped) = (Some(now), did == AtEnd::Stop);
        }
        // Let go, and pressed again.
        let now = t + Duration::from_millis(30 * 50) + PAUSE;
        assert_eq!(at_end(true, false, stopped, paused(last, now)), AtEnd::Go);
    }

    #[test]
    fn space_turns_pages_that_fit_and_stops_at_the_last() {
        let mut nav = reader(0, 3, 40, 40);
        press(&mut nav, &[Key::Char(' ')]);
        assert_eq!((page(&nav), nav.scroll), (1, 0));
        press(&mut nav, &[Key::PageDown, Key::Char(' '), Key::Char(' ')]);
        assert_eq!(page(&nav), 2);
        press(&mut nav, &[Key::Char('b')]);
        assert_eq!(page(&nav), 1);
    }

    /// The place a relayout anchors on is the page the reader is on now, not the one last drawn: a jump
    /// read in the pass the new layout arrives counts. The last draw's rows give how far down the page
    /// only when they are this page's, of this level.
    #[test]
    fn a_relayout_anchors_on_the_page_the_reader_is_on_now_not_the_one_last_drawn() {
        let view = |level, page| View { level, page, fit: Fit::Page, cols: 10, rows: 20, size: FALLBACK_SIZE };
        let height = |_page: usize| 1000.0;
        // Drawn at page 1 of level 3, scrolled 25 of 100 rows; then `9g`, before the draw.
        let mut nav = reader(0, 20, 30, 100);
        nav.scroll = 25;
        assert_eq!(place(&nav, 3, Some((view(3, 0), 100)), height), Some((0, 250.0)), "as drawn");
        nav.go(8);
        assert_eq!(place(&nav, 3, Some((view(3, 0), 100)), height), Some((8, 0.0)), "the jump counts, at its top");
        nav.go(0);
        nav.scroll = 25;
        assert_eq!(place(&nav, 3, Some((view(4, 0), 100)), height), Some((0, 0.0)), "another level's rows don't count");
        assert_eq!(place(&nav, 3, Some((view(3, 0), 0)), height), Some((0, 0.0)), "nor none");
        assert_eq!(place(&nav, 3, None, height), Some((0, 0.0)));
        nav.scroll = 300;
        assert_eq!(place(&nav, 3, Some((view(3, 0), 100)), height), Some((0, 1000.0)), "within the page");
        assert_eq!(place(&list(0), 3, None, height), None, "nothing on screen");
    }

    /// Where to scroll to is a share of the page, taken once the draw knows the rows, and kept in range.
    #[test]
    fn a_scroll_asked_for_as_a_share_of_the_page_is_taken_once_the_rows_are_known() {
        let mut nav = reader(0, 2, 30, 100);
        nav.scroll_to = Some(0.5);
        nav.shown(30, 100);
        assert_eq!((nav.scroll, nav.scroll_to), (50, None));
        nav.shown(30, 100);
        assert_eq!(nav.scroll, 50, "once");
        nav.scroll_to = Some(0.9);
        nav.shown(30, 100);
        assert_eq!(nav.scroll, 70, "within the rows the page has");
        nav.scroll_to = Some(0.5);
        nav.shown(40, 40);
        assert_eq!(nav.scroll, 0, "a page that fits doesn't scroll");
        nav.scroll_to = Some(f32::NAN);
        nav.shown(30, 100);
        assert_eq!(nav.scroll, 0);
    }

    #[test]
    fn a_tall_page_scrolls_before_the_next_one() {
        // 30 of 100 rows on screen: space scrolls 30, 30, then the last 10, then turns the page.
        let mut nav = reader(0, 2, 30, 100);
        for expected in [30, 60, 70] {
            press(&mut nav, &[Key::Char(' ')]);
            assert_eq!((page(&nav), nav.scroll), (0, expected));
        }
        press(&mut nav, &[Key::Char(' ')]);
        assert_eq!((page(&nav), nav.scroll), (1, 0));
        // Back from the top of page 2 lands on the bottom of page 1, once the draw clamps it.
        press(&mut nav, &[Key::Char('b')]);
        assert_eq!(page(&nav), 0);
        nav.shown(30, 100);
        assert_eq!(nav.scroll, 70);
        press(&mut nav, &[Key::Char('k')]);
        assert_eq!(nav.scroll, 70 - STEP);
        press(&mut nav, &[Key::Char('j')]);
        assert_eq!((page(&nav), nav.scroll), (0, 70));
        // At the bottom, a row more is the next page.
        press(&mut nav, &[Key::Down]);
        assert_eq!((page(&nav), nav.scroll), (1, 0));
        nav.shown(30, 100);
        press(&mut nav, &[Key::Enter]);
        assert_eq!((page(&nav), nav.scroll), (1, STEP));
    }

    #[test]
    fn page_keys_jump() {
        let mut nav = reader(4, 10, 40, 40);
        press(&mut nav, &[Key::Char('n')]);
        assert_eq!(page(&nav), 5);
        press(&mut nav, &[Key::Left, Key::Char('p')]);
        assert_eq!(page(&nav), 3);
        press(&mut nav, &[Key::Char('G')]);
        assert_eq!(page(&nav), 9);
        press(&mut nav, &[Key::Right]);
        assert_eq!(page(&nav), 9, "past the last page stays on it");
        press(&mut nav, &[Key::Home]);
        assert_eq!(page(&nav), 0);
        press(&mut nav, &[Key::Left]);
        assert_eq!(page(&nav), 0);
    }

    #[test]
    fn two_pages_side_by_side_turn_like_a_book() {
        let mut nav = reader(0, 5, 40, 40);
        nav.grid(2, 1, 8);
        assert_eq!(nav.on_screen(), [Some(0), Some(1)]);
        for (keys, expected) in [
            (&[Key::Char(' ')][..], [Some(2), Some(3)]),
            (&[Key::Char('n')], [Some(4), None]),
            (&[Key::Char('n')], [Some(4), None]),
            (&[Key::Char('b')], [Some(2), Some(3)]),
            (&[Key::Char('p')], [Some(0), Some(1)]),
            (&[Key::Char('p')], [Some(0), Some(1)]),
            (&[Key::Char('G')], [Some(4), None]),
        ] {
            press(&mut nav, keys);
            assert_eq!(nav.on_screen(), expected, "{keys:?}");
        }
        // A typed page shows the spread it is on: page 4 is the right page of 3–4.
        press(&mut nav, &[Key::Char('4'), Key::Enter]);
        assert_eq!(nav.on_screen(), [Some(2), Some(3)]);
        // Zoomed in, one to a screen from where the reader is, at once: a key before the next
        // draw steps by one page.
        press(&mut nav, &[Key::Char('+')]);
        assert_eq!(nav.zoom, Zoom::PerRow(1));
        assert_eq!(nav.on_screen(), [Some(3)]);
        press(&mut nav, &[Key::Char('p')]);
        assert_eq!(nav.on_screen(), [Some(2)]);
        // As wide as the window, one page too.
        press(&mut nav, &[Key::Char('+'), Key::Char('n')]);
        assert_eq!((nav.zoom, nav.on_screen()), (Zoom::Width, vec![Some(3)]));
    }

    /// `,` and `.` set pages to a row as `-` and `+` zoom: one more, one fewer, then the width, as far
    /// as the window takes; a count sets that many, clamped to the most the window takes, and `0.`
    /// goes back to `auto`. On a document with a font size they are still the pages to a row.
    #[test]
    fn comma_and_dot_set_pages_to_a_row_as_the_zoom_does() {
        let mut nav = reader(4, 20, 40, 40);
        let chars = |text: &str| text.chars().map(Key::Char).collect::<Vec<_>>();
        press(&mut nav, &chars(",,"));
        assert_eq!((nav.zoom, nav.on_screen()), (Zoom::PerRow(3), vec![Some(3), Some(4), Some(5)]));
        assert!(squeezed(&nav.status("a.pdf", 120, false)).contains(" pages 4–6/20 · 3 per row "));
        // A window that takes four to a row stops there, and says so; a count past it is clamped.
        nav.grid(3, 1, 4);
        press(&mut nav, &chars(",,"));
        assert_eq!((nav.zoom, nav.message.as_deref()), (Zoom::PerRow(4), Some("fully zoomed out")));
        press(&mut nav, &chars("7."));
        assert_eq!((nav.zoom, nav.message.as_deref(), nav.typed.as_str()), (Zoom::PerRow(4), Some("fully zoomed out"), ""));
        press(&mut nav, &chars("999999999,"));
        assert_eq!(nav.zoom, Zoom::PerRow(4));
        press(&mut nav, &chars("2,"));
        assert_eq!((nav.zoom, nav.message.as_deref()), (Zoom::PerRow(2), None));
        // In: one fewer, then the width, and no further.
        press(&mut nav, &chars(".."));
        assert_eq!(nav.zoom, Zoom::Width);
        press(&mut nav, &chars("."));
        assert_eq!((nav.zoom, nav.message.as_deref()), (Zoom::Width, Some("fully zoomed in")));
        press(&mut nav, &chars(","));
        assert_eq!(nav.zoom, Zoom::PerRow(1));
        // `0.` and `0,`: back to auto.
        press(&mut nav, &chars("3.0."));
        assert_eq!(nav.zoom, Zoom::Auto);
        press(&mut nav, &chars("3,0,"));
        assert_eq!(nav.zoom, Zoom::Auto);
        // From auto, from what was drawn: a book of two.
        let mut auto = reader(0, 20, 40, 40);
        auto.grid(2, 1, 8);
        press(&mut auto, &chars(","));
        assert_eq!(auto.zoom, Zoom::PerRow(3));
        let mut auto = reader(0, 20, 40, 40);
        auto.grid(2, 1, 8);
        press(&mut auto, &chars("."));
        assert_eq!(auto.zoom, Zoom::PerRow(1));
        // A document whose `+` and `-` are its font size: `,` and `.` are still the pages to a row.
        let mut doc = declaring_font(reader(0, 20, 40, 40), &["font"], Some(170));
        press(&mut doc, &chars("3."));
        assert_eq!(doc.zoom, Zoom::PerRow(3));
        // `?` lists them, in the pages and in a list.
        assert!(doc.help_lines().iter().any(|(keys, _)| keys == ", .  3."));
        assert!(tiles(10, 3, 2).help_lines().iter().any(|(keys, what)| keys == ", .  3." && what.contains("tile")));
    }

    #[test]
    fn plus_and_minus_zoom_between_the_width_and_the_most_pages_to_a_row() {
        let mut nav = reader(4, 20, 40, 40);
        // Out, a page more to a row each time, from the reader's row: page 5 stays on screen.
        press(&mut nav, &[Key::Char('-')]);
        assert_eq!((nav.zoom, nav.on_screen()), (Zoom::PerRow(2), vec![Some(4), Some(5)]));
        press(&mut nav, &[Key::Char('-')]);
        assert_eq!((nav.zoom, nav.on_screen()), (Zoom::PerRow(3), vec![Some(3), Some(4), Some(5)]));
        assert!(squeezed(&nav.status("a.pdf", 120, false)).contains(" pages 4–6/20 · 3 per row "));
        // Keys before the next draw step by the new row.
        press(&mut nav, &[Key::Char('n')]);
        assert_eq!(nav.on_screen(), [Some(6), Some(7), Some(8)]);
        // `_` is `-` with Shift. A window that takes four to a row stops there, and says so.
        press(&mut nav, &[Key::Char('_')]);
        nav.grid(4, 1, 4);
        press(&mut nav, &[Key::Char('-')]);
        assert_eq!((nav.zoom, nav.message.as_deref()), (Zoom::PerRow(4), Some("fully zoomed out")));
        // In, a page fewer each time (`=` is `+` without Shift), then the width, and no further.
        press(&mut nav, &[Key::Char('+'), Key::Char('='), Key::Char('+')]);
        assert_eq!(nav.zoom, Zoom::PerRow(1));
        press(&mut nav, &[Key::Char('+')]);
        assert_eq!(nav.zoom, Zoom::Width);
        assert!(squeezed(&nav.status("a.pdf", 120, false)).contains(" page 7/20 · width "));
        press(&mut nav, &[Key::Char('+')]);
        assert_eq!((nav.zoom, nav.message.as_deref()), (Zoom::Width, Some("fully zoomed in")));
        press(&mut nav, &[Key::Char('-')]);
        assert_eq!(nav.zoom, Zoom::PerRow(1));
        // From Auto, a step from what the last draw showed.
        let mut auto = reader(0, 20, 40, 40);
        auto.grid(2, 1, 8);
        press(&mut auto, &[Key::Char('-')]);
        assert_eq!(auto.zoom, Zoom::PerRow(3));
        let mut auto = reader(0, 20, 40, 40);
        auto.grid(2, 1, 8);
        press(&mut auto, &[Key::Char('+')]);
        assert_eq!(auto.zoom, Zoom::PerRow(1));
    }

    #[test]
    fn a_grid_turns_a_screen_or_a_row_and_ends_with_the_last_row_at_the_bottom() {
        // Ten pages, three to a row in two rows.
        let mut nav = Nav::new((0..10).collect(), 10, Zoom::PerRow(3));
        nav.grid(3, 2, 8);
        nav.shown(20, 20);
        let screen = |first: usize| (first..first + 6).map(|p| (p < 10).then_some(p)).collect::<Vec<_>>();
        assert_eq!(nav.on_screen(), screen(0));
        assert!(squeezed(&nav.status("a.pdf", 120, false)).contains(" pages 1–6/10 · 3 per row "));
        assert_eq!(nav.around(2, 1), [6, 7, 8, 9]);
        // A screen on is the last row and the one above: the last row stays at the bottom.
        for (key, first) in [(Key::Char(' '), 6), (Key::Char('b'), 0), (Key::Char('j'), 3), (Key::Down, 6), (Key::Char('j'), 6), (Key::Char('k'), 3)]
        {
            press(&mut nav, &[key]);
            assert_eq!(nav.on_screen(), screen(first), "{key:?}");
        }
        for (keys, first) in [(&[Key::Char('G')][..], 6), (&[Key::Char('p')], 0), (&[Key::Char('n')], 6), (&[Key::Home], 0)] {
            press(&mut nav, keys);
            assert_eq!(nav.on_screen(), screen(first), "{keys:?}");
        }
        // A typed page shows the row it is on, at the top when it can be.
        press(&mut nav, &[Key::Char('5'), Key::Enter]);
        assert_eq!(nav.on_screen(), screen(3));
        press(&mut nav, &[Key::Char('8'), Key::Enter]);
        assert_eq!(nav.on_screen(), screen(6));
    }

    #[test]
    fn the_pages_worked_on_ahead_are_the_next_screens_then_the_one_before() {
        let mut nav = reader(4, 10, 40, 40);
        assert_eq!(nav.around(2, 1), [5, 6, 3]);
        // Two to a screen, 4–5 on it.
        nav.grid(2, 1, 8);
        assert_eq!(nav.around(2, 1), [6, 7, 8, 9, 2, 3]);
        // At the ends, only what exists.
        assert_eq!(reader(9, 10, 40, 40).around(2, 1), [8]);
        assert!(reader(0, 1, 40, 40).around(2, 1).is_empty());
        // However many screens are asked for, the ends stop it.
        assert!(Nav::new(Vec::new(), 0, Zoom::Auto).around(usize::MAX, usize::MAX).is_empty());
        assert_eq!(reader(1, 3, 40, 40).around(usize::MAX, usize::MAX), [2, 0]);
    }

    /// A list of `count` tiles, all of them.
    fn list(count: usize) -> Nav {
        Nav { list: true, ..Nav::new((0..count).collect(), count, Zoom::Auto) }
    }

    /// A list of `count` tiles, `per_row` to a row in `rows` rows, after a draw.
    fn tiles(count: usize, per_row: u16, rows: u16) -> Nav {
        let mut nav = list(count);
        nav.grid(per_row, rows, 8);
        nav.shown(10, 10);
        nav
    }

    /// The tiles on screen, from the first.
    fn screen(nav: &Nav) -> (usize, usize) {
        let on_screen: Vec<usize> = nav.on_screen().into_iter().flatten().collect();
        (on_screen[0], on_screen.len())
    }

    #[test]
    fn in_a_list_the_arrows_go_from_tile_to_tile_and_the_screen_follows_only_when_it_must() {
        // Ten tiles, three to a row in two rows: six on screen.
        let mut nav = tiles(10, 3, 2);
        for (keys, at, first) in [
            (&[Key::Right, Key::Char('l')][..], 2, 0),
            (&[Key::Down], 5, 0),
            // Off the bottom: the screen moves a row, no more.
            (&[Key::Char('j')], 8, 3),
            // Back up within the screen: it stays.
            (&[Key::Up], 5, 3),
            (&[Key::Char('k')], 2, 0),
            (&[Key::Left, Key::Char('h'), Key::Left, Key::Left], 0, 0),
            // Below the last row's tiles, the last tile; then nowhere further.
            (&[Key::Down, Key::Down, Key::Right], 7, 3),
            (&[Key::Down], 9, 6),
            (&[Key::Down, Key::Right, Key::End], 9, 6),
            (&[Key::Home], 0, 0),
            // A screen on and back: the tile chosen with it.
            (&[Key::Right, Key::Char(' ')], 7, 6),
            (&[Key::Char('b')], 1, 0),
            (&[Key::Char('G'), Key::Char('p')], 3, 0),
            (&[Key::Char('n')], 9, 6),
        ] {
            assert_eq!(press(&mut nav, keys), Step::Continue, "{keys:?}");
            assert_eq!((nav.at, screen(&nav).0), (at, first), "{keys:?}");
        }
        // The last row stays at the bottom: four tiles on the last screen.
        assert_eq!(screen(&nav), (6, 4));
    }

    #[test]
    fn enter_opens_the_tile_chosen_and_a_number_chooses_one() {
        let mut nav = tiles(10, 3, 2);
        press(&mut nav, &[Key::Right]);
        assert_eq!(press(&mut nav, &[Key::Enter]), Step::Open(1));
        // A number then Enter chooses that tile, without opening it, the screen moving as little
        // as brings it on.
        assert_eq!(press(&mut nav, &[Key::Char('9'), Key::Enter]), Step::Continue);
        assert_eq!((nav.at, screen(&nav).0), (8, 3));
        assert_eq!(press(&mut nav, &[Key::Char('9'), Key::Char('9'), Key::Enter]), Step::Continue);
        assert_eq!((nav.at, nav.message.as_deref()), (8, Some("no tile 99 (1–10)")));
        assert_eq!((press(&mut nav, &[Key::Escape]), press(&mut nav, &[Key::Backspace])), (Step::Leave, Step::Back));
        // `u` is a screen up, and goes back nowhere.
        assert_eq!((press(&mut nav, &[Key::Char('u')]), nav.at), (Step::Continue, 2));
        // An empty list opens nothing.
        assert_eq!(press(&mut list(0), &[Key::Enter]), Step::Continue);
    }

    /// Tiles given are a list's as pages given are a document's: they keep their numbers, a number
    /// typed is one of them, and Enter opens the tile chosen.
    #[test]
    fn tiles_given_keep_the_lists_numbers() {
        let mut nav = Nav { list: true, ..Nav::new(vec![6, 2, 9], 12, Zoom::Auto) };
        nav.grid(4, 1, 8);
        assert!(squeezed(&nav.status("", 120, false)).contains(" 7/12 · 1 of 3 · 4 per row "));
        press(&mut nav, &[Key::Right]);
        assert!(squeezed(&nav.status("", 120, false)).contains(" 3/12 · 2 of 3 · 4 per row "));
        assert_eq!(press(&mut nav, &[Key::Enter]), Step::Open(2));
        press(&mut nav, &[Key::Char('1'), Key::Char('0'), Key::Enter]);
        assert_eq!((nav.at, nav.message.as_deref()), (2, None));
        // 2 is a tile of the list, not the second of those given.
        press(&mut nav, &[Key::Char('2'), Key::Enter]);
        assert_eq!((nav.at, nav.message.as_deref()), (2, Some("tile 2 isn't one of the tiles given")));
        press(&mut nav, &[Key::Char('1'), Key::Char('3'), Key::Enter]);
        assert_eq!(nav.message.as_deref(), Some("no tile 13 (1–12)"));
    }

    #[test]
    fn a_list_zooms_between_one_tile_to_a_row_and_the_most_the_window_takes() {
        let mut nav = tiles(10, 3, 2);
        press(&mut nav, &[Key::Char('+')]);
        assert_eq!(nav.zoom, Zoom::PerRow(2));
        press(&mut nav, &[Key::Char('+'), Key::Char('+')]);
        assert_eq!((nav.zoom, nav.message.as_deref()), (Zoom::PerRow(1), Some("fully zoomed in")));
        press(&mut nav, &[Key::Char('-'), Key::Char('_')]);
        assert_eq!(nav.zoom, Zoom::PerRow(3));
    }

    /// In a list `,` and `.` are its `-` and `+`: `.` stops at one tile to a row, never the width, and a
    /// count sets that many tiles, as far as the window takes; `+` and `-` take no count.
    #[test]
    fn a_lists_comma_and_dot_set_tiles_to_a_row_down_to_one() {
        let chars = |text: &str| text.chars().map(Key::Char).collect::<Vec<_>>();
        let mut nav = tiles(10, 3, 2);
        press(&mut nav, &chars(".."));
        assert_eq!(nav.zoom, Zoom::PerRow(1));
        press(&mut nav, &chars("."));
        assert_eq!((nav.zoom, nav.message.as_deref()), (Zoom::PerRow(1), Some("fully zoomed in")));
        press(&mut nav, &chars(",,"));
        assert_eq!(nav.zoom, Zoom::PerRow(3));
        nav.grid(3, 2, 5);
        press(&mut nav, &chars("9,"));
        assert_eq!((nav.zoom, nav.message.as_deref()), (Zoom::PerRow(5), Some("fully zoomed out")));
        press(&mut nav, &chars("0."));
        assert_eq!(nav.zoom, Zoom::Auto);
        // A number before `+`, which has no use for it in a list, goes with it.
        press(&mut nav, &chars("4+"));
        assert_eq!(nav.typed, "");
    }

    #[test]
    fn a_lists_status_line_says_which_tile_of_how_many() {
        let mut nav = tiles(10, 3, 2);
        let first = nav.status("a.png", 100, false);
        assert!(first.contains(&format!("  {}  ", LIST_KEYS[0])) && first.ends_with("  1/10  · 3 per row · ? help "), "{first:?}");
        press(&mut nav, &[Key::End]);
        assert!(nav.status("z.png", 100, false).ends_with("  10/10 · 3 per row · ? help "));
        press(&mut nav, &[Key::Char('4')]);
        assert_eq!(nav.status("z.png", 100, false), format!("{:<100}", " 4: enter tile · . per row"));
        // Opened from a list, a file's pages remind of the way back, and its keys list it.
        let opened = Nav { nested: true, ..reader(0, 3, 40, 40) };
        assert!(opened.status("a.pdf", 120, false).contains(&format!("  {}  ", OPENED_KEYS[0])));
        // Without the pages to a row where there isn't room for them.
        assert!(opened.status("a.pdf", 100, false).contains(&format!("  {}  ", OPENED_KEYS[1])));
        assert!(opened.help_lines().contains(&("esc  backspace".into(), "back to the list, or to the file a link led from".into())));
        assert!(reader(0, 3, 40, 40).help_lines().contains(&("q  esc  ctrl-c".into(), "quit".into())));
        assert!(nav.help_lines().iter().any(|(_, what)| what.starts_with("open it")));
    }

    #[test]
    fn pages_given_are_the_only_ones_paged_through() {
        let mut nav = Nav::new(vec![6, 2, 9], 12, Zoom::Auto);
        nav.shown(40, 40);
        assert_eq!(page(&nav), 6);
        press(&mut nav, &[Key::Char(' ')]);
        assert_eq!(page(&nav), 2);
        press(&mut nav, &[Key::Char('G')]);
        assert_eq!(page(&nav), 9);
        press(&mut nav, &[Key::Char('7'), Key::Enter]);
        assert_eq!(page(&nav), 6);
        press(&mut nav, &[Key::Char('5'), Key::Enter]);
        assert_eq!(page(&nav), 6);
        assert_eq!(nav.message.as_deref(), Some("page 5 isn't one of the pages given"));
        assert!(squeezed(&nav.status("a.pdf", 120, false)).contains(" page 7/12 · 1 of 3 · 1 per row "));
    }

    #[test]
    fn a_typed_number_goes_to_that_page() {
        let mut nav = reader(0, 12, 40, 40);
        press(&mut nav, &[Key::Char('1'), Key::Char('2'), Key::Enter]);
        assert_eq!((page(&nav), nav.typed.as_str()), (11, ""));
        press(&mut nav, &[Key::Char('3'), Key::Char('g')]);
        assert_eq!(page(&nav), 2);
        press(&mut nav, &[Key::Char('9'), Key::Char('9'), Key::Enter]);
        assert_eq!(page(&nav), 2);
        assert_eq!(nav.message.as_deref(), Some("no page 99 (1–12)"));
        press(&mut nav, &[Key::Char('0'), Key::Enter]);
        assert_eq!(page(&nav), 2);
        // Backspace and Esc edit and cancel; with nothing typed, they leave, which at the top
        // quits.
        press(&mut nav, &[Key::Char('5'), Key::Char('1'), Key::Backspace, Key::Enter]);
        assert_eq!(page(&nav), 4);
        assert_eq!(press(&mut nav, &[Key::Char('7'), Key::Escape]), Step::Continue);
        assert_eq!(nav.typed, "");
        assert_eq!(press(&mut nav, &[Key::Escape]), Step::Leave);
        assert_eq!(press(&mut nav, &[Key::Backspace]), Step::Back);
        // `u` is a screen up, a number typed or not: it goes back nowhere.
        assert_eq!((press(&mut nav, &[Key::Char('u')]), page(&nav)), (Step::Continue, 3));
        assert_eq!((press(&mut nav, &[Key::Char('4'), Key::Char('u')]), page(&nav), nav.typed.as_str()), (Step::Continue, 3, ""));
        // Long numbers stop growing and simply name no page.
        let mut nav = reader(0, 12, 40, 40);
        press(&mut nav, &[Key::Char('9'); 30]);
        assert_eq!(nav.typed.len(), MAX_TYPED);
    }

    /// A link over `rect` of page `page`, leading to the top of page `to`.
    fn link(page: usize, rect: [f32; 4], to: usize) -> Link {
        Link { page, rects: vec![rect], address: None, target: Target::Place { page: to, y: 0.0 } }
    }

    /// `nav` with the labels of `links`, all on its first page on screen, 100 by 200 units in 50
    /// columns and 20 rows, shown.
    fn labelled(mut nav: Nav, links: Vec<Link>) -> Nav {
        let page = page(&nav);
        let mut hints = Hints::new(Aim::Follow, &[page], Instant::now());
        hints.told(page, Ok(links), 0);
        hints.settle(&[hints::Shown { page, left: 0, top: 0, cols: 50, rows: 20, scroll: 0, of: 20, size: (100.0, 200.0) }], (10.0, 20.0));
        nav.hints = Some(hints);
        nav
    }

    /// `f` in a file's pages asks for the labels of the links on screen, a number typed before it
    /// dropped; in a list it does nothing. While they are waited for, any key drops them and does
    /// nothing else, Esc included, but Ctrl-C, which quits; and the status line says they are read.
    #[test]
    fn hints_f_asks_for_the_labels_and_esc_while_they_are_read_drops_them() {
        let mut nav = reader(1, 12, 20, 40);
        assert_eq!(press(&mut nav, &[Key::Char('7'), Key::Char('f')]), Step::Hints(Aim::Follow));
        assert_eq!(nav.typed, "");
        assert_eq!(press(&mut nav, &[Key::Char('3'), Key::Char('F')]), Step::Hints(Aim::Copy));
        assert_eq!(nav.typed, "");
        assert_eq!(press(&mut tiles(10, 3, 2), &[Key::Char('f')]), Step::Continue, "in a list");
        assert_eq!(press(&mut tiles(10, 3, 2), &[Key::Char('F')]), Step::Continue, "in a list");
        for key in [Key::Escape, Key::Char(' '), Key::Char('s'), Key::Char('q'), Key::Backspace, Key::Enter, Key::Char('u')] {
            let mut nav = reader(1, 12, 20, 40);
            nav.hints = Some(Hints::new(Aim::Follow, &[1], Instant::now()));
            assert!(squeezed(&nav.status("a.pdf", 120, false)).contains(" reading links… "));
            assert_eq!((nav.key(key), nav.hints.is_none(), page(&nav), nav.scroll), (Step::Continue, true, 1, 0), "{key:?}");
        }
        let mut nav = reader(1, 12, 20, 40);
        nav.hints = Some(Hints::new(Aim::Follow, &[1], Instant::now()));
        assert_eq!(nav.key(Key::Interrupt), Step::Quit);
    }

    /// While the labels show they take the keys: a label's letters narrow them, the last one's
    /// chooses its link for the pager to follow, and Backspace takes a letter back; Esc, or a key in
    /// no label, drops them and does nothing else, whatever the key does without them.
    #[test]
    fn hints_take_the_keys_and_a_label_typed_chooses_its_link() {
        let links = || (0..15).map(|n| link(1, [0.0, 10.0 * n as f32, 10.0, 10.0 * n as f32 + 5.0], n)).collect::<Vec<_>>();
        let mut nav = labelled(reader(1, 12, 20, 40), links());
        assert!(squeezed(&nav.status("a.pdf", 140, false)).contains(" f: type a label to follow its link · esc cancel "));
        // `F` shows the same labels, and what is chosen is to be copied.
        let mut copying = labelled(reader(1, 12, 20, 40), links());
        copying.hints = copying.hints.take().map(|_| {
            let mut hints = Hints::new(Aim::Copy, &[1], Instant::now());
            hints.told(1, Ok(links()), 0);
            hints.settle(&[hints::Shown { page: 1, left: 0, top: 0, cols: 50, rows: 20, scroll: 0, of: 20, size: (100.0, 200.0) }], (10.0, 20.0));
            hints
        });
        assert!(squeezed(&copying.status("a.pdf", 140, false)).contains(" F: type a label to copy its link's address · esc cancel "));
        assert_eq!(press(&mut copying, &[Key::Char('a')]), Step::Follow);
        assert_eq!(copying.chosen.take().map(|(_, aim)| aim), Some(Aim::Copy));
        // `s` is a label's first letter here, not a setting's key, and `j` its second, not a move.
        assert_eq!(press(&mut nav, &[Key::Char('s')]), Step::Continue);
        assert!(squeezed(&nav.status("a.pdf", 140, false)).contains(" f: type a label to follow its link · s · esc cancel "));
        assert_eq!(press(&mut nav, &[Key::Backspace, Key::Char('s'), Key::Char('j')]), Step::Follow);
        assert_eq!((nav.chosen.take(), nav.hints.is_none()), (Some((link(1, [0.0, 40.0, 10.0, 45.0], 4), Aim::Follow)), true));
        assert_eq!((page(&nav), nav.scroll), (1, 0), "the pager follows it, not the keys");
        // The fifteenth alone starts with `a`.
        let mut nav = labelled(reader(1, 12, 20, 40), links());
        assert_eq!(press(&mut nav, &[Key::Char('a')]), Step::Follow);
        assert_eq!(nav.chosen.take().map(|(link, _)| link.target), Some(Target::Place { page: 14, y: 0.0 }));
        // What drops them does nothing else: no move, no quit, no leaving.
        for key in
            [Key::Escape, Key::Char(' '), Key::Char('q'), Key::Char('u'), Key::Char('x'), Key::Char('G'), Key::Enter, Key::PageDown, Key::Backspace]
        {
            let mut nav = labelled(reader(1, 12, 20, 40), links());
            assert_eq!(
                (nav.key(key), nav.hints.is_none(), page(&nav), nav.scroll, nav.chosen.is_none()),
                (Step::Continue, true, 1, 0, true),
                "{key:?}"
            );
        }
        let mut nav = labelled(reader(1, 12, 20, 40), links());
        assert_eq!(press(&mut nav, &[Key::Char('s'), Key::Char('x')]), Step::Continue, "a letter no label goes on with");
        assert!(nav.hints.is_none());
        assert_eq!(labelled(reader(1, 12, 20, 40), links()).key(Key::Interrupt), Step::Quit);
    }

    /// `?` lists as idle the keys that do nothing on what is shown, by what the source says of
    /// itself: a setting it hasn't; one a document is laid out again for, in a list or among pages
    /// picked; and the contents, where it declares no place for them. Every other key is as ever.
    #[test]
    fn the_keys_that_do_nothing_on_what_is_shown_are_listed_as_idle() {
        let idle = |nav: &Nav, keys: &str| nav.help_rows().iter().find(|(listed, ..)| listed == keys).map(|(.., idle)| *idle);
        let page = || reader(0, 12, 40, 40);
        assert_eq!((idle(&declaring(page(), false), "D"), idle(&declaring(page(), true), "D")), (Some(true), Some(false)));
        let both = ["shade", "width"];
        let document = declaring_both(page(), &both);
        assert_eq!((idle(&document, "D"), idle(&document, "[ ]  12]")), (Some(false), Some(false)));
        assert_eq!(
            (idle(&declaring_both(page(), &["shade"]), "D"), idle(&declaring_both(page(), &["shade"]), "[ ]  12]")),
            (Some(false), Some(true))
        );
        // Laid out again only shown by itself: in a list, and among pages picked, its keys say so.
        let (tiles, picked) = (declaring_both(list(9), &both), Nav { picked: true, ..declaring_both(page(), &both) });
        assert_eq!(
            (idle(&tiles, "D"), idle(&tiles, "[ ]  12]"), idle(&picked, "D"), idle(&picked, "[ ]  12]")),
            (Some(false), Some(true), Some(false), Some(true))
        );
        let contents = Nav { contents: Some(Landmark { called: "Contents", name: "contents".to_owned() }), ..page() };
        assert_eq!((idle(&page(), "T"), idle(&contents, "T"), idle(&list(9), "T")), (Some(true), Some(false), None));
        for nav in [document, tiles, contents] {
            assert!(nav.help_rows().iter().all(|(keys, _, idle)| !idle || ["D", "[ ]  12]", "T"].contains(&keys.as_str())), "{:?}", nav.help_rows());
        }
    }

    /// `?` writes what a line says over as many rows as it takes, under its own column, where the
    /// window has the rows: then no line is cut. Where it hasn't, each line is one row, as it was,
    /// so that every key is still listed. A row is idle as its line is.
    #[test]
    fn the_keys_lines_go_over_rows_where_the_window_has_them() {
        let line = |keys: &str, what: &str, idle: bool| (keys.to_owned(), what.to_owned(), idle);
        let help = [line("k", "aaa bbb ccc dd e", true), line("kk", "x", false), line("a long one", "y zz", false)];
        let listed = |width: usize, rows: usize| keys_listed(&help, width, rows);
        let rows = |lines: &[(&str, bool)]| lines.iter().map(|(line, idle)| ((*line).to_owned(), *idle)).collect::<Vec<_>>();
        // The column is the widest keys', here: two, then three spaces, after two.
        let whole = rows(&[("Keys", false), ("  k            aaa bbb ccc dd e", true), ("  kk           x", false), ("  a long one   y zz", false)]);
        assert_eq!(listed(40, 4), whole);
        let over = [
            ("Keys", false),
            ("  k            aaa bbb", true),
            ("               ccc dd e", true),
            ("  kk           x", false),
            ("  a long one   y zz", false),
        ];
        assert_eq!(listed(23, 5), rows(&over));
        assert_eq!(listed(23, 4), whole, "more rows than the window has: a row each");
        assert_eq!(wrap("aaa bbb ccc", 7, 3), ["aaa bbb", "ccc"]);
        // A word that fits no row has one to itself; one that only the first has no room for starts the next.
        assert_eq!(
            (wrap("abcdefgh i", 4, 6), wrap("abcdef g", 4, 6), wrap("", 4, 6)),
            (vec!["abcdefgh".to_owned(), "i".into()], vec![String::new(), "abcdef".into(), "g".into()], vec![String::new()])
        );
        // The keys as they are, at 80 columns: in a window of 60 rows none is past its width.
        for nav in [declaring_both(reader(0, 12, 40, 40), &["shade", "width"]), declaring(tiles(10, 3, 2), true)] {
            let (wide, tall) = (keys_listed(&nav.help_rows(), 78, 60), keys_listed(&nav.help_rows(), 78, 15));
            assert!(wide.len() > nav.help_rows().len() + 1 && wide.iter().all(|(line, _)| chars(line) <= 78), "{wide:?}");
            assert!(tall.len() == nav.help_rows().len() + 1 && tall.iter().any(|(line, _)| chars(line) > 78));
        }
    }

    /// `contents` is offered only where what is shown says where its contents are: its key asks
    /// the pager to go there, `?` lists it, and the status line says the key, after what the source
    /// calls the place, when the file opens. Elsewhere the key says there is none, `?` lists it as
    /// a key that does nothing here, and nothing is said. A list has no such key.
    #[test]
    fn the_contents_command_is_offered_only_where_a_place_is_declared() {
        let place = || Some(Landmark { called: "Contents", name: "contents".to_owned() });
        let mut nav = Nav { contents: place(), ..reader(4, 12, 40, 40) };
        assert_eq!(nav.offer().as_deref(), Some("Contents: T"));
        assert_eq!(press(&mut nav, &[Key::Char('T')]), Step::Contents);
        assert!(nav.help_lines().contains(&("T".into(), "to the contents: backspace comes back".into())), "{:?}", nav.help_lines());
        // A number typed before it means nothing to it, and is dropped.
        assert_eq!(press(&mut nav, &[Key::Char('3'), Key::Char('T')]), Step::Contents);
        assert!(nav.typed.is_empty() && nav.message.is_none());
        let mut without = reader(4, 12, 40, 40);
        assert_eq!((press(&mut without, &[Key::Char('T')]), without.message.as_deref()), (Step::Continue, Some(NO_CONTENTS)));
        // Listed all the same, as a key that does nothing here.
        assert!(without.offer().is_none() && without.help_rows().contains(&("T".into(), "to the contents: backspace comes back".into(), true)));
        assert!(nav.help_rows().contains(&("T".into(), "to the contents: backspace comes back".into(), false)));
        let mut tiles = Nav { contents: place(), ..list(9) };
        assert_eq!((press(&mut tiles, &[Key::Char('T')]), tiles.message.clone(), tiles.offer()), (Step::Continue, None, None));
        assert!(!tiles.help_lines().iter().any(|(keys, _)| keys == "T"));
    }

    /// A link followed takes the reader to its page, the place a third of the way down the screen
    /// where the page scrolls, and Backspace comes back through the places left, the last
    /// first, before they leave the file; a search kept is cleared first, and Esc never steps back.
    #[test]
    fn backspace_goes_back_through_the_links_followed_before_it_leaves_the_file() {
        let from = |page| Jump { level: 0, anchor: None, page, y: 0.0 };
        let mut nav = reader(1, 12, 30, 100);
        nav.jump(7, Some(0.5), from(1));
        nav.shown(30, 100);
        assert_eq!((page(&nav), nav.scroll, nav.land), (7, 40, None), "half way down 100 rows, 10 rows under the top");
        nav.jump(2, Some(0.05), from(7));
        nav.shown(30, 100);
        assert_eq!((page(&nav), nav.scroll), (2, 0), "as far as the page scrolls");
        nav.jump(3, None, from(2));
        nav.shown(30, 100);
        assert_eq!((page(&nav), nav.scroll), (3, 0));
        nav.jump(4, Some(f32::NAN), from(3));
        nav.shown(30, 100);
        assert_eq!((page(&nav), nav.scroll), (4, 0));
        assert_eq!(nav.jumps, [from(1), from(7), from(2), from(3)]);
        // The pager pops them: here, what the keys ask.
        assert_eq!(press(&mut nav, &[Key::Backspace]), Step::Return);
        assert_eq!((press(&mut nav, &[Key::Char('u')]), nav.jumps.len()), (Step::Continue, 4), "`u` comes back from nowhere");
        assert_eq!(press(&mut nav, &[Key::Escape]), Step::Leave, "Esc leaves, with places to come back to");
        assert_eq!(press(&mut nav, &[Key::Char('5'), Key::Backspace]), Step::Continue, "a number typed is edited first");
        nav.typed.clear();
        nav.search = Some(Search::new(Box::new(search::tests::Fake::of(&["text"])), &nav.pages, nav.count));
        nav.search.as_mut().unwrap().typed('t');
        nav.search.as_mut().unwrap().enter(&search::Screen { top: 4, pages: &[4], near: &[], visible: None });
        assert_eq!((press(&mut nav, &[Key::Char('u')]), nav.search.is_some()), (Step::Continue, true), "`u` clears no search");
        assert_eq!((press(&mut nav, &[Key::Backspace]), nav.search.is_none(), nav.jumps.len()), (Step::Continue, true, 4), "the search first");
        nav.jumps.clear();
        assert_eq!(press(&mut nav, &[Key::Backspace]), Step::Back);
        // Two pages side by side don't scroll: the place's page comes on screen, at its top.
        let mut nav = reader(0, 12, 40, 40);
        nav.grid(2, 1, 8);
        nav.jump(5, Some(0.9), from(0));
        nav.shown(40, 40);
        assert_eq!((nav.on_screen(), nav.scroll, nav.land), (vec![Some(4), Some(5)], 0, None));
        // The last hundred places are kept.
        let mut nav = reader(0, 300, 40, 40);
        for to in 1..=150 {
            nav.jump(to, None, from(to - 1));
        }
        assert_eq!((nav.jumps.len(), nav.jumps.first(), nav.jumps.last()), (MAX_JUMPS, Some(&from(50)), Some(&from(149))));
    }

    #[test]
    fn q_and_ctrl_c_quit_and_r_renders_again() {
        let mut nav = reader(0, 2, 30, 100);
        // Zooming starts at the top of the page.
        press(&mut nav, &[Key::Char(' '), Key::Char('+')]);
        assert_eq!((nav.zoom, nav.scroll), (Zoom::Width, 0));
        press(&mut nav, &[Key::Char('r')]);
        assert!(nav.rerender);
        assert_eq!(press(&mut nav, &[Key::Char('q')]), Step::Quit);
        assert_eq!(press(&mut nav, &[Key::Interrupt]), Step::Quit);
        assert_eq!(press(&mut nav, &[Key::Char('x'), Key::PageUp, Key::End]), Step::Continue);
    }

    /// `c` copies the page the reader is on, by its number in the document; in a list, the tile
    /// chosen. Nothing else moves.
    #[test]
    fn c_copies_the_page_the_reader_is_on_or_the_tile_chosen() {
        let mut nav = reader(4, 10, 40, 40);
        assert_eq!(press(&mut nav, &[Key::Char('c')]), Step::ToClipboard(4));
        assert_eq!(page(&nav), 4);
        // Two side by side: the reader's page, the one zooming and typed numbers anchor on.
        nav.grid(2, 1, 8);
        press(&mut nav, &[Key::Char('n')]);
        assert_eq!((nav.on_screen(), press(&mut nav, &[Key::Char('c')])), (vec![Some(6), Some(7)], Step::ToClipboard(6)));
        // Pages given keep their numbers.
        let mut given = Nav::new(vec![6, 2, 9], 12, Zoom::Auto);
        given.shown(40, 40);
        press(&mut given, &[Key::Char(' ')]);
        assert_eq!(press(&mut given, &[Key::Char('c')]), Step::ToClipboard(2));
        // In a list, the tile chosen; the pager tells a folder's from a file's.
        let mut chosen = tiles(10, 3, 2);
        press(&mut chosen, &[Key::Right, Key::Down]);
        assert_eq!(press(&mut chosen, &[Key::Char('c')]), Step::ToClipboard(4));
        assert_eq!(chosen.at, 4);
        assert_eq!(press(&mut Nav { list: true, ..Nav::new(vec![6, 2, 9], 12, Zoom::Auto) }, &[Key::Char('c')]), Step::ToClipboard(6));
        // Nothing to copy in an empty list; with the keys on screen, `c` only goes back.
        assert_eq!(press(&mut list(0), &[Key::Char('c')]), Step::Continue);
        press(&mut nav, &[Key::Char('?')]);
        assert_eq!((press(&mut nav, &[Key::Char('c')]), nav.help), (Step::Continue, false));
    }

    /// `o` opens the file whose pages these are, from whatever page; in a list, the tile chosen,
    /// which the pager tells a folder's from a file's. Nothing else moves. With the keys on screen,
    /// it only goes back.
    #[test]
    fn o_opens_the_file_from_the_page_the_reader_is_on_or_the_tile_chosen() {
        let mut nav = reader(4, 10, 40, 40);
        assert_eq!(press(&mut nav, &[Key::Char('o')]), Step::Launch(4));
        assert_eq!(page(&nav), 4);
        let mut chosen = tiles(10, 3, 2);
        press(&mut chosen, &[Key::Right, Key::Down]);
        assert_eq!((press(&mut chosen, &[Key::Char('o')]), chosen.at), (Step::Launch(4), 4));
        assert_eq!(press(&mut list(0), &[Key::Char('o')]), Step::Continue);
        press(&mut nav, &[Key::Char('?')]);
        assert_eq!((press(&mut nav, &[Key::Char('o')]), nav.help), (Step::Continue, false));
    }

    /// `P` copies the path of the file whose pages these are, from whatever page; in a list, of the
    /// tile chosen. Nothing moves. With the keys on screen, it only goes back.
    #[test]
    fn capital_p_copies_the_path_from_the_page_the_reader_is_on_or_the_tile_chosen() {
        let mut nav = reader(4, 10, 40, 40);
        assert_eq!(press(&mut nav, &[Key::Char('P')]), Step::CopyPath(4));
        assert_eq!(page(&nav), 4);
        let mut chosen = tiles(10, 3, 2);
        press(&mut chosen, &[Key::Right, Key::Down]);
        assert_eq!((press(&mut chosen, &[Key::Char('P')]), chosen.at), (Step::CopyPath(4), 4));
        assert_eq!(press(&mut list(0), &[Key::Char('P')]), Step::Continue);
        press(&mut nav, &[Key::Char('?')]);
        assert_eq!((press(&mut nav, &[Key::Char('P')]), nav.help), (Step::Continue, false));
    }

    #[test]
    fn an_empty_list_shows_no_page_and_never_panics() {
        let mut nav = Nav::new(Vec::new(), 0, Zoom::Auto);
        nav.grid(2, 1, 1);
        nav.shown(1, 1);
        assert_eq!(nav.on_screen(), [None, None]);
        let keys = [' ', 'b', 'j', 'k', 'n', 'p', 'G', '-', '-', '+', '+', '+', '1'].map(Key::Char);
        press(&mut nav, &keys);
        press(&mut nav, &[Key::Enter]);
        assert!(nav.status("a.pdf", 80, false).contains("no page"));
    }

    /// `line` with each run of spaces made one: what it says, whatever the padding.
    fn squeezed(line: &str) -> String {
        line.split(' ').filter(|w| !w.is_empty()).fold(String::from(" "), |all, w| all + w + " ")
    }

    /// The character the last `needle` in `line` starts at.
    fn column(line: &str, needle: &str) -> usize {
        chars(&line[..line.rfind(needle).unwrap_or_else(|| panic!("{needle:?} in {line:?}"))])
    }

    /// A file opened from a list says its place in the list after the page's (`file 5/12`), the
    /// tile's number in the whole list. A narrow window drops it right after `auto`, before what the
    /// document is laid out at and the zoom; and the right side stays put whatever the tile.
    #[test]
    fn file_place_follows_the_page_and_goes_right_after_auto() {
        let mut nav = Nav { nested: true, in_list: Some((4, 12)), hint: false, ..declaring_both(reader(0, 3, 40, 40), &["width"]) };
        nav.laid = Some("width 72".into());
        nav.settings.auto_reload.set(true);
        let line = |nav: &Nav, cols| squeezed(&nav.status("a.md", cols, false));
        assert_eq!(line(&nav, 120), " a.md page 1/3 · file 5/12 · width 72 · 1 per row · auto · ? help ");
        let dropped: Vec<String> = (20..=120).rev().map(|cols| line(&nav, cols)).collect();
        let gone = |said: &str| dropped.iter().position(|line| !line.contains(said)).unwrap_or(usize::MAX);
        assert!(gone("auto") < gone("file 5/12") && gone("file 5/12") < gone("width 72") && gone("width 72") < gone("per row"), "{dropped:?}");
        assert!(dropped.iter().any(|line| line.contains(" page 1/3 · file 5/12 · width 72 · 1 per row · ? help")));
        // As wide for every tile: the zoom stays where it is.
        let at = column(&nav.status("a.md", 120, false), "per row");
        nav.in_list = Some((0, 12));
        assert_eq!(column(&nav.status("a.md", 120, false), "per row"), at);
        for cols in 0..=200 {
            assert_eq!(chars(&nav.status("a.md", cols, false)), usize::from(cols));
        }
        // A file given alone, or that a link led to, shows its page alone.
        for nav in [reader(0, 3, 40, 40), Nav { nested: true, ..reader(0, 3, 40, 40) }] {
            assert!(!nav.status("a.pdf", 120, false).contains("file"));
        }
    }

    #[test]
    fn the_status_line_fills_the_width_exactly() {
        let nav = reader(2, 12, 40, 40);
        for cols in 0..=200 {
            let line = nav.status("report.pdf", cols, false);
            assert_eq!(chars(&line), usize::from(cols), "{line:?}");
        }
        let wide = nav.status("report.pdf", 120, false);
        assert!(wide.starts_with(" report.pdf  ") && wide.ends_with(" page 3/12      · 1 per row · ? help "), "{wide:?}");
        let mut two = reader(2, 12, 40, 40);
        two.grid(2, 1, 8);
        assert!(two.status("report.pdf", 120, false).ends_with(" pages 3–4/12   · 2 per row · ? help "));
        let mut typing = nav;
        typing.key(Key::Char('7'));
        assert_eq!(typing.status("a.pdf", 80, false), format!("{:<80}", " 7: g page · . per row"));
    }

    /// A file changed on disk is said first on the status line, with the key that reloads it, before
    /// any message, and cut last; the terminal gets it black on yellow and the rest in reverse video,
    /// the line as wide as the window whatever it is. A file gone from disk says so; none, nothing.
    #[test]
    fn the_status_line_warns_of_a_file_changed_on_disk() {
        const YELLOW: &str = "\x1b[0;1;30;43m";
        let painted = |nav: &Nav, cols| String::from_utf8(nav.painted("report.pdf", cols, false)).unwrap();
        let mut nav = reader(2, 12, 40, 40);
        assert!(!painted(&nav, 120).contains(YELLOW) && !nav.status("report.pdf", 120, false).contains("disk"));
        nav.disk = Disk::Changed;
        nav.message = Some("a page's warning".into());
        let line = nav.status("report.pdf", 120, false);
        assert!(line.starts_with(" report.pdf  ") && line.contains("  changed on disk, r reloads  a page's warning  "), "{line:?}");
        assert!(painted(&nav, 120).contains(&format!("{YELLOW}changed on disk, r reloads\x1b[0;7m  a page's warning")), "{:?}", painted(&nav, 120));
        for cols in 0..=200 {
            assert_eq!(chars(&nav.status("report.pdf", cols, false)), usize::from(cols));
            let painted = painted(&nav, cols);
            let shown = painted.replace(YELLOW, "").replace("\x1b[0;7m", "").replace("\x1b[7m", "").replace("\x1b[0m", "");
            assert_eq!(shown, nav.status("report.pdf", cols, false), "only colours are added");
        }
        // Narrow, the message goes before the warning, which then says less.
        assert!(nav.status("report.pdf", 70, false).starts_with(" changed on disk, r reloads  …  "), "{:?}", nav.status("report.pdf", 70, false));
        assert!(nav.status("report.pdf", 50, false).starts_with("   changed    page"), "{:?}", nav.status("report.pdf", 50, false));
        nav.disk = Disk::Gone;
        assert!(painted(&nav, 120).contains(&format!("{YELLOW}gone from disk\x1b[0;7m")));
    }

    /// While a number is typed, the status line is the number and the keys that take it here, and
    /// nothing else: on a file's pages `g` and `.`; on a document, its settings with numbers too, by
    /// their names, the font's on `+` first; in a list `Enter` and `.`; with `--pages`, no setting that
    /// lays out again. Cut to fit, the last keys first, and as wide as the window whatever it is.
    #[test]
    fn a_number_typed_says_the_keys_that_take_it() {
        let typed = |mut nav: Nav, digits: &str| {
            for c in digits.chars() {
                nav.key(Key::Char(c));
            }
            nav
        };
        let pdf = typed(reader(0, 12, 40, 40), "7");
        assert_eq!(pdf.status("report.pdf", 60, true), format!("{:<60}", " 7: g page · . per row"), "the name, the place, the zoom gone");
        let doc = typed(declaring_font(reader(0, 12, 40, 40), &["shade", "font", "width"], Some(170)), "72");
        assert_eq!(doc.status("a.md", 80, false).trim_end(), " 72: g page · . per row · + font · ] width");
        // Cut to fit: the last keys go first, then all but the number.
        assert_eq!(doc.status("a.md", 30, false), format!("{:<30}", " 72: g page · . per row"));
        assert_eq!(doc.status("a.md", 12, false), format!("{:<12}", " 72: g page"));
        assert_eq!(doc.status("a.md", 5, false), " 72: ");
        let picked = typed(Nav { picked: true, ..declaring_font(reader(0, 12, 40, 40), &["font", "width"], Some(170)) }, "3");
        assert_eq!(picked.status("a.md", 80, false).trim_end(), " 3: g page · . per row");
        let list = typed(declaring_font(Nav { list: true, ..reader(0, 12, 40, 40) }, &["font", "width"], Some(170)), "4");
        assert_eq!(list.status("", 80, false).trim_end(), " 4: enter tile · . per row");
        let long = typed(doc, "9999999");
        for cols in 0..=120 {
            assert_eq!(chars(&long.status("a.md", cols, false)), usize::from(cols));
        }
    }

    /// Where the reader is, the zoom and the key for the keys stay where they are whatever the
    /// reader does: whatever the page, the name, the message, the zoom or the rendering.
    #[test]
    fn the_right_side_of_the_status_line_never_moves() {
        let long = "a file name long enough to fill most of a window, and then some more.pdf";
        let mut nav = reader(0, 120, 40, 40);
        let at = column(&nav.status("a.pdf", 100, false), "page 1/120");
        for (page, per_row) in [(0, 1), (8, 1), (9, 2), (98, 2), (99, 1), (119, 8)] {
            nav.go(page);
            nav.grid(per_row, 1, 8);
            for name in ["a.pdf", long] {
                for message in [None, Some("no page 999 (1–120)")] {
                    nav.message = message.map(String::from);
                    for rendering in [false, true] {
                        let line = nav.status(name, 100, rendering);
                        assert_eq!(column(&line, "page"), at, "{line:?}");
                        assert_eq!(chars(&line), 100);
                        assert!(line.ends_with(" per row · ? help "), "{line:?}");
                    }
                }
            }
        }
        nav.zoom = Zoom::Width;
        nav.grid(1, 1, 8);
        nav.message = None;
        assert!(nav.status("a.pdf", 100, false).ends_with(" page 120/120      · width     · ? help "));
        // A message cuts the name short, in its middle, and stays whole itself.
        nav.message = Some("no page 999 (1–120)".into());
        let told = nav.status(long, 100, false);
        assert!(told.starts_with(" a file name long …hen some more.pdf  no page 999 (1–120)    page 120/120 "), "{told:?}");
        assert_eq!(column(&told, "page 120/120"), at);
    }

    #[test]
    fn the_keys_are_reminded_of_until_the_first_one_and_then_the_key_for_them() {
        let mut nav = reader(4, 13, 40, 40);
        let first = nav.status("report.pdf", 120, false);
        assert!(first.contains(&format!("  {}  ", KEYS[0])) && first.ends_with(" · ? help "), "{first:?}");
        // As much of the reminder as fits, or none.
        assert!(nav.status("report.pdf", 70, false).contains(&format!("  {}  ", KEYS[3])));
        assert!(!nav.status("report.pdf", 50, false).contains("quit"));
        nav.key(Key::Char('x'));
        let after = nav.status("report.pdf", 120, false);
        assert!(!after.contains("quit") && after.ends_with(" · ? help "), "{after:?}");
        // A narrow window drops the zoom, then the key and the padding; the place stays whole as
        // long as it can.
        assert_eq!(nav.status("report.pdf", 30, false), " …f   page 5/13      · ? help ");
        assert_eq!(nav.status("report.pdf", 18, false), " r…df   page 5/13 ");
        assert_eq!(nav.status("report.pdf", 8, false), "  page 5");
    }

    #[test]
    fn a_name_too_long_keeps_its_start_and_its_end() {
        assert_eq!(cut("IMG_20240817_2041.jpg", 12), "IMG_2…41.jpg");
        assert_eq!(cut("IMG_20240817_2042.jpg", 11), "IMG_2…2.jpg");
        assert_eq!(cut("short", 5), "short");
        assert_eq!(cut("rapport-été.pdf", 6), "ra…pdf");
        assert_eq!((cut("ab", 1), cut("ab", 0), cut("", 0)), ("…".into(), String::new(), String::new()));
    }

    #[test]
    fn question_mark_shows_the_keys_and_any_key_goes_back() {
        let mut nav = reader(3, 12, 40, 40);
        press(&mut nav, &[Key::Char('?')]);
        assert!(nav.help);
        // That key only goes back: n doesn't turn the page, q doesn't quit, Esc doesn't either.
        for key in [Key::Char('n'), Key::Char('q'), Key::Escape] {
            assert_eq!(press(&mut nav, &[key]), Step::Continue);
            assert_eq!((nav.help, page(&nav)), (false, 3), "{key:?}");
            press(&mut nav, &[Key::Char('?')]);
        }
        // Ctrl-C quits all the same.
        assert_eq!(press(&mut nav, &[Key::Interrupt]), Step::Quit);
    }

    #[test]
    fn the_status_line_never_carries_an_escape_sequence() {
        let mut nav = reader(0, 3, 40, 40);
        // A file name and an error message that would write to the clipboard (OSC 52).
        nav.message = Some("page 1: renderer crashed: \x1b]52;c;cHduZWQ=\x07".into());
        let line = nav.status("evil\x1b]52;c;cHduZWQ=\x07.pdf", 200, false);
        assert!(!line.chars().any(char::is_control), "{line:?}");
        assert_eq!(chars(&line), 200);
        nav.message = None;
        assert!(nav.status("a.pdf", 80, true).contains("… page 1/3 "));
    }

    /// Page `page` sent as image `id`, `mb` megabytes of pixels, with `warning`.
    fn sent(page: usize, id: u32, mb: u32, warning: Option<&str>) -> Sent {
        let view = View { level: 0, page, fit: Fit::Page, cols: 50, rows: 40, size: FALLBACK_SIZE };
        Sent { view, id, cols: 50, rows: 40, width: 1024, height: mb * 256, warning: warning.map(String::from), text: Vec::new(), tint: 0 }
    }

    #[test]
    fn pages_kept_in_the_terminal_stay_under_the_count_and_the_budget() {
        let mut kept: Vec<Sent> = (0..4).map(|p| sent(p, p as u32 + 1, 10, None)).collect();
        let screen = [Some(kept[0].view), None];
        // 40 MB kept, 10 more coming: under 64, nothing goes.
        assert!(make_room(&mut kept, 10 << 20, 64 << 20, MAX_SENT, &screen).is_empty());
        // Under 32: the least recently shown go first, never the page on screen.
        assert_eq!(make_room(&mut kept, 10 << 20, 32 << 20, MAX_SENT, &screen), [2, 3]);
        assert_eq!(kept.iter().map(|s| s.id).collect::<Vec<_>>(), [1, 4]);
        // A page bigger than the whole budget: all but the screen go, and it goes in anyway.
        assert_eq!(make_room(&mut kept, 100 << 20, 32 << 20, MAX_SENT, &screen), [4]);
        assert_eq!(kept.len(), 1);
        // And never more than the most pages kept, however small: a grid's screens keep more.
        let mut many: Vec<Sent> = (0..MAX_SENT).map(|p| sent(p, p as u32, 1, None)).collect();
        assert!(make_room(&mut many, 1, u64::MAX, 4 * MAX_SENT, &[]).is_empty());
        assert_eq!(make_room(&mut many, 1, u64::MAX, MAX_SENT, &[None, None]), [0]);
        // Sizes that would overflow don't.
        let mut huge = vec![Sent { width: u32::MAX, height: u32::MAX, ..sent(0, 1, 1, None) }];
        assert_eq!(make_room(&mut huge, u64::MAX, BUDGET, MAX_SENT, &[None, None]), [1]);
    }

    /// A page sent again with another tint takes the place of the one sent before: once it is
    /// placed, every other image of that page goes, and only of that page; about to be sent while
    /// off screen, they all go.
    #[test]
    fn a_page_sent_again_takes_the_place_of_the_one_before() {
        let tinted = |page: usize, id: u32, tint: u64| Sent { tint, ..sent(page, id, 1, None) };
        let mut kept = vec![tinted(0, 1, 0), tinted(1, 2, 0), tinted(0, 3, 7), tinted(0, 4, 9)];
        let view = kept[0].view;
        assert_eq!(outdated(&mut kept, &[(4, 1)]), [1, 3]);
        assert_eq!(kept.iter().map(|s| (s.id, s.tint)).collect::<Vec<_>>(), [(2, 0), (4, 9)]);
        assert!(outdated(&mut kept, &[(4, 1)]).is_empty(), "nothing more to go");
        // The one placed is the one with the tint of now, whichever was sent last; while none has it,
        // the last sent, which stays up until the right one comes.
        let kept = vec![tinted(0, 1, 7), tinted(1, 2, 0), tinted(0, 3, 9)];
        let id = |key| shown(&kept, view, key).map(|s| s.id);
        assert_eq!((id(7), id(9), id(5), shown(&kept, sent(4, 9, 1, None).view, 7).map(|s| s.id)), (Some(1), Some(3), Some(3), None));
    }

    /// A page sent again while its old copy is on screen is held beside it until placed, so the two
    /// count against what the terminal keeps: beside what the screen holds already it is sent only
    /// if all of it fits; otherwise it waits for an old copy on its way out, if that makes the
    /// room; and otherwise goes first. With no copy on screen it is sent as any page is.
    #[test]
    fn a_page_sent_again_fits_the_budget_beside_its_old_copy_or_waits_or_goes_first() {
        // The rule, whatever the pager's own budget is: here 192 MiB.
        const BUDGET: u64 = 192 << 20;
        let mib = |n: u64| n << 20;
        // Two pages of 61 MiB on screen, 122 held, each to be sent again: the first beside all of it
        // (183), the second not beside that (244), until the first's old copy has gone (122 again).
        assert_eq!(replacing(mib(61), mib(61), mib(122), 0, BUDGET), Replace::Beside);
        assert_eq!(replacing(mib(61), mib(61), mib(183), mib(61), BUDGET), Replace::Wait);
        assert_eq!(replacing(mib(61), mib(61), mib(122), 0, BUDGET), Replace::Beside);
        // Three of 51 MiB, 153 held: a fourth image never fits, and nothing is on its way out, so
        // waiting would be for ever. Each goes first, and the three are held again, never four.
        assert_eq!(replacing(mib(51), mib(51), mib(153), 0, BUDGET), Replace::Instead);
        // Nor does it wait for room that wouldn't be enough: 30 MiB to go, 12 short.
        assert_eq!(replacing(mib(51), mib(51), mib(183), mib(30), BUDGET), Replace::Instead);
        assert_eq!(replacing(mib(51), mib(51), mib(183), mib(42), BUDGET), Replace::Wait, "to the byte");
        // A page past half of what the terminal keeps, alone on screen, never beside itself.
        assert_eq!(replacing(mib(100), mib(100), mib(100), 0, BUDGET), Replace::Instead);
        assert_eq!(replacing(mib(20), mib(20), mib(20), 0, MIN_BUDGET), Replace::Instead);
        assert_eq!(replacing(mib(16), mib(16), mib(16), 0, MIN_BUDGET), Replace::Beside, "to the byte");
        // No copy on screen: as any page, the budget the caller's own.
        let unplaced = (replacing(0, mib(61), mib(183), 0, BUDGET), replacing(0, u64::MAX, u64::MAX, 0, BUDGET));
        assert_eq!(unplaced, (Replace::Beside, Replace::Beside));
        assert_eq!(replacing(u64::MAX, u64::MAX, u64::MAX, u64::MAX, BUDGET), Replace::Wait, "sizes that would overflow don't");
        assert_eq!(replacing(u64::MAX, u64::MAX, u64::MAX, 0, BUDGET), Replace::Instead);
        // Taken out whole for one that goes first.
        let mut all = vec![sent(0, 1, 10, None), sent(1, 2, 10, None), sent(0, 3, 10, None)];
        let view = all[0].view;
        assert_eq!((superseded(&mut all, view), all.iter().map(|s| s.id).collect::<Vec<_>>()), (vec![1, 3], vec![2]));
        // What is on screen of a page, and what isn't.
        let tinted = |page: usize, id: u32, tint: u64| Sent { tint, ..sent(page, id, 10, None) };
        let mut kept = vec![tinted(0, 1, 0), tinted(1, 2, 0), tinted(0, 3, 7), tinted(2, 4, 0), tinted(2, 5, 3)];
        let (first, third) = (kept[0].view, kept[3].view);
        let placed = [(1, 1), (2, 2)];
        assert_eq!((displayed(&kept, first, &placed), displayed(&kept, third, &placed), displayed(&kept, first, &[])), (mib(10), 0, 0));
        // A copy nobody sees goes as its page is sent again; one placed stays.
        assert_eq!((unseen(&mut kept, third, &placed), unseen(&mut kept, first, &placed)), (vec![4, 5], vec![3]));
        assert_eq!(kept.iter().map(|s| s.id).collect::<Vec<_>>(), [1, 2]);
        // Placed: of each page held twice, the one on screen stays, or with none on screen the last sent.
        let mut kept = vec![tinted(0, 1, 0), tinted(1, 2, 0), tinted(0, 3, 7), tinted(2, 4, 0), tinted(2, 5, 3), tinted(3, 6, 0)];
        assert_eq!(outdated(&mut kept, &[(3, 1), (2, 2)]), [1, 4]);
        assert_eq!(kept.iter().map(|s| s.id).collect::<Vec<_>>(), [2, 3, 5, 6]);
        assert!(outdated(&mut kept, &[(3, 1), (2, 2)]).is_empty() && outdated(&mut kept, &[]).is_empty());
        // The older of two on screen: placed, it stays, and the newer goes.
        let mut kept = vec![tinted(0, 1, 7), tinted(0, 3, 9)];
        assert_eq!(outdated(&mut kept, &[(1, 1)]), [3]);
    }

    #[test]
    fn a_page_takes_four_bytes_a_pixel() {
        // US Letter at 2 px per point: 1224 × 1584 pixels.
        assert_eq!(pixel_bytes((612.0, 792.0), 2.0), 1224 * 1584 * 4);
        assert_eq!(pixel_bytes((0.5, 0.5), 1.0), 4, "a part of a pixel is a pixel");
        assert_eq!(pixel_bytes((f32::MAX, 1.0), 2.0), 0, "an endless side counts for nothing");
        assert_eq!(pixel_bytes((1e6, 1e6), 1.0), 8192 * 8192 * 4);
        assert_eq!(pixel_bytes((f32::NAN, -5.0), 1.0), 0);
    }

    #[test]
    fn the_status_line_names_what_is_wrong_with_a_page_on_screen_whenever_it_is() {
        let kept = [sent(0, 1, 1, None), sent(1, 2, 1, Some("page 2: content past the page's safety budget was skipped"))];
        let view = |page| Some(View { level: 0, page, fit: Fit::Page, cols: 50, rows: 40, size: FALLBACK_SIZE });
        // Page 2 was rendered ahead with something skipped: said when it shows, not before.
        assert_eq!(note(&[view(0), None], &kept, &[]), None);
        assert_eq!(note(&[view(1), None], &kept, &[]).as_deref(), Some("page 2: content past the page's safety budget was skipped"));
        assert!(note(&[view(0), view(1)], &kept, &[]).is_some());
        // A failure first.
        let failed = [(view(0).unwrap(), "page 1: broken".to_string())];
        assert_eq!(note(&[view(0), view(1)], &kept, &failed).as_deref(), Some("page 1: broken"));
    }

    #[test]
    fn source_rows_follow_the_scroll() {
        let view = View { level: 0, page: 0, fit: Fit::Width, cols: 50, rows: 40, size: FALLBACK_SIZE };
        let shown = Sent { view, id: 1, cols: 50, rows: 100, width: 1000, height: 2000, warning: None, text: Vec::new(), tint: 0 };
        assert_eq!(source_rows(&shown, 0, 30), Rect { x: 0, y: 0, w: 1000, h: 600 });
        assert_eq!(source_rows(&shown, 70, 30), Rect { x: 0, y: 1400, w: 1000, h: 600 });
        // Never past the bottom, whatever it is asked.
        let past = source_rows(&shown, u16::MAX, 30);
        assert_eq!((past.y, past.h), (2000, 0));
        let empty = Sent { rows: 0, height: 0, ..shown };
        assert_eq!(source_rows(&empty, 5, 5), Rect { x: 0, y: 0, w: 1000, h: 0 });
    }

    /// The names of a list's tiles, 1 to 8.
    const PHOTOS: [&str; 8] = ["Beach.jpg", "city.png", "beach-2.jpg", "trip/", "Café.jpg", "notes.pdf", "BEACH/", "zoo.png"];

    /// A list of tiles named `names`, all of them, four to a row in two rows, after a draw.
    fn named<S: AsRef<str>>(names: &[S]) -> Nav {
        let mut nav = Nav { names: names.iter().map(|name| fold(name.as_ref())).collect(), ..list(names.len()) };
        nav.grid(4, 2, 8);
        nav.shown(10, 10);
        nav
    }

    /// `text` typed, a key a character: what the first key that asks more than a move asks.
    fn type_in(nav: &mut Nav, text: &str) -> Step {
        press(nav, &text.chars().map(Key::Char).collect::<Vec<_>>())
    }

    /// The tiles the reader moves among, and the one chosen.
    fn matching(nav: &Nav) -> (Vec<usize>, Option<usize>) {
        (nav.pages.clone(), nav.pages.get(nav.at).copied())
    }

    /// Whether a filter is being typed.
    fn typing(nav: &Nav) -> bool {
        nav.filter.as_ref().is_some_and(|filter| filter.typing)
    }

    /// The filter's text.
    fn filter_text(nav: &Nav) -> Option<&str> {
        nav.filter.as_ref().map(|filter| filter.text.as_str())
    }

    #[test]
    fn slash_narrows_a_list_to_the_names_that_hold_what_is_typed_as_it_is_typed() {
        let mut nav = named(&PHOTOS);
        assert_eq!(press(&mut nav, &[Key::Char('/')]), Step::Continue);
        // Nothing typed yet: every tile.
        assert_eq!((typing(&nav), matching(&nav)), (true, ((0..8).collect(), Some(0))));
        type_in(&mut nav, "b");
        assert_eq!(matching(&nav), (vec![0, 2, 6], Some(0)));
        // Upper and lower case alike, in the names and in what is typed. The tile chosen no longer
        // matches: the next that does is chosen.
        type_in(&mut nav, "EACH-");
        assert_eq!(matching(&nav), (vec![2], Some(2)));
        // It still matches: it stays chosen.
        press(&mut nav, &[Key::Backspace]);
        assert_eq!(matching(&nav), (vec![0, 2, 6], Some(2)));
        // A folder's name ends with `/`.
        type_in(&mut nav, "/");
        assert_eq!((filter_text(&nav), matching(&nav)), (Some("bEACH/"), (vec![6], Some(6))));
    }

    #[test]
    fn while_a_filter_is_typed_every_key_that_types_a_character_is_text() {
        let mut nav = declaring(named(&PHOTOS), true);
        let zoom = nav.zoom;
        press(&mut nav, &[Key::Char('/')]);
        // Keys that quit, move, zoom, go up, show the keys or type a number, elsewhere.
        assert_eq!(type_in(&mut nav, "q j1?u gG+-/rcd"), Step::Continue);
        assert_eq!(filter_text(&nav), Some("q j1?u gG+-/rcd"));
        assert_eq!(nav.settings.values.get(), Values::default(), "typed, a setting's key is a letter of the filter");
        assert_eq!((nav.help, nav.zoom, nav.typed.as_str(), nav.rerender, typing(&nav)), (false, zoom, "", false, true));
        // A control character isn't, nor Ctrl or Alt with a character: Ctrl-L renders again, and
        // Ctrl-C still quits.
        press(&mut nav, &[Key::Char('\u{1b}'), Key::Ctrl('n'), Key::Alt('v'), Key::Alt('q')]);
        assert_eq!((nav.rerender, filter_text(&nav), typing(&nav)), (false, Some("q j1?u gG+-/rcd"), true));
        press(&mut nav, &[Key::Ctrl('l')]);
        assert_eq!((nav.rerender, filter_text(&nav)), (true, Some("q j1?u gG+-/rcd")));
        assert_eq!(press(&mut nav, &[Key::Interrupt]), Step::Quit);
    }

    #[test]
    fn while_a_filter_is_typed_the_keys_that_move_move_among_the_matches() {
        let mut nav = named(&PHOTOS);
        type_in(&mut nav, "/b");
        for (key, chosen) in [(Key::Right, 2), (Key::End, 6), (Key::Left, 2), (Key::Home, 0), (Key::Down, 0), (Key::PageDown, 6), (Key::PageUp, 0)] {
            assert_eq!(press(&mut nav, &[key]), Step::Continue, "{key:?}");
            assert_eq!((matching(&nav).1, typing(&nav)), (Some(chosen), true), "{key:?}");
        }
    }

    #[test]
    fn enter_keeps_the_filter_and_the_lists_keys_move_among_the_matches() {
        let mut nav = named(&PHOTOS);
        type_in(&mut nav, "/b");
        assert_eq!(press(&mut nav, &[Key::Enter]), Step::Continue, "Enter keeps the filter, and opens nothing");
        assert!(!typing(&nav) && nav.filter.is_some());
        for (keys, chosen) in [(&[Key::Char('l')][..], 2), (&[Key::Char('G')], 6), (&[Key::Char('g')], 0), (&[Key::Char('l'); 3], 6)] {
            press(&mut nav, keys);
            assert_eq!(matching(&nav).1, Some(chosen), "{keys:?}");
        }
        assert_eq!(press(&mut nav, &[Key::Enter]), Step::Open(6));
        // `/` again: a new filter, from nothing, every tile matching until a letter is typed.
        press(&mut nav, &[Key::Char('/')]);
        assert_eq!((filter_text(&nav), typing(&nav), matching(&nav).0), (Some(""), true, (0..8).collect()));
        type_in(&mut nav, "e");
        assert_eq!((filter_text(&nav), typing(&nav), matching(&nav).0), (Some("e"), true, vec![0, 2, 5, 6]));
    }

    #[test]
    fn with_a_filter_kept_esc_and_backspace_clear_it_before_they_go_back() {
        for key in [Key::Escape, Key::Backspace] {
            let mut nav = named(&PHOTOS);
            type_in(&mut nav, "/b");
            press(&mut nav, &[Key::Enter, Key::Char('G')]);
            assert_eq!(press(&mut nav, &[key]), Step::Continue, "{key:?}");
            // Every tile again, the one chosen still chosen.
            assert_eq!((nav.filter.is_none(), matching(&nav)), (true, ((0..8).collect(), Some(6))), "{key:?}");
            let then = if key == Key::Escape { Step::Leave } else { Step::Back };
            assert_eq!(press(&mut nav, &[key]), then, "{key:?}");
        }
        // A number being typed goes first, as without a filter.
        let mut nav = named(&PHOTOS);
        type_in(&mut nav, "/b");
        press(&mut nav, &[Key::Enter, Key::Char('7'), Key::Escape]);
        assert_eq!((nav.typed.as_str(), filter_text(&nav)), ("", Some("b")));
    }

    #[test]
    fn esc_while_a_filter_is_typed_puts_back_what_was_there_before_the_slash() {
        let mut nav = named(&PHOTOS);
        press(&mut nav, &[Key::Char('l'); 5]);
        type_in(&mut nav, "/be");
        assert_eq!(matching(&nav), (vec![0, 2, 6], Some(6)));
        assert_eq!(press(&mut nav, &[Key::Escape]), Step::Continue);
        assert_eq!((nav.filter.is_none(), matching(&nav)), (true, ((0..8).collect(), Some(5))));
        // With a filter kept: that filter, and the tile chosen then.
        type_in(&mut nav, "/b");
        press(&mut nav, &[Key::Enter, Key::Char('g')]);
        type_in(&mut nav, "/beach-");
        assert_eq!(matching(&nav), (vec![2], Some(2)));
        assert_eq!(press(&mut nav, &[Key::Escape]), Step::Continue);
        assert_eq!((filter_text(&nav), typing(&nav), matching(&nav)), (Some("b"), false, (vec![0, 2, 6], Some(0))));
    }

    #[test]
    fn backspace_or_enter_with_nothing_typed_leaves_no_filter() {
        let mut nav = named(&PHOTOS);
        assert_eq!(press(&mut nav, &[Key::Char('/'), Key::Backspace]), Step::Continue, "Backspace doesn't go back");
        assert!(nav.filter.is_none());
        assert_eq!(press(&mut nav, &[Key::Char('/'), Key::Enter]), Step::Continue, "Enter opens nothing");
        assert!(nav.filter.is_none());
        assert_eq!(press(&mut nav, &[Key::Enter]), Step::Open(0));
        // Nor past what was typed, from a filter kept or not.
        type_in(&mut nav, "/ab");
        press(&mut nav, &[Key::Backspace, Key::Backspace]);
        assert_eq!((typing(&nav), filter_text(&nav)), (true, Some("")));
        press(&mut nav, &[Key::Backspace]);
        assert!(nav.filter.is_none());
        type_in(&mut nav, "/b");
        assert_eq!(press(&mut nav, &[Key::Enter, Key::Char('/'), Key::Backspace]), Step::Continue);
        assert_eq!((nav.filter.is_none(), nav.pages.len()), (true, 8), "the filter kept is gone too");
    }

    #[test]
    fn a_filter_that_matches_nothing_says_so_and_every_key_still_works() {
        let mut nav = named(&PHOTOS);
        type_in(&mut nav, "/xyz");
        assert_eq!(matching(&nav), (vec![], None));
        assert!(squeezed(&nav.status("", 100, false)).contains(" /xyz ⏎ keep · esc cancel no match · 4 per row "));
        press(&mut nav, &[Key::Enter]);
        assert_eq!((nav.on_screen(), nav.around(AHEAD, BEHIND)), (vec![None; 8], vec![]));
        assert!(squeezed(&nav.status("", 100, false)).ends_with(" /xyz no match · 4 per row · ? help "));
        for key in [Key::Left, Key::Right, Key::Up, Key::Down, Key::PageDown, Key::PageUp, Key::Home, Key::End, Key::Enter]
            .into_iter()
            .chain([' ', 'b', 'n', 'p', 'j', 'k', 'g', 'G', '+', '-', '?', 'x'].map(Key::Char))
        {
            assert_eq!(press(&mut nav, &[key]), Step::Continue, "{key:?}");
            assert_eq!(matching(&nav), (vec![], None), "{key:?}");
            for cols in 0..=120 {
                assert_eq!(chars(&nav.status("", cols, false)), usize::from(cols));
            }
        }
        press(&mut nav, &[Key::Char('3'), Key::Enter]);
        assert_eq!(nav.message.as_deref(), Some("tile 3 doesn't match /xyz"));
        // Back to a filter that matches: near the tile chosen before none did.
        let mut nav = named(&PHOTOS);
        press(&mut nav, &[Key::Char('l'); 3]);
        type_in(&mut nav, "/t");
        assert_eq!(matching(&nav), (vec![1, 3, 5], Some(3)));
        type_in(&mut nav, "x");
        assert_eq!(matching(&nav), (vec![], None));
        press(&mut nav, &[Key::Backspace]);
        assert_eq!(matching(&nav), (vec![1, 3, 5], Some(3)));
    }

    /// A number is the list's, filtered or not, as with the tiles given: `12 Enter` chooses the
    /// 12th tile if it matches.
    #[test]
    fn a_number_typed_in_a_filtered_list_is_still_the_lists() {
        let mut nav = named(&PHOTOS);
        type_in(&mut nav, "/b");
        press(&mut nav, &[Key::Enter, Key::Char('7'), Key::Enter]);
        assert_eq!((matching(&nav).1, nav.message.as_deref()), (Some(6), None));
        press(&mut nav, &[Key::Char('2'), Key::Enter]);
        assert_eq!((matching(&nav).1, nav.message.as_deref()), (Some(6), Some("tile 2 doesn't match /b")));
        press(&mut nav, &[Key::Char('9'), Key::Char('9'), Key::Enter]);
        assert_eq!(nav.message.as_deref(), Some("no tile 99 (1–8)"));
    }

    #[test]
    fn a_filter_narrows_the_tiles_given_and_keeps_their_order() {
        // `--pages 7,3,1,6`.
        let mut nav = named(&PHOTOS);
        nav.pages = vec![6, 2, 0, 5];
        type_in(&mut nav, "/b");
        assert_eq!(matching(&nav), (vec![6, 2, 0], Some(6)));
        assert!(squeezed(&nav.status("", 120, false)).contains(" 7/8 · 1 of 3 · 4 per row "));
        press(&mut nav, &[Key::Enter, Key::Char('6'), Key::Enter]);
        assert_eq!(nav.message.as_deref(), Some("tile 6 doesn't match /b"));
        press(&mut nav, &[Key::Char('2'), Key::Enter]);
        assert_eq!(nav.message.as_deref(), Some("tile 2 isn't one of the tiles given"));
        // Cleared, the tiles given, not the list's.
        press(&mut nav, &[Key::Char('G'), Key::Escape]);
        assert_eq!(matching(&nav), (vec![6, 2, 0, 5], Some(0)));
        assert!(squeezed(&nav.status("", 120, false)).contains(" 1/8 · 3 of 4 · 4 per row "));
    }

    #[test]
    fn the_status_line_shows_the_filter_and_where_the_reader_is_among_the_matches() {
        let mut nav = named(&PHOTOS);
        press(&mut nav, &[Key::Char('/')]);
        let line = nav.status("Beach.jpg", 100, false);
        assert!(squeezed(&line).contains(" Beach.jpg / ⏎ keep · esc cancel 1/8 · 1 of 8 · 4 per row · ? help "), "{line:?}");
        let at = column(&line, "1/8");
        type_in(&mut nav, "beach");
        let line = nav.status("Beach.jpg", 100, false);
        assert!(squeezed(&line).contains(" Beach.jpg /beach ⏎ keep · esc cancel 1/8 · 1 of 3 · 4 per row "), "{line:?}");
        // Where the reader is stays where it was, whatever matches.
        assert_eq!(column(&line, "1/8"), at);
        type_in(&mut nav, "x");
        assert_eq!(column(&nav.status("", 100, false), "no match"), at);
        // A narrow window drops the keys first.
        press(&mut nav, &[Key::Backspace]);
        let narrow = nav.status("Beach.jpg", 60, false);
        assert!(narrow.contains("  /beach  ") && !narrow.contains("keep"), "{narrow:?}");
        // Kept, the filter, when there is nothing else to say.
        press(&mut nav, &[Key::Enter]);
        assert!(squeezed(&nav.status("Beach.jpg", 100, false)).contains(" Beach.jpg /beach 1/8 · 1 of 3 · "));
        press(&mut nav, &[Key::Char('4')]);
        assert_eq!(nav.status("Beach.jpg", 100, false).trim_end(), " 4: enter tile · . per row");
        // Whatever is typed, the line is exactly as wide as the window.
        type_in(&mut nav, "/ünïcödé, 写真 and more");
        for cols in 0..=200 {
            let line = nav.status("Beach.jpg", cols, false);
            assert_eq!(chars(&line), usize::from(cols), "{line:?}");
            assert!(!line.chars().any(char::is_control), "{line:?}");
        }
    }

    /// A reader on the first of five pages, whose text is a chunk a page: `Title, page N`. And the
    /// text, to say what it gives and when.
    fn searching() -> (Nav, Rc<search::tests::Fake>) {
        let fake = search::tests::Fake::of(&["Title, page 1", "Title, page 2", "Title, page 3", "Title, page 4", "Title, page 5"]);
        (reader(0, 5, 40, 40), fake)
    }

    /// `keys` pressed as the pager takes them: `/` asks the source for its text, here `texts`, and
    /// what there is to read is read and matched after each key.
    fn search_keys(nav: &mut Nav, texts: &Rc<search::tests::Fake>, keys: &[Key]) -> Step {
        // Until two passes in a row have no news: what one asks for, the next is given.
        let news = |nav: &mut Nav| {
            let (said, drawn) = nav.search_on(&search::tests::square);
            said || drawn
        };
        let mut first = Step::Continue;
        for key in keys {
            let mut step = nav.key(*key);
            if step == Step::Search {
                nav.start_search(Some(Box::new(texts.clone())));
                step = Step::Continue;
            }
            while news(nav) | news(nav) {}
            if first == Step::Continue {
                first = step;
            }
        }
        // With no key, the passes alone: after keys pressed together, with none between them.
        while news(nav) | news(nav) {}
        first
    }

    /// `text` typed after `/`, as [`search_keys`] presses keys.
    fn search_for(nav: &mut Nav, texts: &Rc<search::tests::Fake>, text: &str) -> Step {
        search_keys(nav, texts, &text.chars().map(Key::Char).collect::<Vec<_>>())
    }

    /// What the status line says of the search, and nothing else of it.
    fn searched(nav: &Nav) -> String {
        let line = squeezed(&nav.status("a.pdf", 120, false));
        let said = line.trim_start_matches(" a.pdf ");
        said[..said.rfind(" page").unwrap_or(said.len())].to_owned()
    }

    /// `/` in a file's pages opens a prompt: what is typed is counted in the text, the view
    /// staying where it is; Enter goes to the first match from the top of the screen and keeps the
    /// search, which the status line says, with the match the reader is on.
    #[test]
    fn slash_in_a_files_pages_searches_its_text_and_enter_goes_to_the_first_match() {
        let (mut nav, texts) = searching();
        assert_eq!(nav.key(Key::Char('/')), Step::Search, "the pager's to ask the source");
        assert_eq!(search_for(&mut nav, &texts, "/page 3"), Step::Continue);
        assert_eq!((page(&nav), searched(&nav)), (0, "/page 3 1 ⏎ search · esc cancel".into()), "counted, the view where it was");
        search_keys(&mut nav, &texts, &[Key::Enter]);
        assert_eq!((page(&nav), searched(&nav)), (2, "/page 3 1/1".into()));
        assert!(nav.search.as_ref().is_some_and(|search| !search.typing()));
        // From the top of the screen, not of the file: on page 4, the first match is page 4's.
        let (mut nav, texts) = searching();
        nav.go(3);
        search_for(&mut nav, &texts, "/PAGE");
        search_keys(&mut nav, &texts, &[Key::Enter]);
        assert_eq!((page(&nav), searched(&nav)), (3, "/PAGE 4/5".into()));
        // A number typed before `/` is dropped.
        let (mut nav, texts) = searching();
        search_for(&mut nav, &texts, "4/e 2");
        search_keys(&mut nav, &texts, &[Key::Enter]);
        assert_eq!((page(&nav), nav.typed.as_str(), searched(&nav)), (1, "", "/e 2 1/1".into()));
    }

    /// With a search kept, `n` and `N` go from match to match, round the ends, saying so; a
    /// number first goes that many on; the arrows still turn pages; and paged away, `n` goes on from
    /// the top of the screen.
    #[test]
    fn n_and_shift_n_go_from_match_to_match_while_a_search_is_kept() {
        let (mut nav, texts) = searching();
        search_for(&mut nav, &texts, "/page");
        search_keys(&mut nav, &texts, &[Key::Enter, Key::Char('n'), Key::Char('n')]);
        assert_eq!((page(&nav), searched(&nav)), (2, "/page 3/5".into()));
        search_keys(&mut nav, &texts, &[Key::Char('N')]);
        assert_eq!((page(&nav), searched(&nav)), (1, "/page 2/5".into()));
        search_keys(&mut nav, &texts, &[Key::Char('3'), Key::Char('n')]);
        assert_eq!((page(&nav), nav.typed.as_str(), searched(&nav)), (4, "", "/page 5/5".into()));
        search_keys(&mut nav, &texts, &[Key::Char('n')]);
        assert_eq!((page(&nav), searched(&nav)), (0, "/page 1/5 · search wrapped".into()));
        search_keys(&mut nav, &texts, &[Key::Char('N')]);
        assert_eq!((page(&nav), searched(&nav)), (4, "/page 5/5 · search wrapped".into()));
        // The arrows turn pages, and the match the reader was on is no longer on screen: `n` goes on
        // from the top of the screen, to the match there.
        search_keys(&mut nav, &texts, &[Key::Left, Key::Left]);
        assert_eq!((page(&nav), searched(&nav)), (2, "/page 5/5".into()));
        search_keys(&mut nav, &texts, &[Key::Char('n')]);
        assert_eq!((page(&nav), searched(&nav)), (2, "/page 3/5".into()));
        // A number typed says that `n` takes it.
        search_keys(&mut nav, &texts, &[Key::Char('2')]);
        assert_eq!(nav.status("a.pdf", 80, false).trim_end(), " 2: g page · . per row · n p match");
        // Two pages to a screen: a match on the page beside the reader's moves nothing.
        let (mut nav, texts) = searching();
        nav.grid(2, 1, 8);
        search_for(&mut nav, &texts, "/page");
        search_keys(&mut nav, &texts, &[Key::Enter, Key::Char('n')]);
        assert_eq!((nav.on_screen(), searched(&nav)), (vec![Some(0), Some(1)], "/page 2/5".into()));
        search_keys(&mut nav, &texts, &[Key::Char('n')]);
        assert_eq!((nav.on_screen(), searched(&nav)), (vec![Some(2), Some(3)], "/page 3/5".into()));
    }

    /// With a search kept, `p` goes to the match before, as `N` does and as `n` goes to the next:
    /// round the start, saying so, and a number first goes that many back. The arrows still turn
    /// pages; and once the search is cleared, `p` turns back a page again.
    #[test]
    fn p_goes_to_the_match_before_while_a_search_is_kept_as_shift_n_does() {
        let (mut nav, texts) = searching();
        search_for(&mut nav, &texts, "/page");
        search_keys(&mut nav, &texts, &[Key::Enter, Key::Char('p')]);
        assert_eq!((page(&nav), searched(&nav)), (4, "/page 5/5 · search wrapped".into()), "round to the last");
        search_keys(&mut nav, &texts, &[Key::Char('p')]);
        assert_eq!((page(&nav), searched(&nav)), (3, "/page 4/5".into()));
        search_keys(&mut nav, &texts, &[Key::Char('3'), Key::Char('p')]);
        assert_eq!((page(&nav), nav.typed.as_str(), searched(&nav)), (0, "", "/page 1/5".into()));
        // `n` on, `p` back, as `N`: the same match either way.
        search_keys(&mut nav, &texts, &[Key::Char('n'), Key::Char('n'), Key::Char('p')]);
        let with_p = (page(&nav), searched(&nav));
        search_keys(&mut nav, &texts, &[Key::Char('n'), Key::Char('N')]);
        assert_eq!((with_p.clone(), (page(&nav), searched(&nav))), ((1, "/page 2/5".into()), with_p));
        // The arrows turn pages all along, and paged away, `p` goes from the top of the screen.
        search_keys(&mut nav, &texts, &[Key::Right, Key::Right, Key::Left]);
        assert_eq!((page(&nav), searched(&nav)), (2, "/page 2/5".into()));
        search_keys(&mut nav, &texts, &[Key::Char('p')]);
        assert_eq!((page(&nav), searched(&nav)), (1, "/page 2/5".into()), "the last match before the page on screen");
        // A number typed says that `n` and `p` take it; `?` lists `p` with `N`.
        search_keys(&mut nav, &texts, &[Key::Char('2')]);
        assert_eq!(nav.status("a.pdf", 80, false).trim_end(), " 2: g page · . per row · n p match");
        search_keys(&mut nav, &texts, &[Key::Escape]);
        assert!(nav.help_lines().iter().any(|(keys, what)| keys == "n  N p  3n" && what.contains("N or p")), "{:?}", nav.help_lines());
        // Cleared: `p` turns back a page, as `n` turns one on.
        search_keys(&mut nav, &texts, &[Key::Escape, Key::Char('n'), Key::Char('n'), Key::Char('p')]);
        assert_eq!((nav.search.is_none(), page(&nav)), (true, 2));
    }

    /// Text that arrives after Enter: the first match read is gone to, once; the match the reader
    /// is on stays theirs as the rest arrives, in whatever order, its number following.
    #[test]
    fn text_arriving_out_of_order_leaves_the_match_the_reader_is_on() {
        let (mut nav, texts) = searching();
        nav.go(3);
        texts.allow(0);
        search_for(&mut nav, &texts, "/page");
        assert_eq!(searched(&nav), "/page 0… ⏎ search · esc cancel");
        search_keys(&mut nav, &texts, &[Key::Enter]);
        assert_eq!((page(&nav), searched(&nav)), (3, "/page 0…".into()), "none read yet: the view stays");
        // Read outward from the page on screen: page 4 first, then, the reader back on page 1, pages 1, 2,
        // 3 and 5.
        nav.go(0);
        texts.allow(1);
        nav.search_on(&search::tests::square);
        assert_eq!((page(&nav), searched(&nav)), (3, "/page 1/1…".into()), "the first to arrive brings the view to it");
        nav.key(Key::Char('g'));
        for (allowed, said) in [(1, "/page 2/2…"), (2, "/page 4/4…"), (1, "/page 4/5")] {
            texts.allow(allowed);
            nav.search_on(&search::tests::square);
            nav.search_on(&search::tests::square);
            assert_eq!((page(&nav), searched(&nav).as_str()), (0, said), "no match found later moves it");
        }
    }

    /// A number being typed is cleared first, as ever. Then Esc and Backspace clear a kept
    /// search before they go back or quit, and `n` turns pages again; `/` again starts a new query.
    #[test]
    fn with_a_search_kept_esc_and_backspace_clear_it_before_they_go_back() {
        for key in [Key::Escape, Key::Backspace] {
            let (mut nav, texts) = searching();
            search_for(&mut nav, &texts, "/page");
            search_keys(&mut nav, &texts, &[Key::Enter, Key::Char('n')]);
            assert_eq!(search_keys(&mut nav, &texts, &[Key::Char('7'), Key::Escape]), Step::Continue);
            assert_eq!((nav.typed.as_str(), nav.search.is_some()), ("", true), "the number first");
            assert_eq!(search_keys(&mut nav, &texts, &[key]), Step::Continue, "{key:?}");
            assert_eq!((nav.search.is_none(), page(&nav)), (true, 1), "{key:?}: cleared, the view where it was");
            assert!(!nav.status("a.pdf", 100, false).contains(" /page"));
            // `n` turns pages again, and the key goes back, or quits.
            search_keys(&mut nav, &texts, &[Key::Char('n')]);
            assert_eq!(page(&nav), 2);
            let then = if key == Key::Escape { Step::Leave } else { Step::Back };
            assert_eq!(search_keys(&mut nav, &texts, &[key]), then, "{key:?}");
        }
        // `/` again: a new query, from nothing, the view where it was.
        let (mut nav, texts) = searching();
        search_for(&mut nav, &texts, "/page");
        search_keys(&mut nav, &texts, &[Key::Enter, Key::Char('n'), Key::Char('/')]);
        assert_eq!((page(&nav), searched(&nav)), (1, "/ ⏎ search · esc cancel".into()));
        search_for(&mut nav, &texts, "page 4");
        search_keys(&mut nav, &texts, &[Key::Enter]);
        assert_eq!((page(&nav), searched(&nav)), (3, "/page 4 1/1".into()));
    }

    /// While a search is typed, every key that types a character is part of it, at most
    /// [`MAX_FILTER`] of them; Backspace takes one back; Esc leaves no search, as Enter and Backspace
    /// do with nothing typed; Ctrl-C still quits, and the keys that move do nothing.
    #[test]
    fn while_a_search_is_typed_every_key_that_types_a_character_is_text() {
        let (nav, texts) = searching();
        let mut nav = declaring(nav, true);
        assert_eq!(search_for(&mut nav, &texts, "/q nN1?u gG+-/rcd"), Step::Continue);
        assert_eq!(nav.search.as_ref().map(Search::query), Some("q nN1?u gG+-/rcd"));
        assert_eq!((nav.help, nav.typed.as_str(), nav.rerender, page(&nav)), (false, "", false, 0));
        assert_eq!(nav.settings.values.get(), Values::default(), "typed, a setting's key is a letter of the search");
        for key in [Key::Right, Key::Left, Key::Down, Key::PageDown, Key::End, Key::Ctrl('l'), Key::Ctrl('n'), Key::Alt('v'), Key::Alt('q')] {
            assert_eq!(search_keys(&mut nav, &texts, &[key]), Step::Continue, "{key:?}");
            assert_eq!((page(&nav), nav.rerender, nav.search.as_ref().map(Search::query)), (0, false, Some("q nN1?u gG+-/rcd")), "{key:?}");
        }
        search_keys(&mut nav, &texts, &[Key::Backspace]);
        assert_eq!(nav.search.as_ref().map(Search::query), Some("q nN1?u gG+-/rc"));
        assert_eq!(search_keys(&mut nav, &texts, &[Key::Interrupt]), Step::Quit);
        assert_eq!(search_keys(&mut nav, &texts, &[Key::Escape]), Step::Continue, "Esc doesn't leave the file");
        assert!(nav.search.is_none());
        for key in [Key::Enter, Key::Backspace] {
            assert_eq!(search_keys(&mut nav, &texts, &[Key::Char('/'), key]), Step::Continue, "{key:?} goes nowhere");
            assert!(nav.search.is_none(), "{key:?}");
        }
        search_for(&mut nav, &texts, "/ab");
        search_keys(&mut nav, &texts, &[Key::Backspace, Key::Backspace]);
        assert_eq!(nav.search.as_ref().map(|search| (search.typing(), search.query())), Some((true, "")));
        search_keys(&mut nav, &texts, &[Key::Backspace]);
        assert!(nav.search.is_none());
        // Esc while a new query is typed, after `/` again, puts back the search kept, and the match
        // the reader is on; Backspace with nothing typed leaves no search, the one kept with it.
        search_for(&mut nav, &texts, "/page");
        search_keys(&mut nav, &texts, &[Key::Enter, Key::Char('n'), Key::Char('/'), Key::Char('x'), Key::Escape]);
        assert_eq!(searched(&nav), "/page 2/5");
        search_keys(&mut nav, &texts, &[Key::Char('n')]);
        assert_eq!(searched(&nav), "/page 3/5");
        search_keys(&mut nav, &texts, &[Key::Char('/'), Key::Backspace]);
        assert!(nav.search.is_none());
        search_keys(&mut nav, &texts, &[Key::Char('/')]);
        search_keys(&mut nav, &texts, &[Key::Char('é'); MAX_FILTER + 10]);
        assert_eq!(nav.search.as_ref().map(|search| search.query().chars().count()), Some(MAX_FILTER));
        for cols in 0..=200 {
            assert_eq!(chars(&nav.status("a.pdf", cols, false)), usize::from(cols));
        }
    }

    /// A source with no text to search says so at `/`, and opens no prompt; `N` without a search
    /// says there is none.
    #[test]
    fn a_source_without_text_says_no_text_to_search() {
        let mut nav = reader(2, 12, 40, 40);
        assert_eq!(nav.key(Key::Char('/')), Step::Search);
        nav.start_search(None);
        assert_eq!((nav.message.as_deref(), nav.search.is_none(), page(&nav)), (Some(NO_TEXT), true, 2));
        assert!(nav.status("scan.png", 80, false).contains(&format!("  {NO_TEXT}  ")));
        // The keys after it are the pager's.
        assert_eq!(press(&mut nav, &[Key::Char('n'), Key::Char('q')]), Step::Quit);
        assert_eq!(page(&nav), 3);
        press(&mut nav, &[Key::Char('N')]);
        assert_eq!((nav.message.as_deref(), page(&nav)), (Some("no search: / starts one"), 3));
    }

    /// The status line with a search: typed, what is typed and its count, the keys when there is
    /// room; kept, the match the reader is on, before whatever else there is to say; the right side
    /// where it was, and nothing a query holds reaching the terminal raw.
    #[test]
    fn the_status_line_shows_the_search_and_the_match_the_reader_is_on() {
        let (mut nav, texts) = searching();
        let at = column(&nav.status("a.pdf", 100, false), "page 1/5");
        search_for(&mut nav, &texts, "/Page");
        let line = nav.status("a.pdf", 100, false);
        assert!(squeezed(&line).starts_with(" a.pdf /Page 5 ⏎ search · esc cancel page 1/5 "), "{line:?}");
        assert_eq!(column(&line, "page 1/5"), at);
        let narrow = nav.status("a.pdf", 50, false);
        assert!(narrow.contains("  /Page 5  ") && !narrow.contains("cancel"), "{narrow:?}");
        search_keys(&mut nav, &texts, &[Key::Enter, Key::Char('n')]);
        nav.message = Some("page 2: content past the page's safety budget was skipped".into());
        let line = nav.status("a.pdf", 120, false);
        assert!(line.contains("  /Page 2/5  page 2: content past the page's safety budget was skipped  "), "{line:?}");
        assert_eq!(column(&nav.status("a.pdf", 100, false), "page 2/5"), at);
        search_for(&mut nav, &texts, "/Page\u{1b}]52;c;cHduZWQ=\u{7}");
        for cols in 0..=200 {
            let line = nav.status("a.pdf", cols, false);
            assert!(chars(&line) == usize::from(cols) && !line.chars().any(char::is_control), "{line:?}");
        }
        // Why some text was left unread comes while the search is typed, and is said with it.
        nav.message = Some("page 4's text took too long to read".into());
        let line = nav.status("a.pdf", 140, false);
        assert!(line.contains(" /Page]52;c;cHduZWQ= no match  page 4's text took too long to read  "), "{line:?}");
        // `?` lists the search's keys in a file's pages.
        let keys: Vec<String> = nav.help_lines().into_iter().map(|(keys, _)| keys).collect();
        assert!(keys.contains(&"/".to_owned()) && keys.contains(&"n  N p  3n".to_owned()), "{keys:?}");
    }

    /// Zoomed in to a page that scrolls, the match gone to is scrolled into view once the source says
    /// where it is: a third of the way down the screen; one already on screen leaves the view.
    #[test]
    fn a_match_on_a_page_that_scrolls_is_scrolled_into_view() {
        let fake = search::tests::Fake::of(&["", &format!("{}abab and ab", "x ".repeat(30))]);
        let mut nav = reader(0, 2, 20, 100);
        search_for(&mut nav, &fake, "/ab");
        search_keys(&mut nav, &fake, &[Key::Enter]);
        // The match is 60 characters into its chunk: the fake puts it 60 of the page's 100 units down,
        // 10 high.
        assert_eq!((page(&nav), nav.scroll, nav.reveal), (1, 0, Some((0.6, 0.7))));
        nav.shown(20, 100);
        assert_eq!((nav.scroll, nav.reveal), (54, None), "row 60, a third of the 20 rows from the top");
        // The next match is on screen already (rows 62 to 72): the view stays. The one after is only
        // partly (rows 69 to 79): it comes a third of the way down.
        search_keys(&mut nav, &fake, &[Key::Char('n')]);
        nav.shown(20, 100);
        assert_eq!((page(&nav), nav.scroll, searched(&nav)), (1, 54, "/ab 2/3".into()));
        search_keys(&mut nav, &fake, &[Key::Char('n')]);
        nav.shown(20, 100);
        assert_eq!(nav.scroll, 63);
        search_keys(&mut nav, &fake, &[Key::Char('N')]);
        nav.shown(20, 100);
        assert_eq!((searched(&nav), nav.scroll), ("/ab 2/3".into(), 56), "back to the second, its top above the screen");
        // Scrolled away to the top of the page, the match off screen: `N` goes from the top of the screen,
        // where none comes before, so round to the last, into view. Near the end, as far as the page scrolls.
        nav.scroll = 0;
        search_keys(&mut nav, &fake, &[Key::Char('N')]);
        nav.shown(20, 100);
        assert_eq!((searched(&nav), nav.scroll), ("/ab 3/3 · search wrapped".into(), 63));
        // A match that ends where the screen does is on it.
        nav.scroll = 60;
        nav.reveal = Some((0.7, 0.8));
        nav.shown(20, 100);
        assert_eq!(nav.scroll, 60);
        nav.reveal = Some((0.95, 1.0));
        nav.shown(20, 100);
        assert_eq!(nav.scroll, 80);
    }

    /// On a page that scrolls, "on screen" is the part of it on screen: with the reader's match
    /// scrolled off, `n` and `N` go from the top of what is shown, not from that match; and Enter
    /// goes to the first match at or after the top of what is shown, not of the page.
    #[test]
    fn on_a_page_that_scrolls_n_goes_from_the_part_on_screen() {
        // Three matches, 10, 50 and 90 of the page's 100 units down, each 10 high; 20 rows of 100 show.
        let text = format!("{0}ab{1}ab{1}ab", "x".repeat(10), "x".repeat(38));
        let fake = search::tests::Fake::of(&[&text]);
        let mut nav = reader(0, 1, 20, 100);
        search_for(&mut nav, &fake, "/ab");
        search_keys(&mut nav, &fake, &[Key::Enter]);
        nav.shown(20, 100);
        assert_eq!((searched(&nav), nav.scroll), ("/ab 1/3".into(), 0), "rows 10 to 20: on screen already");
        // Scrolled to the bottom, rows 80 to 100: the match there is the next, and the view stays.
        nav.scroll = 80;
        search_keys(&mut nav, &fake, &[Key::Char('n')]);
        nav.shown(20, 100);
        assert_eq!((searched(&nav), nav.scroll), ("/ab 3/3".into(), 80));
        // Scrolled to the middle, rows 40 to 60, the reader's match off screen below: `N` goes to
        // the last match above the top of the screen, and `n` to the first from it.
        nav.scroll = 40;
        search_keys(&mut nav, &fake, &[Key::Char('N')]);
        assert_eq!(searched(&nav), "/ab 1/3");
        nav.shown(20, 100);
        nav.scroll = 40;
        search_keys(&mut nav, &fake, &[Key::Char('n')]);
        nav.shown(20, 100);
        assert_eq!((searched(&nav), nav.scroll), ("/ab 2/3".into(), 40));
        // With the match on screen, from it, as ever.
        search_keys(&mut nav, &fake, &[Key::Char('n')]);
        assert_eq!(searched(&nav), "/ab 3/3");
        // Enter, scrolled past the first two: the first match from the top of what is shown.
        nav.shown(20, 100);
        nav.scroll = 70;
        search_for(&mut nav, &fake, "/ab");
        search_keys(&mut nav, &fake, &[Key::Enter]);
        assert_eq!(searched(&nav), "/ab 3/3");
        nav.scroll = 30;
        search_for(&mut nav, &fake, "/ab");
        search_keys(&mut nav, &fake, &[Key::Enter]);
        assert_eq!(searched(&nav), "/ab 2/3");
    }

    /// Keys read together step from match to match as keys read apart do: on a page that scrolls,
    /// the match a key went to is where the next key goes on from, though the view hasn't been
    /// scrolled to it yet. `nn` from the first of three ends on the third; `pp` and `Np` come back.
    #[test]
    fn steps_read_together_go_on_from_one_another_on_a_page_that_scrolls() {
        let text = format!("{0}ab{1}ab{1}ab", "x".repeat(10), "x".repeat(38));
        let fake = search::tests::Fake::of(&[&text]);
        let mut nav = reader(0, 1, 20, 100);
        search_for(&mut nav, &fake, "/ab");
        search_keys(&mut nav, &fake, &[Key::Enter]);
        nav.shown(20, 100);
        assert_eq!((searched(&nav), nav.scroll), ("/ab 1/3".into(), 0));
        // One read, no pass between the keys: the second goes on from the second match, off screen still.
        press(&mut nav, &[Key::Char('n'), Key::Char('n')]);
        search_keys(&mut nav, &fake, &[]);
        nav.shown(20, 100);
        assert_eq!((searched(&nav), nav.scroll), ("/ab 3/3".into(), 80));
        for back in [[Key::Char('p'), Key::Char('p')], [Key::Char('N'), Key::Char('p')]] {
            press(&mut nav, &back);
            search_keys(&mut nav, &fake, &[]);
            nav.shown(20, 100);
            assert_eq!((searched(&nav), nav.scroll), ("/ab 1/3".into(), 4), "{back:?}");
            press(&mut nav, &[Key::Char('n'), Key::Char('n')]);
            search_keys(&mut nav, &fake, &[]);
            nav.shown(20, 100);
            assert_eq!(searched(&nav), "/ab 3/3");
        }
        // A key that isn't a step in between gives the view back to the reader: from the screen again.
        nav.scroll = 0;
        press(&mut nav, &[Key::Char('N'), Key::Char('k'), Key::Char('n')]);
        search_keys(&mut nav, &fake, &[]);
        assert_eq!(searched(&nav), "/ab 1/3", "the first on the screen at the top, not the one after the second");
    }

    proptest::proptest! {
        /// Whatever is pressed with a search typed or kept, and whenever its text comes, nothing
        /// panics, the reader's page is on screen, and the status line is as wide as the window.
        #[test]
        fn a_search_never_takes_the_reader_off_the_pages(
            steps in proptest::collection::vec(
                (proptest::sample::select(vec![
                    Key::Char('/'), Key::Char('p'), Key::Char('a'), Key::Char(' '), Key::Char('3'), Key::Char('n'), Key::Char('N'),
                    Key::Char('u'), Key::Char('+'), Key::Enter, Key::Escape, Key::Backspace, Key::Right, Key::PageDown,
                 ]),
                 0usize..3),
                0..60,
            ),
        ) {
            let (mut nav, texts) = searching();
            texts.allow(0);
            for (key, allowed) in steps {
                texts.allow(allowed);
                if nav.key(key) == Step::Search {
                    nav.start_search(Some(Box::new(texts.clone())));
                }
                nav.search_on(&search::tests::square);
                nav.shown(40, 40);
                proptest::prop_assert!(nav.at < 5 && nav.on_screen().contains(&Some(nav.at)), "{nav:?}");
                proptest::prop_assert_eq!(chars(&nav.status("a.pdf", 90, false)), 90);
            }
        }
    }

    #[test]
    fn a_filter_keeps_at_most_max_filter_characters() {
        let mut nav = named(&PHOTOS);
        press(&mut nav, &[Key::Char('/')]);
        press(&mut nav, &[Key::Char('é'); MAX_FILTER + 10]);
        assert_eq!(filter_text(&nav).map(|text| text.chars().count()), Some(MAX_FILTER));
        assert_eq!(chars(&nav.status("a.png", 80, false)), 80);
    }

    #[test]
    fn a_filter_matches_letters_past_ascii_in_any_case() {
        let mut nav = named(&["Café.jpg", "CAFÉ-2.png", "cafe.png", "ÉTÉ/"]);
        type_in(&mut nav, "/CAFÉ");
        assert_eq!(matching(&nav).0, [0, 1]);
        press(&mut nav, &[Key::Escape]);
        type_in(&mut nav, "/été");
        assert_eq!(matching(&nav).0, [3]);
        press(&mut nav, &[Key::Escape]);
        type_in(&mut nav, "/cafe");
        assert_eq!(matching(&nav).0, [2], "é is not e");
    }

    /// The row of the screen the tile chosen is on.
    fn screen_row(nav: &Nav) -> usize {
        nav.at / nav.row() - nav.first() / nav.row()
    }

    #[test]
    fn the_tile_chosen_keeps_its_row_on_screen_as_the_filter_changes() {
        // Forty tiles, four to a row in three rows; every other one's name holds an x.
        let names: Vec<String> = (0..40).map(|i| format!("{}{i}", if i % 2 == 1 { "x" } else { "f" })).collect();
        let mut nav = named(&names);
        nav.grid(4, 3, 8);
        // A screen on, tile 14 on its top row.
        press(&mut nav, &[Key::PageDown, Key::Right]);
        assert_eq!((matching(&nav).1, screen_row(&nav), nav.first()), (Some(13), 0, 12));
        // Filtered, cancelled, and filtered, kept and cleared: on the top row all along, where
        // the screen moving as little as brings it on would show it lower.
        for keys in [&[Key::Char('/'), Key::Char('x')][..], &[Key::Escape], &[Key::Char('/'), Key::Char('x'), Key::Enter], &[Key::Escape]] {
            press(&mut nav, keys);
            assert_eq!((matching(&nav).1, screen_row(&nav)), (Some(13), 0), "{keys:?}");
        }
        assert!(nav.filter.is_none());
        // From the bottom row, the bottom row.
        press(&mut nav, &[Key::Char('j'), Key::Char('j')]);
        type_in(&mut nav, "/x");
        assert_eq!((matching(&nav).1, screen_row(&nav)), (Some(21), 2));
    }

    /// What a list's screen shows, and what is rendered ahead, follows the filter: only the tiles
    /// that match. They keep the size the whole list gives them.
    #[test]
    fn only_the_tiles_that_match_are_on_screen_or_worked_on_ahead() {
        let names: Vec<String> = (0..40).map(|i| format!("{}{i}", if i % 3 == 0 { "beach" } else { "city" })).collect();
        let mut nav = named(&names);
        type_in(&mut nav, "/beach");
        assert_eq!(nav.pages, (0..40).filter(|i| i % 3 == 0).collect::<Vec<_>>());
        let wanted: Vec<usize> = nav.on_screen().into_iter().flatten().chain(nav.around(AHEAD, BEHIND)).collect();
        assert_eq!(wanted, [0, 3, 6, 9, 12, 15, 18, 21, 24, 27, 30, 33, 36, 39]);
        assert_eq!(nav.listed(), 40);
        press(&mut nav, &[Key::Enter]);
        assert_eq!(nav.listed(), 40);
    }

    proptest::proptest! {
        /// Whatever is typed into a list's filter, and whatever else is pressed, the tiles moved
        /// among are those given whose names hold the filter, in their order (all of them without
        /// one), and the tile chosen is one of them, on screen.
        #[test]
        fn a_filter_keeps_the_tiles_that_match_in_order_and_the_one_chosen_on_screen(
            names in proptest::collection::vec("[abAB/]{0,3}", 1..30),
            given in proptest::option::of(proptest::collection::vec(0usize..30, 1..30)),
            steps in proptest::collection::vec(
                (proptest::sample::select(vec![
                    Key::Char('/'), Key::Char('a'), Key::Char('B'), Key::Char('q'), Key::Char('2'), Key::Char('u'), Key::Char(' '),
                    Key::Char('+'), Key::Char('-'), Key::Enter, Key::Escape, Key::Backspace, Key::Left, Key::Right, Key::Down,
                    Key::Up, Key::End, Key::Home, Key::PageDown,
                 ]),
                 proptest::option::of((1u16..=8, 1u16..=6))),
                0..80,
            ),
        ) {
            let count = names.len();
            let given: Vec<usize> = given.map_or_else(|| (0..count).collect(), |g| g.into_iter().map(|t| t % count).collect());
            let mut nav = Nav { list: true, names: names.iter().map(|name| fold(name)).collect(), ..Nav::new(given.clone(), count, Zoom::Auto) };
            for (key, draw) in steps {
                if nav.key(key) == Step::Quit {
                    break;
                }
                if let Some((most, rows)) = draw {
                    let per_row = match nav.zoom { Zoom::PerRow(n) => n.min(most), _ => 4.min(most) };
                    nav.grid(per_row, rows, most);
                }
                let text = nav.filter.as_ref().map(|filter| fold(&filter.text));
                let expected: Vec<usize> = given.iter().copied().filter(|t| text.as_ref().is_none_or(|text| fold(&names[*t]).contains(text.as_str()))).collect();
                proptest::prop_assert_eq!(&nav.pages, &expected);
                if let Some(filter) = &nav.filter {
                    proptest::prop_assert_eq!(&filter.given, &given);
                }
                let first = nav.first();
                proptest::prop_assert!(nav.pages.is_empty() || (nav.at >= first && nav.at < first + nav.per_screen() && nav.at < nav.pages.len()), "{nav:?}");
                proptest::prop_assert_eq!(first % nav.row(), 0);
            }
        }
    }

    proptest::proptest! {
        /// In a list, whatever the reader presses and however the draws lay the tiles out, the
        /// tile chosen is on screen, and the screen starts a row.
        #[test]
        fn the_tile_chosen_is_always_on_screen(
            count in 1usize..60,
            steps in proptest::collection::vec(
                (proptest::sample::select(vec![Key::Left, Key::Right, Key::Up, Key::Down, Key::Char(' '), Key::Char('b'), Key::Home, Key::End, Key::Char('+'), Key::Char('-'), Key::Char('7'), Key::Enter]),
                 proptest::option::of((1u16..=8, 1u16..=6))),
                0..60,
            ),
        ) {
            let mut nav = list(count);
            for (key, draw) in steps {
                nav.key(key);
                if let Some((most, rows)) = draw {
                    let per_row = match nav.zoom { Zoom::PerRow(n) => n.min(most), _ => 4.min(most) };
                    nav.grid(per_row, rows, most);
                }
                let on_screen = nav.on_screen();
                proptest::prop_assert!(nav.at < count && on_screen.contains(&Some(nav.at)), "{nav:?}");
                proptest::prop_assert_eq!(nav.first() % nav.row(), 0);
            }
        }

        /// Whatever the reader presses, zooming included, and however the draws in between lay
        /// the pages out, the reader's page is on screen, and the screen starts a row of pages.
        #[test]
        fn the_readers_page_is_always_on_screen(
            count in 1usize..40,
            steps in proptest::collection::vec(
                (proptest::sample::select(vec![' ', 'b', 'j', 'k', 'n', 'p', 'g', 'G', '+', '-', '=', '_']),
                 proptest::option::of((1u16..=8, 1u16..=8, 1u16..=8))),
                0..40,
            ),
        ) {
            let mut nav = reader(0, count, 40, 40);
            for (key, draw) in steps {
                nav.key(Key::Char(key));
                if let Some((auto, rows, most)) = draw {
                    // As a draw does: the zoom asked, as far as the window takes.
                    let (per_row, rows) = match nav.zoom {
                        Zoom::Width => (1, 1),
                        Zoom::PerRow(n) => (n.min(most), rows),
                        Zoom::Auto => (auto.min(2), rows),
                        // A list's alone: never a file's pages'.
                        Zoom::Tiles(_) => (1, rows),
                    };
                    nav.grid(per_row, rows, most);
                    nav.shown(40, 40);
                }
                let on_screen = nav.on_screen();
                proptest::prop_assert!(nav.at < count && on_screen.contains(&Some(nav.at)), "{nav:?}");
                proptest::prop_assert_eq!(nav.first() % nav.row(), 0);
                proptest::prop_assert_eq!(on_screen.len(), nav.per_screen());
            }
        }
    }
}
