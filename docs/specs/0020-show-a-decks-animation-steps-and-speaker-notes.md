# Spec-0020: Show a deck's animation steps and speaker notes

- **Status:** Done
- **Date:** 2026-12-02
- **Related:**
  - [Spec-0019](0019-show-powerpoint-presentations.md): the presentations backend, which this spec
    builds on. It is `Done`.
  - [ADR-0047](../adr/0047-presentations-drawn-by-deckcraft-in-a-worker-process.md): deckcraft in a
    worker process, and the caps that it is held to.
  - [ADR-0021](../adr/0021-a-backend-declares-its-settings-and-their-options-hold-for-any-file.md)
    and [ADR-0033](../adr/0033-backends-share-a-setting-by-declaring-its-name.md): the settings that
    a backend declares, and how another backend shares one.
  - [ADR-0022](../adr/0022-markdown-and-html-reflow-to-a-width-in-characters-as-a-new-level.md): a
    document laid out again as a new level.
  - The architecture: [Settings](../architecture.md#settings),
    [Relayout](../architecture.md#relayout).
  - The manual: [The status line](../usage.md#the-status-line), [Keys](../usage.md#keys).
  - It delivers none of README's Plans.

## Summary

[Spec-0019](0019-show-powerpoint-presentations.md) shows a presentation as one page for each slide,
at rest. That hides two things that the presentation holds: what each click of a slide's animations
shows, and the speaker notes. This spec adds two settings to the presentations backend. Both lay the
presentation out again.

- `steps-as-pages`, on the key `a`: a slide with N clicks of animation becomes N+1 pages.
- `show-notes`, on the key `m`: each page is the slide, with its speaker notes in a column on the
  right.

The two settings combine. A new method of the contract, `Source::label`, gives a page a name, so
that the status line says `page 12/40 · slide 7, step 2 of 3`. The reader stays on the same slide
when either setting turns.

## Requirements

### `steps-as-pages`

- The option is `--steps-as-pages off|on`, the command is `cycle-steps-as-pages`, and the key is
  `a`. The default is `off`. It applies to the `.pptx` group of formats only.
- With `on`, a slide with N clicks of animation gives N+1 pages. Page k of them, from 0, shows the
  slide after k clicks. Each step that starts by itself up to there has played to its end.
- A slide with no clicks stays one page. Its automatic first step, if it has one, has played.
- An animation started by a trigger is not played.
- **The count of clicks.** With `on`, N is the count of the slide's timeline: its main steps that
  wait for a click. The presentation's setting "show without animation" does not change N.
- A shape that leaves by an exit animation is gone once its click has come. A shape that an entrance
  animation shows is not there before its click. A paragraph that a build shows one at a time
  follows the same rule.
- **What a page searches.** With `on`, each page searches the text that it shows, and only that.
  The same word can match on several pages of a slide, once on each page that shows it. Text that
  is not drawn on a page is not searched there: a shape that is gone or not yet shown, a paragraph
  that a build has not yet shown, and text that is fully transparent.
- **Where a match is.** A match's rectangles are where the page draws the text. Text that an
  animation has moved, scaled or turned is tinted where it is drawn after the move.
- **Links.** A link shows on a page only when the page draws its shape. A hyperlink on text shows
  only when the page draws its paragraph. Its rectangles move with the shape, as a match's do.
- A link to a slide goes to the page of its first step.
- Each page of a hidden slide has the warning `hidden slide`.
- **The warning with `off`.** Spec-0019's animation warning names the option:
  `3 clicks of animation, --steps-as-pages shows each`. Its count stays Spec-0019's: a
  presentation set to show without animation has no such warning. With `on`, there is no such
  warning, except past the cap.
- On a `.ppt`, `a` says what a setting's key says on a format that doesn't have it.
- **The cap.** Steps add at most `MAX_STEP_PAGES` pages beyond one page for each slide, so every
  slide keeps a page. clv gives the extra pages slide by slide, in order. A slide whose clicks don't
  fit in what is left of the cap gives one page, at rest. So does each slide after it, even one
  that would fit.
  - Each slide past the cap has the warning `3 clicks of animation, past the cap on steps`.
  - The first page has the warning `steps shown up to slide 41 of 300`.
  - A measurement sets `MAX_STEP_PAGES` (Open questions).

### `show-notes`

- The option is `--show-notes off|beside`, the command is `cycle-show-notes`, and the key is `m`.
  The default is `off`. It applies to every format that the backend opens, the `.ppt` group too.
- With `beside`, each page is the slide with a column on its right, and a gap between the two, a
  400th of the slide's width, a couple of pixels, clear, so that the terminal's own colour shows, as
  between pages. The
  column is half as wide as the slide, as tall as the slide, and white. It holds the slide's notes,
  with the presentation's fonts and with the formatting of the notes' own text.
- The column has a title at its top right, `PRESENTATION NOTES`: small, gray, in the presentation's
  font, aligned right, on one line, on a white backing four fifths opaque. It takes no room of its
  own: the notes start at the column's top, and the title is laid over them, theirs showing faintly
  under its backing. It is on every page with the column, a slide without notes too, and it is never
  searched and has no link.
- A slide without notes has an empty column, but for its title, so that every page keeps one size.
- Notes taller than the column are cut at its bottom, with the page warning `notes cut short`.
- With `beside`, `/` searches the notes too. On each page, they come after the slide's text. With
  `steps-as-pages` on, each page of the slide shows the notes, so each page searches them.
- Links in the notes get no label.
- **A page past the limits.** clv checks the size of the whole page, the slide and its column,
  against the limits of a slide drawn by itself: the most pixels, and the longest side. A page past
  them fails as a slide too large fails today, with the error
  `the page is too large to draw at this size`.
- **Notes that fail.** clv draws the slide and its notes in two requests to the worker. When the
  notes fail (deckcraft refuses them, panics, or the worker dies on them), the page is the slide
  with an empty column. It has the warning `notes not shown: <why>`. A search of that page says that
  its notes were not searched, as a search does for a slide that it can't read.

### Both

- `Source::label(page)` gives the name of a page, `None` by default. The status line writes it after
  the page: `page 12/40 · slide 7, step 2 of 3`. Steps count from 1, and N+1 of them make a slide.
- The backend gives a label only with `steps-as-pages` on. A slide that is one page has the label
  `slide 7`.
- With more than one page on screen, the status line has no label.
- The label goes through `printable`, and it never takes more than 40 characters.
- `--pages`, a number typed before `g`, and the count of pages go by the pages as shown, not by
  slides. With `--pages`, the keys of both settings change nothing and say why, as for every
  relayout setting. The options still hold.
- The reader stays on the same slide when either setting turns:
  - `steps-as-pages` turned on lands on the slide's last step.
  - `steps-as-pages` turned off lands on the slide.
  - `show-notes` keeps the page, and the place on it.
- In a list, a tile is the first slide at rest, without notes, whatever the settings. A presentation
  gone into from a list is laid out at the settings.
- The config and the autosave file set both, as they set every setting.
- **A turn reads the file again only when the worker lost the presentation.** A turn keeps the
  presentation's identity: its key, what the worker said when it read it, and the moment that its
  date fields show. While the worker holds that key, a turn reads nothing again. When the worker
  holds another presentation, or was killed once idle, the worker gets the presentation again by
  Spec-0019's path: its bytes read again, and refused if they changed since it was opened.

## Out of scope

- Animations played in time: motion, fades, and transitions between slides. A step's page is the
  slide at rest after a click.
- Animations started by a trigger. Sounds and video.
- Steps on a `.ppt`: its reader keeps no animations.
- Notes below the slide, as PowerPoint prints its Notes Page (`deckcraft_pdf::notes_frames`).
  `show-notes` can take another value for it later.
- Links in the notes, and the comments of reviewers.
- Steps or notes in a list's tiles.
- A count of clicks with `off` for a presentation set to show without animation. Spec-0019's
  warning follows how the show runs, and this spec keeps it.
- A page drawn smaller to fit the limits with its notes. A page past them fails, as a slide does.
- Another backend that declares either setting. The names do not say "slide", so that one can
  (ADR-0033).
- The previous version of a document kept, so that going back to it is instant. It would serve every
  relayout setting: in the [backlog](../backlog.md#the-version-before-a-relayout-kept-for-going-back).
- A prefix for the keys of a format: in the [backlog](../backlog.md#a-prefix-for-a-formats-own-keys).

## Approach

**Evidence:** deckcraft read at Spec-0019's pin, `7c5bbeda349105b332b4174e7177c07a95f97796`, on
2026-12-01, and again on 2026-12-04 for the placement of text and the renderer's states. clv's code
read on 2026-12-04, after Spec-0019. Nothing here was run.

**What deckcraft gives:**

- `Timeline::state(shape, para, step, t)` is the state when `step` main steps have played, and the
  next has played for `t` seconds. At `t <= 0` the next has not started, and at `step >= steps()`
  everything is done. `step_is_auto(i)` says whether step `i` starts by itself.
- So page k of a slide is `state(id, para, s, 0.0)`, where `s` is the index of the (k+1)th step
  that waits for a click. The last page has `s = steps()`. Each automatic step before `s` has
  played, an automatic first step too.
- `shape_state` in deckcraft's `ui-egui/src/canvas/preview.rs` maps that state to the renderer's
  `ShapeState`, and the paragraphs of `paragraph_targets` to `ParaState`. clv does not build
  `ui-egui`, so the backend has a mapping of its own.
- The renderer (`render/src/renderer.rs`, `shape_at`) asks `RenderOpts::state` for every shape of
  the slide's own that it draws. It draws the master's and the layout's shapes without states
  (`backdrop`, `RenderOpts { state: None, .. }`), since their ids may be the slide's shapes'. It
  draws nothing of a shape that is not
  visible or whose opacity is at most 0.001, the shapes of a group included. It moves a shape by its
  state's offset, and scales and turns it around its centre. At the pin, a group's state does not
  move the shapes in it.
- `place_slide_with` ignores `RenderOpts::state`. It walks the master's shapes, the layout's and the
  slide's, in that order, depth first. It leaves out a hidden shape, one past 32 groups deep, one
  without a finite place, an empty text, a chart and ink. A table gives a `PlacedText` for each cell
  with text.
- A `PlacedText` has no shape's id. A `PlacedLink` has one, `shape`, for a hyperlink on text too.
  clv builds the labels of text hyperlinks from `PlacedText`'s paragraphs (`links_of`), so a text's
  shape must come from elsewhere.
- No call of the renderer draws a slide's notes. deckcraft's PDF export draws them through krilla,
  and its editor through egui.
- The `.ppt` reader keeps each slide's notes (`ppt/src/convert.rs`, by the slide that its
  `NotesAtom` names), so `show-notes` serves the 97-2003 formats too.
- `Presentation` holds its slides, its masters and the bytes of its media behind `Arc`, so a copy of
  it costs little.

**What clv has (after Spec-0019):**

- The worker holds one presentation (`Held`). The service knows which by its key (`State::held`)
  and kills the worker 10 s after its last answer (`IDLE`).
- `Service::ask` gives the worker the presentation again when it holds another or none. It reads the
  bytes through `Kept::bytes`, and `Deck::bytes` refuses them when their length and hash changed
  (`CHANGED`). `Service::read` refuses an answer that differs from the first `Summary`.
- `clicks` counts 0 when `show.without_animation` is set. `slide_warnings` writes the warning from
  it.
- `drawn_size` checks a slide's pixels against `MAX_PIXELS` and deckcraft's `MAX_SIDE`. The worker
  checks it in `drawn`, and the viewer in `Deck::slide`, each for one slide.

**Files:**

- `src/source.rs`: `Source::label`, beside `anchor` and `find`.
- `src/view/pager.rs`: `Nav::place` adds the label. It counts in the widest place too, so that the
  right side of the status line stays put.
- `src/source/deckcraft.rs`:
  - The two `Setting`s, both `Effect::Relayout`. `Source::settings`, `Format::settings` and
    `Deferred::settings` leave `steps-as-pages` out for the PowerPoint 97-2003 formats.
  - **The steps.** A new request, `STEPS`, answers the count of clicks of each slide, from its
    timeline, `show.without_animation` ignored. The viewer asks it once, when steps are first
    wanted, and keeps the answer with the `Deck`. `clicks` stays as it is, for the warning with
    `off`.
  - **The table of pages**, each a slide and a step, made from that answer and the cap. It is made
    when the presentation opens and in the job of a relayout. `open_tile` makes it with both
    settings off, and `Source::tile` says so.
  - **A slide at a step.** `DRAW` takes a step. The worker renders with `RenderOpts::state`, which
    asks the slide's timeline. The worker keeps one timeline, the last slide's, beside `Held::placed`.
  - **A slide's text at a step.** `TEXT`, `RECTS` and `LINKS` take a step, and `Laid` is kept by
    slide and step. The worker pairs each `PlacedText` with its shape by its own walk, in
    `place_slide_with`'s order and with its conditions. It checks the pairing: as many texts, and
    each with as many paragraphs as its shape's text. Then it leaves out of the text, the
    rectangles and the links what the renderer would not draw at that step. It moves the rest by the
    shape's state, as `shape_at` does. A `PlacedLink` of a shape's action has its shape already.
    When the pairing fails on a slide, the slide's pages at a step answer no text and no links, and
    say why. The page at rest is the same as today.
  - **The notes.** A new request, `NOTES`, draws a slide's notes as the column. The worker makes a
    second `Presentation` for the notes, once, from a copy of the first. Its slide size is the
    column's. It has a slide for each slide, white, without its master's shapes, with one text box
    that holds the notes. `render_slide` draws it and `place_slide_with` places its text. The viewer
    joins the two images. The column's width in pixels is its own rounding of half the slide's
    width, and the page's size is the sum. Both sides check that sum against `MAX_PIXELS` and
    `MAX_SIDE` before they draw. The rectangles of the notes' text move right by the slide's width.
  - `anchor` and `find` by slide and step, two halves of 32 bits. At rest, the step is `u32::MAX`,
    which `find` takes as the slide's last step.
  - **A turn.** `relayout`'s job keeps the `Deck` in its `Arc`: its key, its `Summary`, its `now`,
    its count of kills, and its steps once asked. It never calls `Deck::read`. It asks the worker
    only for the steps, if it has none yet. It keeps no pixels.
- `tests/data/old-talk.pps`, copied by the test as `noted-talk.ppt`: deckcraft's record builders
  put their `notes()` record in it already, so it holds notes. `tests/data/README.md` says so.
- `tests/it/deckcraft.rs`: presentations written with deckcraft's own exporter, with clicks, an
  automatic first step, an exit of a whole shape, a build by paragraph, a motion path, and a
  trigger. The tests are listed in Tasks.
- `tests/it/deckcraft.rs` too: `a` and `m` on a presentation, on a pseudo-terminal, through
  `view_pager.rs`'s `Session`, as Spec-0019's are, since no other test names deckcraft. The tests
  are listed in Tasks.
- The docs, at `Done`: usage (the settings of presentations, the keys, the status line),
  architecture (`Source::label`, the requests of the worker, and what a turn keeps), and CHANGELOG.

**Patterns to follow:**

- `wordcraft.rs`: a relayout's job that owns what it needs, `laid_at` with the values exactly as
  asked, and a place packed into an `Anchor`.
- `epub.rs` for a tile opened apart from the whole file (`open_tile`, `Source::tile`).
- `deckcraft.rs`'s own `Service::ask` and `Deck::slide`, for a new request and the check of its
  answer.

**Decided:**

- deckcraft's renderer draws the notes, by way of a presentation made for them. clv lays out no text
  of its own for them.
- What the notes' text does not set comes from the presentation's slide master, not from its notes
  master. A text box on a slide cannot take the notes master's styles.
- With `steps-as-pages` on, the setting "show without animation" does not count. It says how a show
  runs, and the reader asked for steps. With `off`, the warning keeps Spec-0019's count, so such a
  presentation says nothing of its clicks. The owner decided this on 2026-12-04.
- Each page searches what it draws, so a word matches once on each page that shows it. The owner
  decided this on 2026-12-04, over a match on the last step alone.
- The worker pairs a text with its shape by a walk of its own, not by a change to deckcraft.
  deckcraft is a third party's, and the pin is measured. The pairing is checked on each slide, and a
  test checks it at the pin.
- The cap keeps one page for each slide, and gives steps to whole slides only, in order. A slide's
  steps cut partway would give labels that lie.
- A slide and its notes are two requests, so notes that fail cost the column and not the slide.
- deckcraft runs in Spec-0019's worker process, with its caps, and the steps and the notes are drawn
  there too. The owner decided this on 2026-12-03, from Spec-0019's measurements.
- A turn keeps the `Deck`, and no pixels. Most pages differ after a turn, and pixels kept would need
  a cap. The worker keeps nothing for a turn: it can serve other presentations, or be killed once
  idle, and Spec-0019's path gives it the presentation again.
- `m` for the notes, not `t` or `S`: a capital is the sibling of its lowercase key (`n` and `N`),
  and `T` and `s` already mean other things.
- The options say what they do, so that another format can share them: `--steps-as-pages` and
  `--show-notes`, not `--steps` and `--notes`.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **The look of the notes.** How far they differ from PowerPoint's when they inherit from the
  slide master. Look at them on real presentations.
- 🟡 **The cost of the steps.** Measure the answer to `STEPS` on a large presentation, through the
  release binary and the worker's caps. Set `MAX_STEP_PAGES` from that, and record it in
  `docs/adr/0047-measure/`'s notes.
- 🟡 **The cost of notes.** A page with notes draws two images in the worker. Check that the worker's
  caps hold each on the heaviest slides that Spec-0019 measured.
- 🟡 **The pairing at a new pin.** The walk copies `place_slide_with`'s order. When deckcraft's pin
  moves, `the_texts_of_a_slide_are_paired_with_their_shapes` says whether it still holds.

## Tasks

One checkbox each: a session's work, and a commit that builds and passes on its own.

- [x] **`Source::label` and the status line** — the method, `None` by default, written after the
  page, through `printable`, cut to 40 characters, none with more than one page on screen. No
  backend gives one yet. *Files:* `src/source.rs`, `src/view/pager.rs`. *Verify:* `cargo test -j 2
  --bin clv label`: unit tests of `Nav::place` with a fake source's labels (a label, a long one, two
  pages on screen, the widest place).
- [x] **Steps as pages** — `STEPS`, the table of pages and the cap, `DRAW` at a step, the label,
  `anchor` and `find`, the warnings, and the setting on `a`, PPTX only. The text and links of a step
  wait for the next task: until then, a page at a step searches nothing and has no links.
  *Files:* `src/source/deckcraft.rs`, `tests/it/deckcraft.rs`, `tests/it/view_pager.rs`.
  *Verify:* `cargo test -j 2 --test it deckcraft::steps`: the count of pages, the pixels of each step
  (an entrance, an exit, a build by paragraph, a motion path), an automatic first step, a trigger
  not played, a presentation set to show without animation (pages with `on`, no warning with `off`),
  the warning with `off`, and the cap (a slide that doesn't fit, one after it that would, both
  warnings). `cargo test -j 2 --test it deckcraft::pager_steps`: `a` and the label, the slide kept across
  each turn, `a` on a `.ppt`, and a turn after the worker was killed once idle (`ps`).
- [x] **What a step shows, searched and linked** — the pairing of texts with shapes, the text,
  rectangles and links of a page at a step, and a link to a slide to its first step. *Files:*
  `src/source/deckcraft.rs`, `tests/it/deckcraft.rs`, `tests/it/view_pager.rs`. *Verify:* `cargo
  test -j 2 --bin clv the_texts_of_a_slide_are_paired_with_their_shapes` (a master's text, a group,
  a table, a hidden shape, an empty text). `cargo test -j 2 --test it deckcraft::pager_steps_search`: a
  word matches on each page that shows it, not on a page before its entrance or after its exit, not
  in a paragraph not yet built, and a moved word is tinted where it is drawn. `cargo test -j 2 --test
  it deckcraft::pager_steps_links`: `f` leaves out a link whose shape is not drawn.
- [x] **Notes beside the slide** — `NOTES`, the notes' presentation, the column joined, the limits
  of the whole page, a failure of the notes, the search of the notes, and the setting on `m`.
  *Files:* `src/source/deckcraft.rs`, `tests/data/README.md`, `tests/it/deckcraft.rs`.
  *Verify:* `cargo test -j 2 --test it deckcraft::notes`: the width of a page, an empty column,
  notes cut short, and `noted-talk.ppt`'s notes drawn. `cargo test -j 2 --bin clv notes_`: a page
  past `MAX_PIXELS` with notes but not without, and notes that the worker dies on (the slide drawn,
  the warning), with fake workers, since a print can't choose its scale. `cargo test -j 2 --test it deckcraft::pager_notes`: `m`
  keeps the page, `/` finds a word of the notes after the slide's words, and with `a` on, on each
  page of the slide.

## Done

- [x] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [x] Tests added, each seen failing without the change: the `deckcraft::steps`, `deckcraft::notes`,
  `deckcraft::pager_steps`, `deckcraft::pager_steps_search`, `deckcraft::pager_steps_links` and
  `deckcraft::pager_notes` tests, and `the_texts_of_a_slide_are_paired_with_their_shapes`.
- [x] The settings combined: `cargo test -j 2 --test it deckcraft::pager_steps_and_notes` turns `a`, then
  `m`, then `a` again on a slide with 2 clicks and notes. It sees the page's width with the column,
  the label `slide 1, step 3 of 3`, then `slide 1`, and the same slide each time.
- [x] A `.ppt`'s notes: `cargo test -j 2 --test it deckcraft::notes_ppt` shows
  `noted-talk.ppt` (a copy of `tests/data/old-talk.pps`) with `--show-notes beside`, and finds a
  word of its notes with `/`.
  With `a`, it says that the format doesn't have the setting.
- [x] The cap: `cargo test -j 2 --test it deckcraft::steps_cap` opens a presentation whose clicks pass
  `MAX_STEP_PAGES` at its third slide. Slides 1 and 2 give their steps, and every slide after them
  gives one page with the warning. The first page says `steps shown up to slide 2 of N`.
- [x] Manual: in kitty, open a real presentation with builds and notes, press `a`, then `n` through
  a slide: each click's text appears as PowerPoint shows it. Press `m`: the notes are in the right
  column. Press `/` and a word of a bullet that leaves: it is tinted on the pages that show it only.
- [x] Manual: in kitty, open a real `.ppt` with notes, press `m`: its notes are in the column.
- [x] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

## Changelog

- 2026-12-02 — Ready (spec-new).
- 2026-12-03 — deckcraft runs in Spec-0019's worker process: the steps, the notes and a turn's
  reuse of the presentation go through it.
- 2026-12-04 — Review fixes: the count of clicks with `on` and `off`, each page searching and
  linking what it draws, a turn keeping the `Deck` and not the worker, the cap's fallback, the
  limits and failures of notes, and Tasks and Done made concrete. Dropped: "searched on the last
  step's page only", which could tint text that an exit had removed (spec-update).
- 2026-12-04 — Implementing ([notes](0020-show-a-decks-animation-steps-and-speaker-notes-impl-20261204_1910.md)).
- 2026-12-04 — The pager's tests on a presentation are in `tests/it/deckcraft.rs`, as Spec-0019's
  are, so the test filters are `deckcraft::…` (implementation).
- 2026-12-04 — `old-talk.pps` holds notes already, from the same builders, so the `.ppt` test copies
  it as `noted-talk.ppt` and no file is added. The limits of a page with notes and notes that the
  worker dies on are unit tests with fake workers (implementation).
- 2026-12-04 — Approach corrected: the renderer asks no state of the master's and the layout's
  shapes, only of the slide's own; it said it asked every shape's (Codex review, implementation).
- 2026-12-07 — A clear gap between a slide and its notes' column, a 48th of the slide's width: the
  owner asked for it, so that the two read as apart.
- 2026-12-07 — A title at the top of the notes' column, `Presentation notes`, small and gray,
  aligned right: the owner asked for it, so that an empty column reads as no notes.
- 2026-12-07 — The gap narrowed to a 400th of the slide's width, a couple of pixels: the owner
  found a 48th too wide.
- 2026-12-08 — The notes' title laid over the notes, on a white backing four fifths opaque, in
  capitals: the owner asked for it, so that the notes keep the column's top.
- 2026-12-08 — Done.
