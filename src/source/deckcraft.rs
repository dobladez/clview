//! PowerPoint presentations (pptx and its kin, ppt), as deckcraft draws them: a page for each
//! slide, at the slide's size, drawn at rest, as PowerPoint's editor shows it; or, with
//! `steps-as-pages` on, a page for each click of a slide's animations ([`Table`]).
//!
//! A pptx is a zip: this backend is asked before the documents' and the spreadsheets' backends,
//! which take a zip by a name of theirs, and before the zip backend. It knows a presentation by the
//! files that start it, or by its name.
//!
//! Everything deckcraft does runs in a worker process of clv's own, `clv --worker slides`, capped
//! on its heap and on each request's CPU time (ADR-0047): what a presentation costs can't be bounded
//! before it is spent. The worker holds the presentation it read last. One worker serves every
//! presentation in turn ([`Service`]): a request for another first gives the worker that file.
//! This file is both sides of the worker, and the only one that names deckcraft.

use std::hash::{DefaultHasher, Hasher};
use std::io::Read as _;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use deckcraft_anim::Timeline;
use deckcraft_model::resolve::{self, Ctx};
use deckcraft_model::style::{ColorRef, Fill};
use deckcraft_model::text::{Action, Align, Anchor as TextAnchor, BodyProps, Hyperlink, ParaProps, Paragraph, Run, RunProps, TextBody, TextDir};
use deckcraft_model::{Background, Presentation, Rgba, Shape, ShapeId, ShapeKind, Size, Slide, Xfrm};
use deckcraft_render::{ParaState, Placed, PlacedText, RenderOpts, ShapeState};
use deckcraft_text::datetime::DateTime;
use deckcraft_text::{LineInfo, NoFields, Opts, TextLayout};

use super::head::{COMPOUND, Names, ZIP};
use super::texts::{Answer, Queue};
use super::threads::Threads;
use super::worker::{self, Died, FAILED, Link, Session, WALL, Worker};
use super::{
    Again, Anchor, Ask, Backend, Basis, Bounded, Claim, Deferred, Effect, Format, Frame, Got, Input, Job, Keys, Links, MAX_ADDRESS, MAX_LINK_RECTS,
    MAX_LINKS, MAX_NAME, Named, Opened, Pixels, Pool, Render, Request, Room, Setting, Source, Target, Texts, Told, Value, Values, Want, guarded,
};
use crate::args::{OptionSpec, Parsed, Settable, Shape as Shaped};

/// A presentation of PowerPoint 2007 on, by what it is named where its first bytes can't tell: a
/// presentation, a show and a template, each with macros or without.
const PPTX: Format = Format::of("PowerPoint", &["pptx", "pptm", "ppsx", "ppsm", "potx", "potm"]).having(PACKAGE_SETTINGS);

/// A presentation of PowerPoint 97-2003, by its name alone, since documents and workbooks are
/// compound files too: a presentation, a show and a template.
const PPT: Format = Format::of("PowerPoint 97-2003", &["ppt", "pps", "pot"]).having(BINARY_SETTINGS);

/// Whether a slide's clicks of animation are each a page of their own: off, the slide at rest, as
/// PowerPoint's editor shows it. It lays the presentation out again. Its name says what it does,
/// not "slide", so that another format can share it (ADR-0033).
const STEPS: Setting = Setting {
    name: "steps-as-pages",
    named: &[Named { name: OFF, says: "slides at rest" }, Named { name: ON, says: "steps as pages" }],
    numbers: None,
    default: Value::Named(OFF),
    zero: Value::Named(OFF),
    auto: None,
    keys: Keys::Cycle('a'),
    option: OptionSpec {
        name: "--steps-as-pages",
        short: None,
        value: Some("off|on"),
        help: "a presentation's clicks of animation each a page of their own, or each slide at rest",
        alias: None,
        shape: Shaped::Setting,
        config: Settable::Yes,
    },
    help: "a slide's clicks as pages, or at rest",
    does: "show animation steps",
    effect: Effect::Relayout,
    sets_width: false,
};
const OFF: &str = "off";
const ON: &str = "on";

/// Whether each page is its slide with the slide's speaker notes in a column on its right, half as
/// wide as the slide. It lays the presentation out again, since the pages are wider. Its name says
/// what it does, not "slide", so that another format can share it (ADR-0033).
const NOTES: Setting = Setting {
    name: "show-notes",
    named: &[Named { name: OFF, says: "no notes" }, Named { name: BESIDE, says: "notes beside" }],
    numbers: None,
    default: Value::Named(OFF),
    zero: Value::Named(OFF),
    auto: None,
    keys: Keys::Cycle('m'),
    option: OptionSpec {
        name: "--show-notes",
        short: None,
        value: Some("off|beside"),
        help: "a presentation's speaker notes in a column beside each slide, or none",
        alias: None,
        shape: Shaped::Setting,
        config: Settable::Yes,
    },
    help: "the speaker notes beside the slide, or none",
    does: "show speaker notes",
    effect: Effect::Relayout,
    sets_width: false,
};
const BESIDE: &str = "beside";

/// The settings a package has, and a PowerPoint 97-2003 file, whose reader keeps no animations.
const PACKAGE_SETTINGS: &[&str] = &[STEPS.name, NOTES.name];
const BINARY_SETTINGS: &[&str] = &[NOTES.name];

/// The most pages that the steps add to a presentation, beyond one for each slide: a slide whose
/// clicks don't fit in what is left is shown at rest, and so is each slide after it ([`Table`]). As
/// many as the slides a presentation is taken with ([`MAX_SLIDES`]), so that its pages are never
/// more than twice what it may have without steps. A page costs the viewer about 50 bytes; the cap
/// bounds what a search asks of the worker (ADR-0047's update of 2026-12-04).
const MAX_STEP_PAGES: usize = 10_000;

/// The largest presentation read: deckcraft's own cap on one part of a package, which a video can
/// reach (ADR-0047). The worker's read of it takes three times as much heap.
const MAX_FILE: usize = 512 << 20;

/// The most the worker's heap holds, what it is given included: a read of [`MAX_FILE`] of video,
/// and twice what the costliest real presentation measured took (ADR-0047).
const MAX_HEAP: usize = 2 << 30;

/// The CPU seconds a request may take in the worker: more than five times the slowest real one
/// measured (ADR-0047). The viewer waits [`WALL`] times as long.
const CPU: u64 = 5;

/// How long the worker is kept once idle: killed this long after its last answer. A reader
/// lingers on a slide, and the next one drawn after it is gone reads the presentation again.
const IDLE: Duration = Duration::from_secs(10);

/// How many workers killed in a row on one presentation end what is asked of it: three cost at
/// most 15 s of CPU.
const MAX_KILLS: u32 = 3;

/// The most pixels a slide is drawn with: four times what the viewer asks of any page.
const MAX_PIXELS: u64 = 1 << 26;

/// The most slides a presentation is taken with: deckcraft's own cap.
const MAX_SLIDES: u32 = 10_000;

// A place packs a slide and a step in 16 bits each ([`Slides::anchor`]).
const _: () = assert!(MAX_SLIDES < u16::MAX as u32 && MAX_STEP_PAGES < u16::MAX as usize);

/// The most of deckcraft's warnings on reading a presentation that are kept, and the most bytes of
/// each.
const MAX_WARNINGS: usize = 32;
const MAX_WHY: usize = 512;

/// The longest answer to a read: the slides, their size, and the warnings, each with its length.
const MAX_OPENED: usize = 4 + 8 + 8 + 4 + MAX_WARNINGS * (4 + MAX_WHY);

/// The most bytes of a slide's text that a search reads, as of a PDF's page: the search keeps no
/// more of one.
const MAX_SLIDE_TEXT: usize = 1 << 20;

/// The most rectangles a match is given: one a line of each paragraph it runs over.
const MAX_RECTS: usize = 64;

/// The longest words for a link that isn't followed, and the most of a custom show's name in them.
const MAX_SAID: usize = 256;
const MAX_SHOW_NAME: usize = 64;

/// The longest answer of a slide's links: each with its rectangles, its address, and where it
/// leads, at its longest.
const MAX_LINKED: usize = 8 + MAX_LINKS * (4 + MAX_LINK_RECTS * 16 + 4 + MAX_ADDRESS + 1 + 4 + MAX_ADDRESS + 4 + MAX_NAME);

// The requests, each its kind's number: a later kind takes a number of its own, and these keep
// theirs.

/// A package's bytes, to read and hold, then the moment its date fields show ([`moment`]).
const OPEN_PACKAGE: u8 = 1;
/// A PowerPoint 97-2003 file's bytes, to read and hold, then the moment its date fields show.
const OPEN_BINARY: u8 = 2;
/// A compound file named as a package: protected with a password, or not a presentation, to say
/// which. Then a moment, as the others have.
const OPEN_WRAPPED: u8 = 3;
/// The bytes of a moment after a presentation's: whether there is one, the year, then the month,
/// the day, the hour, the minute and the second.
const MOMENT: usize = 10;
/// A slide of the presentation held, to draw: its index, the scale, in pixels a point, and the step,
/// a page among the slide's clicks ([`AT_REST`] for none).
const DRAW: u8 = 4;
/// A slide's text, for a search: its index, and the step ([`AT_REST`] for none).
const TEXT: u8 = 5;
/// Where characters of a slide's text are on the slide: its index, the step, then the first
/// character and the one past the last.
const RECTS: u8 = 6;
/// A slide's links: its index, and the step.
const LINKS: u8 = 7;
/// The clicks of each slide's animations, as its timeline has them, whatever the show is set to.
const STEPS_OF: u8 = 8;

/// The step of a slide drawn at rest, as PowerPoint's editor shows it: no animation played.
const AT_REST: u32 = u32::MAX;
/// A slide's speaker notes drawn as the column beside it: its index, then the scale, in pixels a
/// point, as the slide's own.
const NOTES_DRAW: u8 = 9;
/// A slide's notes' text, for a search: its index.
const NOTES_TEXT: u8 = 10;
/// Where characters of a slide's notes are in their column: its index, then the first character
/// and the one past the last.
const NOTES_RECTS: u8 = 11;

// The answers.

/// The presentation read and held: its slides, their width and height in points, and deckcraft's
/// warnings on reading it.
const OPENED: u8 = 1;
/// A slide drawn: its width and height in pixels, the clicks of its animations as the show runs
/// them ([`clicks`]), its warnings (hidden), then its pixels, premultiplied RGBA, row by row.
const DRAWN: u8 = 2;
/// Why not, in words for the reader.
const REFUSED: u8 = 3;
/// No presentation is held: give the worker its bytes again.
const NOT_HELD: u8 = 4;
/// A slide's text, in UTF-8: the paragraphs that deckcraft places on it, in the order it places
/// them, a line each.
const TEXT_READ: u8 = 5;
/// Where the characters asked for are: a rectangle for each line they run over, at most
/// [`MAX_RECTS`], each its left, top, right and bottom in points from the slide's top left.
const PLACED: u8 = 6;
/// A slide's links, at most [`MAX_LINKS`], and how many more it has ([`put_links`]).
const LINKED: u8 = 7;
/// The clicks of each slide, a number each, in the slides' order ([`STEPS_OF`]).
const STEPPED: u8 = 8;
/// A slide's notes drawn: the column's width and height in pixels, whether the notes were cut at
/// its bottom (a byte, 1 for cut), then its pixels, premultiplied RGBA, row by row.
const NOTED: u8 = 9;

/// Why a worker answered [`FAILED`]: what it was asked isn't a request.
const MALFORMED: u8 = 1;

/// How an empty zip starts: with the end of its directory, as it has no file.
const EMPTY_ZIP: &[u8] = b"PK\x05\x06";

/// What kind of presentation a file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A package of PowerPoint 2007 on, a zip.
    Package,
    /// A presentation of PowerPoint 97-2003, a compound file.
    Binary,
    /// A compound file named as a package: protected with a password, or not a presentation.
    Wrapped,
}

impl Kind {
    /// The kind of the file at `path`, which starts with `head`, if this backend reads it. A
    /// package is a zip with a file in `ppt/` among the first, or named as a presentation, unless
    /// its first file is a `mimetype` (an epub, an OpenDocument file) or a file among the first is
    /// a Word document's or a workbook's. An empty zip, named as a presentation, is one too, for
    /// deckcraft to say why it shows nothing. A compound file only when named so.
    fn of(path: &str, head: &[u8]) -> Option<Self> {
        Self::claimed(path, head).map(|(kind, _)| kind)
    }

    /// [`Kind::of`], with the claim that it makes ([`Backend::claim`]): by its content, a zip that
    /// holds a file in `ppt/`; by its container and its name, the rest.
    fn claimed(path: &str, head: &[u8]) -> Option<(Self, Claim)> {
        let named =
            |format: Format, found| format.extension_of(path).map(|named| Claim::by(Basis::ContainerAndName, format.name, found).named(named));
        if head.starts_with(EMPTY_ZIP) {
            return Some((Self::Package, named(PPTX, "an empty zip")?));
        }
        if head.starts_with(ZIP) {
            // A directory's entry (`ppt/`) is no file in it.
            if Names(head).any(|name| name.starts_with(b"ppt/") && !name.ends_with(b"/")) {
                return Some((Self::Package, Claim::by(Basis::Content, PPTX.name, "a zip with a file in ppt/")));
            }
            let other =
                Names(head).next() == Some(b"mimetype".as_slice()) || Names(head).any(|name| name.starts_with(b"word/") || name.starts_with(b"xl/"));
            return named(PPTX, "a zip").filter(|_| !other).map(|claim| (Self::Package, claim));
        }
        if head.starts_with(COMPOUND) {
            let binary = named(PPT, "a compound file").map(|claim| (Self::Binary, claim));
            return binary.or_else(|| named(PPTX, "a compound file").map(|claim| (Self::Wrapped, claim)));
        }
        None
    }

    /// The settings a file of this kind has.
    fn settings(self) -> &'static [&'static str] {
        match self {
            Self::Package => PACKAGE_SETTINGS,
            Self::Binary | Self::Wrapped => BINARY_SETTINGS,
        }
    }

    /// The request that reads a file of this kind.
    fn request(self) -> u8 {
        match self {
            Self::Package => OPEN_PACKAGE,
            Self::Binary => OPEN_BINARY,
            Self::Wrapped => OPEN_WRAPPED,
        }
    }
}

pub(super) struct Deckcraft;

impl Backend for Deckcraft {
    fn name(&self) -> &'static str {
        "deckcraft"
    }

    fn shows(&self) -> &'static str {
        "presentations"
    }

    fn formats(&self) -> Vec<Format> {
        vec![PPTX, PPT]
    }

    fn credits(&self) -> &[&'static str] {
        &["deckcraft"]
    }

    fn options(&self) -> &'static [OptionSpec] {
        &[]
    }

    fn settings(&self) -> &'static [Setting] {
        &[STEPS, NOTES]
    }

    fn claim(&self, path: &str, head: &[u8]) -> Option<Claim> {
        Kind::claimed(path, head).map(|(_, claim)| claim)
    }

    fn deferred(&self, path: &str, head: &[u8]) -> Option<Deferred> {
        Kind::of(path, head).map(|kind| Deferred { settings: kind.settings() })
    }

    fn open(&self, input: Input, options: &Parsed<'_>) -> Result<Opened, String> {
        let deck = Arc::new(read_from(input)?);
        let at = At::given(options, deck.kind);
        let (table, said) = match Table::at(&deck, at) {
            Ok(table) => (table, None),
            Err(why) => (Table::Rest(deck.summary.slides), Some(format!("steps not shown: {why}"))),
        };
        // What isn't shown is laid out at what it shows: the steps it couldn't count, off.
        let at = At { steps: at.steps && said.is_none(), ..at };
        Ok(Opened::Pages(Box::new(Slides { deck, table: Arc::new(table), at, tile: false, said })))
    }

    /// The first slide alone is a list's tile: at rest, whatever the settings. Gone into, it is laid
    /// out at them ([`Slides::relayout`]).
    fn open_tile(&self, input: Input, _options: &Parsed<'_>, _room: Room) -> Result<Opened, String> {
        let deck = Arc::new(read_from(input)?);
        let table = Arc::new(Table::Rest(deck.summary.slides));
        Ok(Opened::Pages(Box::new(Slides { deck, table, at: At::default(), tile: true, said: None })))
    }
}

/// The presentation `input` is, read by the worker, or why not.
fn read_from(input: Input) -> Result<Deck, String> {
    let path = input.path.clone();
    let error = |e: String| format!("{path}: {e}");
    let kind = Kind::of(&path, &input.head).ok_or_else(|| error("not a presentation".into()))?;
    // Read again from where it is, never past the cap: a pipe is read to a byte past it, and
    // kept; a file held in another to a bound, where its holder can stop early.
    let kept = match input.holder() {
        Some((again, bounded)) => Kept::Held(again, bounded),
        None if input.is_a_file() => Kept::Disk(PathBuf::from(&path)),
        None => match input.at_most(MAX_FILE as u64)? {
            Some(bytes) => Kept::Memory(Arc::new(bytes)),
            None => return Err(error(too_large())),
        },
    };
    Deck::read(kind, kept, &SERVICE).map_err(error)
}

/// Why a file isn't read: it is past [`MAX_FILE`].
fn too_large() -> String {
    format!("the presentation is more than {} MiB", MAX_FILE >> 20)
}

// The worker's side.

/// The worker that reads presentations and draws their slides: `clv --worker slides`.
pub(crate) struct Presentations;

pub(crate) static SLIDES: Presentations = Presentations;

impl Worker for Presentations {
    fn name(&self) -> &'static str {
        "slides"
    }

    fn takes(&self, kind: u8) -> Option<(u64, usize)> {
        match kind {
            OPEN_PACKAGE | OPEN_BINARY | OPEN_WRAPPED => Some((CPU, MAX_FILE.saturating_add(MOMENT))),
            DRAW => Some((CPU, 12)),
            STEPS_OF => Some((CPU, 0)),
            NOTES_DRAW => Some((CPU, 8)),
            NOTES_TEXT => Some((CPU, 4)),
            NOTES_RECTS => Some((CPU, 12)),
            TEXT => Some((CPU, 8)),
            RECTS => Some((CPU, 16)),
            LINKS => Some((CPU, 8)),
            _ => None,
        }
    }

    fn heap(&self) -> usize {
        MAX_HEAP
    }

    fn session(&self) -> Box<dyn Session> {
        Box::new(Held::default())
    }
}

/// What the worker keeps between requests.
#[derive(Default)]
struct Held {
    /// The presentation it read last, and the moment its date fields show: the one the viewer sent
    /// with it, the same each time it sends that presentation.
    presentation: Option<(Presentation, Option<DateTime>)>,
    /// The slide it placed last: a search asks for a slide's text, then where its matches are.
    placed: Option<Laid>,
    /// The timeline of the slide it drew at a step last, by the slide's index: the next page asked
    /// is most often the next step of the same slide.
    timeline: Option<(usize, Timeline)>,
    /// The presentation made of its notes, once they are asked for ([`notes_of`]), and the notes'
    /// slide it placed last, for a search.
    notes: Option<Presentation>,
    noted: Option<Laid>,
}

/// A slide as the worker placed it: which slide it is, its texts and links, and where each piece of
/// its text is. With it, for each of its texts, the box in the text's own space that a WordArt warp
/// bends it within ([`bent`]), or `None` for text drawn straight. The step it is laid out at
/// ([`AT_REST`] for none): what the renderer draws there of each text and each shape's action, and
/// the pieces of the text that a search reads there.
struct Laid {
    index: usize,
    placed: Placed,
    bent: Vec<Option<[f64; 4]>>,
    /// Each text's shape, from the worker's own walk of the slide, once a step asks for it; or why
    /// the walk and deckcraft's placement don't agree ([`paired`]).
    owners: Option<Result<Walked, String>>,
    step: u32,
    drawn: Vec<Option<Drawn>>,
    actions: Vec<Acted>,
    lines: Vec<Line>,
}

impl Session for Held {
    /// A presentation comes: what it held, let go of before the new one's bytes are read, so an old
    /// presentation takes none of the room the new one needs.
    fn coming(&mut self, kind: u8) {
        if matches!(kind, OPEN_PACKAGE | OPEN_BINARY | OPEN_WRAPPED) {
            (self.presentation, self.placed, self.timeline, self.notes, self.noted) = (None, None, None, None, None);
        }
    }

    fn answer(&mut self, kind: u8, payload: Vec<u8>) -> (u8, Vec<u8>) {
        // deckcraft's panics cost the request, and the worker goes on: what it holds is read only,
        // and a placement is kept only once whole.
        let answered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match kind {
            OPEN_PACKAGE | OPEN_BINARY | OPEN_WRAPPED => {
                // What it held, let go of first: the new one may need the room.
                (self.presentation, self.placed, self.timeline, self.notes, self.noted) = (None, None, None, None, None);
                let Some((payload, now)) = timed(payload) else { return (FAILED, vec![MALFORMED]) };
                match read(kind, payload) {
                    Ok((presentation, warnings)) => {
                        let opened = opened(&presentation, &warnings);
                        self.presentation = Some((presentation, now));
                        opened
                    }
                    Err(why) => refused(&why),
                }
            }
            DRAW => match (self.presentation.is_some(), Asked::of(&payload)) {
                (false, _) => (NOT_HELD, Vec::new()),
                (true, Some(asked)) => self.drawn(asked),
                (true, None) => (FAILED, vec![MALFORMED]),
            },
            NOTES_DRAW | NOTES_TEXT | NOTES_RECTS if self.presentation.is_none() => (NOT_HELD, Vec::new()),
            NOTES_DRAW => match Cursor::whole(&payload, |at| Some((at.u32()?, f32::from_bits(at.u32()?)))) {
                Some((slide, scale)) => self.noted_drawn(slide, scale),
                None => (FAILED, vec![MALFORMED]),
            },
            NOTES_TEXT => match Cursor::whole(&payload, |at| at.u32()) {
                Some(slide) => self.notes_text(slide),
                None => (FAILED, vec![MALFORMED]),
            },
            NOTES_RECTS => match Cursor::whole(&payload, |at| Some((at.u32()?, at.u32()?, at.u32()?))) {
                Some((slide, from, to)) => self.notes_rects(slide, from, to),
                None => (FAILED, vec![MALFORMED]),
            },
            STEPS_OF => match (&self.presentation, payload.is_empty()) {
                (None, _) => (NOT_HELD, Vec::new()),
                (Some((presentation, _)), true) => stepped(presentation),
                (Some(_), false) => (FAILED, vec![MALFORMED]),
            },
            TEXT | RECTS | LINKS if self.presentation.is_none() => (NOT_HELD, Vec::new()),
            TEXT => match Cursor::whole(&payload, |at| Some((at.u32()?, at.u32()?))) {
                Some((slide, step)) => self.text(slide, step),
                None => (FAILED, vec![MALFORMED]),
            },
            RECTS => match Cursor::whole(&payload, |at| Some((at.u32()?, at.u32()?, at.u32()?, at.u32()?))) {
                Some((slide, step, from, to)) => self.rects(slide, step, from, to),
                None => (FAILED, vec![MALFORMED]),
            },
            LINKS => match Cursor::whole(&payload, |at| Some((at.u32()?, at.u32()?))) {
                Some((slide, step)) => self.links(slide, step),
                None => (FAILED, vec![MALFORMED]),
            },
            _ => (FAILED, vec![MALFORMED]),
        }));
        answered.unwrap_or_else(|_| refused("deckcraft failed on it"))
    }
}

/// A piece of a slide's text: lines of a paragraph that are on the slide, one after another. Which
/// of the slide's placed texts it is in, and which of that text's paragraphs; its first character
/// in the paragraph; its first character in the slide's text, and its length.
struct Line {
    text: usize,
    para: usize,
    first: usize,
    start: usize,
    len: usize,
}

impl Held {
    /// The answer to a slide asked for: [`DRAWN`], or why not. At a step, by the slide's timeline,
    /// kept for the next step.
    fn drawn(&mut self, asked: Asked) -> (u8, Vec<u8>) {
        let Some((presentation, now)) = &self.presentation else { return (NOT_HELD, Vec::new()) };
        let Some(index) = usize::try_from(asked.slide).ok().filter(|i| *i < presentation.slides.len()) else {
            return refused("the presentation has no such slide");
        };
        if asked.step == AT_REST {
            return drawn(presentation, now, asked, None);
        }
        if self.timeline.as_ref().is_none_or(|(held, _)| *held != index) {
            // The one before, let go of first.
            self.timeline = None;
            self.timeline = Some((index, deckcraft_anim::ShowState::timeline(presentation, index)));
        }
        let Some((_, timeline)) = &self.timeline else { return refused("the presentation has no such slide") };
        let step = played(timeline, asked.step);
        let state = |id: ShapeId| shape_state(timeline, id, step);
        drawn(presentation, now, asked, Some(&state))
    }

    /// Slide `slide` placed and laid out at `step`, and its text if it was read now: the one placed
    /// last, or placed now, with the date its pages are drawn with. Or why not: a slide it hasn't,
    /// or a step of a slide whose texts the worker can't pair with their shapes.
    fn placed(&mut self, slide: u32, step: u32) -> Result<(&Laid, Option<String>), String> {
        let Self { presentation, placed, timeline, .. } = self;
        let (presentation, now) = presentation.as_ref().ok_or(NO_SLIDE)?;
        let index = usize::try_from(slide).ok().filter(|i| *i < presentation.slides.len()).ok_or(NO_SLIDE)?;
        let mut fresh = false;
        if placed.as_ref().is_none_or(|laid| laid.index != index) {
            // What it placed before, let go of first.
            *placed = None;
            let opts = RenderOpts { now: *now, ..RenderOpts::default() };
            let laid = deckcraft_render::place_slide_with(presentation, index, &opts);
            let bent = bent(presentation, index, &laid);
            let (drawn, actions) = resting(&laid, &bent);
            *placed = Some(Laid { index, placed: laid, bent, owners: None, step: AT_REST, drawn, actions, lines: Vec::new() });
            fresh = true;
        }
        let laid = placed.as_mut().ok_or(NO_SLIDE)?;
        let mut text = None;
        if fresh || laid.step != step {
            if step == AT_REST {
                (laid.drawn, laid.actions) = resting(&laid.placed, &laid.bent);
            } else {
                if timeline.as_ref().is_none_or(|(held, _)| *held != index) {
                    *timeline = None;
                    *timeline = Some((index, deckcraft_anim::ShowState::timeline(presentation, index)));
                }
                let (_, timeline) = timeline.as_ref().ok_or(NO_SLIDE)?;
                let owners = laid.owners.get_or_insert_with(|| paired(presentation, index, &laid.placed));
                let walked = owners.as_ref().map_err(|why| format!("slide {}'s text isn't read at a step: {why}", index.saturating_add(1)))?;
                (laid.drawn, laid.actions) = at_step((presentation, index), (&laid.placed, &laid.bent), walked, timeline, played(timeline, step));
            }
            let (read, lines) = text_of(&laid.placed, &laid.drawn, size_of(presentation));
            (laid.lines, laid.step, text) = (lines, step, Some(read));
        }
        Ok((laid, text))
    }

    /// The answer to slide `slide`'s text at `step`: [`TEXT_READ`], or why not.
    fn text(&mut self, slide: u32, step: u32) -> (u8, Vec<u8>) {
        let Some(size) = self.presentation.as_ref().map(|(presentation, _)| size_of(presentation)) else {
            return (NOT_HELD, Vec::new());
        };
        let (laid, read) = match self.placed(slide, step) {
            Ok(placed) => placed,
            Err(why) => return refused(&why),
        };
        let text = read.unwrap_or_else(|| text_of(&laid.placed, &laid.drawn, size).0);
        if text.len() > MAX_SLIDE_TEXT {
            return refused(&format!("slide {} has more text than a search keeps of one slide", u64::from(slide).saturating_add(1)));
        }
        (TEXT_READ, text.into_bytes())
    }

    /// The answer to where characters `from..to` of slide `slide`'s text at `step` are: [`PLACED`],
    /// or why not.
    fn rects(&mut self, slide: u32, step: u32, from: u32, to: u32) -> (u8, Vec<u8>) {
        let Some(size) = self.presentation.as_ref().map(|(presentation, _)| size_of(presentation)) else {
            return (NOT_HELD, Vec::new());
        };
        let laid = match self.placed(slide, step) {
            Ok((laid, _)) => laid,
            Err(why) => return refused(&why),
        };
        let at = |n: u32| usize::try_from(n).unwrap_or(usize::MAX);
        let rects = rects_of(laid, (at(from), at(to)), size);
        (PLACED, rects.iter().flat_map(|rect| rect.iter().flat_map(|side| side.to_le_bytes())).collect())
    }

    /// The answer to slide `slide`'s links at `step`: [`LINKED`], or why not.
    fn links(&mut self, slide: u32, step: u32) -> (u8, Vec<u8>) {
        if let Err(why) = self.placed(slide, step) {
            return refused(&why);
        }
        let (Some((presentation, _)), Some(laid)) = (&self.presentation, &self.placed) else {
            return refused(NO_SLIDE);
        };
        let (links, more) = links_of(presentation, laid);
        let mut out = Vec::new();
        put_links(&mut out, &links, more);
        (LINKED, out)
    }
}

impl Held {
    /// The presentation made of the notes of the one held, made now if it wasn't.
    fn notes(&mut self) -> Option<&Presentation> {
        if self.notes.is_none() {
            let (presentation, _) = self.presentation.as_ref()?;
            self.notes = Some(notes_of(presentation));
        }
        self.notes.as_ref()
    }

    /// The answer to slide `slide`'s notes drawn at `scale` as the column beside it: [`NOTED`], or
    /// why not.
    fn noted_drawn(&mut self, slide: u32, scale: f32) -> (u8, Vec<u8>) {
        let Some((presentation, now)) = &self.presentation else { return (NOT_HELD, Vec::new()) };
        let (now, size) = (*now, size_of(presentation));
        let Some(index) = usize::try_from(slide).ok().filter(|i| *i < presentation.slides.len()) else { return refused(NO_SLIDE) };
        let Some(((_, h), _, column)) = page_size(size, scale) else { return refused(TOO_LARGE) };
        let Some(notes) = self.notes() else { return (NOT_HELD, Vec::new()) };
        let opts = RenderOpts { scale: f64::from(scale), now, ..RenderOpts::default() };
        let before = deckcraft_render::panics_caught();
        let image = deckcraft_render::render_slide(notes, index, &opts);
        if panicked(before, deckcraft_render::panics_caught(), &image.pixels) {
            return refused("deckcraft could not draw these notes");
        }
        let pixels = u64::from(image.width).saturating_mul(u64::from(image.height)).saturating_mul(4);
        if (image.width, image.height) != (column, h) || u64::try_from(image.pixels.len()).ok() != Some(pixels) {
            return refused("deckcraft drew the notes at another size");
        }
        let placed = deckcraft_render::place_slide_with(notes, index, &RenderOpts { now, ..RenderOpts::default() });
        // The notes, under the title, the last text placed.
        let cut = placed.texts.iter().rev().skip(1).any(|text| {
            let [_, _, _, d, _, f] = text.transform.as_coeffs();
            // The column is the box the text is laid out in, upright: a line goes past it downward.
            text.layout.lines.iter().any(|line| d * line.bottom + f > size.1 + 0.5)
        });
        let mut out = Vec::new();
        if out.try_reserve_exact(image.pixels.len().saturating_add(9)).is_err() {
            return refused("no room for the notes' pixels");
        }
        out.extend_from_slice(&image.width.to_le_bytes());
        out.extend_from_slice(&image.height.to_le_bytes());
        out.push(u8::from(cut));
        out.extend_from_slice(&image.pixels);
        (NOTED, out)
    }

    /// Slide `slide`'s notes placed, and their text if they were placed now; or why not.
    fn noted(&mut self, slide: u32) -> Result<(&Laid, Option<String>), String> {
        let now = self.presentation.as_ref().ok_or(NO_SLIDE)?.1;
        let notes = self.notes().ok_or(NO_SLIDE)?;
        let index = usize::try_from(slide).ok().filter(|i| *i < notes.slides.len()).ok_or(NO_SLIDE)?;
        let size = size_of(notes);
        let mut text = None;
        if self.noted.as_ref().is_none_or(|laid| laid.index != index) {
            self.noted = None;
            let notes = self.notes.as_ref().ok_or(NO_SLIDE)?;
            let placed = deckcraft_render::place_slide_with(notes, index, &RenderOpts { now, ..RenderOpts::default() });
            let bent = bent(notes, index, &placed);
            let (mut drawn, actions) = resting(&placed, &bent);
            // The title, the last text placed, is never searched.
            if let Some(title) = drawn.last_mut() {
                *title = None;
            }
            let (read, lines) = text_of(&placed, &drawn, size);
            text = Some(read);
            self.noted = Some(Laid { index, placed, bent, owners: None, step: AT_REST, drawn, actions, lines });
        }
        Ok((self.noted.as_ref().ok_or(NO_SLIDE)?, text))
    }

    /// The answer to slide `slide`'s notes' text: [`TEXT_READ`], or why not.
    fn notes_text(&mut self, slide: u32) -> (u8, Vec<u8>) {
        let read = match self.noted(slide) {
            Ok((_, read)) => read,
            Err(why) => return refused(&why),
        };
        let (Some(notes), Some(laid)) = (&self.notes, &self.noted) else { return refused(NO_SLIDE) };
        let text = read.unwrap_or_else(|| text_of(&laid.placed, &laid.drawn, size_of(notes)).0);
        if text.len() > MAX_SLIDE_TEXT {
            return refused(&format!("slide {}'s notes have more text than a search keeps of one slide", u64::from(slide).saturating_add(1)));
        }
        (TEXT_READ, text.into_bytes())
    }

    /// The answer to where characters `from..to` of slide `slide`'s notes are in their column:
    /// [`PLACED`], or why not.
    fn notes_rects(&mut self, slide: u32, from: u32, to: u32) -> (u8, Vec<u8>) {
        if let Err(why) = self.noted(slide) {
            return refused(&why);
        }
        let (Some(notes), Some(laid)) = (&self.notes, &self.noted) else { return refused(NO_SLIDE) };
        let at = |n: u32| usize::try_from(n).unwrap_or(usize::MAX);
        let rects = rects_of(laid, (at(from), at(to)), size_of(notes));
        (PLACED, rects.iter().flat_map(|rect| rect.iter().flat_map(|side| side.to_le_bytes())).collect())
    }
}

/// The presentation made of `presentation`'s speaker notes, for the column beside each slide: its
/// slides at the column's size, half as wide as a slide and as tall, each white, without its
/// master's or its layout's shapes, holding one text box of the slide's notes, anchored at its top,
/// its lines running across and wrapped. What the notes'
/// text doesn't set comes from the slide master, as for any text box, and its colours from the
/// theme's dark text on its light paper, whatever the master maps them to. A copy costs little: a
/// presentation holds its slides, masters and media behind `Arc`.
fn notes_of(presentation: &Presentation) -> Presentation {
    let mut notes = presentation.clone();
    let (width, height) = size_of(presentation);
    let column = width / 2.0;
    notes.slide_size = Size { width: column, height };
    let white = Background::Fill { fill: Fill::Solid { color: ColorRef::rgb(Rgba::rgb(255, 255, 255)) } };
    let colours: Vec<(String, String)> =
        [("bg1", "lt1"), ("tx1", "dk1"), ("bg2", "lt2"), ("tx2", "dk2")].iter().map(|(a, b)| ((*a).into(), (*b).into())).collect();
    notes.slides = presentation
        .slides
        .iter()
        .map(|slide| {
            // At the top, upright, straight and wrapped, within the column's edges, whatever the
            // notes say: notes taller than the column are cut at its bottom, and said, never
            // shifted up past its top nor run past one of its sides.
            let mut notes = slide.notes.clone();
            for inset in [&mut notes.body.inset_l, &mut notes.body.inset_t, &mut notes.body.inset_r, &mut notes.body.inset_b] {
                *inset = inset.map(|inset| inset.max(0.0));
            }
            notes.body.anchor = Some(TextAnchor::Top);
            notes.body.vert = Some(TextDir::Horizontal);
            notes.body.rot = Some(0.0);
            notes.body.wrap = Some(true);
            notes.body.warp = None;
            let text = Shape {
                id: ShapeId(1),
                xfrm: Some(Xfrm { x: 0.0, y: 0.0, w: column, h: height, ..Xfrm::default() }),
                text: Some(notes),
                text_box: true,
                ..Shape::default()
            };
            Arc::new(Slide {
                id: slide.id,
                layout: slide.layout,
                shapes: vec![text],
                background: Some(white.clone()),
                show_master_shapes: false,
                color_map: Some(colours.clone()),
                ..Slide::default()
            })
        })
        .collect();
    // The title last, over the notes: always the last text placed. As wide as its line, measured
    // once in the presentation's font, at the column's top right.
    let wide = titled_width(&notes).unwrap_or(column).min(column);
    let title = titled(column, wide);
    for slide in &mut notes.slides {
        Arc::make_mut(slide).shapes.push(title.clone());
    }
    notes
}

/// The title at the top of the notes' column, on every page with the column, notes or none: so an
/// empty column reads as no notes. The owner asked for it. Never searched, and no link.
const TITLE: &str = "PRESENTATION NOTES";

/// The title's type size, in points: small, as capitals read larger.
const TITLE_SIZE: f64 = 8.0;

/// The space about the title's line within its backing, in points, each side and above and below.
const TITLE_PAD: f64 = 3.0;

/// The title's height: a line of it, and its padding above and below.
const TITLE_HEIGHT: f64 = TITLE_SIZE * 1.2 + 2.0 * TITLE_PAD;

/// The title's text box, at the top right of a column `column` points wide, its line `wide` points:
/// [`TITLE`] in the presentation's font, small, gray, on one line, aligned right, on a white backing
/// four fifths opaque, so it stays legible over the notes and theirs show under it faintly.
fn titled(column: f64, wide: f64) -> Shape {
    let gray = Fill::Solid { color: ColorRef::rgb(Rgba::rgb(128, 128, 128)) };
    let props = RunProps { size: Some(TITLE_SIZE), fill: Some(gray), ..RunProps::default() };
    let paragraph = Paragraph {
        props: ParaProps { align: Some(Align::Right), ..ParaProps::default() },
        runs: vec![Run::with(TITLE, props)],
        ..Paragraph::default()
    };
    let body = BodyProps {
        anchor: Some(TextAnchor::Top),
        vert: Some(TextDir::Horizontal),
        rot: Some(0.0),
        wrap: Some(false),
        inset_l: Some(TITLE_PAD),
        inset_r: Some(TITLE_PAD),
        inset_t: Some(TITLE_PAD),
        inset_b: Some(TITLE_PAD),
        ..BodyProps::default()
    };
    let w = (wide + 2.0 * TITLE_PAD).min(column);
    Shape {
        id: ShapeId(2),
        xfrm: Some(Xfrm { x: column - w, y: 0.0, w, h: TITLE_HEIGHT, ..Xfrm::default() }),
        text: Some(TextBody { body, paragraphs: vec![paragraph], ..TextBody::default() }),
        text_box: true,
        fill: Some(Fill::Solid { color: ColorRef::rgb(Rgba::rgba(255, 255, 255, 204)) }),
        ..Shape::default()
    }
}

/// How wide the title's line is in the notes' presentation `notes`, in points, as deckcraft lays it
/// out in the font its first slide gives a text box. `None` without a slide to measure on.
fn titled_width(notes: &Presentation) -> Option<f64> {
    let slide = notes.slides.first()?;
    let ctx = Ctx::for_slide(notes, slide)?;
    let shape = titled(notes.slide_size.width, notes.slide_size.width);
    let body = shape.text.as_ref()?;
    let (w, h) = (notes.slide_size.width, TITLE_HEIGHT);
    let rect = deckcraft_render::shape_geometry(&shape, w, h).text_rect;
    let layout = deckcraft_text::layout(&ctx, &shape, body, &Opts { rect, fields: &NoFields, prompt_color: None, no_shrink: false });
    let spans = layout.lines.iter().flat_map(|line| line.spans(line.start, line.end));
    let (left, right) = spans.fold((f64::INFINITY, f64::NEG_INFINITY), |(left, right), (l, r)| (left.min(l), right.max(r)));
    (left.is_finite() && right.is_finite() && right > left).then_some(right - left)
}

/// How wide the gap between a slide and its notes' column is, a share of the slide's width: a
/// couple of pixels, 3 on a slide drawn 1,000 pixels wide and 4 on one 1,600 wide, at least 1. The
/// owner asked for it, so that the two read as apart. A share, never a floor in pixels: the page's
/// size in points (`Source::size`) is what the viewer maps a match's place into its pixels by.
const GAP: f64 = 1.0 / 400.0;

/// How wide a page of a slide `width` points and its notes is, in points: the slide, the gap and
/// the column, half as wide as the slide.
fn noted_width(width: f64) -> f64 {
    width * (1.5 + GAP)
}

/// The size in pixels of a page of a slide `size` points and its notes' column, drawn at `scale`:
/// the slide's, the gap's width and the column's, each as deckcraft rounds them. `None` past
/// [`MAX_PIXELS`] or deckcraft's longest side, for the whole page.
fn page_size(size: (f64, f64), scale: f32) -> Option<((u32, u32), u32, u32)> {
    let (w, h) = drawn_size(size.0, size.1, scale)?;
    let (gap, _) = drawn_size(size.0 * GAP, size.1, scale)?;
    let (column, _) = drawn_size(size.0 / 2.0, size.1, scale)?;
    let wide = w.checked_add(gap)?.checked_add(column).filter(|wide| *wide <= deckcraft_render::MAX_SIDE)?;
    (u64::from(wide).saturating_mul(u64::from(h)) <= MAX_PIXELS).then_some(((w, h), gap, column))
}

/// Why a page isn't drawn at the size asked.
const TOO_LARGE: &str = "the page is too large to draw at this size";

/// Why a slide asked for isn't there.
const NO_SLIDE: &str = "the presentation has no such slide";

/// How deckcraft's renderer draws a placed text at a step: under which transform from the text's own
/// space to the slide (its coefficients), and each of its paragraphs moved by how much in that
/// space, `None` for one it doesn't draw. The box a WordArt warp bends it within ([`bent`]); and the
/// text laid out again, where the renderer lays it out again at the step: `None` for as placed.
#[derive(Debug)]
struct Drawn {
    transform: [f64; 6],
    paras: Vec<Option<(f64, f64)>>,
    bent: Option<[f64; 4]>,
    layout: Option<TextLayout>,
}

impl Drawn {
    /// The text `text` drawn as deckcraft placed it, within `bent` if a warp bends it.
    fn placed(text: &PlacedText, bent: Option<[f64; 4]>) -> Self {
        Self { transform: text.transform.as_coeffs(), paras: vec![Some((0.0, 0.0)); text.body.paragraphs.len()], bent, layout: None }
    }

    /// The lines of `text` as drawn: laid out again, or as placed.
    fn layout<'a>(&'a self, text: &'a PlacedText) -> &'a TextLayout {
        self.layout.as_ref().unwrap_or(&text.layout)
    }
}

/// Where a shape's action is at a step: where deckcraft placed it, its box (`place_slide_with`'s,
/// in the slide's points); where the step moves its shape, the shape's own box, `size`, mapped to
/// the slide by `.0`; or nowhere, where the step doesn't draw its shape.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Acted {
    AsPlaced,
    Moved([f64; 6], (f64, f64)),
    Gone,
}

/// The identity, as an affine map's coefficients.
const IDENTITY: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// What a slide `placed`, its texts bent within `bent`, draws at rest: every text where deckcraft
/// placed it, and every shape's action.
fn resting(placed: &Placed, bent: &[Option<[f64; 4]>]) -> (Vec<Option<Drawn>>, Vec<Acted>) {
    let drawn = placed.texts.iter().enumerate().map(|(at, text)| Some(Drawn::placed(text, bent.get(at).copied().flatten())));
    (drawn.collect(), vec![Acted::AsPlaced; placed.links.len()])
}

/// What slide `index` of `presentation`, placed as `placed`, its texts bent within `bent` and paired
/// with their shapes `walked`, draws `step` main steps of `timeline` played, as deckcraft's renderer
/// does. The master's and the layout's shapes take no state, as the renderer draws them
/// (`backdrop`): their ids may be the slide's shapes'. A slide's text only where its shape and the
/// groups it is in are visible and not fully transparent, moved by its shape's state around the
/// shape's centre, laid out again where the renderer does so ([`relaid`]), and its paragraphs that a
/// build hides left out; and the same of each shape's action.
fn at_step(
    (presentation, index): (&Presentation, usize),
    (placed, bent): (&Placed, &[Option<[f64; 4]>]),
    walked: &Walked,
    timeline: &Timeline,
    step: usize,
) -> (Vec<Option<Drawn>>, Vec<Acted>) {
    let shown = |id: &ShapeId| {
        let state = timeline.state(*id, None, step, 0.0);
        state.visible && state.opacity > 0.001
    };
    let moved = |owner: &Owner| -> Option<(ShapeState, [f64; 6])> {
        let id = *owner.chain.last()?;
        if !owner.chain.iter().all(shown) {
            return None;
        }
        let state = shape_state(timeline, id, step);
        let moved = moved(owner, &state)?;
        Some((state, moved))
    };
    let drawn = placed.texts.iter().zip(&walked.texts).enumerate().map(|(at, (text, (owner, _)))| {
        let bent = bent.get(at).copied().flatten();
        if !owner.slide {
            return Some(Drawn::placed(text, bent));
        }
        let (state, moved) = moved(owner)?;
        let para = |at: usize| match state.paras.iter().find(|(para, _)| *para == at) {
            Some((_, para)) if !para.visible || para.opacity <= 0.001 => None,
            Some((_, para)) => Some((para.offset.x, para.offset.y)),
            None => Some((0.0, 0.0)),
        };
        let paras = (0..text.body.paragraphs.len()).map(para).collect();
        match relaid((presentation, index), text, owner, times(moved, times(owner.parent, owner.own))) {
            Some((transform, layout, bent)) => Some(Drawn { transform, paras, bent, layout: Some(layout) }),
            None => Some(Drawn { transform: times(moved, text.transform.as_coeffs()), paras, bent, layout: None }),
        }
    });
    // Actions in the order deckcraft placed them, which is the walk's.
    let mut owners = walked.shapes.iter();
    let actions = placed.links.iter().map(|link| {
        if link.text {
            return Acted::AsPlaced;
        }
        match owners.next() {
            Some(owner) if owner.slide => match moved(owner) {
                Some((_, moved)) => Acted::Moved(times(moved, times(owner.parent, owner.own)), owner.size),
                None => Acted::Gone,
            },
            _ => Acted::AsPlaced,
        }
    });
    (drawn.collect(), actions.collect())
}

/// Text `text` of slide `index` of `presentation`, whose shape `owner` the step places at `at` on
/// the slide, laid out again as deckcraft's renderer does: a shape's text in a group is set at the
/// shape's size on the slide, in points (`text_space`), so where the step scales the shape, its lines
/// break anew. Its transform, its lines, and the box a warp bends them within. `None` where the
/// renderer draws the placement as it is: outside a group, at the shape's size as placed, or for a
/// table's cell, which clv leaves as placed.
fn relaid(
    (presentation, index): (&Presentation, usize),
    text: &PlacedText,
    owner: &Owner,
    at: [f64; 6],
) -> Option<([f64; 6], TextLayout, Option<[f64; 4]>)> {
    let path = owner.path.as_ref()?;
    let (w, h) = owner.size;
    let (tw, th, space) = text_space(at, owner.depth, w, h);
    let (placed_w, placed_h, _) = text_space(times(owner.parent, owner.own), owner.depth, w, h);
    if (tw - placed_w).abs() < 1e-9 && (th - placed_h).abs() < 1e-9 {
        return None;
    }
    let slide = presentation.slides.get(index)?;
    let ctx = Ctx::for_slide(presentation, slide)?;
    let (first, rest) = path.split_first()?;
    let shape = rest.iter().try_fold(slide.shapes.get(*first)?, |shape, at| match &shape.kind {
        ShapeKind::Group { children, .. } => children.get(*at),
        _ => None,
    })?;
    let rect = deckcraft_render::shape_geometry(shape, tw, th).text_rect;
    let opts = Opts { rect, fields: &NoFields, prompt_color: None, no_shrink: false };
    // The placed body: its fields already hold what they show.
    let layout = deckcraft_text::layout(&ctx, shape, &text.body, &opts);
    let transform = text_transform(space, [rect.x0, rect.y0, rect.x1, rect.y1], layout.rotation);
    let bent = bent_box(Some(&ctx), &text.body, &layout);
    Some((transform, layout, bent))
}

/// The size a shape `w` × `h`, `depth` groups deep, placed on the slide by `at`, sets its text at,
/// and the transform its text is drawn under, as deckcraft's `text_space`: in a group whose space
/// scales the shape, the shape's size on the slide, `at` with that scale taken out, so insets and
/// font sizes stay in points; else the shape's own size, and `at`.
fn text_space(at: [f64; 6], depth: usize, w: f64, h: f64) -> (f64, f64, [f64; 6]) {
    let [a, b, c, d, _, _] = at;
    let (sx, sy) = (a.hypot(b), c.hypot(d));
    let ok = |k: f64| k.is_finite() && k > 1e-9;
    if depth == 0 || !ok(sx) || !ok(sy) || ((sx - 1.0).abs() < 1e-9 && (sy - 1.0).abs() < 1e-9) {
        return (w, h, at);
    }
    let (tw, th) = (w * sx, h * sy);
    if !tw.is_finite() || !th.is_finite() {
        return (w, h, at);
    }
    (tw, th, times(at, [1.0 / sx, 0.0, 0.0, 1.0 / sy, 0.0, 0.0]))
}

/// The transform a text laid out in `rect` (left, top, right, bottom) is drawn under, its shape
/// drawn under `at`, as deckcraft's `text_transform`: flipped back where `at` mirrors it, and turned
/// by the text's own `rotation`, in degrees, around the rectangle's centre.
fn text_transform(at: [f64; 6], [left, top, right, bottom]: [f64; 4], rotation: f64) -> [f64; 6] {
    let (cx, cy) = ((left + right) / 2.0, (top + bottom) / 2.0);
    let around = |m: [f64; 6]| [translated(cx, cy), m, translated(-cx, -cy)].into_iter().fold(IDENTITY, times);
    let [a, b, c, d, _, _] = at;
    let centred = cx.is_finite() && cy.is_finite();
    let mut out = at;
    if a * d - b * c < 0.0 && centred {
        out = times(out, around([-1.0, 0.0, 0.0, 1.0, 0.0, 0.0]));
    }
    if rotation != 0.0 && rotation.is_finite() && centred {
        let (sin, cos) = rotation.to_radians().sin_cos();
        out = times(out, around([cos, sin, -sin, cos, 0.0, 0.0]));
    }
    out
}

/// What `state` moves its shape `owner` by on the slide, as deckcraft's renderer moves a shape: its
/// offset in its parent's space, and its scale and turn around its centre. `None` where the shape's
/// place has no inverse, a box of no size.
fn moved(owner: &Owner, state: &ShapeState) -> Option<[f64; 6]> {
    if state.offset.x == 0.0 && state.offset.y == 0.0 && state.scale == (1.0, 1.0) && state.rotate == 0.0 {
        return Some(IDENTITY);
    }
    let (w, h) = owner.size;
    let (sin, cos) = state.rotate.to_radians().sin_cos();
    let around = [
        translated(w / 2.0, h / 2.0),
        [cos, sin, -sin, cos, 0.0, 0.0],
        [state.scale.0, 0.0, 0.0, state.scale.1, 0.0, 0.0],
        translated(-w / 2.0, -h / 2.0),
    ]
    .into_iter()
    .fold(IDENTITY, times);
    let at = times(owner.parent, owner.own);
    let moved = [owner.parent, translated(state.offset.x, state.offset.y), owner.own, around].into_iter().fold(IDENTITY, times);
    let moved = times(moved, inverse(at)?);
    moved.iter().all(|c| c.is_finite()).then_some(moved)
}

/// A translation by `x`, `y`, as an affine map's coefficients.
fn translated(x: f64, y: f64) -> [f64; 6] {
    [1.0, 0.0, 0.0, 1.0, x, y]
}

/// The affine map `a` after `b`, each as its coefficients: a point mapped by `b`, then by `a`.
fn times([a, b, c, d, e, f]: [f64; 6], [g, h, i, j, k, l]: [f64; 6]) -> [f64; 6] {
    [a * g + c * h, b * g + d * h, a * i + c * j, b * i + d * j, a * k + c * l + e, b * k + d * l + f]
}

/// The inverse of the affine map `m`, if it has one.
fn inverse([a, b, c, d, e, f]: [f64; 6]) -> Option<[f64; 6]> {
    let det = a * d - b * c;
    (det.is_finite() && det.abs() > 1e-12).then(|| [d / det, -b / det, -c / det, a / det, (c * f - d * e) / det, (b * e - a * f) / det])
}

/// A shape on a slide, as the worker walks it: the shapes whose state the renderer asks before it
/// draws it, the groups it is in, outermost first, then itself; its parent's space on the slide, and
/// its own place in that space, each as an affine map's coefficients; its size; how many groups deep
/// it is; whether it is the slide's own, not its master's or its layout's; and, for a shape whose
/// own text this is, where it is among the slide's shapes, an index at each depth.
#[derive(Clone, Debug)]
struct Owner {
    chain: Vec<ShapeId>,
    parent: [f64; 6],
    own: [f64; 6],
    size: (f64, f64),
    depth: usize,
    slide: bool,
    path: Option<Vec<usize>>,
}

/// A slide's shapes, as the worker walks it: for each text that deckcraft places, in its order, the
/// shape it is in and how many paragraphs it has; and each shape with an action, in its order.
#[derive(Debug, Default)]
struct Walked {
    texts: Vec<(Owner, usize)>,
    shapes: Vec<Owner>,
}

/// The texts of slide `index` of `presentation` paired with their shapes: the worker's own walk of
/// the slide ([`walked`]), checked against what deckcraft placed, `placed`, text by text, by their
/// count of paragraphs, and by the count of shapes' actions. Or why they don't agree.
fn paired(presentation: &Presentation, index: usize, placed: &Placed) -> Result<Walked, String> {
    let walked = walked(presentation, index);
    if walked.texts.len() != placed.texts.len() {
        return Err(format!("deckcraft placed {} texts, and its shapes hold {}", placed.texts.len(), walked.texts.len()));
    }
    for (at, (text, (_, paragraphs))) in placed.texts.iter().zip(&walked.texts).enumerate() {
        if text.body.paragraphs.len() != *paragraphs {
            return Err(format!(
                "deckcraft placed text {} with {} paragraphs, and its shape holds {paragraphs}",
                at.saturating_add(1),
                text.body.paragraphs.len()
            ));
        }
    }
    let actions = placed.links.iter().filter(|link| !link.text).count();
    if actions != walked.shapes.len() {
        return Err(format!("deckcraft placed {actions} shapes' actions, and its shapes have {}", walked.shapes.len()));
    }
    Ok(walked)
}

/// The shapes of slide `index` of `presentation` that deckcraft places text of, in the order it
/// places them (`place_slide_with`): the master's shapes but its placeholders, if the slide shows
/// them, then the layout's likewise, then the slide's own, each depth first.
fn walked(presentation: &Presentation, index: usize) -> Walked {
    let mut out = Walked::default();
    let Some(slide) = presentation.slides.get(index) else { return out };
    let Some(ctx) = Ctx::for_slide(presentation, slide) else { return out };
    let (show_layout, show_master) = resolve::show_master_shapes(slide, ctx.layout);
    let start = (IDENTITY, 0);
    if show_master {
        let master = Ctx::for_master(presentation, ctx.master);
        for shape in ctx.master.shapes.iter().filter(|shape| shape.ph.is_none()) {
            walk(&master, shape, start, (&[], None), &mut out);
        }
    }
    if show_layout && let Some(layout) = ctx.layout {
        let layout_ctx = Ctx::for_layout(presentation, ctx.master, layout);
        for shape in layout.shapes.iter().filter(|shape| shape.ph.is_none()) {
            walk(&layout_ctx, shape, start, (&[], None), &mut out);
        }
    }
    for (at, shape) in slide.shapes.iter().enumerate() {
        walk(&ctx, shape, start, (&[], Some(&[at])), &mut out);
    }
    out
}

/// `shape`, `depth` groups deep in a parent space that `parent` maps to the slide, within the groups
/// `chain`, walked as deckcraft places text: not a hidden shape, nor one past 32 groups deep, nor one
/// without a finite place; a group's shapes in it; a table's cells with text, each a text; no text of
/// a chart or of ink; and a shape's own text, unless it is empty. `path` is where it is among the
/// slide's own shapes; `None` for the master's and the layout's.
fn walk(ctx: &Ctx, shape: &Shape, (parent, depth): ([f64; 6], usize), (chain, path): (&[ShapeId], Option<&[usize]>), out: &mut Walked) {
    if depth > 32 || shape.hidden {
        return;
    }
    let xfrm = resolve::xfrm(ctx, shape);
    if !xfrm.is_finite() {
        return;
    }
    let mut chain = chain.to_vec();
    chain.push(shape.id);
    let owner = Owner { chain, parent, own: xfrm.affine().as_coeffs(), size: (xfrm.w, xfrm.h), depth, slide: path.is_some(), path: None };
    if shape.click.is_some() {
        out.shapes.push(owner.clone());
    }
    match &shape.kind {
        ShapeKind::Group { children, child } => {
            // As deckcraft maps a group's children to it: its child box scaled to its own box.
            let scale = |own: f64, theirs: f64| if theirs.abs() > 1e-9 { own / theirs } else { 1.0 };
            let inner = [owner.own, [scale(xfrm.w, child.w), 0.0, 0.0, scale(xfrm.h, child.h), 0.0, 0.0], translated(-child.x, -child.y)];
            let inner = times(parent, inner.into_iter().fold(IDENTITY, times));
            for (at, child) in children.iter().enumerate() {
                let path = path.map(|path| [path, &[at]].concat());
                walk(ctx, child, (inner, depth.saturating_add(1)), (&owner.chain, path.as_deref()), out);
            }
        }
        ShapeKind::Table(table) => {
            // Which cells, as deckcraft lists them: their rows' heights don't change which.
            for (row, column, _) in deckcraft_render::table_cell_rects(table, &vec![0.0; table.rows.len()]) {
                if let Some(cell) = table.cell(row, column).filter(|cell| !cell.text.is_empty()) {
                    out.texts.push((owner.clone(), cell.text.paragraphs.len()));
                }
            }
        }
        ShapeKind::Chart(_) | ShapeKind::Ink { .. } => {}
        _ => {
            if let Some(text) = shape.text.as_ref().filter(|text| !text.is_empty()) {
                let path = path.map(<[usize]>::to_vec);
                out.texts.push((Owner { path, ..owner }, text.paragraphs.len()));
            }
        }
    }
}

/// A slide's width and height in points.
fn size_of(presentation: &Presentation) -> (f64, f64) {
    (presentation.slide_size.width, presentation.slide_size.height)
}

/// The bounds of `rect` (left, top, right, bottom) on a slide `size` points, cut to it: `None` for
/// one off it, or with a side that isn't a number. The sides are checked before they are cut, as a
/// cut would make a number of one that isn't.
fn on_slide(rect: [f64; 4], (width, height): (f64, f64)) -> Option<[f32; 4]> {
    if !rect.iter().all(|side| side.is_finite()) {
        return None;
    }
    let [left, top, right, bottom] = rect;
    let (left, top, right, bottom) = (left.max(0.0), top.max(0.0), right.min(width), bottom.min(height));
    (left < right && top < bottom).then_some([left as f32, top as f32, right as f32, bottom as f32])
}

/// The bounds on a slide `size` points of what the slide shows of `rect` (left, top, right,
/// bottom) in a placed text's own space, mapped to the slide by `transform`'s coefficients. The
/// four corners are mapped, and the shape they make is cut by each of the slide's edges in turn.
/// The bounds of what is left are square to the slide. `None` for a rectangle wholly off the slide,
/// as a turned line past a corner is though its bounds meet the slide, or with a corner that isn't
/// a number.
fn mapped([a, b, c, d, e, f]: [f64; 6], [left, top, right, bottom]: [f64; 4], (width, height): (f64, f64)) -> Option<[f32; 4]> {
    let corners = [(left, top), (right, top), (right, bottom), (left, bottom)].map(|(x, y)| (a * x + c * y + e, b * x + d * y + f));
    if !corners.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
        return None;
    }
    let mut shown = corners.to_vec();
    for (axis, edge, side) in [(0, 0.0, 1.0), (0, width, -1.0), (1, 0.0, 1.0), (1, height, -1.0)] {
        shown = clipped(&shown, axis, edge, side);
    }
    let none = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    let bounds = shown.iter().fold(none, |[left, top, right, bottom], &(x, y)| [left.min(x), top.min(y), right.max(x), bottom.max(y)]);
    // Nothing left is no number, and no rectangle.
    on_slide(bounds, (width, height))
}

/// The polygon `points` cut by the line where coordinate `axis` (0 for x, 1 for y) is `edge`: what
/// is on its `side` (1 past the line, -1 before it), and where the polygon's edges cross the line,
/// as Sutherland and Hodgman cut a polygon by a window's edge.
fn clipped(points: &[(f64, f64)], axis: usize, edge: f64, side: f64) -> Vec<(f64, f64)> {
    let at = |point: (f64, f64)| if axis == 0 { point.0 } else { point.1 };
    let kept = |point: (f64, f64)| side * (at(point) - edge) >= 0.0;
    let mut out = Vec::with_capacity(points.len().saturating_add(1));
    for (&from, &to) in points.iter().zip(points.iter().cycle().skip(1)) {
        if kept(from) {
            out.push(from);
        }
        // One end on each side, so the two differ along the axis.
        if kept(from) != kept(to) {
            let t = (edge - at(from)) / (at(to) - at(from));
            out.push((from.0 + t * (to.0 - from.0), from.1 + t * (to.1 - from.1)));
        }
    }
    out
}

/// For each text of slide `index` of `presentation`, `placed`, the box in its own space that
/// deckcraft bends it within through a WordArt warp; `None` for text drawn straight. A text is bent
/// as deckcraft's renderer decides (`text_warp`): by a warp of its own body's that deckcraft draws,
/// unless the text runs vertically. clv doesn't map a character through the warp, which deckcraft
/// keeps to its renderer. A warp's guides span the shape's text rectangle, and carry a line up to
/// about its height past it. So the box is the text's box, grown on each side by its tallest line.
fn bent(presentation: &Presentation, index: usize, placed: &Placed) -> Vec<Option<[f64; 4]>> {
    let ctx = presentation.slides.get(index).and_then(|slide| Ctx::for_slide(presentation, slide));
    placed.texts.iter().map(|text| bent_box(ctx.as_ref(), &text.body, &text.layout)).collect()
}

/// The box in its own space that a warp of `body`'s bends its lines, laid out as `layout`, within
/// ([`bent`]); `None` for text drawn straight.
fn bent_box(ctx: Option<&Ctx>, body: &TextBody, layout: &TextLayout) -> Option<[f64; 4]> {
    // A shape that has the text's own body properties alone: a warp it inherits isn't seen.
    let own = Shape { text: Some(TextBody { body: body.body.clone(), ..TextBody::default() }), ..Shape::default() };
    deckcraft_render::text_warp(ctx?, &own, layout.inner).filter(|_| layout.rotation == 0.0)?;
    let tallest = layout.lines.iter().map(|line| line.bottom - line.top).fold(0.0, f64::max);
    let inner = layout.inner;
    Some([inner.x0 - tallest, inner.y0 - tallest, inner.x1 + tallest, inner.y1 + tallest])
}

/// The lines of paragraph `para` of a text laid out as `layout` that may hold characters
/// `from..to`: those from the first that ends past `from` (a paragraph's lines are in its order).
fn lines_of(layout: &TextLayout, para: usize, (from, to): (usize, usize)) -> impl Iterator<Item = &LineInfo> {
    let (first, count) = layout.para_lines.get(para).copied().unwrap_or((0, 0));
    let lines = layout.lines.get(first..first.saturating_add(count)).unwrap_or(&[]);
    let lines = lines.get(lines.partition_point(|line| line.end <= from)..).unwrap_or(&[]);
    lines.iter().take_while(move |line| line.start < to).filter(move |line| line.para == para)
}

/// The rectangles of characters `from..to` of paragraph `para` of `text`, drawn as `drawn` says, on
/// a slide `size` points: one a line they run over, from that line's own characters (more where
/// bidi text parts them), square to the slide and cut to it. None for a line off the slide, nor for
/// a paragraph not drawn. For text that a warp bends ([`Drawn::bent`]), that box alone, once,
/// wherever the characters are, moved with the paragraph.
fn boxes(text: &PlacedText, drawn: &Drawn, para: usize, (from, to): (usize, usize), size: (f64, f64)) -> Vec<[f32; 4]> {
    let Some((dx, dy)) = drawn.paras.get(para).copied().flatten() else { return Vec::new() };
    let (transform, bent, layout) = (drawn.transform, drawn.bent, drawn.layout(text));
    let lines = || lines_of(layout, para, (from, to));
    let straight = bent.is_none().then(lines).into_iter().flatten().flat_map(move |line| {
        let spans = line.spans(from, to);
        spans.into_iter().filter_map(move |(left, right)| mapped(transform, [left + dx, line.top + dy, right + dx, line.bottom + dy], size))
    });
    let shown = bent.filter(|_| lines().any(|line| !line.spans(from, to).is_empty()));
    let shown = shown.map(|[left, top, right, bottom]| [left + dx, top + dy, right + dx, bottom + dy]);
    straight.chain(shown.and_then(|rect| mapped(transform, rect, size))).collect()
}

/// The hyperlinks on `paragraph`'s text: for each, its first character and one past its last, as
/// deckcraft counts them. Runs side by side under equal hyperlinks are one link; a character
/// between them that is under none makes them two.
fn linked(paragraph: &Paragraph) -> Vec<(usize, usize, &Hyperlink)> {
    let mut out: Vec<(usize, usize, &Hyperlink)> = Vec::new();
    let mut at = 0usize;
    for run in &paragraph.runs {
        let end = at.saturating_add(run.char_len());
        match (&run.props.link, out.last_mut()) {
            (Some(link), Some(last)) if last.1 == at && last.2 == link => last.1 = end,
            (Some(link), _) => out.push((at, end, link)),
            (None, _) => {}
        }
        at = end;
    }
    out
}

/// The links of a slide of `presentation`, `laid`: each hyperlink on text, a rectangle a line it
/// runs over; then each shape's action, its box. At most [`MAX_LINKS`], each with at most
/// [`MAX_LINK_RECTS`] rectangles, and how many more there were. None for a link off the slide.
fn links_of(presentation: &Presentation, laid: &Laid) -> (Vec<super::Link>, usize) {
    let (size, index, placed) = (size_of(presentation), laid.index, &laid.placed);
    let (mut links, mut more) = (Vec::<super::Link>::new(), 0usize);
    let mut add = |rects: &mut dyn Iterator<Item = [f32; 4]>, link: &Hyperlink| {
        let Some(first) = rects.next() else { return };
        if links.len() >= MAX_LINKS {
            more = more.saturating_add(1);
            return;
        }
        let rects = std::iter::once(first).chain(rects.take(MAX_LINK_RECTS.saturating_sub(1))).collect();
        let (address, target) = leads(presentation, index, link);
        links.push(super::Link { page: index, rects, address, target });
    };
    // A hyperlink on text by the characters it is on, never by where deckcraft's own boxes for it
    // are: a link's runs are its own, whatever text with the same link is beside them.
    for (at, text) in placed.texts.iter().enumerate() {
        // A text not drawn at the step has no links.
        let Some(drawn) = laid.drawn.get(at).and_then(Option::as_ref) else { continue };
        for (para, paragraph) in text.body.paragraphs.iter().enumerate() {
            for (from, to, link) in linked(paragraph) {
                add(&mut boxes(text, drawn, para, (from, to), size).into_iter(), link);
            }
        }
    }
    // A shape's action where the step draws the shape: its box as placed, or the shape's own box
    // where the step moves it.
    for (action, acted) in placed.links.iter().zip(&laid.actions).filter(|(link, _)| !link.text) {
        let rect = match acted {
            Acted::AsPlaced => on_slide([action.rect.x0, action.rect.y0, action.rect.x1, action.rect.y1], size),
            Acted::Moved(at, (w, h)) => mapped(*at, [0.0, 0.0, *w, *h], size),
            Acted::Gone => continue,
        };
        add(&mut rect.into_iter(), &action.link);
    }
    (links, more)
}

/// Where `link`, on slide `index` of `presentation`, leads, and its address for the reader to copy,
/// if it has one. A slide goes to its page, the next, the previous, the first and the last
/// slide too; an address as a document's does. A sound is never played, nor the show's own
/// actions taken: those are said.
fn leads(presentation: &Presentation, index: usize, link: &Hyperlink) -> (Option<String>, Target) {
    let slides = presentation.slides.len();
    let page = |page: Option<usize>, none: &str| match page.filter(|page| *page < slides) {
        Some(page) => (None, Target::Place { page, y: 0.0 }),
        None => (None, Target::Other(none.into())),
    };
    let said = |words: &str| (None, Target::Other(cut(words, MAX_SAID).to_owned()));
    match &link.action {
        Action::Url { url } => addressed(url),
        Action::Slide { slide } => {
            page(presentation.slides.iter().position(|held| held.id == *slide), "a link to a slide this presentation doesn't have")
        }
        Action::NextSlide => page(index.checked_add(1), "no slide after the last"),
        Action::PreviousSlide => page(index.checked_sub(1), "no slide before the first"),
        Action::FirstSlide => page(Some(0), "no slide"),
        Action::LastSlide => page(slides.checked_sub(1), "no slide"),
        Action::EndShow => said("a link that ends the slide show, which clv doesn't play"),
        Action::LastViewed => said("a link to the last slide seen in the slide show, which clv doesn't play"),
        Action::CustomShow { name, .. } => said(&format!("a link to the custom show {}, which clv doesn't play", cut(name, MAX_SHOW_NAME))),
        Action::Program { .. } => said("a link that starts a program, which clv doesn't"),
        Action::PlayMedia => said("a link that plays a sound or a video, which clv doesn't"),
    }
}

/// Where the address `url` leads, as a document's does: what starts as a URI does, a scheme and a
/// colon, to a web address, whatever the scheme; anything else to a file, by its path, with the
/// place in it after a `#`. A path and a name are a URL's: percent-decoded, where that gives text.
fn addressed(url: &str) -> (Option<String>, Target) {
    let said = |words: &str| (None, Target::Other(words.into()));
    if url.len() > MAX_ADDRESS {
        return said("a link whose address is too long to follow");
    }
    let address = Some(url.to_owned());
    let scheme = url.split_once(':').map(|(scheme, _)| scheme);
    let is_scheme = |scheme: &str| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    };
    if scheme.is_some_and(is_scheme) {
        return (address, Target::Web(url.to_owned()));
    }
    let (path, fragment) = match url.split_once('#') {
        Some((path, name)) => (path, Some(decoded(name)).filter(|name| !name.is_empty())),
        None => (url, None),
    };
    match fragment.as_ref().is_some_and(|name| name.len() > MAX_NAME) {
        true => said("a link to a place whose name is too long to follow"),
        false => (address, Target::File { path: decoded(path), fragment, page: None }),
    }
}

/// `text` with each `%` and two hexadecimal digits made the byte they say, as a URL's path or
/// fragment is read; as it is where that isn't UTF-8.
fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let digit = |at: usize| bytes.get(at).and_then(|b| char::from(*b).to_digit(16)).and_then(|d| u8::try_from(d).ok());
    let (mut out, mut at) = (Vec::with_capacity(bytes.len()), 0usize);
    while let Some(byte) = bytes.get(at) {
        match (*byte, digit(at.saturating_add(1)), digit(at.saturating_add(2))) {
            (b'%', Some(high), Some(low)) => {
                out.push(high.saturating_mul(16).saturating_add(low));
                at = at.saturating_add(3);
            }
            _ => {
                out.push(*byte);
                at = at.saturating_add(1);
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// `links` and how many `more` there were, as [`LINKED`] gives them: the two counts, then each
/// link's rectangles after their count, its address (empty for none), and where it leads, a byte
/// for its kind before what it holds ([`Cursor::link`]).
fn put_links(out: &mut Vec<u8>, links: &[super::Link], more: usize) {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes();
    let put = |out: &mut Vec<u8>, text: &str| {
        out.extend_from_slice(&count(text.len()));
        out.extend_from_slice(text.as_bytes());
    };
    out.extend_from_slice(&count(links.len()));
    out.extend_from_slice(&count(more));
    for link in links {
        out.extend_from_slice(&count(link.rects.len()));
        link.rects.iter().for_each(|rect| rect.iter().for_each(|side| out.extend_from_slice(&side.to_le_bytes())));
        put(out, link.address.as_deref().unwrap_or_default());
        match &link.target {
            Target::Place { page, .. } => {
                out.push(PLACE);
                out.extend_from_slice(&count(*page));
            }
            Target::Web(address) => {
                out.push(WEB);
                put(out, address);
            }
            Target::File { path, fragment, .. } => {
                out.push(FILE);
                put(out, path);
                put(out, fragment.as_deref().unwrap_or_default());
            }
            Target::Other(said) => {
                out.push(OTHER);
                put(out, cut(said, MAX_SAID));
            }
        }
    }
}

/// The kinds of where a link leads, in a [`LINKED`] answer.
const PLACE: u8 = 0;
const WEB: u8 = 1;
const FILE: u8 = 2;
const OTHER: u8 = 3;

/// The text of a slide `placed`, drawn as `drawn` says, on a slide `size` points, as a search reads
/// it, but a text or a paragraph that isn't drawn: what is on the
/// slide of each paragraph, a line of the search's each, with where each piece is (a piece runs
/// over the paragraph's lines on the slide, one after another). A line partly on the slide is
/// read whole; a line wholly off it, and its characters, are left out. A text that a warp bends,
/// within its box in `bent`, is on the slide or off it whole, as that box is.
fn text_of(placed: &Placed, drawn: &[Option<Drawn>], size: (f64, f64)) -> (String, Vec<Line>) {
    let (mut text, mut lines, mut at) = (String::new(), Vec::<Line>::new(), 0usize);
    for (index, placed) in placed.texts.iter().enumerate() {
        let Some(drawn) = drawn.get(index).and_then(Option::as_ref) else { continue };
        let (transform, bent, layout) = (drawn.transform, drawn.bent, drawn.layout(placed));
        for (para, paragraph) in placed.body.paragraphs.iter().enumerate() {
            let Some((dx, dy)) = drawn.paras.get(para).copied().flatten() else { continue };
            // As deckcraft counts the characters of a paragraph: a line break within it is one.
            let chars: Vec<char> = paragraph.text().chars().collect();
            let mut piece = |(first, end): (usize, usize)| {
                let Some(read) = chars.get(first..end) else { return };
                if !lines.is_empty() {
                    text.push('\n');
                    at = at.saturating_add(1);
                }
                lines.push(Line { text: index, para, first, start: at, len: read.len() });
                text.extend(read);
                at = at.saturating_add(read.len());
            };
            let mut open: Option<(usize, usize)> = None;
            for line in lines_of(layout, para, (0, usize::MAX)) {
                let spans = line.spans(line.start, line.end);
                // A line with nothing to see, a break's own, neither ends a piece nor starts one.
                if spans.is_empty() {
                    continue;
                }
                let on = match bent {
                    Some([left, top, right, bottom]) => mapped(transform, [left + dx, top + dy, right + dx, bottom + dy], size).is_some(),
                    None => spans
                        .iter()
                        .any(|(left, right)| mapped(transform, [*left + dx, line.top + dy, *right + dx, line.bottom + dy], size).is_some()),
                };
                match (on, open.as_mut()) {
                    (true, Some((_, end))) => *end = line.end,
                    (true, None) => open = Some((line.start, line.end)),
                    (false, Some(_)) => piece(open.take().unwrap_or_default()),
                    (false, None) => {}
                }
            }
            if let Some(last) = open {
                piece(last);
            }
        }
    }
    (text, lines)
}

/// Where characters `from..to` of the text of a slide `laid` are: for each line they run over, its
/// bounds on a slide `size` points, square to it, and cut to it; for text that a warp bends, the box
/// it bends it within, once. At most [`MAX_RECTS`].
fn rects_of(laid: &Laid, (from, to): (usize, usize), size: (f64, f64)) -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    // Each piece's own: across a paragraph's end, deckcraft would add a box for the line's break.
    for line in laid.lines.iter().take_while(|line| line.start < to) {
        let end = line.start.saturating_add(line.len);
        let Some(text) = laid.placed.texts.get(line.text).filter(|_| from < end) else { continue };
        let Some(drawn) = laid.drawn.get(line.text).and_then(Option::as_ref) else { continue };
        let at = |n: usize| n.clamp(line.start, end).saturating_sub(line.start).saturating_add(line.first);
        for rect in boxes(text, drawn, line.para, (at(from), at(to)), size) {
            // A warped text's box once, across its paragraphs too.
            if out.contains(&rect) {
                continue;
            }
            out.push(rect);
            if out.len() >= MAX_RECTS {
                return out;
            }
        }
    }
    out
}

/// `now` as an open request ends with it: [`MOMENT`] bytes.
fn moment(now: Option<DateTime>) -> [u8; MOMENT] {
    let mut out = [0; MOMENT];
    if let Some(now) = now {
        let small = |n: u32| u8::try_from(n).unwrap_or(u8::MAX);
        let year = now.year.to_le_bytes();
        out = [1, year[0], year[1], year[2], year[3], small(now.month), small(now.day), small(now.hour), small(now.minute), small(now.second)];
    }
    out
}

/// An open request's `payload` parted: the presentation's bytes, and the moment after them.
/// `None` for a payload that ends with no moment.
fn timed(mut payload: Vec<u8>) -> Option<(Vec<u8>, Option<DateTime>)> {
    let at = payload.len().checked_sub(MOMENT)?;
    let now = match payload.get(at..)? {
        [0, rest @ ..] if rest.iter().all(|byte| *byte == 0) => None,
        [1, year @ .., month, day, hour, minute, second] => {
            let year = i32::from_le_bytes(year.try_into().ok()?);
            Some(DateTime::new(year, (*month).into(), (*day).into(), (*hour).into(), (*minute).into(), (*second).into()))
        }
        _ => return None,
    };
    payload.truncate(at);
    Some((payload, now))
}

/// The presentation in `bytes`, read by the reader that `kind` asks for, and deckcraft's warnings
/// on reading it: the slides it left out, then what it cut at its limits. Or why not.
fn read(kind: u8, bytes: Vec<u8>) -> Result<(Presentation, Vec<String>), String> {
    let read = match kind {
        OPEN_WRAPPED if deckcraft_pptx::is_encrypted(&bytes) => {
            return Err("the presentation is protected with a password, which deckcraft can't decrypt".into());
        }
        OPEN_WRAPPED => return Err("not a presentation: a compound file, named as a package".into()),
        OPEN_BINARY => deckcraft_ppt::import_checked(&bytes).map(|(presentation, lost)| (presentation, left_out(lost))).map_err(|e| e.to_string()),
        _ => deckcraft_pptx::import_report(&bytes)
            .map(|(presentation, lost, said)| (presentation, [left_out(lost), said].concat()))
            .map_err(|e| e.to_string()),
    };
    drop(bytes);
    read
}

/// The slides deckcraft left out, as it names them (a part's name, or a slide's number), in the
/// reader's words.
fn left_out(lost: Vec<String>) -> Vec<String> {
    lost.into_iter().map(|slide| format!("a slide that deckcraft couldn't read is left out: {slide}")).collect()
}

/// The answer [`OPENED`] for `presentation`, read with `warnings`.
fn opened(presentation: &Presentation, warnings: &[String]) -> (u8, Vec<u8>) {
    let slides = u32::try_from(presentation.slides.len()).unwrap_or(u32::MAX);
    let mut out = Vec::new();
    out.extend_from_slice(&slides.to_le_bytes());
    out.extend_from_slice(&presentation.slide_size.width.to_le_bytes());
    out.extend_from_slice(&presentation.slide_size.height.to_le_bytes());
    put_strings(&mut out, warnings);
    (OPENED, out)
}

/// A slide asked for: its index, the scale, and the step, a page among its clicks ([`played`]), or
/// [`AT_REST`].
#[derive(Clone, Copy, Debug, PartialEq)]
struct Asked {
    slide: u32,
    scale: f32,
    step: u32,
}

impl Asked {
    fn to_bytes(self) -> Vec<u8> {
        [self.slide.to_le_bytes(), self.scale.to_le_bytes(), self.step.to_le_bytes()].concat()
    }

    fn of(bytes: &[u8]) -> Option<Self> {
        Cursor::whole(bytes, |at| Some(Self { slide: at.u32()?, scale: f32::from_bits(at.u32()?), step: at.u32()? }))
    }
}

/// The main steps of `timeline` played for page `page` of its slide, page 0 the slide before its
/// first click: those before its `page`th step that waits for a click, each step that starts by
/// itself among them; past its last click, all of them.
fn played(timeline: &Timeline, page: u32) -> usize {
    let steps = timeline.steps();
    let page = usize::try_from(page).unwrap_or(usize::MAX);
    (0..steps).filter(|step| !timeline.step_is_auto(*step)).nth(page).unwrap_or(steps)
}

/// The state that deckcraft's renderer draws shape `id` in, `step` main steps of `timeline`
/// played and the next not started; and each paragraph that a build shows on its own. As
/// deckcraft's editor maps a timeline's state to the renderer's, which clv doesn't build.
fn shape_state(timeline: &Timeline, id: ShapeId, step: usize) -> ShapeState {
    let anim = timeline.state(id, None, step, 0.0);
    let mut state = ShapeState {
        visible: anim.visible,
        opacity: anim.opacity,
        scale: (anim.scale_x, anim.scale_y),
        rotate: anim.rotate,
        clip: anim.clip,
        tint: anim.tint,
        ..ShapeState::default()
    };
    (state.offset.x, state.offset.y) = (anim.offset_x, anim.offset_y);
    state.paras = timeline
        .paragraph_targets(id)
        .into_iter()
        .map(|para| {
            let anim = timeline.state(id, Some(para), step, 0.0);
            let mut state = ParaState { visible: anim.visible, opacity: anim.opacity, ..ParaState::default() };
            (state.offset.x, state.offset.y) = (anim.offset_x, anim.offset_y);
            (para, state)
        })
        .collect();
    state
}

/// The answer [`STEPPED`] for `presentation`: the clicks of each slide's timeline, whatever the
/// show is set to. A slide whose count panics has none.
fn stepped(presentation: &Presentation) -> (u8, Vec<u8>) {
    let mut out = Vec::with_capacity(presentation.slides.len().saturating_mul(4));
    for index in 0..presentation.slides.len() {
        let count = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| timeline_clicks(presentation, index))).unwrap_or(0);
        out.extend_from_slice(&u32::try_from(count).unwrap_or(u32::MAX).to_le_bytes());
    }
    (STEPPED, out)
}

/// The width and height of a slide `width` × `height` points drawn at `scale`, as deckcraft
/// rounds them, if they are no more than [`MAX_PIXELS`].
fn drawn_size(width: f64, height: f64, scale: f32) -> Option<(u32, u32)> {
    let scale = f64::from(scale);
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    let side = |points: f64| {
        let pixels = (points * scale).round().max(1.0);
        // Within u32 and deckcraft's own side, so exact as u32.
        (pixels.is_finite() && pixels <= f64::from(deckcraft_render::MAX_SIDE)).then_some(pixels as u32)
    };
    let (w, h) = (side(width)?, side(height)?);
    (u64::from(w).saturating_mul(u64::from(h)) <= MAX_PIXELS).then_some((w, h))
}

/// The answer to a slide asked of `presentation`, read at `now`, its shapes drawn in `state`, at rest
/// without: [`DRAWN`], or why not.
fn drawn(presentation: &Presentation, now: &Option<DateTime>, asked: Asked, state: Option<&dyn Fn(ShapeId) -> ShapeState>) -> (u8, Vec<u8>) {
    let Some(index) = usize::try_from(asked.slide).ok().filter(|i| *i < presentation.slides.len()) else {
        return refused("the presentation has no such slide");
    };
    let (width, height) = (presentation.slide_size.width, presentation.slide_size.height);
    let Some((w, h)) = drawn_size(width, height, asked.scale) else {
        return refused("the slide is too large to draw at this size");
    };
    let opts = RenderOpts { scale: f64::from(asked.scale), now: *now, state, ..RenderOpts::default() };
    let before = deckcraft_render::panics_caught();
    let image = deckcraft_render::render_slide(presentation, index, &opts);
    if panicked(before, deckcraft_render::panics_caught(), &image.pixels) {
        return refused("deckcraft could not draw this slide");
    }
    let pixels = u64::from(image.width).saturating_mul(u64::from(image.height)).saturating_mul(4);
    if (image.width, image.height) != (w, h) || u64::try_from(image.pixels.len()).ok() != Some(pixels) {
        return refused("deckcraft drew the slide at another size");
    }
    let mut out = Vec::new();
    if out.try_reserve_exact(image.pixels.len().saturating_add(64)).is_err() {
        return refused("no room for the slide's pixels");
    }
    out.extend_from_slice(&image.width.to_le_bytes());
    out.extend_from_slice(&image.height.to_le_bytes());
    // A panic in the count costs the warning, not the slide.
    let clicks = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| clicks(presentation, index))).unwrap_or(0);
    out.extend_from_slice(&u32::try_from(clicks).unwrap_or(u32::MAX).to_le_bytes());
    put_strings(&mut out, &slide_warnings(presentation, index));
    out.extend_from_slice(&image.pixels);
    (DRAWN, out)
}

/// Whether a render panicked: deckcraft counted a panic while it drew (`before`, then `after`), and
/// gave the image it gives then, all white. A white slide drawn while another panicked would read
/// as one too, but the worker draws one slide at a time.
fn panicked(before: u64, after: u64, pixels: &[u8]) -> bool {
    after > before && pixels.iter().all(|byte| *byte == u8::MAX)
}

/// What the reader should know of slide `index` of `presentation` from the worker: that it is
/// hidden. The clicks of its animations, the viewer words ([`clicked`]).
fn slide_warnings(presentation: &Presentation, index: usize) -> Vec<String> {
    let mut warnings = Vec::new();
    if presentation.slides.get(index).is_some_and(|slide| slide.hidden) {
        warnings.push("hidden slide".to_string());
    }
    warnings
}

/// How many steps of the main sequence of slide `index`'s animations wait for a click, as the show
/// runs them: none in a show set to run without animation ([`timeline_clicks`]).
fn clicks(presentation: &Presentation, index: usize) -> usize {
    if presentation.show.without_animation {
        return 0;
    }
    timeline_clicks(presentation, index)
}

/// How many steps of the main sequence of slide `index`'s animations wait for a click: not a first
/// step that starts by itself, nor a sequence that a click on a shape starts.
fn timeline_clicks(presentation: &Presentation, index: usize) -> usize {
    let timeline = deckcraft_anim::ShowState::timeline(presentation, index);
    (0..timeline.steps()).filter(|step| !timeline.step_is_auto(*step)).count()
}

/// The warning of `count` clicks of animation on a slide, `why` after it if it has one: none for no
/// clicks.
fn clicked(count: u32, why: &str) -> Option<String> {
    let clicks = match count {
        0 => return None,
        1 => "1 click of animation".to_string(),
        n => format!("{n} clicks of animation"),
    };
    Some(if why.is_empty() { clicks } else { format!("{clicks}, {why}") })
}

/// The answer [`REFUSED`], saying `why`.
fn refused(why: &str) -> (u8, Vec<u8>) {
    (REFUSED, cut(why, MAX_WHY).as_bytes().to_vec())
}

/// `strings`, at most [`MAX_WARNINGS`] of them, each cut to [`MAX_WHY`] bytes, after their count,
/// each after its length.
fn put_strings(out: &mut Vec<u8>, strings: &[String]) {
    let kept = &strings[..strings.len().min(MAX_WARNINGS)];
    // At most MAX_WARNINGS, so exact as u32.
    out.extend_from_slice(&(kept.len() as u32).to_le_bytes());
    for string in kept {
        let string = cut(string, MAX_WHY);
        // At most MAX_WHY, so exact as u32.
        out.extend_from_slice(&(string.len() as u32).to_le_bytes());
        out.extend_from_slice(string.as_bytes());
    }
}

/// `text` cut to at most `most` bytes, at a character.
fn cut(text: &str, most: usize) -> &str {
    let mut end = most.min(text.len());
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    text.get(..end).unwrap_or_default()
}

/// An answer read from its start, each read taking what it reads off: `None` past its end.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    /// What `read` takes of `bytes`, if it takes them all.
    fn whole<T>(bytes: &'a [u8], read: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let mut at = Cursor(bytes);
        let value = read(&mut at)?;
        at.0.is_empty().then_some(value)
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(taken)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn f64(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }

    /// A string after its length, at most `most` bytes, and UTF-8.
    fn string(&mut self, most: usize) -> Option<String> {
        let len = usize::try_from(self.u32()?).ok().filter(|n| *n <= most)?;
        String::from_utf8(self.take(len)?.to_vec()).ok()
    }

    /// A link on page `page` as [`put_links`] writes it: at least one rectangle and at most
    /// [`MAX_LINK_RECTS`], each a number, and what it holds within the limits of the [`Links`]
    /// contract.
    fn link(&mut self, page: usize) -> Option<super::Link> {
        let rects = usize::try_from(self.u32()?).ok().filter(|n| (1..=MAX_LINK_RECTS).contains(n))?;
        let rects = (0..rects)
            .map(|_| {
                let mut rect = [0.0; 4];
                for side in &mut rect {
                    *side = f32::from_bits(self.u32()?);
                }
                rect.iter().all(|side| side.is_finite()).then_some(rect)
            })
            .collect::<Option<Vec<_>>>()?;
        let address = Some(self.string(MAX_ADDRESS)?).filter(|address| !address.is_empty());
        let target = match self.u8()? {
            PLACE => Target::Place { page: usize::try_from(self.u32()?).ok()?, y: 0.0 },
            WEB => Target::Web(self.string(MAX_ADDRESS)?),
            FILE => {
                let path = self.string(MAX_ADDRESS)?;
                let fragment = Some(self.string(MAX_NAME)?).filter(|name| !name.is_empty());
                Target::File { path, fragment, page: None }
            }
            OTHER => Target::Other(self.string(MAX_SAID)?),
            _ => return None,
        };
        Some(super::Link { page, rects, address, target })
    }

    /// Strings as [`put_strings`] writes them, at most [`MAX_WARNINGS`], each UTF-8.
    fn strings(&mut self) -> Option<Vec<String>> {
        let count = usize::try_from(self.u32()?).ok().filter(|n| *n <= MAX_WARNINGS)?;
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let len = usize::try_from(self.u32()?).ok().filter(|n| *n <= MAX_WHY)?;
            out.push(String::from_utf8(self.take(len)?.to_vec()).ok()?);
        }
        Some(out)
    }
}

// The viewer's side.

/// The presentations' worker, which every presentation asks in turn.
static SERVICE: Service = Service::new(|| worker::spawn(&SLIDES));

/// Where a presentation's bytes are, to read them again.
#[derive(Clone)]
enum Kept {
    /// On disk, by its path.
    Disk(PathBuf),
    /// As they came through a pipe.
    Memory(Arc<Vec<u8>>),
    /// In another file (an archive), read from it each time: to a bound where the holder can stop
    /// early, else whole, within the holder's limits.
    Held(Again, Option<Bounded>),
}

impl Kept {
    /// The file's bytes, read again, within [`MAX_FILE`].
    fn bytes(&self) -> Result<Arc<Vec<u8>>, String> {
        let most = u64::try_from(MAX_FILE).unwrap_or(u64::MAX);
        let bytes = match self {
            Self::Disk(path) => {
                // A regular file still, or opening it could wait for good (a FIFO put in its place),
                // and every presentation's turn with it.
                if !std::fs::metadata(path).is_ok_and(|meta| meta.is_file()) {
                    return Err(CHANGED.into());
                }
                let file = std::fs::File::open(path).map_err(|e| format!("reading the file: {e}"))?;
                let mut bytes = Vec::new();
                file.take(most.saturating_add(1)).read_to_end(&mut bytes).map_err(|e| format!("reading the file: {e}"))?;
                Arc::new(bytes)
            }
            Self::Memory(bytes) => bytes.clone(),
            Self::Held(_, Some(bounded)) => Arc::new(bounded(most)?.ok_or_else(too_large)?),
            Self::Held(again, None) => Arc::new(again()?),
        };
        match bytes.len() > MAX_FILE {
            true => Err(too_large()),
            false => Ok(bytes),
        }
    }
}

/// Why a presentation isn't read again: its file isn't the one first read.
const CHANGED: &str = "the presentation changed since it was opened";

/// The hash of a file's bytes, to know them again.
fn hashed(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

/// The key of the next presentation read: each has its own.
static KEYS: AtomicU64 = AtomicU64::new(0);

/// What the worker said of a presentation as it read it ([`OPENED`]): its slides, a slide's width
/// and height in points, as the worker draws it, and what deckcraft said on reading it.
#[derive(Clone, Debug, PartialEq)]
struct Summary {
    slides: usize,
    size: (f64, f64),
    warnings: Vec<String>,
}

impl Summary {
    /// What an answer [`OPENED`] says, or why its presentation can't be shown; `None` for an answer
    /// that isn't one.
    fn of(answer: &[u8]) -> Option<Result<Self, String>> {
        let (slides, width, height, warnings) = Cursor::whole(answer, |at| Some((at.u32()?, at.f64()?, at.f64()?, at.strings()?)))?;
        if slides > MAX_SLIDES {
            return None;
        }
        let points = |p: f64| p.is_finite() && p > 0.0 && p <= f64::from(f32::MAX);
        Some(match (slides, points(width) && points(height)) {
            (0, _) => Err("the presentation has no slides".into()),
            (_, false) => Err("deckcraft gave the slides no size".into()),
            // At most MAX_SLIDES, so exact as usize.
            (slides, true) => Ok(Self { slides: slides as usize, size: (width, height), warnings }),
        })
    }
}

/// A presentation, as the viewer knows it: what the worker answered when it read it, and how to
/// give it the presentation again.
struct Deck {
    /// What the worker that holds it knows it by.
    key: u64,
    kind: Kind,
    kept: Kept,
    /// The length and hash of its bytes when first read: read again, they must be the same.
    len: usize,
    hash: u64,
    /// What the worker said when it first read it: read again, it must say the same. Its warnings
    /// come with the first page.
    summary: Summary,
    /// The moment its date fields show, read from the clock when it was first read: given to the
    /// worker each time it is read again, so its pages and its text show the same.
    now: Option<DateTime>,
    /// Workers lost on it since one last answered for it.
    kills: AtomicU32,
    /// The clicks of each slide, once asked for ([`Deck::steps`]): a layout again asks nothing more.
    steps: OnceLock<Arc<[u32]>>,
    /// The slides whose notes failed to draw, and why: a search of their pages says their notes
    /// weren't read, as the page says they weren't shown ([`noted`]). Until they draw.
    unnoted: Mutex<Vec<(usize, String)>>,
    service: &'static Service,
}

impl Deck {
    /// The presentation of `kind`, kept in `kept`, read by `service`'s worker.
    fn read(kind: Kind, kept: Kept, service: &'static Service) -> Result<Self, String> {
        let (key, now) = (KEYS.fetch_add(1, Ordering::Relaxed), DateTime::now_local());
        let (summary, (len, hash)) = service.open((key, kind, now), &kept)?;
        Ok(Self {
            key,
            kind,
            kept,
            len,
            hash,
            summary,
            now,
            kills: AtomicU32::new(0),
            steps: OnceLock::new(),
            unnoted: Mutex::new(Vec::new()),
            service,
        })
    }

    /// Its bytes, read again, if they are the bytes it was first read from.
    fn bytes(&self) -> Result<Arc<Vec<u8>>, String> {
        let bytes = self.kept.bytes()?;
        match bytes.len() == self.len && hashed(&bytes) == self.hash {
            true => Ok(bytes),
            false => Err(CHANGED.into()),
        }
    }

    /// Page `request.page` drawn at `request.scale`, a slide a page at rest, or why not.
    #[cfg(test)]
    fn drawn(&self, request: Request) -> Frame {
        paged(self, &Table::Rest(self.summary.slides), false, None, request)
    }

    /// The clicks of each slide's animations, as the worker counted them ([`STEPS_OF`]): asked once,
    /// and kept. Or why not, for the reader.
    fn steps(&self) -> Result<Arc<[u32]>, String> {
        if let Some(steps) = self.steps.get() {
            return Ok(steps.clone());
        }
        let slides = self.summary.slides;
        let take = |answer: Vec<u8>| {
            let (counts, rest) = answer.as_chunks::<4>();
            (rest.is_empty() && counts.len() == slides).then(|| counts.iter().map(|count| u32::from_le_bytes(*count)).collect::<Arc<[u32]>>())
        };
        let steps = self.service.ask(self, (STEPS_OF, Vec::new()), (STEPPED, slides.saturating_mul(4)), For::Steps, take)?;
        Ok(self.steps.get_or_init(|| steps).clone())
    }

    /// Slide `slide` at `step` drawn at `request.scale`, for page `request.page`, with its own
    /// warnings, and the clicks of its animations as the show runs them; or why not.
    fn slide(&self, request: Request, slide: usize, step: Step) -> (Frame, u32) {
        let Some(slide) = u32::try_from(slide).ok().filter(|_| slide < self.summary.slides) else {
            return (Frame::failed(request, "no such slide".into()), 0);
        };
        // The slide's size in points as the worker has it, so both round its pixels alike.
        let (width, height) = self.summary.size;
        let Some((w, h)) = drawn_size(width, height, request.scale) else {
            return (Frame::failed(request, "the slide is too large to draw at this size".into()), 0);
        };
        let pixels = usize::try_from(u64::from(w).saturating_mul(u64::from(h)).saturating_mul(4)).unwrap_or(usize::MAX);
        let longest = pixels.saturating_add(MAX_OPENED);
        let take = |answer: Vec<u8>| {
            let mut at = Cursor(&answer);
            let (width, height, clicks, warnings) = (at.u32()?, at.u32()?, at.u32()?, at.strings()?);
            if (width, height) != (w, h) || at.0.len() != pixels {
                return None;
            }
            let start = answer.len().saturating_sub(pixels);
            Some((clicks, warnings, Tail(answer, start)))
        };
        let asked = (DRAW, Asked { slide, scale: request.scale, step: step.code() }.to_bytes());
        match self.service.ask(self, asked, (DRAWN, longest), For::Slide, take) {
            Ok((clicks, warnings, pixels)) => {
                let mut frame = Frame::failed(request, String::new());
                (frame.width, frame.height, frame.rgba, frame.error, frame.warnings) = (w, h, Pixels::new(pixels), None, warnings);
                (frame, clicks)
            }
            Err(why) => (Frame::failed(request, why), 0),
        }
    }
}

/// Page `request.page` of `deck` laid out as `table`, with its slide's `notes` beside it or not,
/// drawn, or why not: with the clicks of its slide's animations said as the layout has it, and the
/// first page with what deckcraft said on reading the presentation and what the layout says, `said`
/// among it, before its own warnings.
fn paged(deck: &Deck, table: &Table, notes: bool, said: Option<&str>, request: Request) -> Frame {
    let Some((slide, step)) = table.place(request.page) else { return Frame::failed(request, "no such slide".into()) };
    let (mut frame, clicks) = match notes {
        true => noted(deck, request, slide, step),
        false => deck.slide(request, slide, step),
    };
    let clicked = match (table, step) {
        // A PowerPoint 97-2003 file has no steps to show.
        (Table::Rest(_), _) if deck.kind != Kind::Package => clicked(clicks, ""),
        (Table::Rest(_), _) => clicked(clicks, "--steps-as-pages shows each"),
        (Table::Steps(steps), Step::Rest) => clicked(steps.clicks.get(slide).copied().unwrap_or(0), "past the cap on steps"),
        (Table::Steps(_), Step::At(..)) => None,
    };
    frame.warnings.extend(clicked);
    if request.page == 0 {
        let first = deck.summary.warnings.iter().cloned().chain(said.map(str::to_owned)).chain(table.said(deck.summary.slides));
        frame.warnings.splice(0..0, first);
    }
    frame
}

/// Slide `slide` of `deck` at `step`, and its notes in the column beside it, drawn at
/// `request.scale` for page `request.page`, with the slide's warnings and the clicks of its
/// animations, as [`Deck::slide`]. Between the two, a gap ([`GAP`]), clear, so that the terminal's
/// own colour shows, as between pages. Two requests to the worker: notes that fail leave the column
/// white, and say why. A page past the limits fails as a slide does, before either is drawn.
fn noted(deck: &Deck, request: Request, slide: usize, step: Step) -> (Frame, u32) {
    let Some(((w, h), gap, column)) = page_size(deck.summary.size, request.scale) else { return (Frame::failed(request, TOO_LARGE.into()), 0) };
    let (mut frame, clicks) = deck.slide(request, slide, step);
    if frame.error.is_some() {
        return (frame, clicks);
    }
    let notes = deck.notes(slide, request.scale, (column, h));
    deck.noted(slide, notes.as_ref().err());
    // Within MAX_PIXELS, as page_size checked, so each fits in usize.
    let (w, gap, column, h) = (w as usize, gap as usize, column as usize, h as usize);
    let mut pixels = Vec::new();
    if pixels.try_reserve_exact(w.saturating_add(gap).saturating_add(column).saturating_mul(h).saturating_mul(4)).is_err() {
        return (Frame::failed(request, "no room for the page's pixels".into()), clicks);
    }
    let (white, clear) = (vec![u8::MAX; column.saturating_mul(4)], vec![0; gap.saturating_mul(4)]);
    let rows = frame.rgba.chunks(w.saturating_mul(4).max(1));
    let theirs: Box<dyn Iterator<Item = &[u8]>> = match &notes {
        Ok((_, noted)) => Box::new(noted.as_ref().chunks(column.saturating_mul(4).max(1))),
        Err(_) => Box::new(std::iter::repeat(white.as_slice())),
    };
    for (row, beside) in rows.zip(theirs).take(h) {
        pixels.extend_from_slice(row);
        pixels.extend_from_slice(&clear);
        pixels.extend_from_slice(beside);
    }
    match notes {
        Ok((true, _)) => frame.warnings.push("notes cut short".into()),
        Ok((false, _)) => {}
        Err(why) => frame.warnings.push(format!("notes not shown: {why}")),
    }
    // The gap's and the column's widths within MAX_SIDE, so exact as u32.
    frame.width = frame.width.saturating_add(gap as u32).saturating_add(column as u32);
    frame.rgba = Pixels::new(pixels);
    (frame, clicks)
}

/// Where a page is among its slide's clicks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The slide at rest, as PowerPoint's editor shows it.
    Rest,
    /// Page `.0` of the slide's `.1`, page 0 before its first click ([`played`]).
    At(u32, u32),
}

impl Step {
    /// The step as a request asks for it ([`Asked`]).
    fn code(self) -> u32 {
        match self {
            Self::Rest => AT_REST,
            Self::At(page, _) => page,
        }
    }
}

/// How a presentation's pages are its slides: a page each, at rest; or with steps, a page for each
/// click of a slide's animations and one before them, as far as [`MAX_STEP_PAGES`] goes.
enum Table {
    /// A slide a page, at rest: how many.
    Rest(usize),
    Steps(Stepped),
}

/// The pages of a presentation's steps.
struct Stepped {
    /// The clicks of each slide, as the worker counted them.
    clicks: Arc<[u32]>,
    /// The first page of each slide.
    first: Vec<usize>,
    pages: usize,
    /// The first slide whose clicks didn't fit in the cap: it, and each slide after it, a page at
    /// rest.
    cut: Option<usize>,
}

impl Table {
    /// The pages of `deck` laid out `at`: with steps, the clicks asked of the worker once. Or why
    /// not, for the reader.
    fn at(deck: &Deck, at: At) -> Result<Self, String> {
        match at.steps {
            true => Ok(Self::stepped(deck.steps()?)),
            false => Ok(Self::Rest(deck.summary.slides)),
        }
    }

    /// The pages of the steps of slides with `clicks` each: the slides in order, each with its
    /// clicks and a page before them, until a slide's clicks don't fit in what is left of
    /// [`MAX_STEP_PAGES`]; from that slide on, a page each.
    fn stepped(clicks: Arc<[u32]>) -> Self {
        let (mut first, mut pages, mut extra, mut cut) = (Vec::with_capacity(clicks.len()), 0usize, 0usize, None);
        for (slide, count) in clicks.iter().enumerate() {
            first.push(pages);
            let count = usize::try_from(*count).unwrap_or(usize::MAX);
            let fits = cut.is_none() && extra.checked_add(count).is_some_and(|extra| extra <= MAX_STEP_PAGES);
            if fits {
                extra = extra.saturating_add(count);
                pages = pages.saturating_add(count).saturating_add(1);
            } else {
                cut = cut.or(Some(slide));
                pages = pages.saturating_add(1);
            }
        }
        Self::Steps(Stepped { clicks, first, pages, cut })
    }

    fn pages(&self) -> usize {
        match self {
            Self::Rest(slides) => *slides,
            Self::Steps(steps) => steps.pages,
        }
    }

    /// The slide that page `page` shows, and at which step. `None` past the last page.
    fn place(&self, page: usize) -> Option<(usize, Step)> {
        let steps = match self {
            Self::Rest(slides) => return (page < *slides).then_some((page, Step::Rest)),
            Self::Steps(steps) => steps,
        };
        if page >= steps.pages {
            return None;
        }
        let slide = steps.first.partition_point(|first| *first <= page).checked_sub(1)?;
        if steps.cut.is_some_and(|cut| slide >= cut) {
            return Some((slide, Step::Rest));
        }
        let at = page.checked_sub(*steps.first.get(slide)?)?;
        let of = self.pages_of(slide)?;
        Some((slide, Step::At(u32::try_from(at).ok()?, u32::try_from(of).ok()?)))
    }

    /// How many pages slide `slide` has.
    fn pages_of(&self, slide: usize) -> Option<usize> {
        match self {
            Self::Rest(slides) => (slide < *slides).then_some(1),
            Self::Steps(steps) => {
                let first = steps.first.get(slide)?;
                let next = steps.first.get(slide.saturating_add(1)).copied().unwrap_or(steps.pages);
                next.checked_sub(*first)
            }
        }
    }

    /// The page of slide `slide` at step `step`, from 0: a step past its last, its last; and the
    /// page of the slide itself, if it is a page at rest.
    fn find(&self, slide: usize, step: u32) -> Option<usize> {
        let first = match self {
            Self::Rest(slides) => return (slide < *slides).then_some(slide),
            Self::Steps(steps) => *steps.first.get(slide)?,
        };
        let last = self.pages_of(slide)?.checked_sub(1)?;
        Some(first.saturating_add(usize::try_from(step).unwrap_or(usize::MAX).min(last)))
    }

    /// The name of page `page`, with steps: its slide, and its step when the slide has more than
    /// one page (`slide 7, step 2 of 3`).
    fn label(&self, page: usize) -> Option<String> {
        let Self::Steps(_) = self else { return None };
        match self.place(page)? {
            (slide, Step::At(at, of)) if of > 1 => Some(format!("slide {}, step {} of {of}", slide.saturating_add(1), at.saturating_add(1))),
            (slide, _) => Some(format!("slide {}", slide.saturating_add(1))),
        }
    }

    /// What the first page says of the layout, of a presentation of `slides`: where the steps
    /// stopped at the cap.
    fn said(&self, slides: usize) -> Option<String> {
        let Self::Steps(Stepped { cut: Some(cut), .. }) = self else { return None };
        Some(format!("steps shown up to slide {cut} of {slides}"))
    }
}

/// What a presentation is laid out at: the values of its relayout settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct At {
    steps: bool,
    notes: bool,
}

impl At {
    /// What `values` want of a presentation of `kind`: a setting it doesn't have, off.
    fn wanted(values: &Values, kind: Kind) -> Self {
        let has = |setting: &Setting| kind.settings().contains(&setting.name);
        Self {
            steps: has(&STEPS) && values.get(STEPS.name) == Some(Value::Named(ON)),
            notes: has(&NOTES) && values.get(NOTES.name) == Some(Value::Named(BESIDE)),
        }
    }

    /// What the options a presentation of `kind` is opened with want of it.
    fn given(options: &Parsed<'_>, kind: Kind) -> Self {
        let mut values = Values::default();
        if options.value(STEPS.option.name) == Some(ON) {
            let _ = values.set(STEPS.name, Value::Named(ON));
        }
        if options.value(NOTES.option.name) == Some(BESIDE) {
            let _ = values.set(NOTES.name, Value::Named(BESIDE));
        }
        Self::wanted(&values, kind)
    }

    /// The values it says, for a presentation of `kind`: the settings it has.
    fn values(self, kind: Kind) -> Values {
        let mut values = Values::default();
        if kind.settings().contains(&STEPS.name) {
            let _ = values.set(STEPS.name, Value::Named(if self.steps { ON } else { OFF }));
        }
        if kind.settings().contains(&NOTES.name) {
            let _ = values.set(NOTES.name, Value::Named(if self.notes { BESIDE } else { OFF }));
        }
        values
    }
}

impl Deck {
    /// Slide `slide`'s notes drawn at `scale` as the column beside it, `size` pixels ([`NOTED`]):
    /// whether they were cut at its bottom, and their pixels; or why not, for the reader.
    fn notes(&self, slide: usize, scale: f32, (column, h): (u32, u32)) -> Result<(bool, Tail), String> {
        let asked = For::Read(slide.saturating_add(1), "notes");
        let Some(at) = u32::try_from(slide).ok().filter(|_| slide < self.summary.slides) else {
            return Err(NO_SLIDE.into());
        };
        let pixels = usize::try_from(u64::from(column).saturating_mul(u64::from(h)).saturating_mul(4)).unwrap_or(usize::MAX);
        let take = |answer: Vec<u8>| {
            let mut at = Cursor(&answer);
            let (width, height, cut) = (at.u32()?, at.u32()?, at.u8()?);
            if (width, height) != (column, h) || cut > 1 || at.0.len() != pixels {
                return None;
            }
            let start = answer.len().saturating_sub(pixels);
            Some((cut == 1, Tail(answer, start)))
        };
        let payload = [at.to_le_bytes(), scale.to_le_bytes()].concat();
        self.service.ask(self, (NOTES_DRAW, payload), (NOTED, pixels.saturating_add(9)), asked, take)
    }

    /// That slide `slide`'s notes drew, or why they didn't (`failed`), for a search of its page.
    fn noted(&self, slide: usize, failed: Option<&String>) {
        let mut unnoted = self.unnoted.lock().unwrap_or_else(PoisonError::into_inner);
        unnoted.retain(|(held, _)| *held != slide);
        if let Some(why) = failed {
            unnoted.push((slide, why.clone()));
        }
    }

    /// Slide `slide`'s notes' text, for a search ([`TEXT_READ`]), or why not, for the reader: why
    /// they didn't draw, if they didn't, since the page doesn't show them.
    fn notes_text(&self, slide: usize) -> Result<String, String> {
        let failed = self.unnoted.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|(held, _)| *held == slide).map(|(_, why)| why.clone());
        if let Some(why) = failed {
            return Err(format!("notes not shown: {why}"));
        }
        let asked = For::Read(slide.saturating_add(1), "notes");
        let Some(at) = u32::try_from(slide).ok().filter(|_| slide < self.summary.slides) else {
            return Err(NO_SLIDE.into());
        };
        let take = |text: Vec<u8>| String::from_utf8(text).ok();
        self.service.ask(self, (NOTES_TEXT, at.to_le_bytes().to_vec()), (TEXT_READ, MAX_SLIDE_TEXT), asked, take)
    }

    /// Where characters `from..to` of slide `slide`'s notes are on the page, in the column beside
    /// the slide ([`PLACED`]), or why not, for the reader.
    fn notes_rects(&self, slide: usize, from: usize, to: usize) -> Result<Vec<[f32; 4]>, String> {
        let asked = For::Read(slide.saturating_add(1), "notes");
        let (Some(at), Ok(from), Ok(to)) =
            (u32::try_from(slide).ok().filter(|_| slide < self.summary.slides), u32::try_from(from), u32::try_from(to))
        else {
            return Err(NO_SLIDE.into());
        };
        // The column starts past the slide and the gap.
        let right = (self.summary.size.0 * (1.0 + GAP)) as f32;
        let rect = |rect: &[u8; 16]| {
            let (sides, _) = rect.as_chunks::<4>();
            let mut out = [f32::NAN; 4];
            out.iter_mut().zip(sides).for_each(|(out, side)| *out = f32::from_le_bytes(*side));
            let [left, top, end, bottom] = out;
            let out = [left + right, top, end + right, bottom];
            out.iter().all(|side| side.is_finite()).then_some(out)
        };
        let take = |answer: Vec<u8>| {
            let (rects, rest) = answer.as_chunks::<16>();
            rects.iter().map(rect).collect::<Option<Vec<_>>>().filter(|_| rest.is_empty())
        };
        let payload = [at, from, to].iter().flat_map(|n| n.to_le_bytes()).collect();
        self.service.ask(self, (NOTES_RECTS, payload), (PLACED, MAX_RECTS.saturating_mul(16)), asked, take)
    }
}

impl Deck {
    /// Slide `slide`'s text at `step` ([`AT_REST`] for none), for a search ([`TEXT_READ`]), or why
    /// not, for the reader.
    fn text(&self, slide: usize, step: u32) -> Result<String, String> {
        let asked = For::Read(slide.saturating_add(1), "text");
        let Some(at) = u32::try_from(slide).ok().filter(|_| slide < self.summary.slides) else {
            return Err(NO_SLIDE.into());
        };
        let take = |text: Vec<u8>| String::from_utf8(text).ok();
        let payload = [at, step].iter().flat_map(|n| n.to_le_bytes()).collect();
        self.service.ask(self, (TEXT, payload), (TEXT_READ, MAX_SLIDE_TEXT), asked, take)
    }

    /// Where characters `from..to` of slide `slide`'s text at `step` are on it ([`PLACED`]), or why
    /// not, for the reader.
    fn rects(&self, slide: usize, step: u32, from: usize, to: usize) -> Result<Vec<(usize, [f32; 4])>, String> {
        let asked = For::Read(slide.saturating_add(1), "text");
        let (Some(at), Ok(from), Ok(to)) =
            (u32::try_from(slide).ok().filter(|_| slide < self.summary.slides), u32::try_from(from), u32::try_from(to))
        else {
            return Err(NO_SLIDE.into());
        };
        let payload = [at, step, from, to].iter().flat_map(|n| n.to_le_bytes()).collect();
        let rect = |rect: &[u8; 16]| {
            let (sides, _) = rect.as_chunks::<4>();
            let mut out = [f32::NAN; 4];
            out.iter_mut().zip(sides).for_each(|(out, side)| *out = f32::from_le_bytes(*side));
            out.iter().all(|side| side.is_finite()).then_some((slide, out))
        };
        let take = |answer: Vec<u8>| {
            let (rects, rest) = answer.as_chunks::<16>();
            rects.iter().map(rect).collect::<Option<Vec<_>>>().filter(|_| rest.is_empty())
        };
        self.service.ask(self, (RECTS, payload), (PLACED, MAX_RECTS.saturating_mul(16)), asked, take)
    }
}

impl Deck {
    /// Slide `slide`'s links at `step`, at most [`MAX_LINKS`], and how many more it has
    /// ([`LINKED`]), or why not, for the reader.
    fn links(&self, slide: usize, step: u32) -> Result<(Vec<super::Link>, usize), String> {
        let asked = For::Read(slide.saturating_add(1), "links");
        let Some(at) = u32::try_from(slide).ok().filter(|_| slide < self.summary.slides) else {
            return Err(NO_SLIDE.into());
        };
        let take = |answer: Vec<u8>| {
            Cursor::whole(&answer, |at| {
                let count = usize::try_from(at.u32()?).ok().filter(|n| *n <= MAX_LINKS)?;
                let more = usize::try_from(at.u32()?).ok()?;
                let links = (0..count).map(|_| at.link(slide)).collect::<Option<Vec<_>>>()?;
                Some((links, more))
            })
        };
        let payload = [at, step].iter().flat_map(|n| n.to_le_bytes()).collect();
        self.service.ask(self, (LINKS, payload), (LINKED, MAX_LINKED), asked, take)
    }
}

/// A presentation's links for the viewer ([`Links`]): a slide's, asked of the service on the
/// queue's thread. A presentation names no place but its slides, so a `#name` is in none.
struct SlidesLinks(Queue<Told>);

impl SlidesLinks {
    fn new(deck: Arc<Deck>, table: Arc<Table>) -> Self {
        let queue = Queue::new();
        queue.serve("slides links", move |ask| match ask {
            Ask::Page(page) => match page_links(&deck, &table, page) {
                Ok((links, more)) => Told::Page { page, links: Ok(links), more },
                Err(why) => Told::Page { page, links: Err(why), more: 0 },
            },
            Ask::Name(name) => Told::Name { name, at: Ok(None) },
        });
        Self(queue)
    }
}

/// The links of page `page` of `deck` laid out as `table`, those drawn at its step, at most
/// [`MAX_LINKS`], and how many more it has; or why not, for the reader. A link to a slide leads to
/// its first page.
fn page_links(deck: &Deck, table: &Table, page: usize) -> Result<(Vec<super::Link>, usize), String> {
    let (slide, step) = table.place(page).ok_or(NO_SLIDE)?;
    let (links, more) = deck.links(slide, step.code())?;
    let led = |target: Target| match target {
        Target::Place { page, y } => Target::Place { page: table.find(page, 0).unwrap_or(page), y },
        other => other,
    };
    Ok((links.into_iter().map(|link| super::Link { page, target: led(link.target), ..link }).collect(), more))
}

impl Links for SlidesLinks {
    fn set_queue(&self, wanted: Vec<Ask>) {
        self.0.set_queue(wanted);
    }

    fn try_recv(&self) -> Option<Told> {
        self.0.try_recv()
    }
}

/// A presentation's text for a search ([`Texts`]): a chunk a page, read on the queue's thread
/// ([`Queue`]), which asks the service for what is wanted, a slide's text or a range's rectangles
/// at a time; with the notes beside the slides, two a page, the slide's then its notes'. A slide
/// that costs a worker costs the search that slide alone, and notes that do, the notes.
struct SlidesText {
    queue: Queue,
    pages: usize,
    /// Chunks a page: two with the notes.
    each: usize,
}

impl SlidesText {
    fn new(deck: Arc<Deck>, table: Arc<Table>, notes: bool) -> Self {
        let queue: Queue = Queue::new();
        let (pages, each) = (table.pages(), if notes { 2 } else { 1 });
        queue.start("slides text", Reader { deck, table, each });
        Self { queue, pages, each }
    }
}

impl Texts for SlidesText {
    fn chunks(&self) -> usize {
        self.pages.saturating_mul(self.each)
    }

    fn chunks_on(&self, page: usize) -> Range<usize> {
        let first = page.saturating_mul(self.each);
        first..first.saturating_add(self.each)
    }

    fn set_queue(&self, wanted: Vec<Want>) {
        self.queue.set_queue(wanted);
    }

    fn try_recv(&self) -> Option<Got> {
        self.queue.try_recv()
    }
}

/// The queue's side of a [`SlidesText`]: its chunks, `each` a page, the first its slide's text at
/// its step, the second its notes'.
struct Reader {
    deck: Arc<Deck>,
    table: Arc<Table>,
    each: usize,
}

impl Reader {
    /// The page that `chunk` is on, its slide and step, and whether it is the notes.
    fn of(&self, chunk: usize) -> Result<(usize, usize, Step, bool), String> {
        let page = chunk.checked_div(self.each).ok_or(NO_SLIDE)?;
        let (slide, step) = self.table.place(page).ok_or(NO_SLIDE)?;
        Ok((page, slide, step, chunk % self.each.max(1) == 1))
    }
}

impl Answer for Reader {
    fn text(&mut self, chunk: usize) -> Result<String, String> {
        match self.of(chunk)? {
            (_, slide, _, true) => self.deck.notes_text(slide),
            (_, slide, step, false) => self.deck.text(slide, step.code()),
        }
    }

    fn rects(&mut self, chunk: usize, from: usize, to: usize) -> Result<Vec<(usize, [f32; 4])>, String> {
        let (page, slide, step, notes) = self.of(chunk)?;
        let rects = match notes {
            true => self.deck.notes_rects(slide, from, to)?,
            false => self.deck.rects(slide, step.code(), from, to)?.into_iter().map(|(_, rect)| rect).collect(),
        };
        Ok(rects.into_iter().map(|rect| (page, rect)).collect())
    }
}

/// The bytes of a vector from `.1` on: an answer's pixels, after what comes before them.
struct Tail(Vec<u8>, usize);

impl AsRef<[u8]> for Tail {
    fn as_ref(&self) -> &[u8] {
        self.0.get(self.1..).unwrap_or_default()
    }
}

/// The one worker that reads presentations and draws their slides, in turn: held behind a lock,
/// started when a presentation is first wanted, started again after it dies, and killed once idle
/// ([`IDLE`]) by a timer of the service's own.
struct Service {
    state: Mutex<State>,
    /// How a worker is started: [`SLIDES`], but in the tests.
    spawn: fn() -> Result<Link, Died>,
    /// Whether a worker started is given an idle timer: always, but in a test of a service whose
    /// timer can't be started.
    timer: bool,
}

struct State {
    link: Option<Link>,
    /// The key of the presentation the worker holds.
    held: Option<u64>,
    /// When the worker last answered, or was started.
    last: Option<Instant>,
    /// How many workers were started: the idle timer serves the one it was started with.
    started: u64,
    /// Whether an idle timer serves the worker.
    timed: bool,
}

/// Why a request to the worker gave nothing to use.
enum Failed {
    /// No worker was asked: none could be started, or the presentation's file changed.
    Unasked(String),
    /// The worker answered, and said why not.
    Refused(String),
    /// The worker was lost on the request: killed, or let go of for an answer that isn't one.
    Lost(String),
}

impl Failed {
    /// Why, for the reader.
    fn why(self) -> String {
        match self {
            Self::Unasked(why) | Self::Refused(why) | Self::Lost(why) => why,
        }
    }
}

/// The wall clock a request may take.
const fn wall() -> Duration {
    Duration::from_secs(CPU.saturating_mul(WALL as u64))
}

impl Service {
    const fn new(spawn: fn() -> Result<Link, Died>) -> Self {
        Self { state: Mutex::new(State { link: None, held: None, last: None, started: 0, timed: false }), spawn, timer: true }
    }

    /// A service whose workers have no idle timer, as when its thread can't be started.
    #[cfg(test)]
    const fn untimed(spawn: fn() -> Result<Link, Died>) -> Self {
        Self { state: Mutex::new(State { link: None, held: None, last: None, started: 0, timed: false }), spawn, timer: false }
    }

    /// The service to this caller alone, while it holds it: a request's turn.
    fn turn(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The worker, in `state`, the turn held: one started first if there is none, or if the one
    /// there is gone, for what `asked` is for.
    fn link<'a>(&'static self, state: &'a mut State, asked: For) -> Result<&'a mut Link, String> {
        // Gone between requests (killed from outside, or ended): no request of this turn lost it.
        if state.link.as_ref().is_some_and(Link::gone) {
            (state.link, state.held) = (None, None);
        }
        if state.link.is_none() {
            let link = (self.spawn)().map_err(|died| said(&died, asked))?;
            state.held = None;
            state.started = state.started.wrapping_add(1);
            state.last = Some(Instant::now());
            let (service, started) = (self, state.started);
            // Without a timer, the worker is let go of at the end of each turn instead.
            state.timed = self.timer && std::thread::Builder::new().name("slides idle".into()).spawn(move || service.idle(started)).is_ok();
            state.link = Some(link);
        }
        state.link.as_mut().ok_or_else(|| said(&Died::Unstarted("none started".into()), asked))
    }

    /// The presentation of `kind`, kept in `kept`, read by the worker, which holds it under `key`,
    /// its date fields showing `now`: what the worker said of it, and the length and hash of its
    /// bytes; or why not. Its bytes are read in the turn, so the viewer holds one presentation's at
    /// a time, however many open at once.
    fn open(&'static self, deck: (u64, Kind, Option<DateTime>), kept: &Kept) -> Result<(Summary, (usize, u64)), String> {
        let mut state = self.turn();
        let bytes = kept.bytes()?;
        let fingerprint = (bytes.len(), hashed(&bytes));
        let read = self.read(&mut state, deck, bytes, None);
        self.answered(&mut state);
        read.map(|summary| (summary, fingerprint)).map_err(Failed::why)
    }

    /// The presentation of `kind` in `bytes` read by the worker, in `state`, the turn held, its date
    /// fields showing `now`. The worker holds it under `key` once it has said what it is: the same
    /// as `first` says, if it was read before. A worker that answers anything else is let go of.
    fn read(
        &'static self,
        state: &mut State,
        (key, kind, now): (u64, Kind, Option<DateTime>),
        bytes: Arc<Vec<u8>>,
        first: Option<&Summary>,
    ) -> Result<Summary, Failed> {
        state.held = None;
        let link = self.link(state, For::Presentation).map_err(Failed::Unasked)?;
        let asked = link.request_shared_with(kind.request(), bytes, moment(now).to_vec(), wall(), MAX_OPENED);
        let answer = match answered(link, asked, OPENED) {
            Ok(Ok(answer)) => answer,
            Ok(Err(why)) => return Err(Failed::Refused(why)),
            Err(died) => return Err(self.lost(state, &died, For::Presentation)),
        };
        match Summary::of(&answer) {
            Some(Ok(summary)) if first.is_none_or(|first| *first == summary) => {
                state.held = Some(key);
                Ok(summary)
            }
            Some(Err(why)) if first.is_none() => Err(Failed::Refused(why)),
            _ => Err(self.lost(state, &Died::Malformed, For::Presentation)),
        }
    }

    /// The worker's answer to a request of `kind`, given `payload`, about `deck`: of kind
    /// `expected`, at most `longest` bytes, and as `take` reads it; or why not, for what `asked` is
    /// for. The presentation is given to the worker first if it doesn't hold it. A worker lost on
    /// the request, an answer `take` refuses included, is counted against `deck`. After
    /// [`MAX_KILLS`] in a row, it is asked nothing more.
    fn ask<T>(
        &'static self,
        deck: &Deck,
        (kind, payload): (u8, Vec<u8>),
        (expected, longest): (u8, usize),
        asked: For,
        take: impl FnOnce(Vec<u8>) -> Option<T>,
    ) -> Result<T, String> {
        let mut state = self.turn();
        if deck.kills.load(Ordering::Relaxed) >= MAX_KILLS {
            return Err(format!("deckcraft was stopped {MAX_KILLS} times in a row on this presentation: it is asked nothing more"));
        }
        let answer = self.asked(&mut state, deck, (kind, payload), (expected, longest), asked, take);
        // At the turn's end: the presentation given again and the request, one turn of the worker.
        self.answered(&mut state);
        match &answer {
            Ok(_) | Err(Failed::Refused(_)) => deck.kills.store(0, Ordering::Relaxed),
            Err(Failed::Lost(_)) => {
                deck.kills.fetch_add(1, Ordering::Relaxed);
            }
            Err(Failed::Unasked(_)) => {}
        }
        answer.map_err(Failed::why)
    }

    /// [`Service::ask`], in `state`, the turn held.
    fn asked<T>(
        &'static self,
        state: &mut State,
        deck: &Deck,
        (kind, payload): (u8, Vec<u8>),
        (expected, longest): (u8, usize),
        asked: For,
        take: impl FnOnce(Vec<u8>) -> Option<T>,
    ) -> Result<T, Failed> {
        // Twice at most: a worker that says it holds nothing is given the presentation again.
        for _ in 0..2 {
            if state.held != Some(deck.key) {
                let bytes = deck.bytes().map_err(Failed::Unasked)?;
                self.read(state, (deck.key, deck.kind, deck.now), bytes, Some(&deck.summary))?;
            }
            let link = self.link(state, asked).map_err(Failed::Unasked)?;
            let answer = link.request(kind, payload.clone(), wall(), longest);
            if matches!(&answer, Ok((NOT_HELD, said)) if said.is_empty()) {
                state.held = None;
                continue;
            }
            return match answered(link, answer, expected) {
                Ok(Ok(answer)) => take(answer).ok_or_else(|| self.lost(state, &Died::Malformed, asked)),
                Ok(Err(why)) => Err(Failed::Refused(why)),
                Err(died) => Err(self.lost(state, &died, asked)),
            };
        }
        // Given it, it says again that it holds nothing.
        Err(self.lost(state, &Died::Malformed, asked))
    }

    /// The worker, in `state`, let go of, lost on what `asked` was for as `died` says: why, for the
    /// reader.
    fn lost(&self, state: &mut State, died: &Died, asked: For) -> Failed {
        (state.link, state.held) = (None, None);
        Failed::Lost(said(died, asked))
    }

    /// The worker, at the end of a turn: idle from now, or let go of without a timer.
    fn answered(&self, state: &mut State) {
        state.last = Some(Instant::now());
        if !state.timed {
            state.link = None;
            state.held = None;
        }
    }

    /// The worker let go of, at a test's end, so that it holds none of the places that the tests'
    /// workers share.
    #[cfg(test)]
    fn end(&self) {
        let mut state = self.turn();
        state.link = None;
        state.held = None;
    }

    /// The idle timer of the worker started `started`th: it kills it [`IDLE`] after its last answer,
    /// and ends with it.
    fn idle(&self, started: u64) {
        loop {
            let wait = {
                let mut state = self.turn();
                if state.started != started || state.link.is_none() {
                    return;
                }
                let idle = state.last.map_or(IDLE, |last| last.elapsed());
                if idle >= IDLE {
                    state.link = None;
                    state.held = None;
                    return;
                }
                IDLE.saturating_sub(idle)
            };
            std::thread::sleep(wait);
        }
    }
}

/// What a worker's answer `asked`, to a request whose answer is of kind `expected`, comes to: that
/// answer, or why the worker refused, or, for anything else, the worker gone (and refused, for an
/// answer it had no business giving).
fn answered(link: &mut Link, asked: Result<(u8, Vec<u8>), Died>, expected: u8) -> Result<Result<Vec<u8>, String>, Died> {
    match asked {
        Ok((kind, answer)) if kind == expected => Ok(Ok(answer)),
        Ok((REFUSED, why)) if why.len() <= MAX_WHY => String::from_utf8(why).map(Err).map_err(|_| link.refuse()),
        Ok(_) => Err(link.refuse()),
        Err(died) => Err(died),
    }
}

/// What a request to the worker is for, as the reader is told of it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum For {
    /// The presentation, read.
    Presentation,
    /// A slide, drawn.
    Slide,
    /// A part of slide number `.0` (from 1), read: its `"text"` or its `"links"`.
    Read(usize, &'static str),
    /// The clicks of every slide's animations, counted.
    Steps,
}

/// Why what a request was for (`asked`) isn't read or drawn, in the reader's words, as the worker
/// went: `died`.
fn said(died: &Died, asked: For) -> String {
    let what = match asked {
        For::Presentation => "presentation",
        For::Slide => "slide",
        For::Steps => {
            let what = "the clicks of animation";
            return match died {
                Died::TooMany => format!("too many of {}'s worker processes at once: {what} aren't counted", crate::NAME),
                Died::Unstarted(why) => format!("no process to count {what} in ({why})"),
                Died::TimedOut | Died::Cpu => format!("deckcraft took too long to count {what}"),
                Died::Memory => format!("deckcraft took too much memory to count {what}"),
                Died::Version => format!("{} was replaced while it ran: open the presentation again", crate::NAME),
                Died::Ended(_) | Died::Malformed => format!("deckcraft failed to count {what}"),
            };
        }
        For::Read(number, part) => {
            let what = format!("slide {number}'s {part}");
            return match died {
                Died::TooMany => format!("too many of {}'s worker processes at once: {what} isn't read", crate::NAME),
                Died::Unstarted(why) => format!("no process to read {what} in ({why})"),
                Died::TimedOut | Died::Cpu => format!("{what} took too long to read"),
                Died::Memory => format!("{what} took too much memory to read"),
                Died::Version => format!("{} was replaced while it ran: open the presentation again", crate::NAME),
                Died::Ended(_) | Died::Malformed => format!("deckcraft failed on {what}"),
            };
        }
    };
    match died {
        Died::TooMany => format!("too many of {}'s worker processes at once: the {what} isn't drawn", crate::NAME),
        Died::Unstarted(why) => format!("no process to draw the {what} in ({why})"),
        Died::TimedOut | Died::Cpu => format!("deckcraft took too long on this {what}"),
        Died::Memory => format!("deckcraft took too much memory on this {what}"),
        Died::Version => format!("{} was replaced while it ran: open the presentation again", crate::NAME),
        Died::Ended(_) | Died::Malformed => format!("deckcraft failed on this {what}"),
    }
}

/// A presentation's slides as pages, laid out `at` as `table` says. `said` comes with the first
/// page: why steps asked for aren't shown.
struct Slides {
    deck: Arc<Deck>,
    table: Arc<Table>,
    at: At,
    /// Whether it was opened for a list's tile, at rest whatever the settings ([`Source::tile`]).
    tile: bool,
    said: Option<String>,
}

impl Source for Slides {
    fn pages(&self) -> usize {
        self.table.pages()
    }

    /// The size the pager lays a page out by, narrowed from the worker's own: with the notes, the
    /// slide's, the gap's and the column's, half as wide ([`noted_width`]).
    fn size(&self, page: usize) -> Option<(f32, f32)> {
        let (width, height) = self.deck.summary.size;
        let width = if self.at.notes { noted_width(width) } else { width };
        self.table.place(page).map(|_| (width as f32, height as f32))
    }

    fn natural(&self, _page: usize) -> bool {
        false
    }

    fn settings(&self) -> Vec<&'static str> {
        self.deck.kind.settings().to_vec()
    }

    fn renderer(&self) -> Result<Box<dyn Render + '_>, String> {
        Ok(Box::new(self.drawer()))
    }

    /// One thread, whatever is asked: the worker draws one slide at a time.
    fn pool(&self, _threads: usize) -> Box<dyn Pool> {
        let Drawer { deck, table, notes, said } = self.drawer();
        Box::new(Threads::new(1, Arc::new(move |request| guarded(request, || paged(&deck, &table, notes, said.as_deref(), request)))))
    }

    fn laid_at(&self) -> (Values, Option<Room>) {
        (self.at.values(self.deck.kind), None)
    }

    /// The same presentation at other values: its pages made again from what the worker said of it,
    /// the clicks asked of the worker once, never its file read again here ([`Service::ask`] gives
    /// the worker the presentation again if it lost it). A tile's, at the values whatever they are.
    fn relayout(&self, values: Values, _room: Room) -> Option<Job> {
        let at = At::wanted(&values, self.deck.kind);
        if !self.tile && at == self.at {
            return None;
        }
        let deck = self.deck.clone();
        Some(Box::new(move || {
            let table = Table::at(&deck, at).map_err(|why| format!("steps not shown: {why}"))?;
            Ok(Box::new(Slides { deck, table: Arc::new(table), at, tile: false, said: None }) as Box<dyn Source + Send>)
        }))
    }

    fn tile(&self) -> bool {
        self.tile
    }

    /// The slide and the step, 16 bits each, and how far down the page, as an `f32`'s bits: a
    /// slide's size is the same at every step. A tile's is its slide's first step: a presentation
    /// gone into from a list is opened, not turned, and starts as one opened by itself.
    fn anchor(&self, page: usize, y: f32) -> Option<Anchor> {
        let (slide, step) = self.table.place(page)?;
        let slide = u16::try_from(slide).ok()?;
        // A step is at most MAX_STEP_PAGES, which is below u16::MAX: that is at rest.
        let step = match step {
            Step::Rest if self.tile => 0,
            Step::Rest => u16::MAX,
            Step::At(at, _) => u16::try_from(at).ok().filter(|at| *at != u16::MAX)?,
        };
        let y = if y.is_finite() { y.max(0.0) } else { 0.0 };
        Some(Anchor(u64::from(y.to_bits()) << 32 | u64::from(step) << 16 | u64::from(slide)))
    }

    /// The page of the anchor's slide at its step: at rest, the slide's last step.
    fn find(&self, anchor: &Anchor) -> Option<(usize, f32)> {
        let slide = usize::from(u16::try_from(anchor.0 & 0xFFFF).ok()?);
        let step = match u16::try_from(anchor.0 >> 16 & 0xFFFF).ok()? {
            u16::MAX => u32::MAX,
            at => u32::from(at),
        };
        let y = f32::from_bits(u32::try_from(anchor.0 >> 32).ok()?);
        let page = self.table.find(slide, step)?;
        Some((page, if y.is_finite() { y.max(0.0) } else { 0.0 }))
    }

    fn label(&self, page: usize) -> Option<String> {
        self.table.label(page)
    }

    fn texts(&self) -> Option<Box<dyn Texts>> {
        Some(Box::new(SlidesText::new(self.deck.clone(), self.table.clone(), self.at.notes)))
    }

    fn links(&self) -> Option<Box<dyn Links>> {
        Some(Box::new(SlidesLinks::new(self.deck.clone(), self.table.clone())))
    }
}

impl Slides {
    /// What draws its pages, on any thread.
    fn drawer(&self) -> Drawer {
        Drawer { deck: self.deck.clone(), table: self.table.clone(), notes: self.at.notes, said: self.said.clone() }
    }
}

/// A presentation's pages drawn on the caller's thread.
struct Drawer {
    deck: Arc<Deck>,
    table: Arc<Table>,
    notes: bool,
    said: Option<String>,
}

impl Render for Drawer {
    fn render(&mut self, request: Request) -> Frame {
        guarded(request, || paged(&self.deck, &self.table, self.notes, self.said.as_deref(), request))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::super::Again;
    use super::super::head::zip_head;
    use super::*;

    /// A turn of the tests that start workers, one at a time: they share six places with every
    /// other unit test's workers, and a timed service keeps its worker until the test ends it.
    fn serial() -> MutexGuard<'static, ()> {
        static SERIAL: Mutex<()> = Mutex::new(());
        SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The answer [`OPENED`] for `slides` slides of 960 × 540 points, without warnings.
    fn opened_answer(slides: u32) -> Vec<u8> {
        let mut out = slides.to_le_bytes().to_vec();
        out.extend_from_slice(&960f64.to_le_bytes());
        out.extend_from_slice(&540f64.to_le_bytes());
        put_strings(&mut out, &[]);
        out
    }

    /// A worker of `answer`'s, which takes what [`SLIDES`] takes.
    struct Fake(fn() -> Box<dyn Session>);

    impl Worker for Fake {
        fn name(&self) -> &'static str {
            "fake slides"
        }
        fn takes(&self, kind: u8) -> Option<(u64, usize)> {
            SLIDES.takes(kind)
        }
        fn heap(&self) -> usize {
            MAX_HEAP
        }
        fn session(&self) -> Box<dyn Session> {
            (self.0)()
        }
    }

    /// A session that reads any presentation as two slides, and dies when asked to draw one.
    struct DiesDrawing;

    impl Session for DiesDrawing {
        fn answer(&mut self, kind: u8, _payload: Vec<u8>) -> (u8, Vec<u8>) {
            match kind {
                // The worker's thread ends, and its pipes with it.
                DRAW => std::panic::resume_unwind(Box::new("dies")),
                _ => (OPENED, opened_answer(2)),
            }
        }
    }

    /// A session that reads any presentation as three slides, gives slide 1's text as bytes that
    /// aren't UTF-8 and its rectangles and links cut short, dies on slide 2's text, and gives slide
    /// 3's text whole, a rectangle that isn't a number, and no links.
    struct Mangles;

    impl Session for Mangles {
        fn answer(&mut self, kind: u8, payload: Vec<u8>) -> (u8, Vec<u8>) {
            match (kind, payload.first()) {
                (TEXT, Some(0)) => (TEXT_READ, vec![0xff, 0xfe]),
                (TEXT, Some(1)) => std::panic::resume_unwind(Box::new("dies")),
                (TEXT, _) => (TEXT_READ, b"After".to_vec()),
                (RECTS, Some(0)) => (PLACED, vec![0; 17]),
                (RECTS, _) => (PLACED, [1.0, 2.0, f32::NAN, 4.0].iter().flat_map(|side: &f32| side.to_le_bytes()).collect()),
                (LINKS, Some(0)) => (LINKED, vec![1, 0, 0, 0, 0, 0, 0]),
                (LINKS, _) => (LINKED, vec![0; 8]),
                _ => (OPENED, opened_answer(3)),
            }
        }
    }

    /// What the worker answers of a slide's text is checked: text that isn't UTF-8, rectangles cut
    /// short or that aren't numbers, links cut short, each fail that request. A worker that dies on
    /// a slide's text costs that slide's, and the next slide's is read by the next worker. A
    /// presentation names no place but its slides, so a `#name` is in none.
    #[test]
    fn what_the_worker_answers_of_a_slides_text_is_checked_and_a_slide_it_dies_on_costs_that_slide() {
        let _turn = serial();
        static MANGLES: Fake = Fake(|| Box::new(Mangles));
        static SERVICE: Service = Service::new(|| worker::spawn(&MANGLES));
        let deck = Deck::read(Kind::Package, Kept::Memory(some_bytes()), &SERVICE).unwrap();
        let failed = |slide: usize| format!("deckcraft failed on slide {slide}'s text");
        assert_eq!(deck.text(0, AT_REST), Err(failed(1)));
        assert!(SERVICE.turn().link.is_none(), "a worker that answers what isn't text is let go of");
        assert_eq!(deck.text(1, AT_REST), Err(failed(2)));
        assert_eq!(deck.text(2, AT_REST), Ok("After".to_string()));
        assert_eq!(deck.rects(0, AT_REST, 0, 1), Err(failed(1)));
        assert_eq!(deck.rects(2, AT_REST, 0, 1), Err(failed(3)));
        assert_eq!(deck.kills.load(Ordering::Relaxed), 2, "each answer that isn't one, a worker lost");
        assert_eq!(deck.text(3, AT_REST), Err("the presentation has no such slide".to_string()));
        assert_eq!(deck.text(2, AT_REST), Ok("After".to_string()));
        assert_eq!(deck.links(0, AT_REST), Err("deckcraft failed on slide 1's links".to_string()));
        let links = SlidesLinks::new(Arc::new(deck), Arc::new(Table::Rest(3)));
        links.set_queue(vec![Ask::Name("x".into()), Ask::Page(2)]);
        let (mut name, mut page) = (None, None);
        let deadline = Instant::now() + Duration::from_secs(10);
        while (name.is_none() || page.is_none()) && Instant::now() < deadline {
            match links.try_recv() {
                Some(Told::Name { at, .. }) => name = Some(at),
                Some(Told::Page { links, more, .. }) => page = Some((links.map(|links| links.len()), more)),
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        assert_eq!((name, page), (Some(Ok(None)), Some((Ok(0), 0))));
        drop(links);
        SERVICE.end();
    }

    /// A session that reads any presentation as three slides, and gives each slide's text but slide
    /// 2's, which takes it past its CPU time.
    struct SlowText;

    impl Session for SlowText {
        fn answer(&mut self, kind: u8, payload: Vec<u8>) -> (u8, Vec<u8>) {
            match (kind, payload.first()) {
                (TEXT, Some(0)) => (TEXT_READ, b"Before".to_vec()),
                (TEXT, Some(1)) => worker::dies_past_its_cpu_time(),
                (TEXT, _) => (TEXT_READ, b"After".to_vec()),
                _ => (OPENED, opened_answer(3)),
            }
        }
    }

    /// A slide whose text takes the worker past its CPU time costs the search that slide, and the
    /// reader is told why: the slides around it are read, the one after it by the next worker. The
    /// worker is a fake that ends as the kernel ends one, since how long a text takes is the
    /// machine's. That the kernel does is tested in `worker.rs`, and that a search goes on past a
    /// text that failed, in `src/view/search.rs`.
    #[test]
    fn a_slide_whose_text_takes_the_worker_past_its_cpu_time_costs_the_search_that_slide() {
        let _turn = serial();
        static SLOW: Fake = Fake(|| Box::new(SlowText));
        static STARTS: AtomicUsize = AtomicUsize::new(0);
        static SERVICE: Service = Service::new(|| {
            STARTS.fetch_add(1, Ordering::SeqCst);
            worker::spawn(&SLOW)
        });
        assert_eq!(SLIDES.takes(TEXT).map(|(cpu, _)| cpu), Some(CPU), "the real worker's time on a text is limited");
        let deck = Deck::read(Kind::Package, Kept::Memory(some_bytes()), &SERVICE).unwrap();
        let texts = SlidesText::new(Arc::new(deck), Arc::new(Table::Rest(3)), false);
        texts.set_queue((0..3).map(Want::Text).collect());
        let mut read = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while read.len() < 3 && Instant::now() < deadline {
            match texts.try_recv() {
                Some(Got::Text(chunk, text)) => read.push((chunk, text)),
                Some(Got::Rects(..)) => panic!("no rectangles were asked for"),
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        let why = "slide 2's text took too long to read";
        assert_eq!(read, [(0, Ok("Before".into())), (1, Err(why.into())), (2, Ok("After".into()))]);
        assert_eq!(STARTS.load(Ordering::SeqCst), 2, "one worker lost, and the next");
        drop(texts);
        SERVICE.end();
    }

    /// A request's payload about a slide at rest: `numbers`, the slide's index first, the step
    /// after it.
    fn rest(numbers: &[u32]) -> Vec<u8> {
        let (slide, rest) = numbers.split_first().unwrap();
        [*slide, AT_REST].iter().chain(rest).flat_map(|n| n.to_le_bytes()).collect()
    }

    /// The bytes any fake is given: what it is given doesn't matter to it.
    fn some_bytes() -> Arc<Vec<u8>> {
        Arc::new(b"PK\x03\x04".to_vec())
    }

    /// A slide asked for at a scale that draws a 960 × 540 slide 2 × 1 pixels.
    fn tiny() -> Request {
        Request { page: 0, scale: 1.0 / 480.0, ..Request::default() }
    }

    /// Three workers killed in a row on a presentation, each its request's failure, and nothing is
    /// asked of it after: no worker is started for it again.
    #[test]
    fn three_workers_killed_in_a_row_on_a_presentation_end_what_is_asked_of_it() {
        let _turn = serial();
        static DYING: Fake = Fake(|| Box::new(DiesDrawing));
        static STARTS: AtomicUsize = AtomicUsize::new(0);
        static SERVICE: Service = Service::new(|| {
            STARTS.fetch_add(1, Ordering::SeqCst);
            worker::spawn(&DYING)
        });
        let deck = Deck::read(Kind::Package, Kept::Memory(some_bytes()), &SERVICE).unwrap();
        assert_eq!((deck.summary.slides, deck.summary.size), (2, (960.0, 540.0)));
        for _ in 0..MAX_KILLS {
            assert_eq!(deck.drawn(tiny()).error.as_deref(), Some("deckcraft failed on this slide"));
        }
        let started = STARTS.load(Ordering::SeqCst);
        let frame = deck.drawn(tiny());
        assert_eq!(frame.error, Some(format!("deckcraft was stopped {MAX_KILLS} times in a row on this presentation: it is asked nothing more")));
        assert_eq!(STARTS.load(Ordering::SeqCst), started);
        SERVICE.end();
    }

    /// A session that reads any presentation as two slides, says once that it holds none when asked
    /// for a slide (unless it has said so, `told`), then draws it: two pixels, red, with how many
    /// times it read a presentation as a warning.
    struct Forgets {
        told: bool,
        reads: usize,
    }

    impl Session for Forgets {
        fn answer(&mut self, kind: u8, _payload: Vec<u8>) -> (u8, Vec<u8>) {
            match kind {
                DRAW if !self.told => {
                    self.told = true;
                    (NOT_HELD, Vec::new())
                }
                DRAW => {
                    let mut out = [2u32.to_le_bytes(), 1u32.to_le_bytes(), 0u32.to_le_bytes()].concat();
                    put_strings(&mut out, &[format!("read {} times", self.reads)]);
                    out.extend_from_slice(&[255, 0, 0, 255, 255, 0, 0, 255]);
                    (DRAWN, out)
                }
                _ => {
                    self.reads += 1;
                    (OPENED, opened_answer(2))
                }
            }
        }
    }

    /// A worker that says it holds no presentation is given it again, and asked again.
    #[test]
    fn a_worker_that_holds_no_presentation_is_given_it_again() {
        let _turn = serial();
        static FORGETS: Fake = Fake(|| Box::new(Forgets { told: false, reads: 0 }));
        static SERVICE: Service = Service::new(|| worker::spawn(&FORGETS));
        let deck = Deck::read(Kind::Package, Kept::Memory(some_bytes()), &SERVICE).unwrap();
        let frame = deck.drawn(tiny());
        assert_eq!((frame.error, frame.width, frame.height, &frame.rgba[..]), (None, 2, 1, &[255, 0, 0, 255, 255, 0, 0, 255][..]));
        assert_eq!(frame.warnings, ["read 2 times"]);
        SERVICE.end();
    }

    /// A session that reads any presentation as two slides of 960 × 540 points and draws a slide
    /// only once it holds one: red, two pixels. Its slides are three in every read but the first,
    /// with `changes`.
    struct Holds {
        reads: usize,
        changes: bool,
    }

    impl Session for Holds {
        fn answer(&mut self, kind: u8, _payload: Vec<u8>) -> (u8, Vec<u8>) {
            match kind {
                DRAW if self.reads == 0 => (NOT_HELD, Vec::new()),
                DRAW => {
                    let mut out = [2u32.to_le_bytes(), 1u32.to_le_bytes(), 0u32.to_le_bytes()].concat();
                    put_strings(&mut out, &[]);
                    out.extend_from_slice(&[255, 0, 0, 255, 255, 0, 0, 255]);
                    (DRAWN, out)
                }
                _ => {
                    self.reads += 1;
                    (OPENED, opened_answer(if self.changes && self.reads > 1 { 3 } else { 2 }))
                }
            }
        }
    }

    /// [`Holds`], whose second slide takes it past its CPU time.
    struct SlowSlide(Holds);

    impl Session for SlowSlide {
        fn answer(&mut self, kind: u8, payload: Vec<u8>) -> (u8, Vec<u8>) {
            match (kind, payload.first()) {
                (DRAW, Some(1)) => worker::dies_past_its_cpu_time(),
                _ => self.0.answer(kind, payload),
            }
        }
    }

    /// A slide that takes the worker past its CPU time fails as a page, saying why, and the next
    /// worker draws the others. The worker is a fake that ends as the kernel ends one, as in
    /// [`a_slide_whose_text_takes_the_worker_past_its_cpu_time_costs_the_search_that_slide`].
    #[test]
    fn a_slide_that_takes_the_worker_past_its_cpu_time_fails_and_the_others_are_drawn() {
        let _turn = serial();
        static SLOW: Fake = Fake(|| Box::new(SlowSlide(Holds { reads: 0, changes: false })));
        static STARTS: AtomicUsize = AtomicUsize::new(0);
        static SERVICE: Service = Service::new(|| {
            STARTS.fetch_add(1, Ordering::SeqCst);
            worker::spawn(&SLOW)
        });
        assert_eq!(SLIDES.takes(DRAW).map(|(cpu, _)| cpu), Some(CPU), "the real worker's time on a slide is limited");
        let deck = Deck::read(Kind::Package, Kept::Memory(some_bytes()), &SERVICE).unwrap();
        let why = |page| deck.drawn(Request { page, ..tiny() }).error;
        assert_eq!((why(0), STARTS.load(Ordering::SeqCst)), (None, 1));
        assert_eq!(why(1).as_deref(), Some("deckcraft took too long on this slide"));
        assert_eq!((why(0), STARTS.load(Ordering::SeqCst)), (None, 2), "drawn by the next worker");
        SERVICE.end();
    }

    /// A presentation's bytes are read in the service's turn, as it opens and as it is given again
    /// to a worker that doesn't hold it: the viewer holds one presentation's at a time, however
    /// many open at once.
    #[test]
    fn a_presentations_bytes_are_read_in_the_services_turn() {
        let _turn = serial();
        static FORGETS: Fake = Fake(|| Box::new(Forgets { told: false, reads: 0 }));
        static SERVICE: Service = Service::new(|| worker::spawn(&FORGETS));
        static READS: AtomicUsize = AtomicUsize::new(0);
        static OUTSIDE: AtomicUsize = AtomicUsize::new(0);
        let again: Again = Arc::new(|| {
            READS.fetch_add(1, Ordering::SeqCst);
            if SERVICE.state.try_lock().is_ok() {
                OUTSIDE.fetch_add(1, Ordering::SeqCst);
            }
            Ok(some_bytes().to_vec())
        });
        let deck = Deck::read(Kind::Package, Kept::Held(again, None), &SERVICE).unwrap();
        assert_eq!(deck.drawn(tiny()).error, None);
        assert_eq!((READS.load(Ordering::SeqCst), OUTSIDE.load(Ordering::SeqCst)), (2, 0), "read twice, each in the turn");
        SERVICE.end();
    }

    /// A slide's pixels are counted from its size in points as the worker has it, never narrowed:
    /// 960 × 508.2 points at 800 pixels wide is 423 high, where 508.2 narrowed would be 424.
    #[test]
    fn a_slides_pixels_are_counted_as_the_worker_counts_them() {
        let _turn = serial();
        static SERVICE: Service = Service::new(|| worker::spawn(&SLIDES));
        let mut p = with_shapes(|_| Vec::new());
        p.slide_size.height = 508.2;
        let bytes = Arc::new(deckcraft_pptx::export(&p).unwrap());
        let deck = Deck::read(Kind::Package, Kept::Memory(bytes), &SERVICE).unwrap();
        let (width, height) = deck.summary.size;
        let scale = 800.0 / 960.0;
        assert_ne!(drawn_size(width, f64::from(height as f32), scale), drawn_size(width, height, scale), "a size its narrowing rounds apart");
        let frame = deck.drawn(Request { scale, ..tiny() });
        assert_eq!((frame.error, frame.width, frame.height), (None, 800, 423));
        SERVICE.end();
    }

    /// A worker that can't be started costs the request, and isn't counted against the
    /// presentation: it was lost on nothing. Nor is a worker gone between requests, which is
    /// started again.
    #[test]
    fn a_worker_that_cant_be_started_or_is_gone_between_requests_is_no_kill() {
        let _turn = serial();
        static HOLDS: Fake = Fake(|| Box::new(Holds { reads: 0, changes: false }));
        static STARTS: AtomicUsize = AtomicUsize::new(0);
        static SERVICE: Service = Service::new(|| match STARTS.fetch_add(1, Ordering::SeqCst) {
            0 | 1 => worker::spawn(&HOLDS),
            _ => Err(Died::TooMany),
        });
        let deck = Deck::read(Kind::Package, Kept::Memory(some_bytes()), &SERVICE).unwrap();
        // Gone, as a kill from outside leaves it: the next request starts another.
        SERVICE.turn().link.as_ref().unwrap().killer().kill();
        assert_eq!(deck.drawn(tiny()).error, None);
        assert_eq!(STARTS.load(Ordering::SeqCst), 2);
        SERVICE.end();
        for _ in 0..=MAX_KILLS {
            let said = deck.drawn(tiny()).error;
            assert_eq!(said.as_deref(), Some("too many of clv's worker processes at once: the presentation isn't drawn"));
        }
        assert_eq!(deck.kills.load(Ordering::Relaxed), 0);
    }

    /// An answer that isn't one changes nothing before it is found so: the worker that gave it is
    /// let go of, nothing is held, and it is counted against the presentation. So an answer to a
    /// read cut short, a slide of another size or another length, a presentation read again that
    /// says other slides than it said first, and a `NOT_HELD` with something in it.
    #[test]
    fn an_answer_that_isnt_one_lets_the_worker_go_and_counts_against_the_presentation() {
        let _turn = serial();
        static CUT: Fake = Fake(|| Box::new(Cut));
        static GARBLES: Fake = Fake(|| Box::new(Garbles));
        static CHANGES: Fake = Fake(|| Box::new(Holds { reads: 0, changes: true }));
        static SAYS: Fake = Fake(|| Box::new(Says));
        static CUT_SERVICE: Service = Service::new(|| worker::spawn(&CUT));
        static GARBLES_SERVICE: Service = Service::new(|| worker::spawn(&GARBLES));
        static CHANGES_SERVICE: Service = Service::new(|| worker::spawn(&CHANGES));
        static SAYS_SERVICE: Service = Service::new(|| worker::spawn(&SAYS));
        /// Reads any presentation as two slides, its answer cut a byte short.
        struct Cut;
        impl Session for Cut {
            fn answer(&mut self, _kind: u8, _payload: Vec<u8>) -> (u8, Vec<u8>) {
                let mut answer = opened_answer(2);
                answer.pop();
                (OPENED, answer)
            }
        }
        /// Reads any presentation as two slides, and draws a slide 3 × 1 pixels, its pixels one short.
        struct Garbles;
        impl Session for Garbles {
            fn answer(&mut self, kind: u8, _payload: Vec<u8>) -> (u8, Vec<u8>) {
                match kind {
                    DRAW => {
                        let mut out = [3u32.to_le_bytes(), 1u32.to_le_bytes(), 0u32.to_le_bytes()].concat();
                        put_strings(&mut out, &[]);
                        out.extend_from_slice(&[0; 11]);
                        (DRAWN, out)
                    }
                    _ => (OPENED, opened_answer(2)),
                }
            }
        }
        /// Reads any presentation as two slides, counting its reads, and says it holds none with
        /// something more.
        struct Says;
        static SAYS_READS: AtomicUsize = AtomicUsize::new(0);
        impl Session for Says {
            fn answer(&mut self, kind: u8, _payload: Vec<u8>) -> (u8, Vec<u8>) {
                match kind {
                    DRAW => (NOT_HELD, vec![1]),
                    _ => {
                        SAYS_READS.fetch_add(1, Ordering::SeqCst);
                        (OPENED, opened_answer(2))
                    }
                }
            }
        }
        let refused = Deck::read(Kind::Package, Kept::Memory(some_bytes()), &CUT_SERVICE).err();
        assert_eq!(refused.as_deref(), Some("deckcraft failed on this presentation"));
        let state = CUT_SERVICE.turn();
        assert!(state.held.is_none() && state.link.is_none(), "a read cut short: nothing held, the worker let go of");
        drop(state);
        for (service, said) in [
            (&GARBLES_SERVICE, "deckcraft failed on this slide"),
            (&CHANGES_SERVICE, "deckcraft failed on this presentation"),
            (&SAYS_SERVICE, "deckcraft failed on this slide"),
        ] {
            let deck = Deck::read(Kind::Package, Kept::Memory(some_bytes()), service).unwrap();
            // Read again for the request: a worker that holds it says what it said first.
            service.turn().held = None;
            assert_eq!(deck.drawn(tiny()).error.as_deref(), Some(said));
            let state = service.turn();
            assert!(state.held.is_none() && state.link.is_none(), "{said}: nothing held, the worker let go of");
            drop(state);
            assert_eq!(deck.kills.load(Ordering::Relaxed), 1, "{said}");
            service.end();
        }
        assert_eq!(SAYS_READS.load(Ordering::SeqCst), 2, "a NOT_HELD with something in it: the presentation never given again");
    }

    /// Without an idle timer, the worker is let go of at the end of a turn, not within it: a
    /// presentation given to a new worker is drawn by that worker.
    #[test]
    fn without_an_idle_timer_a_slide_is_drawn_by_the_worker_given_its_presentation() {
        let _turn = serial();
        static HOLDS: Fake = Fake(|| Box::new(Holds { reads: 0, changes: false }));
        static SERVICE: Service = Service::untimed(|| worker::spawn(&HOLDS));
        let deck = Deck::read(Kind::Package, Kept::Memory(some_bytes()), &SERVICE).unwrap();
        assert!(SERVICE.turn().link.is_none(), "let go of once it answered");
        for _ in 0..2 {
            assert_eq!(deck.drawn(tiny()).error, None);
        }
    }

    /// A session that reads any presentation as two slides of 960 × 540 points, draws a slide red,
    /// and dies when asked to draw its notes; it reads a slide's text as `Slide words` and its notes'
    /// as `Zebra notes`.
    struct DiesOnNotes;

    impl Session for DiesOnNotes {
        fn answer(&mut self, kind: u8, payload: Vec<u8>) -> (u8, Vec<u8>) {
            match kind {
                DRAW => {
                    let Some(asked) = Asked::of(&payload) else { return (FAILED, vec![MALFORMED]) };
                    let (w, h) = drawn_size(960.0, 540.0, asked.scale).unwrap();
                    let mut out = [w.to_le_bytes(), h.to_le_bytes(), 0u32.to_le_bytes()].concat();
                    put_strings(&mut out, &[]);
                    out.extend((0..w * h).flat_map(|_| [255, 0, 0, 255]));
                    (DRAWN, out)
                }
                NOTES_DRAW => std::panic::resume_unwind(Box::new("dies")),
                TEXT => (TEXT_READ, b"Slide words".to_vec()),
                NOTES_TEXT => (TEXT_READ, b"Zebra notes".to_vec()),
                _ => (OPENED, opened_answer(2)),
            }
        }
    }

    /// Notes that the worker dies on cost the column, not the slide: the page is the slide with a
    /// white column, and says why. The worker lost counts against the presentation.
    #[test]
    fn notes_the_worker_dies_on_leave_the_slide_and_say_why() {
        let _turn = serial();
        static DIES: Fake = Fake(|| Box::new(DiesOnNotes));
        static SERVICE: Service = Service::new(|| worker::spawn(&DIES));
        let deck = Deck::read(Kind::Package, Kept::Memory(some_bytes()), &SERVICE).unwrap();
        let frame = paged(&deck, &Table::Rest(2), true, None, tiny());
        // The slide 2 × 1 pixels, the gap 1, clear, and the column 1, white.
        assert_eq!((frame.error, frame.width, frame.height), (None, 4, 1));
        assert_eq!(&frame.rgba[..], &[255, 0, 0, 255, 255, 0, 0, 255, 0, 0, 0, 0, 255, 255, 255, 255]);
        assert_eq!(frame.warnings, ["notes not shown: deckcraft failed on slide 1's notes"]);
        assert_eq!(deck.kills.load(Ordering::Relaxed), 1);
        let alone = paged(&deck, &Table::Rest(2), false, None, tiny());
        assert_eq!((alone.error, alone.width, alone.warnings.len()), (None, 2, 0));
        SERVICE.end();
    }

    /// A search of a page whose notes didn't draw reads the slide's text, and says that the notes
    /// weren't read, as the page says they weren't shown; the other slide's notes are read.
    #[test]
    fn notes_that_didnt_draw_arent_searched() {
        let _turn = serial();
        static DIES: Fake = Fake(|| Box::new(DiesOnNotes));
        static SERVICE: Service = Service::new(|| worker::spawn(&DIES));
        let deck = Arc::new(Deck::read(Kind::Package, Kept::Memory(some_bytes()), &SERVICE).unwrap());
        let frame = paged(&deck, &Table::Rest(2), true, None, tiny());
        assert_eq!(frame.warnings, ["notes not shown: deckcraft failed on slide 1's notes"]);
        let mut reader = Reader { deck, table: Arc::new(Table::Rest(2)), each: 2 };
        assert_eq!(reader.text(0), Ok("Slide words".to_string()));
        assert_eq!(reader.text(1), Err("notes not shown: deckcraft failed on slide 1's notes".to_string()));
        assert_eq!(reader.text(3), Ok("Zebra notes".to_string()), "the second slide's, not drawn yet");
        SERVICE.end();
    }

    /// The whole page, the slide and its column, is held to the limits of a slide drawn by itself:
    /// at a scale where the slide alone fits and the page doesn't, the page with notes fails before
    /// either is asked of the worker, and the slide alone is asked of it (a worker that dies on a
    /// slide, here).
    #[test]
    fn notes_a_page_past_the_limits_fails_with_its_column_and_not_without() {
        assert!(drawn_size(960.0, 540.0, 10.0).is_some() && page_size((960.0, 540.0), 10.0).is_none(), "past MAX_PIXELS with its column");
        assert_eq!(page_size((960.0, 540.0), 9.0), Some(((8640, 4860), 22, 4320)));
        assert!(drawn_size(10_000.0, 10.0, 1.5).is_some() && page_size((10_000.0, 10.0), 1.5).is_none(), "past the longest side");
        let _turn = serial();
        static DYING: Fake = Fake(|| Box::new(DiesDrawing));
        static SERVICE: Service = Service::new(|| worker::spawn(&DYING));
        let deck = Deck::read(Kind::Package, Kept::Memory(some_bytes()), &SERVICE).unwrap();
        let request = Request { scale: 10.0, ..tiny() };
        assert_eq!(paged(&deck, &Table::Rest(2), true, None, request).error.as_deref(), Some(TOO_LARGE));
        assert_eq!(deck.kills.load(Ordering::Relaxed), 0, "nothing asked of the worker");
        let alone = paged(&deck, &Table::Rest(2), false, None, request);
        assert_eq!(alone.error.as_deref(), Some("deckcraft failed on this slide"), "asked of the worker");
        SERVICE.end();
    }

    /// Notes taller than their column are cut at its bottom, and said, even where they say they
    /// are anchored at the bottom, which would shift their start up past the column's top.
    #[test]
    fn notes_anchored_at_the_bottom_are_cut_at_the_bottom_and_said() {
        let mut p = with_shapes(|_| Vec::new());
        let mut notes = TextBody::from_text(&vec!["A line of the notes"; 80].join("\n"));
        notes.body.anchor = Some(TextAnchor::Bottom);
        Arc::make_mut(&mut p.slides[0]).notes = notes;
        Arc::make_mut(&mut p.slides[1]).notes = TextBody::from_text("Short notes");
        let mut held = Held { presentation: Some((p, None)), ..Held::default() };
        let cut = |held: &mut Held, slide: u32| {
            let (kind, answer) = held.answer(NOTES_DRAW, [slide.to_le_bytes(), 0.25f32.to_le_bytes()].concat());
            assert_eq!(kind, NOTED, "{}", String::from_utf8_lossy(&answer));
            answer[8]
        };
        assert_eq!((cut(&mut held, 0), cut(&mut held, 1)), (1, 0));
    }

    /// Notes turned a quarter, in one line that doesn't wrap, are set across and wrapped in their
    /// column, so what is taller than it is cut at its bottom, and said.
    #[test]
    fn notes_turned_are_set_across_and_cut_at_the_bottom() {
        let mut p = with_shapes(|_| Vec::new());
        let mut notes = TextBody::from_text(&"Words of the notes ".repeat(100));
        (notes.body.vert, notes.body.wrap) = (Some(TextDir::Vertical), Some(false));
        Arc::make_mut(&mut p.slides[0]).notes = notes;
        let mut held = Held { presentation: Some((p, None)), ..Held::default() };
        let (kind, answer) = held.answer(NOTES_DRAW, [0u32.to_le_bytes(), 0.25f32.to_le_bytes()].concat());
        assert_eq!((kind, answer.get(8).copied()), (NOTED, Some(1)), "{}", String::from_utf8_lossy(&answer));
    }

    /// Notes whose inset is less than nothing are set within their column all the same: short
    /// notes that a top inset of -200 points would set above it are drawn, and not said cut.
    #[test]
    fn notes_with_an_inset_below_nothing_are_set_within_their_column() {
        let mut p = with_shapes(|_| Vec::new());
        let mut notes = TextBody::from_text("Short notes");
        (notes.body.inset_t, notes.body.inset_l) = (Some(-200.0), Some(-100.0));
        Arc::make_mut(&mut p.slides[0]).notes = notes;
        let mut held = Held { presentation: Some((p, None)), ..Held::default() };
        let (kind, answer) = held.answer(NOTES_DRAW, [0u32.to_le_bytes(), 0.5f32.to_le_bytes()].concat());
        assert_eq!((kind, answer.get(8).copied()), (NOTED, Some(0)), "{}", String::from_utf8_lossy(&answer));
        let ink = answer.get(9..).unwrap().as_chunks::<4>().0.iter().filter(|pixel| pixel[..3].iter().all(|c| *c < 128)).count();
        assert!(ink > 20, "the notes drawn in the column: {ink} dark pixels");
    }

    /// The notes' title is never searched: the notes' text is the notes' alone, neither
    /// `PRESENTATION NOTES` nor `presentation notes` in it, and a word of their first line is found
    /// at the column's top, under the title, where it is drawn.
    #[test]
    fn notes_their_title_is_not_searched_and_lies_over_them() {
        let mut p = with_shapes(|_| Vec::new());
        Arc::make_mut(&mut p.slides[0]).notes = TextBody::from_text("Short notes");
        let mut held = Held { presentation: Some((p, None)), ..Held::default() };
        let (kind, text) = held.answer(NOTES_TEXT, 0u32.to_le_bytes().to_vec());
        assert_eq!((kind, String::from_utf8(text).unwrap()), (TEXT_READ, "Short notes".to_string()));
        let (kind, empty) = held.answer(NOTES_TEXT, 1u32.to_le_bytes().to_vec());
        assert_eq!((kind, empty), (TEXT_READ, Vec::new()), "a slide without notes has no text");
        let (kind, answer) = held.answer(NOTES_RECTS, [0u32, 0, 5].iter().flat_map(|n| n.to_le_bytes()).collect());
        assert_eq!(kind, PLACED);
        let top = f32::from_le_bytes(answer[4..8].try_into().unwrap());
        assert!(top < 12.0, "the word at the column's top: {top}");
    }

    /// The title's backing is white, four fifths opaque: in the strip of its padding, where no letter
    /// of the title falls, notes in large type under it show light gray, neither wiped white nor
    /// black as they are where the column is bare.
    #[test]
    fn notes_show_faintly_under_their_titles_backing() {
        let mut p = with_shapes(|_| Vec::new());
        let run = Run::with("M".repeat(40), RunProps { size: Some(20.0), ..RunProps::default() });
        let body = TextBody { paragraphs: vec![Paragraph { runs: vec![run], ..Paragraph::default() }], ..TextBody::default() };
        Arc::make_mut(&mut p.slides[0]).notes = body;
        let wide = titled_width(&notes_of(&p)).unwrap();
        let left = 480.0 - (wide + 2.0 * TITLE_PAD);
        let mut held = Held { presentation: Some((p, None)), ..Held::default() };
        let (kind, answer) = held.answer(NOTES_DRAW, [0u32.to_le_bytes(), 3.0f32.to_le_bytes()].concat());
        assert_eq!(kind, NOTED);
        let pixels = answer[9..].as_chunks::<4>().0;
        let darkest = |[x0, y0, x1, y1]: [f64; 4]| {
            let at = |p: f64| (p * 3.0) as usize;
            (at(y0)..at(y1))
                .flat_map(|y| (at(x0)..at(x1)).map(move |x| (x, y)))
                .map(|(x, y)| pixels[y * 1440 + x][..3].iter().copied().min().unwrap())
                .min()
                .unwrap()
        };
        let (backed, bare) =
            (darkest([left + 0.5, 1.0, left + TITLE_PAD - 0.5, TITLE_HEIGHT - 0.5]), darkest([20.0, 1.0, 200.0, TITLE_HEIGHT - 0.5]));
        assert!(bare < 60 && (150..250).contains(&backed), "{backed} under the backing, {bare} bare");
    }

    /// The worker's walk pairs each text that deckcraft places with its shape, at the pin: a text on
    /// the master, in a group (with the group above it), each of a table's cells with text, not a
    /// hidden shape nor an empty text, and each with its count of paragraphs. A placement that
    /// doesn't agree with the walk is said.
    #[test]
    fn the_texts_of_a_slide_are_paired_with_their_shapes() {
        use deckcraft_model::table::{Cell, Table};
        use deckcraft_model::{LayoutType, Xfrm, defaults};
        let mut p = defaults::new_presentation(None);
        p.slides.clear();
        let blank = defaults::layout_of_kind(&p, LayoutType::Blank).unwrap();
        let mut slide = defaults::new_slide(&mut p, blank).unwrap();
        let at = |y: f64| Some(Xfrm { x: 36.0, y, w: 300.0, h: 60.0, ..Default::default() });
        let text = |p: &mut Presentation, y: f64, words: &str| Shape {
            id: ShapeId(p.alloc_id().unwrap()),
            xfrm: at(y),
            text: Some(TextBody::from_text(words)),
            text_box: true,
            ..Default::default()
        };
        let master = text(&mut p, 10.0, "On the master");
        Arc::make_mut(&mut p.masters[0]).shapes.push(master.clone());
        let inner = text(&mut p, 0.0, "Grouped\nTwice");
        let group = Shape {
            id: ShapeId(p.alloc_id().unwrap()),
            xfrm: at(80.0),
            kind: ShapeKind::Group { children: vec![inner.clone()], child: at(0.0).unwrap() },
            ..Default::default()
        };
        let mut cells = Table::new(1, 3, 300.0, 40.0);
        cells.rows[0].cells = vec![Cell::new("North"), Cell::new(""), Cell::new("South")];
        let table = Shape { id: ShapeId(p.alloc_id().unwrap()), xfrm: at(160.0), kind: ShapeKind::Table(cells), ..Default::default() };
        let hidden = Shape { hidden: true, ..text(&mut p, 240.0, "Hidden") };
        let (empty, two) = (text(&mut p, 320.0, ""), text(&mut p, 400.0, "One\nTwo"));
        slide.shapes = vec![group.clone(), table.clone(), hidden, empty, two.clone()];
        p.slides.push(Arc::new(slide));
        let placed = deckcraft_render::place_slide_with(&p, 0, &RenderOpts::default());
        let walked = paired(&p, 0, &placed).unwrap();
        let owners: Vec<(ShapeId, usize)> = walked.texts.iter().map(|(owner, paragraphs)| (*owner.chain.last().unwrap(), *paragraphs)).collect();
        assert_eq!(owners, [(master.id, 1), (inner.id, 2), (table.id, 1), (table.id, 1), (two.id, 2)]);
        assert_eq!(walked.texts[1].0.chain, [group.id, inner.id], "the group above its shape");
        let read: Vec<String> =
            placed.texts.iter().map(|text| text.body.paragraphs.iter().map(Paragraph::text).collect::<Vec<_>>().join("|")).collect();
        assert_eq!(read, ["On the master", "Grouped|Twice", "North", "South", "One|Two"]);
        // A shape in a group is placed in the group's space on the slide.
        let inner_at = times(walked.texts[1].0.parent, walked.texts[1].0.own);
        assert_eq!((inner_at[4], inner_at[5]), (36.0, 80.0));
        assert_eq!(paired(&p, 0, &Placed::default()).err().as_deref(), Some("deckcraft placed 0 texts, and its shapes hold 5"));
    }

    /// The pages of steps: a slide with N clicks is N+1 pages, named by slide and step; a place
    /// found again by slide and step, at rest the slide's last step; and past the cap, a page at
    /// rest for the slide that doesn't fit and each after it.
    #[test]
    fn steps_table_pages_names_and_places() {
        let table = Table::stepped(Arc::from([2u32, 0, 1].as_slice()));
        assert_eq!(table.pages(), 3 + 1 + 2);
        let places: Vec<_> = (0..7).map(|page| table.place(page)).collect();
        assert_eq!(
            places,
            [
                Some((0, Step::At(0, 3))),
                Some((0, Step::At(1, 3))),
                Some((0, Step::At(2, 3))),
                Some((1, Step::At(0, 1))),
                Some((2, Step::At(0, 2))),
                Some((2, Step::At(1, 2))),
                None
            ]
        );
        let labels: Vec<_> = (0..6).map(|page| table.label(page).unwrap()).collect();
        assert_eq!(
            labels,
            ["slide 1, step 1 of 3", "slide 1, step 2 of 3", "slide 1, step 3 of 3", "slide 2", "slide 3, step 1 of 2", "slide 3, step 2 of 2"]
        );
        assert_eq!((table.find(0, AT_REST), table.find(0, 1), table.find(2, 0), table.find(3, 0)), (Some(2), Some(1), Some(4), None));
        let rest = Table::Rest(3);
        assert_eq!((rest.pages(), rest.place(2), rest.find(2, 1), rest.label(0), rest.said(3)), (3, Some((2, Step::Rest)), Some(2), None, None));
        // The cap: the second slide doesn't fit, nor does the third after it, though it would.
        let capped = Table::stepped(Arc::from([MAX_STEP_PAGES as u32 - 1, 2, 1].as_slice()));
        assert_eq!(capped.pages(), MAX_STEP_PAGES + 2);
        assert_eq!((capped.place(MAX_STEP_PAGES), capped.place(MAX_STEP_PAGES + 1)), (Some((1, Step::Rest)), Some((2, Step::Rest))));
        assert_eq!(
            (capped.label(MAX_STEP_PAGES + 1).as_deref(), capped.said(3).as_deref()),
            (Some("slide 3"), Some("steps shown up to slide 1 of 3"))
        );
        let fits = Table::stepped(Arc::from([MAX_STEP_PAGES as u32, 0].as_slice()));
        assert_eq!((fits.pages(), fits.said(2)), (MAX_STEP_PAGES + 2, None), "exactly the cap fits");
    }

    /// A place on a page of steps is found again in another layout of the presentation: the same
    /// slide, at its last step from the slide at rest, at the slide from a step, and as far down.
    #[test]
    fn steps_a_place_is_found_on_the_same_slide_in_another_layout() {
        let _turn = serial();
        static FORGETS: Fake = Fake(|| Box::new(Forgets { told: true, reads: 0 }));
        static SERVICE: Service = Service::new(|| worker::spawn(&FORGETS));
        let deck = Arc::new(Deck::read(Kind::Package, Kept::Memory(some_bytes()), &SERVICE).unwrap());
        let source = |table: Table, steps: bool| Slides {
            deck: deck.clone(),
            table: Arc::new(table),
            at: At { steps, notes: false },
            tile: false,
            said: None,
        };
        let (rest, steps) = (source(Table::Rest(2), false), source(Table::stepped(Arc::from([0u32, 3].as_slice())), true));
        let anchor = rest.anchor(1, 120.5).unwrap();
        assert_eq!(steps.find(&anchor), Some((4, 120.5)), "the slide's last step");
        assert_eq!(rest.find(&steps.anchor(2, 7.0).unwrap()), Some((1, 7.0)));
        assert_eq!(steps.find(&steps.anchor(2, 7.0).unwrap()), Some((2, 7.0)));
        assert_eq!(steps.anchor(5, 0.0), None);
        assert_eq!((steps.label(1).as_deref(), rest.label(1)), (Some("slide 2, step 1 of 4"), None));
        SERVICE.end();
    }

    /// A worker told that a presentation comes lets go of the one it holds, and of the slide it
    /// placed, before the new one's bytes are read; told of anything else, it keeps them.
    #[test]
    fn a_worker_told_a_presentation_comes_lets_go_of_the_one_it_holds() {
        let mut held = Held { presentation: Some((with_shapes(|_| Vec::new()), None)), placed: None, ..Held::default() };
        assert_eq!(held.answer(TEXT, rest(&[0])).0, TEXT_READ);
        for kind in [DRAW, TEXT, RECTS, LINKS] {
            held.coming(kind);
            assert!(held.presentation.is_some() && held.placed.is_some(), "{kind}");
        }
        held.coming(OPEN_PACKAGE);
        assert!(held.presentation.is_none() && held.placed.is_none());
    }

    /// A presentation read again for a worker that doesn't hold it fails its request if its file
    /// changed since: it is no longer the presentation shown.
    #[test]
    fn a_presentation_whose_file_changed_since_it_opened_fails_its_requests() {
        let _turn = serial();
        static FORGETS: Fake = Fake(|| Box::new(Forgets { told: true, reads: 0 }));
        static SERVICE: Service = Service::new(|| worker::spawn(&FORGETS));
        let path = std::env::temp_dir().join(format!("clview-slides-changed-{}.pptx", std::process::id()));
        std::fs::write(&path, b"PK\x03\x04 first").unwrap();
        let kept = Kept::Disk(path.clone());
        let deck = Deck::read(Kind::Package, kept.clone(), &SERVICE).unwrap();
        assert_eq!(deck.drawn(tiny()).error, None);
        std::fs::write(&path, b"PK\x03\x04 later").unwrap();
        SERVICE.turn().held = None;
        assert_eq!(deck.drawn(tiny()).error.as_deref(), Some("the presentation changed since it was opened"));
        std::fs::remove_file(&path).unwrap();
        SERVICE.end();
    }

    /// A presentation whose file was put back as a FIFO isn't opened again: opening it would wait for
    /// a writer for good, with the service's turn, so every presentation's requests would wait too.
    #[test]
    fn a_presentation_whose_file_turned_into_a_fifo_is_not_opened_again() {
        let _turn = serial();
        static FORGETS: Fake = Fake(|| Box::new(Forgets { told: true, reads: 0 }));
        static SERVICE: Service = Service::new(|| worker::spawn(&FORGETS));
        let path = std::env::temp_dir().join(format!("clview-slides-fifo-{}.pptx", std::process::id()));
        std::fs::write(&path, b"PK\x03\x04 first").unwrap();
        let deck = Arc::new(Deck::read(Kind::Package, Kept::Disk(path.clone()), &SERVICE).unwrap());
        std::fs::remove_file(&path).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(&path).status().unwrap().success());
        SERVICE.turn().held = None;
        let (tell, told) = std::sync::mpsc::channel();
        let asking = deck.clone();
        std::thread::spawn(move || tell.send(asking.drawn(tiny()).error));
        let error = told.recv_timeout(Duration::from_secs(10));
        if error.is_err() {
            // The open that waits let go, for the test to end: a writer, gone at once.
            drop(std::fs::OpenOptions::new().write(true).open(&path));
        }
        std::fs::remove_file(&path).unwrap();
        assert_eq!(error, Ok(Some(CHANGED.to_string())));
        SERVICE.end();
    }

    /// A presentation's date fields show the moment it was first read, however many times a worker
    /// reads it again: the viewer sends that moment with it each time, and the worker shows it. An
    /// open request without a moment is refused.
    #[test]
    fn a_presentations_date_fields_show_the_moment_it_was_first_read_each_time_it_is_read_again() {
        use deckcraft_model::text::{Paragraph, Run, RunKind, TextBody};
        let _turn = serial();
        static SERVICE: Service = Service::new(|| worker::spawn(&SLIDES));
        let p = with_shapes(|p| {
            let field = Run { kind: RunKind::Field { field: "datetime1".into() }, ..Run::new("saved") };
            let body = TextBody { paragraphs: vec![Paragraph { runs: vec![field], ..Default::default() }], ..Default::default() };
            let xfrm = deckcraft_model::Xfrm { x: 36.0, y: 36.0, w: 300.0, h: 50.0, ..Default::default() };
            vec![deckcraft_model::Shape {
                id: ShapeId(p.alloc_id().unwrap()),
                xfrm: Some(xfrm),
                text: Some(body),
                text_box: true,
                ..Default::default()
            }]
        });
        let bytes = Arc::new(deckcraft_pptx::export(&p).unwrap());
        let mut deck = Deck::read(Kind::Package, Kept::Memory(bytes.clone()), &SERVICE).unwrap();
        let first = deck.now.unwrap();
        assert_eq!(deck.text(0, AT_REST), Ok(format!("{}/{}/{}", first.month, first.day, first.year)));
        // As if it had been first read on 3 February 2001: read again, it shows that day.
        deck.now = Some(DateTime::new(2001, 2, 3, 4, 5, 6));
        SERVICE.turn().held = None;
        assert_eq!(deck.text(0, AT_REST), Ok("2/3/2001".to_string()));
        SERVICE.end();
        let at = DateTime::new(2001, 2, 3, 4, 5, 6);
        assert_eq!(timed([b"PK".to_vec(), moment(Some(at)).to_vec()].concat()), Some((b"PK".to_vec(), Some(at))));
        assert_eq!(timed(moment(None).to_vec()), Some((Vec::new(), None)));
        assert_eq!(timed(vec![0; MOMENT - 1]), None);
        assert_eq!(timed([vec![2], vec![0; MOMENT - 1]].concat()), None);
        assert_eq!(Held::default().answer(OPEN_PACKAGE, bytes.to_vec()), (FAILED, vec![MALFORMED]));
    }

    /// The real worker's session, on a thread: a presentation deckcraft wrote, read and drawn; a
    /// slide it hasn't, refused; and a compound file named as a package, said to be none.
    #[test]
    fn the_worker_reads_a_presentation_and_draws_its_slides() {
        let _turn = serial();
        static SERVICE: Service = Service::new(|| worker::spawn(&SLIDES));
        let mut p = deckcraft_model::defaults::new_presentation(None);
        p.slides.clear();
        let blank = deckcraft_model::defaults::layout_of_kind(&p, deckcraft_model::LayoutType::Blank).unwrap();
        for _ in 0..3 {
            let slide = deckcraft_model::defaults::new_slide(&mut p, blank).unwrap();
            p.slides.push(Arc::new(slide));
        }
        let bytes = Arc::new(deckcraft_pptx::export(&p).unwrap());
        let deck = Deck::read(Kind::Package, Kept::Memory(bytes), &SERVICE).unwrap();
        assert_eq!(deck.summary.slides, 3);
        let frame = deck.drawn(Request { page: 2, scale: 0.1, ..Request::default() });
        let (w, h) = drawn_size(deck.summary.size.0, deck.summary.size.1, 0.1).unwrap();
        assert_eq!((frame.error, frame.width, frame.height, frame.rgba.len()), (None, w, h, (w * h * 4) as usize));
        assert!(frame.rgba.as_chunks::<4>().0.iter().all(|p| p == &[255, 255, 255, 255]), "a blank slide is white");
        assert_eq!(deck.drawn(Request { page: 3, ..tiny() }).error.as_deref(), Some("no such slide"));
        let mut compound = COMPOUND.to_vec();
        compound.resize(4096, 0);
        let compound = Arc::new(compound);
        let refused = Deck::read(Kind::Wrapped, Kept::Memory(compound), &SERVICE).err();
        assert_eq!(refused.as_deref(), Some("not a presentation: a compound file, named as a package"));
        SERVICE.end();
    }

    /// A slide of 960 × 540 points that holds text every way a slide holds it: two paragraphs in a
    /// box, the second wrapping; a box turned a quarter; a box in a group; a table's cells; and a box
    /// that runs off the slide's right edge.
    fn every_text() -> Presentation {
        use deckcraft_model::table::{Cell, Table};
        use deckcraft_model::text::TextBody;
        use deckcraft_model::{Shape, ShapeId, ShapeKind, Size, Xfrm};
        let mut p = deckcraft_model::defaults::new_presentation(None);
        p.slide_size = Size { width: 960.0, height: 540.0 };
        p.slides.clear();
        let blank = deckcraft_model::defaults::layout_of_kind(&p, deckcraft_model::LayoutType::Blank).unwrap();
        let mut slide = deckcraft_model::defaults::new_slide(&mut p, blank).unwrap();
        let at = |x, y, w, h| Some(Xfrm { x, y, w, h, ..Default::default() });
        let text = |p: &mut Presentation, xfrm, text: &str| Shape {
            id: ShapeId(p.alloc_id().unwrap()),
            xfrm,
            text: Some(TextBody::from_text(text)),
            text_box: true,
            ..Default::default()
        };
        let boxed = text(&mut p, at(36.0, 36.0, 200.0, 200.0), "Alpha beta\nWrapping words wrap round here");
        let turned = text(&mut p, Some(Xfrm { rot: 90.0, ..at(600.0, 300.0, 200.0, 50.0).unwrap() }), "Turned");
        let inner = text(&mut p, at(0.0, 0.0, 200.0, 50.0), "Grouped");
        let group = Shape {
            id: ShapeId(p.alloc_id().unwrap()),
            xfrm: at(100.0, 400.0, 200.0, 50.0),
            kind: ShapeKind::Group { children: vec![inner], child: at(0.0, 0.0, 200.0, 50.0).unwrap() },
            ..Default::default()
        };
        let mut table = Table::new(1, 2, 300.0, 40.0);
        table.rows[0].cells = vec![Cell::new("North"), Cell::new("South")];
        let table =
            Shape { id: ShapeId(p.alloc_id().unwrap()), xfrm: at(400.0, 40.0, 300.0, 40.0), kind: ShapeKind::Table(table), ..Default::default() };
        let edge = text(&mut p, at(880.0, 200.0, 300.0, 50.0), "Edge of the slide and past it");
        slide.shapes = vec![boxed, turned, group, table, edge];
        p.slides.push(Arc::new(slide));
        p
    }

    /// Where `word` is in `text`, in characters, as a search asks for it: its first and one past its
    /// last.
    fn chars_of(text: &str, word: &str) -> (u32, u32) {
        let at = text[..text.find(word).unwrap()].chars().count() as u32;
        (at, at + word.chars().count() as u32)
    }

    /// The rectangles the worker `held` answers for characters `from..to` of slide 0's text.
    fn rects_for(held: &mut Held, (from, to): (u32, u32)) -> Vec<[f32; 4]> {
        let (kind, answer) = held.answer(RECTS, rest(&[0, from, to]));
        assert_eq!(kind, PLACED, "{}", String::from_utf8_lossy(&answer));
        let (rects, rest) = answer.as_chunks::<16>();
        assert!(rest.is_empty());
        rects.iter().map(|rect| std::array::from_fn(|i| f32::from_le_bytes(rect[i * 4..i * 4 + 4].try_into().unwrap()))).collect()
    }

    /// Whether `rect` is within left, top, right and bottom `within`.
    fn inside(rect: [f32; 4], within: [f32; 4]) -> bool {
        rect[0] >= within[0] && rect[1] >= within[1] && rect[2] <= within[2] && rect[3] <= within[3] && rect[0] < rect[2] && rect[1] < rect[3]
    }

    /// A slide's text is its paragraphs as deckcraft places them, a line each: a box's, a turned
    /// box's, a group's and a table's cells. A match's rectangles are on the slide where the match is:
    /// one a line where the text wraps, one a paragraph across two, none for the break between them;
    /// the bounds of turned text, square to the slide; and cut to the slide's edge.
    #[test]
    fn the_worker_reads_a_slides_text_and_places_its_matches() {
        let mut held = Held { presentation: Some((every_text(), None)), placed: None, ..Held::default() };
        let (kind, text) = held.answer(TEXT, rest(&[0]));
        let text = String::from_utf8(text).unwrap();
        assert_eq!(
            (kind, text.as_str()),
            (TEXT_READ, "Alpha beta\nWrapping words wrap round here\nTurned\nGrouped\nNorth\nSouth\nEdge of the slide and past it")
        );
        // The paragraph that wraps in a box 200 points wide: a rectangle a line, one under another.
        let wrapped = rects_for(&mut held, chars_of(&text, "Wrapping words wrap round here"));
        assert!(wrapped.len() >= 2 && wrapped.windows(2).all(|two| two[0][3] <= two[1][1] + 0.5), "{wrapped:?}");
        assert!(wrapped.iter().all(|rect| inside(*rect, [36.0, 36.0, 236.0, 236.0])), "{wrapped:?}");
        // Across two paragraphs: a rectangle each, the first no wider than its own words.
        let (from, _) = chars_of(&text, "beta");
        let (_, to) = chars_of(&text, "Wrapping");
        let across = rects_for(&mut held, (from, to));
        let beta = rects_for(&mut held, chars_of(&text, "beta"));
        assert!(across.len() == 2 && across[0] == beta[0], "{across:?} and {beta:?}");
        // Turned a quarter about its centre (700, 325): upright, within the box turned.
        let turned = rects_for(&mut held, chars_of(&text, "Turned"));
        assert!(turned.len() == 1 && turned[0][3] - turned[0][1] > turned[0][2] - turned[0][0], "{turned:?}");
        assert!(inside(turned[0], [675.0, 225.0, 725.0, 425.0]), "{turned:?}");
        let grouped = rects_for(&mut held, chars_of(&text, "Grouped"));
        assert!(grouped.len() == 1 && inside(grouped[0], [100.0, 400.0, 300.0, 450.0]), "{grouped:?}");
        let south = rects_for(&mut held, chars_of(&text, "South"));
        assert!(south.len() == 1 && inside(south[0], [550.0, 40.0, 700.0, 80.0]), "{south:?}");
        // Off the slide's right edge, at 960.
        let edge = rects_for(&mut held, chars_of(&text, "Edge of the slide and past it"));
        assert!(edge.len() == 1 && edge[0][2] == 960.0 && edge[0][0] >= 880.0, "{edge:?}");
        // Past the text, nothing; a slide the presentation hasn't, and a request cut short, refused.
        assert!(rects_for(&mut held, (900, 910)).is_empty());
        assert_eq!(held.answer(TEXT, rest(&[1])).0, REFUSED);
        assert_eq!(held.answer(RECTS, vec![0; 12]), (FAILED, vec![MALFORMED]));
        assert_eq!(Held::default().answer(TEXT, vec![0; 8]).0, NOT_HELD);
    }

    /// Text wholly off the slide isn't read for a search, and a line partly on it is read whole: a
    /// box past the slide's right edge, and lines of a paragraph above its top and below its
    /// bottom. Every word read has a rectangle on the slide where it is, a paragraph read from a line
    /// after its first too.
    #[test]
    fn a_slides_text_off_the_slide_is_left_out_and_each_word_read_is_on_it() {
        use deckcraft_model::text::{Paragraph, Run, RunProps, TextBody};
        use deckcraft_model::{Shape, Xfrm};
        let at = |x, y, w, h| Some(Xfrm { x, y, w, h, ..Default::default() });
        let p = with_shapes(|p| {
            let mut text = |xfrm, words: &str| {
                let run = Run::with(words, RunProps { size: Some(18.0), ..Default::default() });
                let body = TextBody { paragraphs: vec![Paragraph { runs: vec![run], ..Default::default() }], ..Default::default() };
                Shape { id: ShapeId(p.alloc_id().unwrap()), xfrm, text: Some(body), text_box: true, ..Default::default() }
            };
            vec![
                text(at(36.0, 36.0, 200.0, 50.0), "Seen"),
                text(at(2000.0, 36.0, 200.0, 50.0), "Gone"),
                text(at(300.0, -50.0, 110.0, 200.0), "Above under onto the slide from above"),
                text(at(600.0, 500.0, 110.0, 200.0), "Below the slide past its edge and gone"),
            ]
        });
        let mut held = Held { presentation: Some((p, None)), placed: None, ..Held::default() };
        let (kind, text) = held.answer(TEXT, rest(&[0]));
        let text = String::from_utf8(text).unwrap();
        assert_eq!(kind, TEXT_READ);
        assert!(text.starts_with("Seen\n") && !text.contains("Gone"), "{text:?}");
        assert!(!text.contains("Above") && text.contains("slide from above"), "the lines above the slide left out: {text:?}");
        assert!(text.contains("Below") && !text.contains("and gone"), "the lines below the slide left out: {text:?}");
        let mut from = 0;
        for word in text.split(['\n', ' ']) {
            let start = text[from..].find(word).unwrap() + from;
            let (first, end) = (text[..start].chars().count() as u32, (text[..start].chars().count() + word.chars().count()) as u32);
            from = start + word.len();
            let rects = rects_for(&mut held, (first, end));
            assert!(!rects.is_empty() && rects.iter().all(|rect| inside(*rect, [0.0, 0.0, 960.0, 540.0])), "{word}: {rects:?}");
        }
        let onto = rects_for(&mut held, chars_of(&text, "from"));
        assert!(onto.len() == 1 && inside(onto[0], [300.0, 0.0, 410.0, 110.0]), "{onto:?}");
    }

    /// A side that isn't a number, or is past any, is no rectangle, whatever cutting it to the slide
    /// would make of it; nor is a corner mapped by a transform that makes one so.
    #[test]
    fn a_rectangle_with_a_side_that_isnt_a_number_is_none() {
        let slide = (960.0, 540.0);
        assert_eq!(on_slide([-10.0, -10.0, 970.0, 550.0], slide), Some([0.0, 0.0, 960.0, 540.0]));
        for side in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for at in 0..4 {
                let mut rect = [10.0, 10.0, 20.0, 20.0];
                rect[at] = side;
                assert_eq!(on_slide(rect, slide), None, "{rect:?}");
            }
        }
        assert_eq!(mapped([1.0, 0.0, 0.0, 1.0, 5.0, 5.0], [0.0, 0.0, 10.0, 10.0], slide), Some([5.0, 5.0, 15.0, 15.0]));
        assert_eq!(mapped([f64::MAX, 0.0, 0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 10.0, 10.0], slide), None);
        assert_eq!(mapped([1.0, 0.0, f64::NAN, 1.0, 0.0, 0.0], [0.0, 0.0, 10.0, 10.0], slide), None);
    }

    /// A shape in a group that doubles it past any size on the slide: its action is no link, never
    /// the whole slide.
    #[test]
    fn a_shape_past_any_size_on_the_slide_is_no_link() {
        use deckcraft_model::{Shape, ShapeKind, Xfrm};
        let at = |x, y, w, h| Xfrm { x, y, w, h, ..Default::default() };
        let p = with_shapes(|p| {
            let mut id = || ShapeId(p.alloc_id().unwrap());
            let huge = Shape { id: id(), xfrm: Some(at(0.0, 0.0, 1e308, 1e308)), click: Some(hyperlink(Action::NextSlide)), ..Default::default() };
            let doubles = ShapeKind::Group { children: vec![huge], child: at(0.0, 0.0, 480.0, 270.0) };
            vec![Shape { id: id(), xfrm: Some(at(0.0, 0.0, 960.0, 540.0)), kind: doubles, ..Default::default() }]
        });
        assert_eq!(deckcraft_render::place_slide(&p, 0).links.len(), 1, "deckcraft places it");
        assert_eq!(links_answered(p), (Vec::new(), 0));
    }

    /// A hyperlink on a word that wraps where no break is has a rectangle on each line, as a search
    /// for the word has.
    #[test]
    fn a_link_on_a_word_that_wraps_has_a_rectangle_on_each_line() {
        let word = "Unbreakablylongwordwithoutabreak";
        let narrow = deckcraft_model::Xfrm { x: 36.0, y: 36.0, w: 60.0, h: 300.0, ..Default::default() };
        let p = with_shapes(|p| vec![linked_text(p, narrow, word, 18.0, Action::LastSlide)]);
        let mut held = Held { presentation: Some((p.clone(), None)), placed: None, ..Held::default() };
        let (_, text) = held.answer(TEXT, rest(&[0]));
        let searched = rects_for(&mut held, chars_of(&String::from_utf8(text).unwrap(), word));
        let (links, _) = links_answered(p);
        assert!(searched.len() >= 3, "the word wraps: {searched:?}");
        assert_eq!(links.len(), 1, "{links:?}");
        assert_eq!(links[0].rects, searched, "a rectangle a line, as the search has");
    }

    /// Two hyperlinks alike in one box, with text between them, are two links, each its own word.
    #[test]
    fn two_links_alike_with_text_between_them_are_two() {
        use deckcraft_model::text::{Paragraph, Run, RunProps, TextBody};
        let p = with_shapes(|p| {
            let link = || RunProps { link: Some(hyperlink(Action::NextSlide)), size: Some(18.0), ..Default::default() };
            let runs =
                vec![Run::with("left", link()), Run::with(" and ", RunProps { size: Some(18.0), ..Default::default() }), Run::with("right", link())];
            let body = TextBody { paragraphs: vec![Paragraph { runs, ..Default::default() }], ..Default::default() };
            let xfrm = deckcraft_model::Xfrm { x: 400.0, y: 36.0, w: 400.0, h: 50.0, ..Default::default() };
            vec![deckcraft_model::Shape {
                id: ShapeId(p.alloc_id().unwrap()),
                xfrm: Some(xfrm),
                text: Some(body),
                text_box: true,
                ..Default::default()
            }]
        });
        let (links, _) = links_answered(p);
        assert_eq!(links.iter().map(|link| link.rects.len()).collect::<Vec<_>>(), [1, 1], "{links:?}");
        assert!(links[0].rects[0][2] < links[1].rects[0][0], "left, then right: {links:?}");
        assert!(links.iter().all(|link| link.target == Target::Place { page: 1, y: 0.0 }));
    }

    /// The bounds, in points, of what slide 0 of `p` draws other than white, drawn a pixel a point.
    fn ink(p: &Presentation) -> Option<[f32; 4]> {
        let image = deckcraft_render::render_slide(p, 0, &RenderOpts { scale: 1.0, ..RenderOpts::default() });
        let width = image.width as usize;
        let inked = image.pixels.as_chunks::<4>().0.iter().enumerate().filter(|(_, pixel)| pixel[..3].iter().any(|channel| *channel < 250));
        inked.fold(None, |bounds: Option<[f32; 4]>, (at, _)| {
            let (x, y) = ((at % width) as f32, (at / width) as f32);
            let [left, top, right, bottom] = bounds.unwrap_or([x, y, x + 1.0, y + 1.0]);
            Some([left.min(x), top.min(y), right.max(x + 1.0), bottom.max(y + 1.0)])
        })
    }

    /// A line turned an eighth of a turn, past the slide's top left corner, is off the slide, though
    /// its bounds meet the slide: it isn't read for a search, and its link is none. The same line
    /// turned on the slide is read, and linked. The slide shows what the shape that a turned
    /// rectangle makes is cut to: a square turned an eighth, through the corner, is the bounds of
    /// the corner of it on the slide.
    #[test]
    fn a_turned_line_past_a_corner_of_the_slide_is_off_it() {
        use deckcraft_model::text::{Align, ParaProps, Paragraph, Run, RunProps, TextBody};
        use deckcraft_model::{Shape, Xfrm};
        let p = with_shapes(|p| {
            let mut turned = |words: &str, (x, y): (f64, f64)| {
                let run = Run::with(words, RunProps { link: Some(hyperlink(Action::NextSlide)), size: Some(18.0), ..Default::default() });
                let props = ParaProps { align: Some(Align::Center), ..Default::default() };
                let body = TextBody { paragraphs: vec![Paragraph { runs: vec![run], props, ..Default::default() }], ..Default::default() };
                // 300 × 30 points about its centre, turned an eighth of a turn back.
                let xfrm = Xfrm { x: x - 150.0, y: y - 15.0, w: 300.0, h: 30.0, rot: 315.0, ..Default::default() };
                Shape { id: ShapeId(p.alloc_id().unwrap()), xfrm: Some(xfrm), text: Some(body), text_box: true, ..Default::default() }
            };
            vec![turned("Outside Corner", (-25.0, -25.0)), turned("Inside Corner", (200.0, 200.0))]
        });
        // As the test has it: the line's bounds meet the slide, and nothing of it is drawn there.
        let placed = deckcraft_render::place_slide(&p, 0);
        let (outside, line) = (&placed.texts[0], &placed.texts[0].layout.lines[0]);
        let [a, b, c, d, e, f] = outside.transform.as_coeffs();
        let corners = [(line.extent.0, line.top), (line.extent.1, line.top), (line.extent.0, line.bottom), (line.extent.1, line.bottom)];
        let (xs, ys): (Vec<f64>, Vec<f64>) = corners.iter().map(|(x, y)| (a * x + c * y + e, b * x + d * y + f)).unzip();
        assert!(xs.iter().any(|x| *x > 5.0) && ys.iter().any(|y| *y > 5.0), "{xs:?} {ys:?}");
        assert!(ink(&p).is_some_and(|ink| ink[0] > 60.0 && ink[1] > 60.0), "{:?}", ink(&p));
        let mut held = Held { presentation: Some((p.clone(), None)), placed: None, ..Held::default() };
        let (_, text) = held.answer(TEXT, rest(&[0]));
        assert_eq!(String::from_utf8(text).unwrap(), "Inside Corner");
        let (links, _) = links_answered(p);
        assert!(links.len() == 1 && links[0].rects.iter().all(|rect| inside(*rect, [100.0, 100.0, 300.0, 300.0])), "{links:?}");
        // A square of 10 points turned an eighth, its centre 4 points out of each edge: past the
        // corner. At 3 points out, the corner of it within the slide, 1.07 points along each edge.
        let eighth = std::f64::consts::FRAC_1_SQRT_2;
        let square = |out: f64| mapped([eighth, eighth, -eighth, eighth, -out, -out], [-5.0, -5.0, 5.0, 5.0], (960.0, 540.0));
        assert_eq!(square(4.0), None);
        let corner = square(3.0).unwrap();
        assert!(corner[..2] == [0.0, 0.0] && (corner[2] - 1.071).abs() < 0.01 && (corner[3] - 1.071).abs() < 0.01, "{corner:?}");
    }

    /// Text that a WordArt warp bends is found where it is drawn: each match on it, and each link,
    /// is the box the warp bends it within, which holds every letter drawn, whichever the warp. The
    /// same text with a warp deckcraft doesn't draw (`textNoShape`) is as straight text is.
    #[test]
    fn text_a_warp_bends_is_found_where_it_is_drawn() {
        use deckcraft_model::text::{AutoFit, BodyProps, Paragraph, Run, RunProps, TextBody};
        use deckcraft_model::{Shape, Xfrm};
        let warped = |warp: &str| {
            with_shapes(|p| {
                let run = Run::with("Warped WordArt", RunProps { link: Some(hyperlink(Action::NextSlide)), size: Some(36.0), ..Default::default() });
                let body = TextBody {
                    body: BodyProps { warp: Some(warp.into()), autofit: Some(AutoFit::None), ..Default::default() },
                    paragraphs: vec![Paragraph { runs: vec![run], ..Default::default() }],
                    ..Default::default()
                };
                let xfrm = Xfrm { x: 300.0, y: 150.0, w: 360.0, h: 200.0, ..Default::default() };
                vec![Shape { id: ShapeId(p.alloc_id().unwrap()), xfrm: Some(xfrm), text: Some(body), text_box: true, ..Default::default() }]
            })
        };
        for warp in ["textArchUp", "textArchDown", "textCircle", "textInflate", "textWave1", "textSlantUp", "textTriangle"] {
            let p = warped(warp);
            let ink = ink(&p).unwrap();
            let mut held = Held { presentation: Some((p.clone(), None)), placed: None, ..Held::default() };
            let (_, text) = held.answer(TEXT, rest(&[0]));
            assert_eq!(String::from_utf8(text).unwrap(), "Warped WordArt");
            let found = rects_for(&mut held, (0, 6));
            let holds = |rect: [f32; 4]| rect[0] <= ink[0] && rect[1] <= ink[1] && rect[2] >= ink[2] && rect[3] >= ink[3];
            assert!(found.len() == 1 && holds(found[0]), "{warp}: {found:?} doesn't hold the ink {ink:?}");
            let (links, _) = links_answered(p);
            assert!(links.len() == 1 && links[0].rects == found, "{warp}: {links:?}");
        }
        let mut held = Held { presentation: Some((warped("textNoShape"), None)), placed: None, ..Held::default() };
        let (_, text) = held.answer(TEXT, rest(&[0]));
        let word = rects_for(&mut held, (0, 6));
        let whole = rects_for(&mut held, (0, String::from_utf8(text).unwrap().chars().count() as u32));
        assert!(word.len() == 1 && word[0][2] < whole[0][2], "a word's own: {word:?}, {whole:?}");
    }

    /// A request's payload about slide `slide` at step `step`, then `rest`.
    fn at(slide: u32, step: u32, rest: &[u32]) -> Vec<u8> {
        [slide, step].iter().chain(rest).flat_map(|n| n.to_le_bytes()).collect()
    }

    /// The rectangles the worker `held` answers for characters `from..to` of slide 0's text at
    /// `step`.
    fn rects_at(held: &mut Held, step: u32, (from, to): (u32, u32)) -> Vec<[f32; 4]> {
        let (kind, answer) = held.answer(RECTS, at(0, step, &[from, to]));
        assert_eq!(kind, PLACED, "{}", String::from_utf8_lossy(&answer));
        let (rects, rest) = answer.as_chunks::<16>();
        assert!(rest.is_empty());
        rects.iter().map(|rect| std::array::from_fn(|i| f32::from_le_bytes(rect[i * 4..i * 4 + 4].try_into().unwrap()))).collect()
    }

    /// The links the worker `held` answers for slide 0 at `step`.
    fn links_at(held: &mut Held, step: u32) -> Vec<super::super::Link> {
        let (kind, answer) = held.answer(LINKS, at(0, step, &[]));
        assert_eq!(kind, LINKED, "{}", String::from_utf8_lossy(&answer));
        Cursor::whole(&answer, |at| {
            let count = at.u32()? as usize;
            let _more = at.u32()?;
            (0..count).map(|_| at.link(0)).collect::<Option<Vec<_>>>()
        })
        .unwrap()
    }

    /// The master's and the layout's shapes take no state at a step, as deckcraft's renderer draws
    /// them, whatever their ids: a master's text and action whose shape has the id of a slide's shape
    /// that leaves on the first click are still read and linked after it.
    #[test]
    fn steps_the_masters_shapes_take_no_state_whatever_their_ids() {
        use deckcraft_model::{AnimClass, Animation, Xfrm};
        let mut p = with_shapes(|p| {
            let leaves = linked_text(p, Xfrm { x: 100.0, y: 100.0, w: 300.0, h: 60.0, ..Default::default() }, "Leaves", 24.0, Action::NextSlide);
            vec![Shape { text: Some(TextBody::from_text("Leaves")), ..leaves }]
        });
        let id = p.slides[0].shapes[0].id;
        let footer = Shape {
            id,
            xfrm: Some(Xfrm { x: 100.0, y: 400.0, w: 300.0, h: 60.0, ..Default::default() }),
            text: Some(TextBody::from_text("Footer words")),
            text_box: true,
            click: Some(hyperlink(Action::LastSlide)),
            ..Default::default()
        };
        Arc::make_mut(&mut p.masters[0]).shapes.push(footer);
        Arc::make_mut(&mut p.slides[0]).animations = vec![Animation { shape: id, class: AnimClass::Exit, ..Default::default() }];
        let mut held = Held { presentation: Some((p, None)), ..Held::default() };
        let text = |held: &mut Held, step| String::from_utf8(held.answer(TEXT, at(0, step, &[])).1).unwrap();
        assert_eq!((text(&mut held, 0), text(&mut held, 1)), ("Footer words\nLeaves".to_string(), "Footer words".to_string()));
        let leads = |links: Vec<super::super::Link>| links.into_iter().map(|link| link.target).collect::<Vec<_>>();
        assert_eq!(leads(links_at(&mut held, 1)), [Target::Place { page: 2, y: 0.0 }], "the master's action, and not the slide's");
    }

    /// A shape's action at a step is its shape's own box as the step places it: a box 200 × 50
    /// turned 45°, which a spin of 45° turns upright, is 50 × 200 around its centre, not the bounds of
    /// its bounds turned.
    #[test]
    fn steps_an_actions_box_is_its_shapes_own_box_as_the_step_places_it() {
        use deckcraft_model::{AnimClass, Animation, Xfrm};
        let p = with_shapes(|p| {
            let xfrm = Xfrm { x: 380.0, y: 245.0, w: 200.0, h: 50.0, rot: 45.0, ..Default::default() };
            vec![Shape { id: ShapeId(p.alloc_id().unwrap()), xfrm: Some(xfrm), click: Some(hyperlink(Action::NextSlide)), ..Default::default() }]
        });
        let mut p = p;
        let id = p.slides[0].shapes[0].id;
        let spin = Animation { shape: id, class: AnimClass::Emphasis, effect: "spin".into(), amount: Some(45.0), ..Default::default() };
        Arc::make_mut(&mut p.slides[0]).animations = vec![spin];
        let mut held = Held { presentation: Some((p, None)), ..Held::default() };
        let links = links_at(&mut held, 1);
        let [left, top, right, bottom] = links[0].rects[0];
        let near = |a: f32, b: f32| (a - b).abs() < 1.0;
        assert!(near(left, 455.0) && near(top, 170.0) && near(right, 505.0) && near(bottom, 370.0), "{:?}", links[0].rects);
    }

    /// A text box in a group that an animation scales is laid out again at the scaled size, as
    /// deckcraft's renderer lays it out, its type in points: twice as wide, its lines break anew and
    /// are fewer, where the placement's lines scaled would be as many.
    #[test]
    fn steps_a_grouped_text_that_an_animation_scales_is_laid_out_again() {
        use deckcraft_model::{AnimClass, Animation, Xfrm};
        let words = "Words that wrap ".repeat(12);
        let mut id = ShapeId(0);
        let p = with_shapes(|p| {
            id = ShapeId(p.alloc_id().unwrap());
            let inner = Shape {
                id,
                xfrm: Some(Xfrm { x: 0.0, y: 0.0, w: 300.0, h: 100.0, ..Default::default() }),
                text: Some(TextBody::from_text(words.trim_end())),
                text_box: true,
                ..Default::default()
            };
            let box_of = Xfrm { x: 200.0, y: 150.0, w: 300.0, h: 100.0, ..Default::default() };
            let child = Xfrm { x: 0.0, y: 0.0, w: 300.0, h: 100.0, ..Default::default() };
            vec![Shape {
                id: ShapeId(p.alloc_id().unwrap()),
                xfrm: Some(box_of),
                kind: ShapeKind::Group { children: vec![inner], child },
                ..Default::default()
            }]
        });
        let mut p = p;
        let grow = Animation { shape: id, class: AnimClass::Emphasis, effect: "growShrink".into(), amount: Some(2.0), ..Default::default() };
        Arc::make_mut(&mut p.slides[0]).animations = vec![grow];
        let mut held = Held { presentation: Some((p, None)), ..Held::default() };
        let whole = (0, words.trim_end().chars().count() as u32);
        let (rest, grown) = (rects_at(&mut held, 0, whole), rects_at(&mut held, 1, whole));
        assert!(rest.len() >= 4 && grown.len() < rest.len(), "a rectangle a line: {} at rest, {} grown", rest.len(), grown.len());
        let widest = grown.iter().map(|rect| rect[2] - rect[0]).fold(0.0, f32::max);
        assert!(widest > 450.0, "lines as wide as the grown box: {grown:?}");
    }

    /// WordArt whose paragraph a build moves is found where the paragraph is drawn: its box moved
    /// with it.
    #[test]
    fn steps_warped_text_moves_with_its_paragraph() {
        use deckcraft_model::anim::TextBuild;
        use deckcraft_model::text::{AutoFit, BodyProps, Paragraph, Run, RunProps};
        use deckcraft_model::{AnimClass, Animation, Xfrm};
        let mut p = with_shapes(|p| {
            let run = Run::with("Warped WordArt", RunProps { size: Some(36.0), ..Default::default() });
            let body = TextBody {
                body: BodyProps { warp: Some("textArchUp".into()), autofit: Some(AutoFit::None), ..Default::default() },
                paragraphs: vec![Paragraph { runs: vec![run], ..Default::default() }],
                ..Default::default()
            };
            let xfrm = Xfrm { x: 100.0, y: 150.0, w: 360.0, h: 200.0, ..Default::default() };
            vec![Shape { id: ShapeId(p.alloc_id().unwrap()), xfrm: Some(xfrm), text: Some(body), text_box: true, ..Default::default() }]
        });
        let id = p.slides[0].shapes[0].id;
        let path = Animation {
            shape: id,
            class: AnimClass::Path,
            effect: "customPath".into(),
            path: Some("M 0 0 L 0.2 0 E".into()),
            text_build: TextBuild::ByParagraph,
            ..Default::default()
        };
        Arc::make_mut(&mut p.slides[0]).animations = vec![path];
        let mut held = Held { presentation: Some((p, None)), ..Held::default() };
        let (before, after) = (rects_at(&mut held, 0, (0, 6)), rects_at(&mut held, 1, (0, 6)));
        assert!(before.len() == 1 && after.len() == 1, "{before:?} {after:?}");
        assert!((after[0][0] - before[0][0] - 192.0).abs() < 1.0, "moved a fifth of the slide's width: {before:?} then {after:?}");
    }

    /// A link that does `action`.
    fn hyperlink(action: Action) -> Hyperlink {
        Hyperlink { action, tooltip: String::new(), highlight_click: false, sound: None, stop_sound: false, zoom_return: None }
    }

    /// Three slides of 960 × 540 points, the first with `shapes`, built by `shapes` from the
    /// presentation as it is made.
    fn with_shapes(shapes: impl FnOnce(&mut Presentation) -> Vec<deckcraft_model::Shape>) -> Presentation {
        let mut p = deckcraft_model::defaults::new_presentation(None);
        p.slide_size = deckcraft_model::Size { width: 960.0, height: 540.0 };
        p.slides.clear();
        let blank = deckcraft_model::defaults::layout_of_kind(&p, deckcraft_model::LayoutType::Blank).unwrap();
        for _ in 0..3 {
            let slide = deckcraft_model::defaults::new_slide(&mut p, blank).unwrap();
            p.slides.push(Arc::new(slide));
        }
        let shapes = shapes(&mut p);
        Arc::make_mut(&mut p.slides[0]).shapes = shapes;
        p
    }

    /// A text box at `xfrm` reading `words`, all a link that does `action`, in type `size` points.
    fn linked_text(p: &mut Presentation, xfrm: deckcraft_model::Xfrm, words: &str, size: f64, action: Action) -> deckcraft_model::Shape {
        use deckcraft_model::text::{Paragraph, Run, RunProps, TextBody};
        let run = Run::with(words, RunProps { link: Some(hyperlink(action)), size: Some(size), ..Default::default() });
        let body = TextBody { paragraphs: vec![Paragraph { runs: vec![run], ..Default::default() }], ..Default::default() };
        deckcraft_model::Shape { id: ShapeId(p.alloc_id().unwrap()), xfrm: Some(xfrm), text: Some(body), text_box: true, ..Default::default() }
    }

    /// The links the worker answers for slide 0 of `presentation`, read back as the viewer reads them.
    fn links_answered(presentation: Presentation) -> (Vec<super::super::Link>, usize) {
        let mut held = Held { presentation: Some((presentation, None)), placed: None, ..Held::default() };
        let (kind, answer) = held.answer(LINKS, rest(&[0]));
        assert_eq!(kind, LINKED, "{}", String::from_utf8_lossy(&answer));
        Cursor::whole(&answer, |at| {
            let count = at.u32()? as usize;
            let more = at.u32()? as usize;
            Some(((0..count).map(|_| at.link(0)).collect::<Option<Vec<_>>>()?, more))
        })
        .unwrap()
    }

    /// A hyperlink on text that wraps is one link, a rectangle a line, one under another; a shape's
    /// action is one, its box; one off the slide is none, and one partly off it is cut to it.
    #[test]
    fn a_slides_links_are_its_text_links_joined_and_its_shapes_actions() {
        use deckcraft_model::{Shape, Xfrm};
        let at = |x, y, w, h| Xfrm { x, y, w, h, ..Default::default() };
        let p = with_shapes(|p| {
            let wraps = linked_text(p, at(36.0, 36.0, 150.0, 100.0), "A link that wraps round", 18.0, Action::LastSlide);
            let mut shape =
                |xfrm, action| Shape { id: ShapeId(p.alloc_id().unwrap()), xfrm: Some(xfrm), click: Some(hyperlink(action)), ..Default::default() };
            vec![
                wraps,
                shape(at(400.0, 100.0, 100.0, 50.0), Action::NextSlide),
                shape(at(2000.0, 0.0, 10.0, 10.0), Action::FirstSlide),
                shape(at(900.0, 500.0, 100.0, 100.0), Action::FirstSlide),
            ]
        });
        let (links, more) = links_answered(p);
        assert_eq!((links.len(), more), (3, 0), "{links:?}");
        let wraps = &links[0];
        assert!(wraps.rects.len() >= 2 && wraps.rects.windows(2).all(|two| two[0][3] <= two[1][1] + 0.5), "{wraps:?}");
        assert_eq!(wraps.target, Target::Place { page: 2, y: 0.0 });
        assert_eq!((links[1].rects.clone(), &links[1].target), (vec![[400.0, 100.0, 500.0, 150.0]], &Target::Place { page: 1, y: 0.0 }));
        assert_eq!(links[2].rects, [[900.0, 500.0, 960.0, 540.0]]);
    }

    /// A slide's links are at most [`MAX_LINKS`], the rest counted, and a link's rectangles at most
    /// [`MAX_LINK_RECTS`].
    #[test]
    fn a_slides_links_and_a_links_rectangles_are_held_to_the_contracts_limits() {
        use deckcraft_model::{Shape, Xfrm};
        let p = with_shapes(|p| {
            let tall =
                linked_text(p, Xfrm { x: 0.0, y: 0.0, w: 30.0, h: 540.0, ..Default::default() }, &"word ".repeat(100), 4.0, Action::FirstSlide);
            let mut shapes = vec![tall];
            for n in 0..MAX_LINKS + 6 {
                let xfrm = Xfrm { x: 100.0 + (n % 80) as f64 * 10.0, y: (n / 80) as f64 * 10.0, w: 5.0, h: 5.0, ..Default::default() };
                shapes.push(Shape {
                    id: ShapeId(p.alloc_id().unwrap()),
                    xfrm: Some(xfrm),
                    click: Some(hyperlink(Action::LastSlide)),
                    ..Default::default()
                });
            }
            shapes
        });
        let (links, more) = links_answered(p);
        assert_eq!((links.len(), more, links[0].rects.len()), (MAX_LINKS, 7, MAX_LINK_RECTS));
    }

    /// Where each action leads: a slide to its page, a hidden one too, and the next, the previous,
    /// the first and the last; one past the ends said. A URI to a web address, whatever its scheme,
    /// a path to a file, percent-decoded, with the place after its `#`; past the contract's limits,
    /// said. The show's own actions, a program and media, said; a custom show's name cut.
    #[test]
    fn each_action_leads_where_it_says_and_the_shows_own_are_said() {
        let mut p = with_shapes(|_| Vec::new());
        Arc::make_mut(&mut p.slides[1]).hidden = true;
        let second = p.slides[1].id;
        let to = |index: usize, action: Action| leads(&p, index, &hyperlink(action));
        let place = |page| (None, Target::Place { page, y: 0.0 });
        let said = |words: &str| (None, Target::Other(words.into()));
        assert_eq!(to(0, Action::Slide { slide: second }), place(1));
        assert_eq!(to(0, Action::Slide { slide: deckcraft_model::SlideId(u32::MAX) }), said("a link to a slide this presentation doesn't have"));
        assert_eq!((to(0, Action::NextSlide), to(2, Action::NextSlide)), (place(1), said("no slide after the last")));
        assert_eq!((to(1, Action::PreviousSlide), to(0, Action::PreviousSlide)), (place(0), said("no slide before the first")));
        assert_eq!((to(1, Action::FirstSlide), to(0, Action::LastSlide)), (place(0), place(2)));
        let web = "mailto:someone@example.com";
        assert_eq!(to(0, Action::Url { url: web.into() }), (Some(web.into()), Target::Web(web.into())));
        let file = |path: &str, fragment: Option<&str>| Target::File { path: path.into(), fragment: fragment.map(String::from), page: None };
        let written = "../a%20talk.pptx#Slide%203";
        assert_eq!(to(0, Action::Url { url: written.into() }), (Some(written.into()), file("../a talk.pptx", Some("Slide 3"))));
        assert_eq!(to(0, Action::Url { url: "x%FF.pptx#".into() }).1, file("x%FF.pptx", None));
        assert_eq!(to(0, Action::Url { url: "a".repeat(MAX_ADDRESS + 1) }), said("a link whose address is too long to follow"));
        assert_eq!(
            to(0, Action::Url { url: format!("a.pptx#{}", "n".repeat(MAX_NAME + 1)) }),
            said("a link to a place whose name is too long to follow")
        );
        assert_eq!(to(0, Action::EndShow), said("a link that ends the slide show, which clv doesn't play"));
        assert_eq!(to(0, Action::LastViewed), said("a link to the last slide seen in the slide show, which clv doesn't play"));
        assert_eq!(to(0, Action::Program { path: "rm".into() }), said("a link that starts a program, which clv doesn't"));
        assert_eq!(to(0, Action::PlayMedia), said("a link that plays a sound or a video, which clv doesn't"));
        let (_, Target::Other(custom)) = to(0, Action::CustomShow { name: "é".repeat(MAX_SHOW_NAME), returns: true }) else { panic!("not said") };
        assert_eq!(custom, format!("a link to the custom show {}, which clv doesn't play", "é".repeat(MAX_SHOW_NAME / 2)));
    }

    /// Links written as [`LINKED`] gives them read back the same, and an answer cut anywhere, or
    /// with a rectangle that isn't a number, is refused.
    #[test]
    fn links_written_read_back_and_an_answer_cut_anywhere_is_refused() {
        let link =
            |rects: Vec<[f32; 4]>, address: Option<&str>, target| super::super::Link { page: 4, rects, address: address.map(String::from), target };
        let links = vec![
            link(vec![[1.0, 2.0, 3.0, 4.0], [1.0, 5.0, 3.0, 6.0]], None, Target::Place { page: 2, y: 0.0 }),
            link(vec![[0.0; 4]], Some("https://example.com/"), Target::Web("https://example.com/".into())),
            link(vec![[0.0; 4]], Some("b.pptx#x"), Target::File { path: "b.pptx".into(), fragment: Some("x".into()), page: None }),
            link(vec![[0.0; 4]], None, Target::Other("said".into())),
        ];
        let mut out = Vec::new();
        put_links(&mut out, &links, 9);
        let read = |bytes: &[u8]| {
            Cursor::whole(bytes, |at| {
                let count = at.u32()? as usize;
                let more = at.u32()? as usize;
                Some(((0..count).map(|_| at.link(4)).collect::<Option<Vec<_>>>()?, more))
            })
        };
        assert_eq!(read(&out), Some((links.clone(), 9)));
        for end in 0..out.len() {
            assert_eq!(read(&out[..end]), None, "cut at {end}");
        }
        let mut out = Vec::new();
        put_links(&mut out, &[link(vec![[f32::NAN, 0.0, 1.0, 1.0]], None, Target::Other("said".into()))], 0);
        assert_eq!(read(&out), None);
    }

    /// A render that panicked is the white image deckcraft gives then, with its count of panics
    /// gone up: a failed page. A white slide drawn without a panic, or a panic counted with an image
    /// that isn't white, is drawn.
    #[test]
    fn a_render_that_panicked_is_told_from_a_white_slide() {
        let (white, inked) = (vec![255; 16], [vec![255; 12], vec![0, 0, 0, 255]].concat());
        assert!(panicked(4, 5, &white));
        assert!(!panicked(5, 5, &white));
        assert!(!panicked(4, 5, &inked));
        assert!(!panicked(5, 5, &inked));
    }

    /// A slide's size in pixels, as deckcraft rounds it, within deckcraft's side and the cap; none
    /// for a scale that isn't one.
    #[test]
    fn a_slides_size_in_pixels_is_held_to_the_caps() {
        assert_eq!(drawn_size(960.0, 540.0, 1.0), Some((960, 540)));
        assert_eq!(drawn_size(960.0, 540.0, 1.0 / 480.0), Some((2, 1)));
        assert_eq!(drawn_size(960.0, 540.0, 1e-9), Some((1, 1)));
        for scale in [0.0, -1.0, f32::NAN, f32::INFINITY, 1e9] {
            assert_eq!(drawn_size(960.0, 540.0, scale), None, "{scale}");
        }
        // 16,000 pixels on a side, but more than MAX_PIXELS in all.
        assert_eq!(drawn_size(960.0, 960.0, 16.0), None);
        assert_eq!(drawn_size(16_000.0, 1.0, 1.0), Some((16_000, 1)));
        assert_eq!(drawn_size(16_001.0, 1.0, 1.0), None);
        assert_eq!(f64::from(deckcraft_render::MAX_SIDE), 16_000.0);
    }

    /// An answer cut anywhere is refused, never a panic.
    #[test]
    fn an_answer_cut_anywhere_is_refused() {
        let mut answer = opened_answer(3);
        answer.truncate(answer.len() - 4);
        put_strings(&mut answer, &["a warning".into(), "é".repeat(MAX_WHY)]);
        let read = |bytes: &[u8]| {
            let mut at = Cursor(bytes);
            (|| Some((at.u32()?, at.f64()?, at.f64()?, at.strings()?)))().filter(|_| at.0.is_empty())
        };
        let whole = read(&answer).unwrap();
        assert_eq!(whole.3, ["a warning".to_string(), "é".repeat(MAX_WHY / 2)]);
        for end in 0..answer.len() {
            assert_eq!(read(&answer[..end]), None, "cut at {end}");
        }
        let mut many = opened_answer(1);
        many.truncate(many.len() - 4);
        many.extend_from_slice(&(MAX_WARNINGS as u32 + 1).to_le_bytes());
        assert_eq!(read(&many), None);
    }

    #[test]
    fn a_package_is_a_zip_with_ppt_files_first_or_named_so() {
        let package = zip_head(&[("[Content_Types].xml", b"<Types/>"), ("_rels/.rels", b"<Relationships/>"), ("ppt/presentation.xml", b"<p/>")]);
        for name in ["talk.pptx", "talk.docx", "talk", "TALK.ZIP"] {
            assert_eq!(Kind::of(name, &package), Some(Kind::Package), "{name}");
        }
        let unnamed = zip_head(&[("[Content_Types].xml", b"<Types/>"), ("_rels/.rels", b"<Relationships/>")]);
        for name in ["talk.pptx", "TALK.PPTM", "show.ppsx", "show.ppsm", "plan.potx", "plan.potm"] {
            assert_eq!(Kind::of(name, &unnamed), Some(Kind::Package), "{name}");
        }
        assert_eq!(Kind::of("talk.zip", &unnamed), None);
        let folders = zip_head(&[("ppt/", b""), ("ppt/assets/", b""), ("notes.txt", b"notes")]);
        assert_eq!((Kind::of("talk.zip", &folders), Kind::of("talk.pptx", &folders)), (None, Some(Kind::Package)), "folders named ppt/ only");
        let mut empty = EMPTY_ZIP.to_vec();
        empty.resize(22, 0);
        assert_eq!((Kind::of("talk.zip", &empty), Kind::of("talk.pptx", &empty)), (None, Some(Kind::Package)), "an empty zip");
    }

    #[test]
    fn a_zip_another_backend_knows_is_not_one_whatever_its_name() {
        let epub = zip_head(&[("mimetype", b"application/epub+zip"), ("META-INF/container.xml", b"<container/>")]);
        let odp = zip_head(&[("mimetype", b"application/vnd.oasis.opendocument.presentation")]);
        let docx = zip_head(&[("[Content_Types].xml", b"<Types/>"), ("word/document.xml", b"<w/>")]);
        let xlsx = zip_head(&[("[Content_Types].xml", b"<Types/>"), ("xl/workbook.xml", b"<x/>")]);
        for zip in [epub, odp, docx, xlsx] {
            assert_eq!(Kind::of("talk.pptx", &zip), None);
        }
    }

    #[test]
    fn a_compound_file_is_a_presentation_only_when_named_so() {
        let mut compound = COMPOUND.to_vec();
        compound.resize(1024, 0);
        for name in ["old.ppt", "OLD.PPS", "old.pot"] {
            assert_eq!(Kind::of(name, &compound), Some(Kind::Binary), "{name}");
        }
        for name in ["locked.pptx", "locked.ppsm"] {
            assert_eq!(Kind::of(name, &compound), Some(Kind::Wrapped), "{name}");
        }
        for name in ["old.doc", "old.xls", "old", "/dev/stdin"] {
            assert_eq!(Kind::of(name, &compound), None, "{name}");
        }
    }
}
