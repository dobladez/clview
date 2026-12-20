# ADR-0055: A document shown alone keeps its layout for its first render

- **Status:** Accepted
- **Date:** 2026-12-19

## Context

A Markdown, HTML, Word, Org or epub document has no pages until it is laid out. clv read and laid
a document out to open it, kept the sizes of its pages, and let the layout go. The first render
read the file and laid it out again
([ADR-0005](0005-word-documents-through-wordcrafts-readers-layout-and-renderer.md)). ADR-0005 chose
that for a list: a list opens hundreds of documents, and a layout kept by each one, idle, was
about 180 MB for 519 pages.

The layout is most of what a document costs to open. ADR-0005 measured 67 ms to read a docx of 519
pages and 247 ms to lay it out. So a document shown alone took about twice the time that it needed,
and a file shown alone always renders at once.

When ADR-0005 was written, a backend could not tell a list's file from a file shown alone. It can
now: the viewer opens a list's file through `Backend::open_tile`
([ADR-0041](0041-a-books-tile-is-its-first-page-alone.md)), and a file shown alone through
`Backend::open_at`.

## Decision

- **A document opened through `open_at` keeps the layout that it was opened with**
  (`Document::opened` in `src/source/wordcraft.rs`). The first render, search or links that need a
  layout take it (`Document::laid`), and lay nothing out. The layout then lives as any layout
  does: with the renderer, or with the pool and the search that share it.
- **A document laid out again keeps its layout the same way** (`Document::at`): the pager asks
  for a new layout only to show it.
- **A list's file keeps no layout**, as before: `open_tile` keeps none. Nor does `Backend::open`,
  which gives no room. A backend that opens its file through another with no room (the tar
  backend, for a file compressed alone) does so for a list's file too, so `open` is the safe one.
- **A backend that shows its file as another's passes a tile on as a tile**: the Org and epub
  backends through `source::opened_through`, the external tools through `convert::Open`.

The layout is taken once, by the document that it was made for, so it is always the layout for
that document's values and room. Other values or another room make another document.

## Evidence

Apple M3 Max (14 cores), macOS 26.7.3, rustc 1.100.1, wordcraft at `bbe3547`. Release builds
(`cargo build --release -j 2`) of `main` at `3a419df` and of this commit; `main` at `f1f13c1`,
this commit's parent, has the same `src/` as `3a419df`. Other builds ran on the machine at the
same time.

The samples are synthetic. [`0055-measure`](0055-measure/) writes them, and `bench.sh` there times
a `clv` on them:

```sh
cd docs/adr/0055-measure
cargo run --release -- samples $S
(cd $S && for to in docx odt rtf; do textutil -convert $to long-word.html -output long.$to; done)
WINDOW="180 50" ./bench.sh 7 <clv> $S/long.md --pages 1    # a document, for a window of 180 by 50
./bench.sh 7 <clv> $S/list                                 # the list of 24 documents
```

`long.md`, `long.html` and `long.org` are the same 400 sections with 40 pictures, about 530 pages.
The Word documents are `long.html` through `textutil`, 270 to 410 pages. `book.epub` has 80
chapters, and `gallery.epub` 10,061 pictures. `architecture.md` is `docs/architecture.md` at
`3a419df`.

Wall time in milliseconds to show the first page (`--pages 1`), the median of seven runs with the
least and the most, and the median of the peak memory:

| Document | Before | After | Memory before | Memory after |
|---|---|---|---|---|
| `architecture.md`, 233 KB | 180 (170–340) | 110 (110–160) | 78 MiB | 73 MiB |
| `mid.md`, 102 KB | 110 (100–150) | 70 (70–70) | 64 MiB | 63 MiB |
| `long.md`, 678 KB | 570 (540–620) | 330 (320–350) | 190 MiB | 186 MiB |
| `long.html`, 781 KB | 590 (580–620) | 300 (290–410) | 189 MiB | 186 MiB |
| `long.org`, 683 KB | 610 (570–740) | 320 (320–480) | 195 MiB | 188 MiB |
| `long.docx`, 207 KB | 490 (480–510) | 260 (260–370) | 202 MiB | 203 MiB |
| `long.odt`, 167 KB | 450 (440–540) | 250 (240–330) | 174 MiB | 171 MiB |
| `long.rtf`, 1.9 MB | 430 (400–510) | 250 (230–290) | 176 MiB | 174 MiB |
| `book.epub`, 200 KB | 310 (300–410) | 190 (170–290) | 112 MiB | 108 MiB |
| `gallery.epub`, 3.9 MB | 710 (690–780) | 390 (380–570) | 208 MiB | 196 MiB |

The CPU time is within 30 ms of the wall time in every row. `/usr/bin/time` counts in steps of
10 ms.

What does not change, as the decision says:

| What | Before | After | Memory before | Memory after |
|---|---|---|---|---|
| The list of 24 documents | 1,920 (1,880–2,110) | 1,930 (1,900–2,300) | 79 MiB | 79 MiB |
| `long.rtf.gz`, a file compressed alone | 410 (400–450) | 400 (400–480) | 178 MiB | 180 MiB |

The pages are the same bytes before and after: `clv long.md --pages 1,300 --protocol kitty | md5`
gives one sum for both builds, and so does `long.docx`.

## Alternatives considered

- **Lay out again on the first render, as ADR-0005 chose**: right for a list's file, and twice
  the time for a file shown alone.
- **Keep the layout for a list's file too**: a list's tiles would render sooner, but every file
  opened would hold its layout until its tile renders, and a file whose tile is never reached
  would hold it for good. ADR-0005 measured 180 MB for one long document.
- **A store of layouts shared by the documents, with a limit**: it would serve a list too, but
  it needs a rule for what to let go of, and one file shown alone needs none of it.
- **Keep the layout in `Backend::open` too**: one method less to tell apart, but a backend that
  forgets to pass a tile on would make a list hold every layout. As it is, such a backend costs a
  second layout, as before, and no memory.

## Consequences

- **Positive:** a document shown alone opens in 50 to 65% of the time. The peak memory is the
  same or a little lower, since the first layout is no longer made and dropped beside the
  second.
- **Accepted:** a document that is opened and never rendered holds its layout until clv lets the
  document go. The pager renders a file that it shows at once, so that is an open that fails after
  the layout, or `--pages` that picks no page.
- **Accepted:** a list's file is still laid out twice for its tile, and so is a file compressed
  alone.
- **Follow-ups:** a list's tile laid out from the start of its file alone
  ([backlog](../backlog.md)).
- **Revisit when:** wordcraft can lay out a document's first pages alone, or a list is to keep
  its tiles' layouts.

## Update

**2026-12-19.** A review found one open that kept a layout nothing showed. The epub backend opens
a tile's book whole when the reader goes into it (`Whole::opened`). It opened the book with the
list's options, through `open_at`, and then laid it out again where the reader had changed the
width, the font size or the margin. With this decision, the first open kept its layout while the
second layout was made.

`Whole::at` now opens the book with the options that give the values wanted then
(`source::options_at`). The book is laid out once in that path, where it was laid out twice. The
other backends that show a file as another's have no such open: an Org document's tile is the
document itself, and the documents' backend lays it out again from its bytes.
`a_tile_opened_whole_is_laid_out_once_at_the_values_wanted_then` in `src/source/epub.rs` holds it.
