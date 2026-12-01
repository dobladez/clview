# Spec-0019: Show PowerPoint presentations, a slide a page

- **Status:** Ready
- **Date:** 2026-11-30
- **Related:** [ADR-0005](../adr/0005-word-documents-through-wordcrafts-readers-layout-and-renderer.md)
  (wordcraft's readers and renderer, the pattern this follows);
  [ADR-0006](../adr/0006-spreadsheets-printed-by-gridcraft-to-a-pdf-the-pdf-backend-shows.md)
  (gridcraft, a git dependency the same way);
  [ADR-0008](../adr/0008-no-vectorcraft-backend-for-its-own-format-alone.md) (a backend weighed by
  what it adds to the binary); [ADR-0019](../adr/0019-a-list-opens-its-files-when-their-tiles-are-wanted.md)
  (a deck opened when its tile is wanted);
  [ADR-0028](../adr/0028-matches-tinted-into-the-pages-pixels.md) (a match tinted into the pixels);
  [ADR-0038](../adr/0038-an-epub-as-one-document-its-package-read-by-rbook-in-a-worker.md) (a
  library in a capped worker process, one way this may go);
  [ADR-0039](../adr/0039-a-backend-sure-of-a-file-wins-over-one-that-finds-a-mark-in-it.md) (which
  backend opens a file). In the manual: [Spreadsheets](../usage.md#spreadsheets),
  [Searching a document's text](../usage.md#searching-a-documents-text),
  [Following links](../usage.md#following-links) and [Limits](../usage.md#limits). In the
  architecture: [Backends](../architecture.md#backends),
  [How each opens](../architecture.md#how-each-opens-and-what-it-keeps),
  [Searching a file's text](../architecture.md#searching-a-files-text-searchrs-pagerrs) and
  [Following a file's links](../architecture.md#following-a-files-links-hintsrs-linkrs-pagerrs).
  It delivers none of README's Plans. Spec-0020, to be written next, adds a deck's animation steps
  and speaker notes on top of it.

## Summary

PowerPoint decks are as common as Word documents and workbooks, but clv shows a `.pptx` as a zip's
folder and refuses a `.ppt`. This spec adds a backend for presentations, a slide a page: `.pptx`
and its kin (`.pptm`, `.potx`, `.potm`, `.ppsx`, `.ppsm`), and PowerPoint 97-2003's `.ppt`, `.pot`
and `.pps`. The backend reads a deck with the readers of
[deckcraft](https://github.com/storytold/deckcraft) (`deckcraft-pptx`, `deckcraft-ppt`), and draws
each slide to pixels with `deckcraft-render`, as the Word backend draws through wordcraft's
renderer, with no PDF between them as a spreadsheet has. deckcraft is a git dependency pinned to
one commit, as wordcraft and gridcraft are, and only the backend's file names it. A slide shows as
PowerPoint's editor shows it: its master, layout, theme, pictures, shapes, tables and charts, every
shape in place and no animation run. A hidden slide shows in its place, marked as hidden, and a
slide with animations is marked too. The reader searches a deck's text with `/` and follows its
links with `f`. A deck shows anywhere a file does: alone, in a list (its first slide as the tile),
in an archive, through a pipe, and as text cells.

A probe on 2026-11-30 (deckcraft at `7c5bbeda349105b332b4174e7177c07a95f97796`, craft-libs at
`82ae5969349f2f70175011e01983eea32e4ae905`, a release build on an Apple M3 Max) built the three
crates in 1 min 13 s, with no egui, winit or krilla. It read five real decks (three `.pptx` of
4–12 MB and 27–53 slides, two `.ppt`) in 2–40 ms, and drew a slide at 1440 × 810 in 1–130 ms. The
slides matched their content: themes, backgrounds, logos, accented text. The probe binary was
11.9 MB.

## Requirements

### Which files

- A `.pptx` and its kin: a zip with a file in `ppt/` among the names its first 1024 bytes hold, or
  a zip with one of their names. The backend is asked before the epub and zip backends, after the
  Word and spreadsheet backends ([Backends](../architecture.md#backends)).
- A `.ppt`, `.pot` or `.pps`: a compound file (`D0 CF 11 E0`), by its name only, since Word
  documents and workbooks are compound files too.
- A compound file with a name of the `.pptx` kind is a deck protected with a password. clv refuses
  it and says that it is protected: deckcraft detects the encryption (`deckcraft_pptx::is_encrypted`)
  but does not decrypt it.
- A file the readers refuse costs that file alone, with deckcraft's reason in the reader's words.

### Pages

- A page for each slide, in the deck's order, at the slide's size in points.
- Each slide is drawn at rest, as the editor shows it: every shape in place, no animation run, no
  placeholder prompts or dashed outlines (`RenderOpts { edit: false, state: None }`). Date fields
  show today's date.
- A hidden slide keeps its place, with the page warning `hidden slide`.
- A slide with animations has a page warning that says how many clicks it has (`3 clicks of
  animation`).
- What deckcraft says when it reads the deck (`import_checked`'s warnings, slides it could not
  find) comes with the first page's warnings.
- `render_slide` catches its own panics and gives an empty image. The backend gives a failed page
  for an empty image, never a blank one.

### Search and links

- `/` searches a deck's text: every text body on each slide, a table's cells included, hidden
  slides too. A match is tinted where the slide shows it, as on a PDF's page and a document's
  ([Searching a document's text](../usage.md#searching-a-documents-text)).
- `f` labels a slide's links: a text's hyperlink and a shape's own action.
  - A URL goes the way a PDF's URL goes, and `F` copies it.
  - A link to a slide goes to that slide's page. Backspace comes back.
  - The next, previous, first and last slide go where they say.
  - An action clv does not run (a program, a macro, a sound, a custom show) is named on the status
    line, as an Org document's `elisp:` link is.

### Everywhere a file goes

- A deck shows alone, through a pipe, inside a zip or a tar, and as text cells.
- In a list, the backend defers a deck (`Backend::deferred`), and its tile is its first slide.

### Costs and the pin

- clv refuses a deck larger than a cap of its own. A measurement sets the cap, in an ADR.
- A hostile deck costs that deck, never the viewer. The same ADR measures hostile decks (a zip
  bomb, 10,000 slides, groups nested deep, a picture that decodes to a very large size, broken
  XML) and decides from them: in-process with `catch_unwind`, as the Word backend reads, or in a
  worker process capped on its CPU time and heap, as the epub backend reads.
- The same ADR measures what the backend adds to the release binary, as ADR-0008 did for
  vectorcraft.
- Every deckcraft crate comes from one `rev`. `tests/it/deckcraft.rs` checks that the `rev`s
  agree. It checks that no crate deckcraft patches is built here, except `epaint_default_fonts`:
  deckcraft's fork of it holds the same font files as crates.io's 0.37.0, and differs only in
  code for wasm. It checks that nothing else names deckcraft.

## Out of scope

- A deck's animation steps as pages, and its speaker notes beside each slide: Spec-0020, with the
  label a page needs for "slide 7, step 2 of 3".
- Slide transitions, timed or triggered animations, video and audio played. A video shows what
  deckcraft draws for it at rest.
- A deck protected with a password opened.
- Dark paper (`D`): a slide has colors of its own.
- Keynote, OpenDocument presentations (`.odp`) and the other formats deckcraft does not read at
  the pin.
- deckcraft's own `.deckcraft` format: only its app makes these files (ADR-0008's reason).
- A prefix for a format's own keys: in the [backlog](../backlog.md#a-prefix-for-a-formats-own-keys).

## Approach

**Files:**

- `Cargo.toml`: `deckcraft-pptx`, `deckcraft-ppt`, `deckcraft-render`, `deckcraft-model` and
  `deckcraft-text`, every one from the same `rev`, each with a comment that says what it is for.
  A `slides` feature, on by default. `deckcraft-pptx` as a dev-dependency too, so the tests write
  their decks.
- `src/source/deckcraft.rs` (new): the backend.
  - `Kind::of(path, head)`, as `gridcraft.rs` tells its kinds, with `head.rs`'s `Names`, `ZIP` and
    `COMPOUND`.
  - `deferred` and `open_tile`; `catch_unwind` around the readers.
  - The markers as page warnings.
  - `Texts` and `Links` from `deckcraft_render::place_slide`. It gives each text body as a
    `TextLayout` and its transform onto the slide, and each link as a `PlacedLink`: its rectangle
    on the slide and its `Hyperlink`. `TextLayout::selection_rects` gives a match's rectangles.
- `src/source.rs`: the backend's line in `BACKENDS`.
- `tests/it/deckcraft.rs` (new): decks through the viewer, the pin, and that nothing else names
  deckcraft.
- `tests/it/view_pager.rs`: `/` and `f` on a deck, on a pseudo-terminal.
- `tests/data/`: one `.ppt` and its line in the folder's README.
- The docs, at `Done`: usage (a Presentations section, and its row in the formats' table),
  architecture (its row in the backends' table, its bullet in "How each opens", its text and
  links), `CONTRIBUTING.md` (the pin, the rule "A backend's library is its own", Tests), README,
  CHANGELOG, and the ADR.

**Patterns to follow:**

- Open the deck to count its slides and keep their sizes, then let it go. The pool reads it again
  on its first render and keeps it while it lives: `wordcraft.rs`, as ADR-0005 decided, so an idle
  list holds no deck.
- Draw on `source/threads.rs`, as the image and SVG backends do.
- `Texts` and `Links` as `wordcraft.rs` gives them; a URL and a place as `pdfcraft.rs` gives them.
- The pin's test as `tests/it/wordcraft.rs` writes it.
- The tests write their `.pptx` decks with `deckcraft_pptx::export`, as the other backends' tests
  write their files.

**Decided:**

- A slide goes to pixels through `deckcraft-render`, not through deckcraft's PDF export, which
  brings `craft-pdf` and deckcraft's patch of krilla.
- The ADR's measurements come before the backend is built on: they decide the cap and where the
  readers run.
- The `.ppt` fixture is made once by LibreOffice (`soffice --headless --convert-to ppt`) from a
  `.pptx` that a test writes. deckcraft writes no `.ppt`. The folder's README says how, and
  LibreOffice is needed only to make the file again.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **The binary's cost** — if the backend adds about as much as vectorcraft did (16 MB), ask the
  owner before going on. PowerPoint is a common format and vectorcraft's was not, but the cost
  still needs a yes.
- 🟡 **The markers' words** — `hidden slide` and `3 clicks of animation` are drafts. Spec-0020 will
  add `--steps` to the second.

## Tasks

One checkbox each: a session's work, and a commit that builds and passes on its own.

- [ ] **Noun phrase** — what gets built. *Files:* `src/...`, `tests/it/...`. *Verify:* `cargo test -j 2 ...`, or `Manual: in kitty, press X, see Y`.

## Done

- [ ] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [ ] Tests added, each seen failing without the change: name them.
- [ ] Manual: …
- [ ] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

## Changelog

- 2026-11-30 — Ready (spec-new).
