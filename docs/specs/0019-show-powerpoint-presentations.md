# Spec-0019: Show PowerPoint presentations, a slide a page

- **Status:** Implementing
- **Date:** 2026-11-30
- **Related:**
  - [ADR-0005](../adr/0005-word-documents-through-wordcrafts-readers-layout-and-renderer.md):
    wordcraft's readers and renderer, the pattern that this spec follows.
  - [ADR-0006](../adr/0006-spreadsheets-printed-by-gridcraft-to-a-pdf-the-pdf-backend-shows.md):
    gridcraft, a git dependency pinned the same way.
  - [ADR-0008](../adr/0008-no-vectorcraft-backend-for-its-own-format-alone.md): a backend weighed
    by what it adds to the binary.
  - [ADR-0019](../adr/0019-a-list-opens-its-files-when-their-tiles-are-wanted.md): a file opened
    when its tile is wanted.
  - [ADR-0028](../adr/0028-matches-tinted-into-the-pages-pixels.md): a match tinted into the
    page's pixels.
  - [ADR-0038](../adr/0038-an-epub-as-one-document-its-package-read-by-rbook-in-a-worker.md): a
    library in a worker process with caps, one way that this spec can go.
  - [ADR-0039](../adr/0039-a-backend-sure-of-a-file-wins-over-one-that-finds-a-mark-in-it.md):
    which backend opens a file.
  - The manual: [Spreadsheets](../usage.md#spreadsheets),
    [Searching a document's text](../usage.md#searching-a-documents-text),
    [Following links](../usage.md#following-links), [Limits](../usage.md#limits).
  - The architecture: [Backends](../architecture.md#backends),
    [How each opens](../architecture.md#how-each-opens-and-what-it-keeps),
    [Searching a file's text](../architecture.md#searching-a-files-text-searchrs-pagerrs),
    [Following a file's links](../architecture.md#following-a-files-links-hintsrs-linkrs-pagerrs).
  - It delivers none of README's Plans.

## Summary

PowerPoint presentations are as common as Word documents and workbooks. Today clv shows a `.pptx`
as the folder of a zip, and it refuses a `.ppt`. This spec adds a backend that shows a presentation
as pages, one page for each slide. The backend reads a presentation with the readers of
[deckcraft](https://github.com/storytold/deckcraft), and it draws each slide to pixels with
deckcraft's renderer. deckcraft is a git dependency pinned to one commit, as wordcraft and
gridcraft are. A slide shows as PowerPoint's editor shows it, with no animation run. The reader
can search the text of a presentation with `/` and follow its links with `f`.

## Requirements

### The formats

- PowerPoint presentations: `.pptx`, `.pptm`, `.ppsx` and `.ppsm`, and the templates `.potx` and
  `.potm`. deckcraft reads them with `deckcraft-pptx`.
- PowerPoint 97-2003 presentations: `.ppt`, `.pps` and `.pot`. deckcraft reads them with
  `deckcraft-ppt`. This reader keeps text, shapes, pictures and hidden slides. It reads no
  hyperlinks, no actions, no animations, and no tables or charts of their own kind. So the
  requirements below on links and animations apply to the first group only.

### Which files the backend opens

The backend is asked before the Word backend, so that it sees a presentation before the Word and
spreadsheet backends claim it by a name ([Backends](../architecture.md#backends)).

- A zip with a file in `ppt/` among the names that its first 1024 bytes hold is a presentation,
  whatever its name.
- A zip with the name of a presentation is a presentation, but not when its first file is a
  `mimetype` file, or when the names in its first 1024 bytes include `word/` or `xl/`. An epub, an
  OpenDocument file, or a Word or Excel package with a wrong name then goes to its own backend.
- A compound file (`D0 CF 11 E0 A1 B1 1A E1`) with the name of a PowerPoint 97-2003 presentation
  is one. A compound file without such a name is not, since Word documents and workbooks are
  compound files too. Thus a `.ppt` through a pipe, which has no name, does not open.
- A compound file with the name of a `.pptx` and its group:
  - If `deckcraft_pptx::is_encrypted` says it is an encrypted package, clv says that the
    presentation is protected with a password. deckcraft cannot decrypt it.
  - Otherwise, clv says that it is not a presentation.
- A presentation that deckcraft refuses (a zip without `ppt/presentation.xml`, broken XML) costs
  that file alone. clv gives deckcraft's reason.
- A presentation with no slides does not open: clv says that it has no slides.
- The tests cover names in upper case, the macro-enabled names with their own content types, a
  presentation with a Word name, a Word document with a presentation name, an epub with a
  presentation name, and a zip whose first file is a stored PDF.

### Pages

- clv shows one page for each slide, in the order of the presentation, at the size of the slide in
  points.
- clv draws each slide at rest, as the editor shows it: every shape in place, no animation run, no
  placeholder prompts or dashed outlines (`RenderOpts { edit: false, ..Default::default() }`).
  Date fields show the date of the day.
- A hidden slide keeps its place, with the page warning `hidden slide`.
- A slide with animations that the reader starts by clicks has a page warning that says how many
  clicks it has: `3 clicks of animation`. The count is the number of steps of the main sequence that
  wait for a click. A first step that starts by itself is not a click, and an animation started by
  a trigger is not one. A slide whose animations all start by themselves has no warning.
- deckcraft's warnings on reading the file come with the warnings of the first page:
  `import_report` for the first group of formats, `import_checked` for the second. They include
  slides that deckcraft could not find and content that it cut at its limits. When `--pages` leaves
  out the first page, clv does not show them, as for a spreadsheet.
- clv shows the warnings only through `printable`, as it shows every page's warnings.
- On a panic, `render_slide` gives an opaque white image the size of the slide, and adds one to
  `deckcraft_render::panics_caught()`. The backend reads that counter before and after each render.
  When the counter went up and every pixel of the image is white, the backend gives a failed page,
  not a white slide: `deckcraft could not draw this slide`. A white slide that is drawn while
  another slide panics is the one case that this reads wrongly. Then clv shows a failed page where
  a white page was correct.

### Search

- `/` searches the text that each slide shows: the text of each shape, the cells of a table, the
  text in groups, and the text that the slide's layout and master put on it (a footer, a slide
  number). The text of hidden slides is searched too.
- The text of a chart is not searched: `place_slide_with` does not place charts.
- A chunk is one paragraph that `place_slide_with` places, in the order of the slides, then in the
  order of placement. `chunks_on(page)` is a range of chunks that does not break.
- Positions in a text body are characters (Unicode scalar values), as `TextLayout` counts them.
- The rectangles of a match come from `TextLayout::selection_rects`, moved onto the slide by the
  `PlacedText`'s transform. clv takes the bounds of each, square to the page, and clips them to the
  slide.
- The search places the text with the same `RenderOpts` as the render, so a date field says the
  same date in both.
- clv tints a match into the slide's pixels, as on the page of a PDF or a document
  ([Searching a document's text](../usage.md#searching-a-documents-text)).
- The tests search text that wraps, text that turns, text in a group, and text in a table.

### Links

These apply to the first group of formats alone.

- `f` labels the links of a slide: a hyperlink on text, and the action of a shape.
- `place_slide_with` gives a box for each line of a hyperlink that wraps. clv joins the boxes of one
  hyperlink into one `Link`, with a rectangle for each line, and keeps the limits of the `Links`
  contract (`MAX_LINKS`, `MAX_LINK_RECTS`).
- Where each link goes:
  - A web address goes as the web address of a PDF goes. `F` copies it.
  - A path to a file goes as the path in a document goes (`Target::File`).
  - A link to a slide goes to the page of that slide. `backspace` comes back.
  - The next, the previous, the first and the last slide go to that page. A hidden slide counts,
    since it has a page. A link past the first or the last slide says that there is no slide there.
  - The end of the show, the last slide seen, a custom show and a program are named on the status
    line, as an Org document's `elisp:` link is.
- deckcraft drops the macro actions and the links to slides that do not exist when it reads the file.
  clv names only the actions that deckcraft keeps.
- clv never plays a sound, not even a sound on a link that it follows.

### Everywhere a file goes

- A presentation shows by itself, through a pipe, in a zip or a tar, and as text cells, through
  the paths that every page takes for printing and for the pager.
- In a list, the backend defers a presentation (`Backend::deferred`). Its tile is its first slide,
  through the same source as when it is opened by itself, even when that slide is hidden. A
  presentation that fails keeps its tile, as ADR-0019 says.

### What a presentation can cost

- clv reads at most a cap of bytes from a presentation, through `Input::at_most`, before it holds
  the file in memory. Thus a pipe and the file of an archive are bounded too. A measurement sets
  the cap.
- A hostile presentation costs that presentation, never the viewer. `catch_unwind` alone cannot
  stop too much CPU time, a heap that grows too far, or a stack that overflows. So before the
  backend is built on, an ADR measures each part of the work on hostile files: the read, the
  decode of pictures, the render, the placement of text and links, and the count of animations.
  The hostile files include a zip bomb, 10,000 slides, groups nested deep, a picture that decodes
  very large, and broken XML. The ADR decides from the measurements:
  - In-process: the work stays in clv, with `catch_unwind` around each part, as in the Word
    backend, and with the limits that the measurements set.
  - In a worker process with caps on its CPU time and its heap, as the epub backend reads
    ([ADR-0038](../adr/0038-an-epub-as-one-document-its-package-read-by-rbook-in-a-worker.md)), for
    each part whose cost cannot be bounded before it is spent.
- The ADR also measures what the backend adds to the release binary: the default build with and
  without the `slides` feature, as ADR-0008 did for vectorcraft.

### The pin

- Every deckcraft crate comes from one `rev` of `storytold/deckcraft`.
- deckcraft builds its own fork of `epaint_default_fonts`. clv builds `epaint_default_fonts`
  0.37.0 from crates.io instead. The fork holds the same font files, and its code differs only for
  wasm.
- `tests/it/deckcraft.rs` checks the graph that clv resolves, as `tests/it/wordcraft.rs` does:
  - every deckcraft crate at the same `rev`;
  - `epaint_default_fonts` from crates.io at 0.37.0;
  - no other crate that deckcraft patches;
  - no other file that names deckcraft.

## Out of scope

- The steps of a slide's animations as pages, and the speaker notes beside each slide. A later
  spec can add them, with a label for a page such as "slide 7, step 2 of 3".
- Transitions, animations that start by time or by a trigger, video and audio played. A video
  shows what deckcraft draws for it at rest.
- A presentation protected with a password opened.
- Dark paper (`D`): a slide has colors of its own.
- The text of a chart searched.
- Keynote, OpenDocument presentations (`.odp`), and other formats that deckcraft does not read at
  the pin.
- deckcraft's own `.deckcraft` format: only its app makes these files (the reason of ADR-0008).
- A `.ppt` through a pipe.
- A prefix for the keys of a format: in the [backlog](../backlog.md#a-prefix-for-a-formats-own-keys).

## Approach

**Evidence so far:** a probe on 2026-11-30, with deckcraft at
`7c5bbeda349105b332b4174e7177c07a95f97796` and craft-libs at
`82ae5969349f2f70175011e01983eea32e4ae905`, on an Apple M3 Max. It built `deckcraft-pptx`,
`deckcraft-ppt` and `deckcraft-render` in release in 1 min 13 s, without egui, winit or krilla. It
read five real presentations (three `.pptx` of 4 to 12 MB and 27 to 53 slides, and two `.ppt`)
in 2 to 40 ms, and it drew the first three slides of each at 1440 × 810 in 1 to 130 ms. The probe
did not try search or links. The probe's binary was 11.9 MB by itself, which is not what the
backend adds to clv's.

**Files:**

- `Cargo.toml`: `deckcraft-pptx`, `deckcraft-ppt`, `deckcraft-render`, `deckcraft-anim`,
  `deckcraft-model` and `deckcraft-text`, from the same `rev`, each with a comment that says what
  it is for. A `slides` feature, on by default.
- `src/source/deckcraft.rs` (new): the backend.
  - `Kind::of(path, head)`, as `gridcraft.rs` reads the kind of a workbook, with `head.rs`'s
    `Names`, `ZIP`, `COMPOUND` and `mimetype`.
  - `deferred`; `catch_unwind` around each call into deckcraft, or the worker, as the ADR decides.
  - The page warnings, and the failed page after a panic.
  - `Texts` and `Links` from `deckcraft_render::place_slide_with`. It gives each text body as a
    `PlacedText` (a `TextLayout` and its transform onto the slide), and each link as a
    `PlacedLink` (its box on the slide and its `Hyperlink`).
- `src/source.rs`: the backend's line in `BACKENDS`, before the Word backend, and the `slides`
  feature in the `cfg` of the modules that it uses (`head`, and `worker` if the ADR picks a
  worker, with its line in `WORKERS`).
- `tests/it/deckcraft.rs` (new), and its line in `tests/it/main.rs`: presentations through the
  viewer, the pin, and the files that name deckcraft. It writes its presentations with
  `deckcraft_pptx::export`, from a dev-dependency. It gives `tests/it/view_pager.rs` the
  presentations that it needs, so that only this file names deckcraft among the tests.
- `tests/it/view_pager.rs`: `/` and `f` on a presentation, on a pseudo-terminal.
- `tests/data/`: one `.ppt`, and its line in the folder's README.
- The docs, at `Done`: usage (a Presentations section, and its row in the table of formats),
  architecture (its row in the table of backends, with the new order, and its item in "How each
  opens"), `CONTRIBUTING.md` (the pin, the rule "A backend's library is its own", the Tests),
  README, CHANGELOG, and the ADR.

**Patterns to follow:**

- Open the presentation to count its slides and to keep their sizes, then let it go. The pool reads
  it again on its first render. One lazy read is shared by the render, the search and the links,
  and is kept while one of them lives. `wordcraft.rs` does this for a document's layout (ADR-0005),
  so an idle list holds no presentation.
- Keep the bytes as the Word backend keeps them: where they are on disk, or in memory for a pipe or
  an archive's file, within the cap.
- Draw on `source/threads.rs`, as the image and SVG backends do.
- Give `Texts` and `Links` as `wordcraft.rs` gives them, and a web address and a place as
  `pdfcraft.rs` gives them.
- Write the test of the pin as `tests/it/wordcraft.rs` writes it.

**Decided:**

- A slide goes to pixels through `deckcraft-render`, not through deckcraft's PDF export. The PDF
  export brings `craft-pdf` and deckcraft's patch of krilla.
- The ADR's measurements come first. They set the cap, the limits, and where the work runs.
- A failed render is read from the counter and an image that is all white, in-process. A
  fallible render in deckcraft (a `try_render_slide`) would be better. That is for deckcraft to
  add, and the backend can move to it at a later pin.
- LibreOffice makes the `.ppt` fixture once (`soffice --headless --convert-to ppt`), from a
  `.pptx` that a test writes. deckcraft writes no `.ppt`. The folder's README says how. Only a new
  fixture needs LibreOffice.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **The cost to the binary.** If the backend adds about as much as vectorcraft did (16 MB), ask
  the owner before going on. PowerPoint is a common format and vectorcraft's was not, but the cost
  still needs a yes.
- 🟡 **A worker changes the Approach.** If the ADR picks a worker process, update this spec
  (`/spec-update`) before more is built on it.
- 🟡 **The words of the warnings.** `hidden slide` and `3 clicks of animation` are drafts.

## Tasks

One checkbox each: a session's work, and a commit that builds and passes on its own.

- [ ] **Measure deckcraft, and its ADR** — `docs/adr/0047-measure/`, a crate of its own with
  deckcraft at the pin. It writes hostile presentations (a zip bomb, 10,000 slides, groups nested
  deep, a picture that decodes very large, broken XML). It reads, renders, places and counts the
  animations of those and of real ones, and it times each part and counts its heap. What the
  backend adds to the release binary comes from a build with a backend that links deckcraft's
  readers, renderer and placement, against one without. ADR-0047 sets the cap on a file's bytes,
  the limits, and where each part runs. Stop and ask if the binary grows by about 16 MB, or if a
  worker is picked. *Files:* `docs/adr/0047-*.md`, `docs/adr/0047-measure/`, `docs/adr/README.md`.
  *Verify:* `cargo test -j 2 --test docs`, and the ADR's commands give its numbers again.
- [ ] **A presentation as pages** — the dependencies and the `slides` feature, and the backend:
  which files it opens, a page for each slide at the slide's size, drawn at rest, the cap, a
  presentation with no slides or one that deckcraft refuses costing that file alone, and a
  presentation deferred in a list, its tile its first slide. Through a pipe, in a zip and a tar,
  as text cells. The pin's test, the files that name deckcraft, and the `.ppt` fixture. The docs:
  usage's Presentations section and its row in the formats, architecture's backends,
  `CONTRIBUTING.md`'s pin, rule and Tests, README, CHANGELOG. *Files:* `Cargo.toml`,
  `src/source/deckcraft.rs`, `src/source.rs`, `tests/it/deckcraft.rs`, `tests/it/main.rs`,
  `tests/data/`, the docs. *Verify:* `cargo test -j 2 --test it deckcraft::`, and
  `cargo test -j 2 --bin clv deckcraft`.
- [ ] **A slide's warnings** — `hidden slide`, the clicks of a slide's animations, deckcraft's
  warnings on reading the file with the first page's, and a failed page for a slide whose render
  panicked. *Files:* `src/source/deckcraft.rs`, `tests/it/deckcraft.rs`, `docs/usage.md`.
  *Verify:* `cargo test -j 2 --test it deckcraft::`, and `cargo test -j 2 --bin clv deckcraft`.
- [ ] **Search a presentation's text** — `Texts` from `place_slide_with`: a paragraph a chunk, a
  match's rectangles from `selection_rects` moved onto the slide, the match tinted. Text that
  wraps, that turns, in a group and in a table. *Files:* `src/source/deckcraft.rs`,
  `tests/it/deckcraft.rs`, `tests/it/view_pager.rs`, the docs. *Verify:*
  `cargo test -j 2 --test it view_pager::slides_`, and `cargo test -j 2 --bin clv deckcraft`.
- [ ] **Follow a presentation's links** — `Links` from `place_slide_with`: the boxes of a hyperlink
  that wraps joined, a shape's action, and each target as Links says. *Files:*
  `src/source/deckcraft.rs`, `tests/it/deckcraft.rs`, `tests/it/view_pager.rs`, the docs.
  *Verify:* `cargo test -j 2 --test it view_pager::slides_`, and
  `cargo test -j 2 --bin clv deckcraft`.

## Done

- [ ] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [ ] Tests added, each seen failing without the change: name them.
- [ ] Manual: in kitty, open a real `.pptx` of several slides: a page for each slide, at the
  slide's shape, as PowerPoint's editor shows it at rest. Press `/` and type a word of a later
  slide: the slide shows with the word tinted. On a slide with a link to another slide, press `f`
  and its label: that slide shows; `Backspace` comes back. Open a directory that holds the
  `.pptx` and a `.ppt`: each tile is its first slide.
- [ ] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

## Changelog

- 2026-11-30 — Ready (spec-new).
- 2026-11-30 — Revised after a review by Codex: the panic's white slide, the reader of `.ppt`,
  which files the backend opens, the search's chunks and the links, the caps, the pin, the writing.
- 2026-12-03 — Implementing ([notes](0019-show-powerpoint-presentations-impl-20261203_1559.md)).
