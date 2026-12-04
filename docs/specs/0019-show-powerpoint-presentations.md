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
gridcraft are. deckcraft works in a worker process of clv's own, which holds the presentation,
with caps on its heap and its CPU time. A slide shows as PowerPoint's editor shows it, with no
animation run. The reader can search the text of a presentation with `/` and follow its links
with `f`.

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
  `deckcraft_render::panics_caught()`. The worker reads that counter before and after each render.
  When the counter went up and every pixel of the image is white, the backend gives a failed page,
  not a white slide: `deckcraft could not draw this slide`. A white slide that is drawn while
  another slide panics is the one case that this reads wrongly. Then clv shows a failed page where
  a white page was correct. The worker draws one slide at a time, so this case needs two decks
  drawn by one worker at once, which it never does.
- A slide that takes the worker past a cap has a failed page that says why:
  `deckcraft took too long on this slide`, or `too much memory`. The next slide asked for starts
  another worker.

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
- The worker places every slide's text when the presentation opens by itself, and gives the number
  of paragraphs of each slide. When that work takes the worker past a cap, the presentation still
  opens: `/` then says that its text could not be read, and why.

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
  presentation that fails keeps its tile, as ADR-0019 says. A tile asks for no placement of text.
- The presentations of a list share the workers: each tile's presentation is read by a worker in
  its turn.

### What a presentation can cost

- clv reads at most a cap of bytes from a presentation, through `Input::at_most`, before it holds
  the file in memory. Thus a pipe and the file of an archive are bounded too.
- A hostile presentation costs that presentation, never the viewer. Its cost cannot be bounded
  before it is spent: a slide of 23 KiB costs 173 MiB of heap to read, a table of 116 KiB costs
  2 GiB, and drawing text costs more than its length does
  ([Approach](#approach) has the measurements). So everything deckcraft does runs in a worker
  process of clv's own, `clv --worker slides`
  ([`worker.rs`](../../src/source/worker.rs)): the read, the decode of pictures, the drawing, the
  placement of text and links, and the count of animations. clv itself never calls deckcraft's
  readers or renderer.
- The worker's heap has a cap, past which it aborts, and each request has a cap on its CPU time,
  past which the kernel stops it. ADR-0047 sets the caps, with margin above the costliest real
  presentations measured: a read of 421 ms and 95 MiB, and a slide drawn in 891 ms with 683 MiB.
- A worker killed costs the request that it was doing: the presentation, if it was being read; the
  page, if a slide was being drawn; the text of the search, or a page's links. After a few workers
  killed in a row on one presentation, the rest of its requests fail at once, with why.
- The worker reports deckcraft's panics as failures of the request, and keeps going.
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

**Evidence of 2026-12-03:** `docs/adr/0047-measure/`, a crate with deckcraft at the pin, on the
same machine. It reads a presentation as the backend would, then draws each slide 1440 pixels
wide, places its text and links, and counts its clicks. It times each part and counts its heap.
ADR-0047 gives the commands and the numbers.

- 148 real presentations (102 `.ppt`, 45 `.pptx`, one `.pot`; 4,035 slides; files up to 23 MB):
  a read takes at most 421 ms and 95 MiB, and a median of 4 ms. The costliest slide takes 891 ms
  and 683 MiB to draw, and the median slide 90 ms. Text placement takes at most 146 ms a slide,
  and the count of animations at most 27 ms. None panicked.
- Hostile presentations, each a few KiB to 1 MiB:

  | What | Cost |
  |---|---|
  | One slide of 20,000 empty shapes (23 KiB) | read: 173 MiB |
  | Five slides of 20,000 text boxes (859 KiB) | read: 1.3 s and 1.57 GiB |
  | A table of 300 × 300 cells (116 KiB) | read: 2.6 s and 2.0 GiB; draw: 2.6 s; place: 3.7 s and 811 MiB |
  | Four slides of 90 MiB of spaces each (384 KiB) | read: 873 MiB |
  | One paragraph of 1 MiB (28 KiB) | draw: 6.1 s and 421 MiB; place: 3.2 s and 401 MiB. 256 KiB: 0.45 s |
  | 50 shapes with the widest glow, shadow and soft edge (23 KiB) | draw: 2.4 s and 481 MiB |
  | A picture 11,585 pixels square (27 KiB) | draw: 0.4 s and 896 MiB |
  | 10,000 slides (8.6 MiB) | read: 432 ms and 209 MiB |
  | Groups nested 500 deep; XML cut short or never closed | the slide is left out |

  deckcraft allows 20,000 shapes a slide, 10,000 slides, 96 MiB of XML a part and 2 GiB in all,
  so a heap of terabytes is in reach of a file of a few megabytes. A cap on the file's XML can't
  bound it: the heap runs from 2.4 times the XML (spaces) to 1,270 times (empty shapes).
- The release binary grows by 6.12 MB (5.4%) with a backend that links both readers, the renderer,
  the placement and the count of animations: 5.36 MB stripped.

**Files:**

- `Cargo.toml`: `deckcraft-pptx`, `deckcraft-ppt`, `deckcraft-render`, `deckcraft-anim`,
  `deckcraft-model` and `deckcraft-text`, from the same `rev`, each with a comment that says what
  it is for. A `slides` feature, on by default.
- `src/source/deckcraft.rs` (new): the backend, and both sides of its worker, as `pdfcraft.rs` and
  `mermaid.rs` are both sides of theirs.
  - `Kind::of(path, head)`, as `gridcraft.rs` reads the kind of a workbook, with `head.rs`'s
    `Names`, `ZIP` and `COMPOUND`.
  - The worker, `clv --worker slides`. Its session holds one presentation, read, under the
    presentation's key: a hash of the file's bytes, with their length. It answers requests one at a
    time, each a kind of request that names the presentation by its key:
    - open: the key and the file's bytes, given once (`Link::request_shared`). It reads them, and
      answers the number of slides, their size in points, and deckcraft's reading warnings, or
      why it refused them.
    - draw: a slide at a scale. It answers the pixels (premultiplied RGBA), and the page's
      warnings: the hidden slide, the clicks of animation, and a render that panicked.
    - count: each slide's number of paragraphs, placed.
    - text: a slide's paragraphs. Rectangles: where a range of a paragraph is on its slide.
    - links: a slide's links, with where each goes.
    - A presentation that the worker doesn't hold gets the answer that it isn't held. Then the
      viewer gives it the bytes again, and asks again.
  - The worker draws and places with the same `RenderOpts`, with one date for each presentation
    read, so that a date field says the same in the page and in its text.
  - The viewer's side: a service, as `mermaid.rs` has. A few workers serve every presentation in
    turn, within `MAX_WORKERS`. Each holds the presentation it read last. A request goes to the
    worker that holds its presentation, else to a free one, which reads it. A worker is killed
    once idle, and started again when it is wanted. Workers killed in a row are counted for each
    presentation: past a few, its requests fail at once, with why.
  - The source: the number of slides, their size, the reading warnings, the key, and where the
    bytes are, within the cap: on disk, in memory for a pipe, or in the archive that holds the
    file, as `org.rs` keeps them (`Kept`). It reads them again when a worker needs the
    presentation again. Bytes that no longer hash to the key fail the request: the file changed.
  - `pool`: `source/threads.rs` with one thread, whose render asks the service to draw.
  - `deferred`; `open_tile` opens without the count, and `Source::tile` says so.
  - `texts`: the count, asked when the presentation opens by itself, sets the chunks. The text and
    the rectangles are asked on a thread of their own (`source/texts.rs`'s `Queue`).
  - `links`: asked on a thread of their own (`Queue::serve`).
- `src/source.rs`: the backend's line in `BACKENDS`, before the Word backend, its worker's line in
  `WORKERS`, and the `slides` feature in the `cfg` of what it uses (`head`, `texts`, the
  `Got`, `Told` and `Target` that only PDFs and documents give now). `src/source/worker.rs`: the
  `slides` feature in its `cfg_attr`.
- `tests/it/deckcraft.rs` (new), and its line in `tests/it/main.rs`: presentations through the
  viewer, the hostile ones that take the worker past a cap, the pin, and the files that name
  deckcraft. It writes its presentations with `deckcraft_pptx::export`, from a dev-dependency. It
  gives `tests/it/view_pager.rs` the presentations that it needs, so that only this file names
  deckcraft among the tests.
- `tests/it/view_pager.rs`: `/` and `f` on a presentation, on a pseudo-terminal; the worker seen
  with `ps`, started when a slide is wanted and gone once idle.
- `tests/data/`: one `.ppt`, and its line in the folder's README.
- The docs, at `Done`: usage (a Presentations section, its row in the table of formats, and its
  limits), architecture (its row in the table of backends, with the new order, its item in "How
  each opens", and its worker), `CONTRIBUTING.md` (the pin, the rule "A backend's library is its
  own", the Tests), README, CHANGELOG, and the ADR.

**Patterns to follow:**

- `mermaid.rs`'s `Service`: one turn at a time, a worker started when wanted and killed once idle
  by a timer of its own, the kills counted, and `said` for the reader's words of a worker gone. Its
  unit tests drive the service with fake workers that die.
- `pdfcraft.rs`'s text worker (ADR-0027): a worker that holds a document given once as a shared
  payload, and answers a page's text and a range's rectangles. `Texts` and `Links` through it.
- `org.rs`'s `Kept`, for the bytes where they are.
- `source/threads.rs`, as the image and SVG backends draw on it.
- Give a web address and a place as `pdfcraft.rs` gives them.
- Write the test of the pin as `tests/it/wordcraft.rs` writes it, and the tests of the caps as
  `tests/it/epub.rs` and `tests/it/mermaid.rs` write theirs.

**Decided:**

- A slide goes to pixels through `deckcraft-render`, not through deckcraft's PDF export. The PDF
  export brings `craft-pdf` and deckcraft's patch of krilla.
- Everything deckcraft does runs in the worker, and clv's own process never calls it: the read,
  the drawing, the placement and the count of animations. The owner decided this on 2026-12-03,
  from the measurements: none of these costs can be bounded before it is spent.
- The caps: ADR-0047 sets them, with margin above the costliest real presentations measured (a
  read of 421 ms and 95 MiB; a slide of 891 ms and 683 MiB). As a start: the file at most
  128 MiB, the worker's heap 2 GiB, and 5 s of CPU time for each request.
- One presentation in each worker, under its key. A later layout of the same file (Spec-0020's
  settings) has the same key, so the worker that holds it answers without a read.
- The kinds of request are open: a later spec adds its own (Spec-0020: a slide drawn at a step of
  its animations, and a slide's notes), and the kinds here keep their meaning. The worker answers a
  kind it doesn't take as `worker.rs` does: it failed.
- The search's chunks are known when the presentation opens by itself, since `Source::texts` is
  asked on the pager's thread. Placing every slide costs a real presentation little: at most
  146 ms for its costliest slide.
- A failed render is read from the counter and an image that is all white, in the worker. A
  fallible render in deckcraft (a `try_render_slide`) would be better. That is for deckcraft to
  add, and the backend can move to it at a later pin.
- LibreOffice makes the `.ppt` fixture once (`soffice --headless --convert-to ppt`), from a
  `.pptx` that a test writes. deckcraft writes no `.ppt`. The folder's README says how. Only a new
  fixture needs LibreOffice.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **The words of the warnings.** `hidden slide` and `3 clicks of animation` are drafts.
- 🟡 **The `.ppt` fixture.** LibreOffice isn't installed where this is built. The owner chooses:
  install it, or take deckcraft's own `.pps` fixture (CC0, one slide).
- 🟡 **What deckcraft brings from crates.io.** craft-libs' `craft` brings `emath` and `ecolor`
  0.37.0, which deckcraft's workspace patches to its egui fork, as it patches
  `epaint_default_fonts`. Their code is the same as crates.io's. The owner says whether the pin's
  test accepts them as it accepts `epaint_default_fonts`.
- 🟡 **ICU moves down.** craft-libs asks for ICU `~2.3`, so `icu_locale_core` and `icu_provider` go
  from 2.4.0 to 2.3.0 and 2.3.1 in `Cargo.lock`. Blitz asks for `^2.3`. The owner says yes or no.

## Tasks

One checkbox each: a session's work, and a commit that builds and passes on its own.

- [ ] **Measure deckcraft, and its ADR** — `docs/adr/0047-measure/`, a crate of its own with
  deckcraft at the pin. It writes hostile presentations (a zip bomb, 10,000 slides, groups nested
  deep, a picture that decodes very large, broken XML). It reads, renders, places and counts the
  animations of those and of real ones, and it times each part and counts its heap. What the
  backend adds to the release binary comes from a build with a backend that links deckcraft's
  readers, renderer and placement, against one without. ADR-0047 says why every part runs in a
  worker process, and sets the caps: the file's bytes, the worker's heap, each request's CPU
  time, and the workers kept. *Files:* `docs/adr/0047-*.md`, `docs/adr/0047-measure/`,
  `docs/adr/README.md`. *Verify:* `cargo test -j 2 --test docs`, and the ADR's commands give its
  numbers again.
- [ ] **A presentation as pages, drawn in a worker** — the dependencies and the `slides` feature,
  and the backend: which files it opens, a page for each slide at the slide's size, drawn at rest,
  the cap, a presentation with no slides or one that deckcraft refuses costing that file alone,
  and a presentation deferred in a list, its tile its first slide. The worker's open and draw, and
  the service that shares the workers. Hostile presentations that take the worker past its heap
  and past its CPU time, costing the presentation or the page. Through a pipe, in a zip and a
  tar, as text cells. The pin's test, the files that name deckcraft, and the `.ppt` fixture. The
  docs: usage's Presentations section, its row in the formats and its limits, architecture's
  backends and the worker, `CONTRIBUTING.md`'s pin, rule and Tests, README, CHANGELOG. *Files:*
  `Cargo.toml`, `src/source/deckcraft.rs`, `src/source.rs`, `src/source/worker.rs`,
  `tests/it/deckcraft.rs`, `tests/it/main.rs`, `tests/it/view_pager.rs`, `tests/data/`, the docs.
  *Verify:* `cargo test -j 2 --test it deckcraft::`, `cargo test -j 2 --test it view_pager::slides_`,
  and `cargo test -j 2 --bin clv deckcraft`.
- [ ] **A slide's warnings** — `hidden slide`, the clicks of a slide's animations, deckcraft's
  warnings on reading the file with the first page's, and a failed page for a slide whose render
  panicked: the worker's answers to open and draw. *Files:* `src/source/deckcraft.rs`, `tests/it/deckcraft.rs`, `docs/usage.md`.
  *Verify:* `cargo test -j 2 --test it deckcraft::`, and `cargo test -j 2 --bin clv deckcraft`.
- [ ] **Search a presentation's text** — `Texts` from `place_slide_with`, in the worker: the count
  of each slide's paragraphs when the presentation opens, a paragraph a chunk, a match's rectangles
  from `selection_rects` moved onto the slide, the match tinted. Text that wraps, that turns, in a
  group and in a table. A count past the worker's caps leaves the presentation open, without its
  text. *Files:* `src/source/deckcraft.rs`,
  `tests/it/deckcraft.rs`, `tests/it/view_pager.rs`, the docs. *Verify:*
  `cargo test -j 2 --test it view_pager::slides_`, and `cargo test -j 2 --bin clv deckcraft`.
- [ ] **Follow a presentation's links** — `Links` from `place_slide_with`, in the worker: the boxes
  of a hyperlink that wraps joined, a shape's action, and each target as Links says. *Files:*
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
- 2026-12-03 — deckcraft runs in a worker process, from the measurements: the requirements on cost,
  search and lists, the Approach and the Tasks rewritten for it. The questions of the binary's cost
  (6.12 MB) and of a worker are answered; those of the fixture, the crates from crates.io and ICU
  are open (spec-update).
