# Spec-0027: Show a document's first page before its whole layout

- **Status:** Draft
- **Date:** 2026-12-19
- **Related:** [Spec-0026](0026-lay-a-lists-document-tile-out-from-the-start-of-its-file.md),
  which this spec builds on;
  [ADR-0041](../adr/0041-a-books-tile-is-its-first-page-alone.md) (a tile that is a file's first
  page, opened whole when the reader goes into it);
  [ADR-0055](../adr/0055-a-document-shown-alone-keeps-its-layout-for-its-first-render.md) (a
  document shown alone keeps its layout for its first render);
  [ADR-0048](../adr/0048-page-keys-go-on-into-the-next-file-past-a-stop.md) (a key never passes
  a file that the reader did not see);
  [Paging through a document](../usage.md#paging-through-a-document) and
  [The status line](../usage.md#the-status-line) in the manual;
  [Relayout](../architecture.md#relayout) and
  [The room a document is laid out for](../architecture.md#the-room-a-document-is-laid-out-for)
  in the architecture. The prototype is commit `4e70b8b` on the branch `faster-open`, and
  `FINDINGS.md` on that branch (commit `d9f3563`) has its numbers. It delivers none of README's
  Plans.

## Summary

clv lays a Markdown, HTML, Org or epub document out whole before it shows the first page. The
wait grows with the file: 345 ms for a Markdown file of 680 KB, and 1.8 s for one of 3.4 MB. The
largest document that clv opens takes 20 seconds, with nothing on screen.

This spec shows the first screen at once. For a file given alone, for the pager, clv lays out the
start of the file, as Spec-0026 does for a list's tile, and shows those pages. Then clv lays the
whole file out, while the first screen shows. In the prototype, the first page was ready 20 ms
after clv started, for both files above.

Until the whole layout is ready, the pages on screen stand for a file that clv does not know yet:
it has no count of pages, no last page, and no text to search. So the status line says
`opening…` in place of the page's place, and clv holds the keys until the file is laid out. A key
typed ahead then does what it does today. The keys that leave clv act at once.

## Requirements

**When**

- clv shows the first screen first for one file given alone, shown in the pager, with no
  `--pages`. The file is a Markdown, HTML or Org document, or a book.
- Everything else opens as today: a file printed (through a pipe, or with `--no-pager`), a file
  with `--pages`, a list, a file that a link leads to, a file opened again with `r`, and a
  document with pages of its own (docx, doc, odt, RTF).
- A document that Spec-0026 lays out whole for its tile is laid out whole here too: a short one,
  one in UTF-16, one whose start cannot be laid out alone.

**The first screen**

- clv lays out the start of the file for the window's room, by Spec-0026's cut, with the
  definitions from the rest of a Markdown file. The cut goes on until it fills the pages that the
  first screen shows, and two more.
- The pager shows those pages, placed and fitted as the whole file's first screen is. When the
  whole layout is ready, the same pages stay in place: the screen does not flash, and no page
  moves, unless its content differs ([What may differ](0026-lay-a-lists-document-tile-out-from-the-start-of-its-file.md#requirements)
  in Spec-0026).
- The layout of the start is kept for its first render (ADR-0055): clv lays the start out once.
- For a book, the first screen is the book's first page, as its tile is (ADR-0041).

**The status line meanwhile**

- The status line says the file's name and `opening…`. It does not say `page 1/N`, since clv does
  not know `N`, and it says no count of pages that is the stand-in's.
- When the whole layout is ready, the status line is the one that clv shows today for the file.
- The reminders and `?` show what they show for the whole file, since `?` waits (below).

**The keys meanwhile**

- The keys of `quit` leave clv at once, and so does Ctrl-C where it does today. clv stops the
  layout that is under way, as it does when the reader leaves a relayout.
- clv holds every other key, in order, until the whole layout is ready, and then acts on each as
  if the reader pressed it then. So `G` typed as clv starts goes to the file's last page, `7g` to
  page 7, `/` searches the whole file, and `+` sets the font's size once.
- clv holds at most 256 keys. Past that, it drops the keys that follow.
- A resize of the window meanwhile is taken as today: once the whole layout is ready, clv lays
  the file out again for the new room.

**The whole layout**

- The whole layout is the layout that clv makes today for the file, with the same pages. A
  warning that only the whole file gives is said when it is ready.
- When the whole layout fails (a document past 8 MiB of text, a book whose later chapter stops
  the read), clv leaves the pager, says why, and exits with the status that it gives today for a
  file that it cannot show.
- clv chooses to page before it knows the count of pages. A file that shows its first screen
  first has more than one page for that choice. A file that Spec-0026 lays out whole says its
  true count, so a document of one page is printed, as today.

**The gain, and its price**

- The first screen of `long.md` and of `xl.md` (`0055-measure`'s samples, and a Markdown file of
  3.4 MB) is ready to send within 100 ms of clv's start, on a quiet machine.
- The whole layout is ready no more than 100 ms later than it is today. The prototype measured
  25 to 60 ms.
- The tests that the prototype failed pass, unchanged:
  `a_copy_still_rendering_stops_when_the_document_is_laid_out_again`,
  `a_number_typed_on_markdown_names_the_keys_that_take_it`,
  `the_keys_at_80_columns_are_whole_and_those_that_do_nothing_here_are_faint` and
  `the_zoom_keys_are_the_font_size_on_a_markdown_file_and_the_zoom_on_a_pdf`, in
  `tests/it/view_pager.rs`.

## Out of scope

- Pages that arrive one by one while the layout goes on. wordcraft lays a document out whole, and
  cannot stop after a page (ADR-0041's "Revisit when").
- Keys that act on the first screen before the whole layout: a scroll inside the first page, a
  copy of it, a search of its text. They wait. A later change may let some of them act.
- A first screen for a Word document, an RTF, a PDF, a spreadsheet or a presentation.
- A first screen for a file opened from a list, by a link, by `L` and `H`, or by `r`. A list's
  tile gone into keeps ADR-0041's behaviour: its page shows, and the keys act on it.
- A document compressed alone (`report.rtf.gz`), which the tar backend opens for no room.
- A place remembered from the last run (a README Plan): when it exists, a file that starts at
  another page opens whole.

## Approach

**Files:**

- `src/source.rs` — `Backend::open_first(input, options, room)`, which is `open_at` by default.
  `opened_through` takes which of the four ways to open (whole, at a room, a tile, the first
  screen) in place of its `tile: bool`, so that a wrapper hands each on.
- `src/source/wordcraft.rs` — `open_first`: `opened` with Spec-0026's cut, for the window's room,
  until the first screen's pages and two more are filled, and the layout kept
  (`Document::opened`). The source answers `tile()`, and its `relayout` gives the whole file.
- `src/source/org.rs`, `src/source/epub.rs`, `src/source/convert.rs` — hand `open_first` on to the
  backend that opens their HTML. The epub backend writes the book's first page, as for a tile.
- `src/view/mod.rs` — `Opener` opens the one file given through `open_first` when the pager will
  show it with no `--pages`. The choice to page counts a source that says `tile()`, alone, as
  more than one page. The prototype has both.
- `src/view/pager.rs` — while the top level's source says `tile()` and is no list's file: the
  status line's `opening…` in place of the place; the keys held in a queue of 256, drained when
  `Pager::relayout` takes the whole source; `quit` at once; a failed layout as an error that
  leaves the pager. `Pager::laid_for_window` already answers no meanwhile.
- `src/view/relayout.rs` — read only: `wanted` asks for a layout for a `tile`, whatever its room.
- `tests/it/view_pager.rs`, `tests/it/view.rs`, `tests/it/org.rs`, `tests/it/epub.rs`.
- `docs/usage.md`, `docs/architecture.md`, `docs/backlog.md`, `CHANGELOG.md`, a new ADR.

**Patterns to follow:**

- A tile gone into: `Pager::relayout` with `OPENING`, `Pager::replace_with` (which keeps the
  place and asks the new source for the labels that waited), and `Pager::links_on`, where `f`
  waits for the whole file. Tests: `epub_a_tile_gone_into_is_the_whole_book_even_in_the_tiles_room`
  and `a_pdf_tile_gone_into_is_opened_whole_and_f_meanwhile_waits_for_its_links`.
- Keys that wait: `L` and `H` on a file that is still opening (`next_file_…` tests), and the
  bytes of a key still arriving (`MAX_PENDING` in `src/view/pager.rs`) for a bound on what is held.
- The count of layouts: `Document::layouts`, as
  `the_pool_and_a_search_share_the_layout_a_document_opened_with` reads it.
- A wrapper that hands a way to open on: `a_file_shown_as_anothers_is_opened_the_way_it_was_asked_for`
  in `src/source.rs`, with its fake backend.

**Decided:**

- The pager's way is ADR-0041's: the source says `Source::tile`, and the pager asks for a
  relayout whatever the room. The contract gains one method, and the core names no backend.
- The keys wait. A key that acted on the stand-in would act on a file of three pages: `G` would
  go to the wrong page, and a count typed would name the wrong keys. The prototype's four failing
  tests are that. A reader who types ahead today gets the whole file's answer, and keeps it.
- The status line says no page's place meanwhile. The tests of the pager wait for `page 1/` as
  the sign that a file is open, and that stays true.
- A failed whole layout leaves the pager with the error, so `clv big.md` fails as it does today,
  with the same exit status.
- The first screen costs the whole layout its own time, 25 to 60 ms in the prototype. The spec
  accepts up to 100 ms.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **How many pages the first screen shows** — the prototype laid out three pages and showed
  one. At 180 columns the pager can show more pages to a row. The implementer reads the count from
  the room (`Room::per_row`) and the grid, and checks it at 80, 180 and 300 columns.
- 🟡 **A page that changes when the whole layout is ready** — where the end of the file changes
  its start (Spec-0026's list), the page changes under the reader. It is rare, and the whole
  layout is the true one. Say it in the manual's known differences.
- 🟡 **A list's tile gone into** — it shows `page 1/1` and takes keys while it opens. The same
  status line and the same held keys would be more consistent. It is out of scope here, since it
  changes ADR-0041's behaviour and its tests. Propose it after this spec ships.
- 🟡 **Twenty seconds of held keys** — for the largest document, the reader sees the first screen
  and can only leave. That is better than today's empty screen, and Esc cannot stop a layout that
  the file needs. Check that `opening…` is enough, or add the time passed.
- 🟡 **A book read twice** — the epub backend reads the package for the first page, and again for
  the whole book. The prototype measured the whole book ready 57 ms later (153 to 210 ms). If the
  price passes 100 ms on a large book, the backend keeps the first read's answer.
- 🟡 **Text cells** — the pager on a terminal without the graphics protocol draws pages as text.
  Check that the first screen and `opening…` behave the same there.

## Tasks

One checkbox each: a session's work, and a commit that builds and passes on its own. Spec-0026
is `Done` before the first.

- [ ] **`Backend::open_first` and the backends' answers** — the contract's method;
  `opened_through` with the four ways; the documents' backend's first screen with its layout
  kept; Org, epub and the external tools handing it on. The viewer does not call it yet.
  *Files:* `src/source.rs`, `src/source/wordcraft.rs`, `src/source/org.rs`, `src/source/epub.rs`,
  `src/source/convert.rs`, `docs/architecture.md`. *Verify:* `cargo test -j 2 --bin clv first`
  (unit tests: a long document opened first is the start's pages, `tile()` true, no layout at its
  first render, and its relayout is the whole file; a short one is whole; a wrapper hands the way
  on).
- [ ] **The pager shows the first screen and holds the keys** — `Opener` opens the file given
  through `open_first`; the choice to page; the status line; the held keys; `quit`; a failed
  layout; the manual, the changelog, the backlog and the ADR with its measurement. *Files:*
  `src/view/mod.rs`, `src/view/pager.rs`, `tests/it/view_pager.rs`, `tests/it/view.rs`,
  `tests/it/org.rs`, `tests/it/epub.rs`, the docs. *Verify:* `cargo test -j 2 --test it first`,
  the four tests named above, and the time to the first page before and after on a
  pseudo-terminal (`pager.sh` on `faster-open`, at `docs/faster-open-measure/`).

## Done

- [ ] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [ ] Tests added, each seen failing without the change, on a pseudo-terminal unless said:
  - a long Markdown document: a page is sent while the status line says `opening…`, before any
    `page 1/`; then `page 1/N` with the whole file's count, and no page sent twice that did not
    change;
  - `G` typed at once, before the first page: the last page of the whole file shows;
  - `7g`, `+` and `/word` typed at once: page 7, `font 110%`, and a match past the start;
  - `q` typed at once on a document that takes a second to lay out: clv leaves before the layout
    ends, and no thread or worker of its own is left;
  - a document past 8 MiB of text: the first screen, then clv's error and its exit status, as
    today's;
  - a document of one page: printed, not paged, as today;
  - a long Org document and a book: `opening…`, then the whole file;
  - through a pipe and with `--pages 2`: the bytes that the build before printed;
  - unit: the first render takes the kept layout (a count of layouts), and a wrapper hands the
    way on.
- [ ] The four tests named in the requirements pass, unchanged.
- [ ] Manual: in kitty, `clv docs/architecture.md`: the first page shows at once with
  `opening…`, then `page 1/N` with no flash. Type `G` as it starts: the last page shows.
- [ ] Manual: in kitty at 80, 180 and 300 columns, and in tmux: the first screen has the pages
  that the whole layout's first screen has, in the same places.
- [ ] Manual: in a terminal without the graphics protocol (`--protocol ascii` in the pager): the
  same, as text cells.
- [ ] The ADR for `open_first` is written: the alternatives (keys that act on the stand-in, a
  count of pages that grows, wordcraft stopped after a page), and the times to the first page
  and to the whole layout, before and after.
- [ ] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

## Changelog

- 2026-12-19 — Draft (spec-new-auto, for review).
