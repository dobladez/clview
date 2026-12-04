# Spec-0020: Show a deck's animation steps and speaker notes

- **Status:** Ready
- **Date:** 2026-12-02
- **Related:**
  - [Spec-0019](0019-show-powerpoint-presentations.md): the presentations backend, which this spec
    builds on. It must be `Done` first.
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
- The number of clicks is the number in Spec-0019's page warning.
- A shape that leaves by an exit animation is gone once its click has come. A shape that an entrance
  animation shows is not there before its click.
- With `on`, the text of a slide is searched on its last step's page only. The other pages of the
  slide have no text to search. `place_slide_with` places every text, whatever the step, so a match
  on an earlier page could tint text that the page does not show.
- A link shows on a page only when its shape is visible there.
- A link to a slide goes to the page of its first step.
- Each page of a hidden slide has the warning `hidden slide`.
- With `off`, Spec-0019's animation warning names the option:
  `3 clicks of animation, --steps-as-pages shows each`. With `on`, there is no such warning.
- On a `.ppt`, `a` says what a setting's key says on a format that doesn't have it.
- A cap bounds the pages that steps can make. Past the cap, each slide that is left gives one page,
  at rest, and the first page has a warning. A measurement sets the cap.

### `show-notes`

- The option is `--show-notes off|beside`, the command is `cycle-show-notes`, and the key is `m`.
  The default is `off`. It applies to every format that the backend opens.
- With `beside`, each page is the slide with a column on its right. The column is half as wide as
  the slide, as tall as the slide, and white. It holds the slide's notes, with the presentation's
  fonts and with the formatting of the notes' own text.
- A slide without notes has an empty column, so that every page keeps one size.
- Notes taller than the column are cut at its bottom, with the page warning `notes cut short`.
- With `beside`, `/` searches the notes too. On each page, they come after the slide's text. With
  `steps-as-pages` on, they are searched on the slide's last step's page only, as its text is.
- Links in the notes get no label.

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
- A turn reads the presentation again only when nothing of the old layout holds it read.

## Out of scope

- Animations played in time: motion, fades, and transitions between slides. A step's page is the
  slide at rest after a click.
- Animations started by a trigger. Sounds and video.
- Steps on a `.ppt`: its reader keeps no animations.
- Notes below the slide, as PowerPoint prints its Notes Page (`deckcraft_pdf::notes_frames`).
  `show-notes` can take another value for it later.
- Links in the notes, and the comments of reviewers.
- Steps or notes in a list's tiles.
- Another backend that declares either setting. The names do not say "slide", so that one can
  (ADR-0033).
- The previous version of a document kept, so that going back to it is instant. It would serve every
  relayout setting: in the [backlog](../backlog.md#the-version-before-a-relayout-kept-for-going-back).
- A prefix for the keys of a format: in the [backlog](../backlog.md#a-prefix-for-a-formats-own-keys).

## Approach

**Evidence:** deckcraft read at Spec-0019's pin, `7c5bbeda349105b332b4174e7177c07a95f97796`, on
2026-12-01. Nothing here was run.

- `Timeline::state(shape, para, step, t)` is the state when `step` main steps have played, and the
  next has played for `t` seconds. At `t <= 0` the next has not started, and at `step >= steps()`
  everything is done. `steps()` counts an automatic first step, and `step_is_auto(0)` says whether
  there is one. So page k is `state(id, para, k + auto, 0.0)`, with `auto` 1 or 0.
- `shape_state` in deckcraft's `ui-egui/src/canvas/preview.rs` maps that state to the renderer's
  `ShapeState`, and the paragraphs of `paragraph_targets` to `ParaState`. clv does not build
  `ui-egui`, so the backend has a mapping of its own.
- `place_slide_with` ignores `RenderOpts::state`. A `PlacedText` has no shape's id, and a
  `PlacedLink` has one.
- No call of the renderer draws a slide's notes. deckcraft's PDF export draws them through krilla,
  and its editor through egui.
- `Presentation` holds its slides, its masters and the bytes of its media behind `Arc`, so a copy of
  it costs little.

**Files:**

- `src/source.rs`: `Source::label`, beside `anchor` and `find`.
- `src/view/pager.rs`: `Nav::place` adds the label. It counts in the widest place too, so that the
  right side of the status line stays put.
- `src/source/deckcraft.rs`, which Spec-0019 makes:
  - The two `Setting`s, both `Effect::Relayout`. `Source::settings`, `Format::settings` and
    `Deferred::settings` leave `steps-as-pages` out for the PowerPoint 97-2003 formats.
  - Spec-0019's worker process (`clv --worker slides`) holds the presentation, so the work below
    happens there. clv asks it for a slide drawn at a step, with or without its notes, and for the
    text and links of a page. The worker never draws for a step or a page that clv did not ask for.
  - A table of pages, each a slide and a step, made when the presentation opens and in the job of a
    relayout. The worker gives the number of clicks of each slide. `open_tile` makes it with both settings off, and `Source::tile` says so.
  - A timeline for each slide, kept in the worker with the presentation read.
  - A render with `RenderOpts::state`, which asks the slide's timeline.
  - A second `Presentation` for the notes, made once from a copy of the first. Its slide size is the
    column's. It has a slide for each slide, white, without its master's shapes, with one text box
    that holds the notes. `render_slide` draws it and `place_slide_with` places its text. The
    backend joins the two images, and moves the rectangles of the notes' text right by the slide's
    width.
  - `anchor` and `find` by slide and step, two halves of 32 bits. At rest, the step is `u32::MAX`,
    which `find` takes as the slide's last step.
  - `relayout`'s job keeps the worker that holds the presentation and its timelines, when the source
    has one. The new layout asks the same worker, so a turn does not read the file again. It keeps no
    pixels.
- `tests/it/deckcraft.rs`: a presentation with clicks, an automatic first step, an exit and a
  trigger. It checks the count of pages, the pixels of each step, the labels, the cap, and the
  links. For notes, it checks the width of a page, an empty column, and notes cut short.
- `tests/it/view_pager.rs`: `a` and `m` on a presentation: the label on the status line, and the
  slide kept across each turn. `/` finds a word of the notes. A slide's word matches on its last
  step only. `f` leaves out a link whose shape is not yet shown. `a` on a `.ppt` says so.
- The docs, at `Done`: usage (the settings of presentations, the keys, the status line),
  architecture (`Source::label`, and what a turn keeps), and CHANGELOG.

**Patterns to follow:**

- `wordcraft.rs`: a relayout's job that owns what it needs, `laid_at` with the values exactly as
  asked, and a place packed into an `Anchor`.
- `epub.rs` for a tile opened apart from the whole file (`open_tile`, `Source::tile`).

**Decided:**

- deckcraft's renderer draws the notes, by way of a presentation made for them. clv lays out no text
  of its own for them.
- What the notes' text does not set comes from the presentation's slide master, not from its notes
  master. A text box on a slide cannot take the notes master's styles.
- The setting "show without animation" of a presentation does not count. It says how a show runs,
  and the reader asked for steps.
- deckcraft runs in Spec-0019's worker process, with its caps, and the steps and the notes are drawn
  there too. The owner decided this on 2026-12-03, from Spec-0019's measurements.
- A turn keeps the worker and the presentation that it holds, and no pixels. Most pages differ after a
  turn, and pixels kept would need a cap.
- `m` for the notes, not `t` or `S`: a capital is the sibling of its lowercase key (`n` and `N`),
  and `T` and `s` already mean other things.
- The options say what they do, so that another format can share them: `--steps-as-pages` and
  `--show-notes`, not `--steps` and `--notes`.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **The look of the notes.** How far they differ from PowerPoint's when they inherit from the
  slide master. Look at them on real presentations.
- 🟡 **The cost of a turn.** Measure the timelines and the table of pages of a large presentation,
  and set the cap on pages from that.
- 🟡 **The worker's requests.** Spec-0019 designs the worker. Check that it can keep a presentation
  across a relayout, and add the requests for a step and for the notes, without a change to its caps.
- 🟡 **The cost of notes.** A page with notes draws two images in the worker. Check that the worker's
  caps hold it on the heaviest slides that Spec-0019 measured.

## Tasks

One checkbox each: a session's work, and a commit that builds and passes on its own.

- [ ] **Noun phrase** — what gets built. *Files:* `src/...`, `tests/it/...`. *Verify:* `cargo test -j 2 ...`, or `Manual: in kitty, press X, see Y`.

## Done

- [ ] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [ ] Tests added, each seen failing without the change: name them.
- [ ] Manual: …
- [ ] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

## Changelog

- 2026-12-02 — Ready (spec-new).
- 2026-12-03 — deckcraft runs in Spec-0019's worker process: the steps, the notes and a turn's
  reuse of the presentation go through it.
