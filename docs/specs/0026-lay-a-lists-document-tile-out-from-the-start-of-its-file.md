# Spec-0026: Lay a list's Markdown, HTML and Org tile out from the start of its file

- **Status:** Draft
- **Date:** 2026-12-19
- **Related:** [ADR-0041](../adr/0041-a-books-tile-is-its-first-page-alone.md), which gave a book
  such a tile and names this as its follow-up;
  [ADR-0055](../adr/0055-a-document-shown-alone-keeps-its-layout-for-its-first-render.md), which
  left a list's file laid out twice;
  [ADR-0019](../adr/0019-a-list-opens-its-files-when-their-tiles-are-wanted.md) (a list opens a
  file when its tile is wanted);
  [ADR-0012](../adr/0012-bound-what-markdown-and-html-cost-by-their-marks-and-text.md) (the
  documents' limits); [Several files](../usage.md#several-files) and
  [Documents](../usage.md#documents) in the manual;
  [Files opened when their tiles are wanted](../architecture.md#files-opened-when-their-tiles-are-wanted)
  in the architecture; the [backlog](../backlog.md)'s entry "A list's Markdown, HTML and Org
  documents could have a tile of their first page alone". The
  prototype is commit `91715a9` on the branch `faster-open`, and `FINDINGS.md` on that branch
  (commit `d9f3563`) has its numbers. It delivers none of README's Plans.

## Summary

A list shows a tile for each file: the file's first page. For a Markdown, HTML or Org document,
clv reads the whole file and lays it out, twice, to show that one page. A list of 24 documents of
56 to 63 sections each took 1,770 ms and 78 MiB to print.

This spec makes the tile of such a document from the start of its file. clv lays out the first
4 KiB of the file, and more if those do not fill three pages. The tile shows the first of those
pages. When the reader goes into the tile, clv lays the whole file out for the window, as it does
for a book ([ADR-0041](../adr/0041-a-books-tile-is-its-first-page-alone.md)). In the prototype,
the same list took 190 ms and 35 MiB, and its tiles were the same bytes.

A tile made this way must look like the document's first page. The start of a Markdown file can
depend on its end: a link (`[the manual][manual]`) or a footnote (`[^1]`) whose definition is at
the end of the file. Cut off from its definition, the link shows as its source text. So clv reads
the definitions from the rest of the file, and gives them to the tile.

## Requirements

**Which tiles**

- The tile of a Markdown or HTML document in a list is laid out from the start of its file, when
  the file is longer than the cut. That holds for a file in a directory, in a zip or a tar, and
  for a document that an external tool wrote.
- The tile of an Org document is laid out from the start of the HTML that clv writes for it. clv
  still writes the whole HTML: the Org worker's cost does not change.
- These stay as they are, laid out whole: a document with pages of its own (docx, doc, odt, RTF);
  a book, whose tile is already its first page; a document in UTF-16; and a document that fills
  fewer than three pages.
- A file shown alone does not change. Only `Backend::open_tile` makes a tile from the start of a
  file.

**The cut**

- clv takes the first 4 KiB of the file, up to the end of the line that those bytes end in. It
  lays them out. When they fill fewer than three pages, clv takes four times as many bytes, and
  tries again. When the cut reaches the end of the file, clv lays the file out whole, and the tile
  is not a tile of a cut.
- The tile has one page: the first page of that layout. The pages after it are a margin. With a
  whole page after the first, text that the cut left out cannot move what the first page holds.
- A cut that clv cannot lay out (the importer fails on it) is not an error. clv lays the file out
  whole, as today.

**What the tile takes from the rest of the file**

- For Markdown, clv reads the rest of the file for link reference definitions (`[label]: url`)
  and footnote definitions (`[^label]: text`), outside fenced code blocks. It gives them to the
  tile's layout. So a reference link on the first page is a link on the tile, and a footnote's
  mark is a mark.
- clv reads at most 64 KiB of definitions. Past that, the tile shows the links that are left as
  their source text.
- The whole file's size and its count of marks are checked before the cut
  ([Limits](../usage.md#limits)). A file past them is refused as a tile, with the same message as
  when it is opened.

**Going into a tile**

- The source of such a tile says that it is a tile (`Source::tile`). When the reader goes into
  it, with Enter, `L` or `H`, the pager lays the whole file out for the window. The status line
  says `opening…` meanwhile, the tile's page shows, and the keys work, as for a book.
- A warning that only the rest of the file gives (a picture that is missing on page 9) is said
  when the file is opened, not on its tile.
- The limit on a document's text (8 MiB) is checked when the file is opened. A file past it shows
  its tile, and says why it does not open when the reader goes into it.

**What may differ**

A tile is the same picture as the first page of the whole document, laid out for the tile's room,
except where the end of the file changes its start in a way that clv does not read ahead for:

- an HTML `<style>` element that comes after the cut;
- a Markdown definition past the 64 KiB of definitions;
- a table that starts on the first page and goes on past the cut, when a later row is wider.

The manual says so, in a sentence.

**The gain**

- The list of `0055-measure` (`samples/list`: 24 documents, 56 to 63 sections each) prints in a
  quarter of the time or less, and at a lower peak memory, than before this spec. The ADR has the
  numbers.

## Out of scope

- A file shown alone that shows its first page before its whole layout. That is
  [Spec-0027](0027-show-a-documents-first-page-before-its-whole-layout.md), which builds on this
  one.
- A tile of the first page alone for Word's formats. wordcraft lays a document out whole, and
  these files cannot be cut at a line.
- A tile that keeps its layout for its first render. A tile of a cut is still laid out twice. Its
  layout is a few pages, so it could be kept, but that undoes a part of ADR-0055 and needs its own
  measurement of a list's memory.
- One Org worker for all the documents of a list. Each Org document starts a worker (7 to 10 ms).
- Reading `<style>` elements ahead in HTML.
- A change to what a tile's room is (60 by 40 cells), or to when a list opens its files.

## Approach

**Files:**

- `src/source/wordcraft.rs` — `opened` takes how the file is opened. For a tile, it calls a new
  `tile_laid_out` (the prototype has it) in place of `laid_out`. `Document` gains `cut:
  Option<usize>`: how many bytes the tile was laid out from. `Document::laid` lays out
  `bytes.get(..cut)` with the definitions for a tile's render. `Source::tile` answers
  `cut.is_some()`, and `relayout` always gives a job for a tile. `sizes` and `paras` hold one page.
- `src/source/wordcraft.rs` — a new function that reads a Markdown file's definitions after a
  byte position. `marked_up` appends them to the cut before pulldown-cmark reads it.
- `src/source/org.rs` — `Shown::tile` hands `Source::tile` on. The backend already passes a tile
  on as a tile (`source::opened_through`).
- `src/source/epub.rs`, `src/source/convert.rs` — read only. A book writes its own first page
  and its `Book` answers `tile`; check that a book's tile does not also get cut in a way that
  changes it. An external tool's output goes through `convert::Open::Tile`.
- `src/view/pager.rs`, `src/view/relayout.rs` — read only. `relayout::wanted` takes `tile`, and
  the pager's `relayout` says `OPENING` for one. Nothing changes there.
- `tests/it/view.rs`, `tests/it/view_pager.rs`, `tests/it/org.rs`, `tests/it/zip.rs` — a list's
  tiles through a pipe, a tile gone into on a pseudo-terminal.
- `docs/usage.md`, `docs/architecture.md`, `docs/backlog.md`, `CHANGELOG.md`, a new ADR.

**Patterns to follow:**

- A book's tile: `Book::tile` and `Book::relayout` in `src/source/epub.rs`, and its tests
  `epub_a_tile_gone_into_is_the_whole_book_even_in_the_tiles_room` in `tests/it/view_pager.rs`.
- A PDF's tile: `a_pdf_tile_gone_into_is_opened_whole_and_f_meanwhile_waits_for_its_links`.
- The prototype's unit tests in `src/source/wordcraft.rs` at `91715a9`:
  `a_long_documents_tile_is_its_first_page_laid_out_from_its_start`, which compares the tile's
  pixels with the whole document's first page, and
  `a_tile_is_the_whole_of_a_short_document_and_no_document_past_its_limits`.
- The scanner of HTML's fenced blocks in `src/source/wordcraft.rs` (`the_scanner_…` tests), for a
  scanner over untrusted bytes with a property test that it never panics.
- The limits: `within_marks`, taken out of `marked_up` in the prototype, counts the whole file's
  marks before the cut.

**Decided:**

- The pager's way for a tile is ADR-0041's: `Source::tile`, and a relayout on going in. No new
  path in the pager.
- A list's file keeps no layout (ADR-0055). A tile of a cut keeps none either, in this spec.
- The definitions are appended to the cut as text, after a blank line. pulldown-cmark then
  matches labels by its own rules, and a definition inside the cut wins over one appended, as the
  first definition wins in CommonMark. A footnote's text then lands at the end of the cut, on a
  page that the tile does not show.
- A definition is a line that starts one, with at most three spaces before it, and the lines
  after it up to the next blank line. The scan toggles on a line that opens or closes a fenced
  block (three backticks or tildes), and takes no definition inside one.
- The cut is at a line's end, so it never splits a UTF-8 character. A cut inside an HTML tag or
  a Markdown block leaves broken text at the end of the cut, behind the margin of pages.
- The constants (4 KiB, four times, three pages, 64 KiB) are the prototype's. Task 2 measures
  them, and the ADR records them.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **The margin of three pages** — it holds for text. A table, a picture or a code block that
  is taller than two pages at the cut was not tried. Task 2 tries one, and raises the margin if
  the first page moves.
- 🟡 **Definitions as appended text** — pulldown-cmark also has a callback for a reference with no
  definition (`Parser::new_with_broken_link_callback`). It would take only the definitions that
  the cut uses, with no bound, but it has nothing for footnotes. The implementer may choose it for
  links if the appended text proves fragile.
- 🟡 **The text limit on going in** — today a document past 8 MiB of text is a tile that says
  why it cannot be shown. With this spec it is a tile of its first page, and going into it says
  why. Check that the pager stays on the list, or on the tile's page, with the message.
- 🟡 **A tile's warnings** — check what a list says today for a document whose later pages lack a
  picture, so that the manual says what changes.
- 🟡 **An external tool's document** — its source is wrapped by `src/source/convert.rs`. Check that
  the wrapper hands `Source::tile` and `Source::relayout` on, as `org::Shown` must. If it does not,
  either it learns to, or a tool's document stays laid out whole.

## Tasks

One checkbox each: a session's work, and a commit that builds and passes on its own.

- [ ] **A Markdown file's definitions after a place** — the function that reads link and footnote
  definitions from the rest of a file, outside fenced blocks, up to 64 KiB, and never panics.
  Nothing calls it yet. *Files:* `src/source/wordcraft.rs`. *Verify:* `cargo test -j 2 --bin clv
  definitions` (unit tests: a definition on one line and on several, three spaces and four, one
  in a fenced block, the bound, `\r\n` lines, and a property test over any bytes).
- [ ] **The tile from the start of the file** — `tile_laid_out`, `Document::cut`, `Source::tile`
  and the relayout to the whole file, for Markdown and HTML; Org's `Shown::tile`; the definitions
  given to a Markdown tile; the manual, the architecture, the changelog, the backlog and the ADR
  with its measurement. *Files:* `src/source/wordcraft.rs`, `src/source/org.rs`,
  `tests/it/view.rs`, `tests/it/view_pager.rs`, `tests/it/org.rs`, `tests/it/zip.rs`, the docs.
  *Verify:* `cargo test -j 2 --bin clv tile`, `cargo test -j 2 --test it tile`, and
  `docs/adr/0055-measure/bench.sh 7 target/release/clv <samples>/list` before and after.

## Done

- [ ] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [ ] Tests added, each seen failing without the change:
  - a long Markdown and a long HTML document: the tile is one page, the same pixels as the whole
    document's first page, and `tile()` is true;
  - a Markdown document with a reference link and a footnote defined at its end: the tile is the
    same pixels as the whole document's first page (it fails without the definitions);
  - a short document, a UTF-16 document and a docx: laid out whole, `tile()` false;
  - a document past the marks' limit: refused as a tile, with the limit's message;
  - through a pipe, a list of a long Markdown, HTML and Org document, and one in a zip: each tile
    is the PNG that the build before printed;
  - on a pseudo-terminal, Enter on such a tile: `opening…`, then the whole document's page count,
    and `f` meanwhile waits; `L` from another file into it lays it out whole.
- [ ] Manual: in kitty, `clv docs/` in this repository: the tiles show as before, sooner; Enter on
  `architecture.md` shows its first page at once, then `page 1/N` for the whole file; Esc goes back.
- [ ] Manual: in kitty, a list with a Markdown file whose links are defined at its end: the tile
  shows the links in blue, not `[text][label]`.
- [ ] The ADR for the cut is written, with the list's time and memory before and after, and
  ADR-0041's follow-up links to it.
- [ ] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

## Changelog

- 2026-12-19 — Draft (spec-new-auto, for review).
