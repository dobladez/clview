# ADR-0047: Presentations drawn by deckcraft in a worker process, capped at 2 GiB and 5 s a request

- **Status:** Accepted
- **Date:** 2026-12-03

## Context

[Spec-0019](../specs/0019-show-powerpoint-presentations.md) shows a PowerPoint presentation as
pages, a slide each, through deckcraft: its readers of `.pptx` and of `.ppt`, its renderer, its
placement of text and links, and its count of animations. A presentation is untrusted input. The
spec asked what one can cost, and where each part of the work runs: in clv's own process, with a
cap on the file, or in a worker process.

In clv's own process, memory can't be capped: a Rust thread has no heap of its own to limit, and
an allocation that fails aborts the viewer. CPU time can't be capped on a thread either.
[ADR-0026](0026-an-svgs-html-labels-in-a-worker-process-capped-on-cpu-time-and-heap.md) built the
answer for any backend (`src/source/worker.rs`): clv run again as a worker, its heap capped by the
allocator and its CPU time by the kernel, killed past either.
[ADR-0027](0027-a-pdfs-text-read-in-a-worker-process-for-its-heap-cap.md) gave a worker a
document to hold, and [ADR-0031](0031-mermaid-diagrams-through-merman-in-a-worker-process.md) a
service that shares one worker among the files that need it.

## Decision

1. **deckcraft at `7c5bbeda349105b332b4174e7177c07a95f97796`**, from git, and craft-libs at
   `82ae5969349f2f70175011e01983eea32e4ae905`, which it brings. clv names six of its crates:
   `deckcraft-pptx`, `deckcraft-ppt`, `deckcraft-render`, `deckcraft-anim`, `deckcraft-model` and
   `deckcraft-text`. A slide goes to pixels through `deckcraft-render`, never through deckcraft's
   PDF export, which brings `craft-pdf` and deckcraft's patch of krilla.
2. **Everything deckcraft does runs in a worker process,** `clv --worker slides`: the read, the
   drawing, the placement of text and links, and the count of animations. clv's own process
   never calls deckcraft. The worker holds the presentation that it read last. The viewer gives
   each presentation a key, a number, and knows the key of the presentation that its worker
   holds. The worker answers one request at a time, each of a kind: open, draw a slide at a
   scale, a slide's text, a range's rectangles, a slide's links. A later spec adds its own kinds
   of request.
3. **One worker serves every presentation in turn,** as Mermaid's service shares its worker. The
   pager shows one file at a time, and the tiles of a list each need a read of their own. The
   worker is killed once idle for 10 s, and started again when it is wanted. The most that
   presentations cost at once is that worker's heap and stack, and the viewer's copy of a file
   while it gives it to the worker: 2 GiB, 64 MiB and 512 MiB. The viewer reads a file's bytes
   in the worker's turn, so it holds one copy at a time, however many presentations open at
   once. A presentation through a pipe adds its bytes, which the viewer keeps.
4. **The caps:**

   | Cap | Value | Why |
   |---|---|---|
   | A presentation's file | 512 MiB | deckcraft's own cap on one part of a package (`MAX_PART` in craft-pptx), which a video can reach. 22 times the largest real presentation measured. Past it, clv refuses the file and names the cap |
   | The worker's heap | 2 GiB | A read of 512 MiB of video takes 1.5 GiB, the file's bytes included. The costliest real presentation took its process to 1,085 MB, with the measure's own copy of the file |
   | CPU for a request | 5 s | The slowest real request took 678 ms (a slide drawn), and 891 ms on a loaded machine: more than five times either |
   | The wall clock of a request | 15 s | Three times its CPU time, as `worker.rs`'s `WALL` sets for every worker |
   | Workers killed in a row for one presentation | 3 | After that, the presentation's requests fail at once, and say why. Each kill costs at most 5 s of CPU |

5. **A presentation's file goes to the worker whole,** once for each worker that reads it. The
   viewer keeps where the bytes are, not the bytes: the file on disk, an archive's file read
   again from the archive, and a pipe's bytes alone in memory. A file read through `/dev` or
   `/proc` (`/dev/stdin`) is kept as a pipe's bytes, since its path opened again can go on from
   where the first read stopped. A path read again must still be a regular file, since opening a
   FIFO would wait for good. With the bytes goes the moment the date fields show, which the viewer
   reads from the clock once, when the presentation opens: each worker that reads it again shows
   the same date, on its pages and in its text. The worker sets a request's CPU budget before it lets go of the presentation it holds, and
   it lets go of it before it reads the next one's bytes. It lets its copy go once the
   presentation is read. deckcraft keeps no part that it doesn't draw: a presentation of
   256 MiB of video holds 0.7 MiB once read.
6. **The search takes a slide's text as one chunk,** as it takes a PDF's page. So the viewer
   knows the chunks when the presentation opens, and asks the worker nothing for them. The
   [spec](../specs/0019-show-powerpoint-presentations.md) asked for a paragraph a chunk, which
   needs the paragraphs of every slide counted when a presentation opens. That count took 601 ms
   on the costliest real presentation, which the first page would wait for.
7. **What deckcraft brings from crates.io where its own workspace patches it:**
   `epaint_default_fonts`, `emath` and `ecolor`, at 0.37.0. deckcraft's workspace patches them to
   its fork of egui. The sources of `emath` and `ecolor` are the fork's, byte for byte. The fonts
   of `epaint_default_fonts` are the fork's, and its code differs only for wasm. The pin's test
   requires these three from crates.io at 0.37.0, and fails on any other crate that deckcraft
   patches.
8. **ICU moves down:** craft-libs asks for ICU `~2.3`, so `icu_locale_core` goes from 2.4.0 to
   2.3.0 in `Cargo.lock`, and `icu_provider` from 2.4.0 to 2.3.1. Blitz asks for `^2.3`. They move
   back once craft-libs moves past `~2.3`.
9. **fontconfig's bindings come back to `Cargo.lock`, loaded at run time.** deckcraft finds the
   system's fonts through craft-libs, whose `system` feature turns on fontique 0.11's
   `fontconfig-dlopen`. So `yeslogic-fontconfig-sys`, `dlib`, `libloading` and `objc2-core-text`
   are in the lock again, which [ADR-0026](0026-an-svgs-html-labels-in-a-worker-process-capped-on-cpu-time-and-heap.md)'s update took out for Blitz. The bindings' `dlopen`
   feature is on, so nothing links fontconfig, and the static Linux build links (Evidence).
   `tests/it/resvg.rs` checks that Blitz's crates reach none of these bindings, and that the
   bindings, where they are built, have `dlopen`.

## Evidence

Measured on 2026-12-03 on an Apple M3 Max (14 cores, 36 GiB), macOS 26.7.3, Rust 1.100.1, with
deckcraft and craft-libs at the commits above. The machine was idle (a load of 3) unless a line
says otherwise.

[`0047-measure/`](0047-measure/) is a crate of its own, with deckcraft at the pin. Build it with
`cargo build --release` there.

- `measure gen <kind> <n> <out.pptx>` writes a hostile presentation. Its source lists the kinds.
- `measure read <file>…` reads each presentation as the backend does. Then for each slide, it
  draws it 1440 pixels wide, places its text and links, and counts its clicks. It prints the time
  and the heap of each part, the worst slide's for the slides.

Hostile presentations, one `measure read` each:

| What (`gen` kind and `n`) | File | Cost |
|---|---|---|
| One slide of 20,000 empty shapes (`empty 20000`) | 23 KiB | read: 43 ms and 173 MiB |
| Five slides of 20,000 text boxes (`crowded 5`) | 859 KiB | read: 1.06 s and 1.57 GiB, 912 MiB held after; placing one slide: 276 ms |
| A table of 300 × 300 cells (`table 300`) | 116 KiB | read: 570 ms and 2.0 GiB; draw: 1.4 s; place: 2.4 s and 811 MiB |
| Four slides of 90 MiB of spaces each (`bombs 4`) | 384 KiB | read: 92 ms and 873 MiB |
| One paragraph of 1 MiB (`text 1024`) | 28 KiB | draw: 2.1 s and 421 MiB; place: 1.9 s and 401 MiB. 256 KiB (`text 256`): 0.3 s |
| 50 shapes with the widest glow, shadow and soft edge (`blur 50`) | 23 KiB | draw: 0.9 s and 481 MiB |
| A picture 11,585 pixels square (`picture 11585`) | 27 KiB | draw: 0.3 s and 896 MiB |
| Pictures 8,192 pixels square (`pictures 8192`) | 53 KiB | draw: 1.3 s and 450 MiB |
| A path of 1,000,000 points (`path 1000000`) | 8.0 MiB | read: 541 ms and 619 MiB |
| 10,000 slides (`slides 10000`) | 8.4 MiB | read: 287 ms and 209 MiB, 100 MiB held after; placing every slide: 168 ms |
| 100,000 animation steps (`anims 100000`) | 214 KiB | read: 112 ms and 84 MiB; counted: 1.5 ms |
| 128 MiB and 256 MiB of video, stored (`media 128`, `media 256`) | 128 MiB, 256 MiB | read: 257 MiB and 513 MiB, twice the file over its bytes; 0.7 MiB held after |
| Groups nested 500 deep, an element 100,000 deep, XML cut short or never closed, a part that inflates past 600 MiB | 22 to 619 KiB | the slide is left out, said as lost |

deckcraft allows 20,000 shapes a slide, 10,000 slides, 96 MiB of XML a part and 2 GiB in all. So
a file of a few megabytes can ask for terabytes of heap. A cap on a file's XML can't bound it:
the heap runs from 2.4 times the XML (spaces) to 1,270 times (empty shapes). The text's cost grows
faster than its length: 256 KiB of one paragraph took 0.3 s to draw, and 1 MiB took 2.1 s.

148 real presentations, the owner's own, kept private (102 `.ppt`, 45 `.pptx`, one `.pot`; 4,035
slides; files of 1.2 MiB at the median and 23 MiB at most):

| Part, for each presentation | Median presentation | Costliest presentation |
|---|---|---|
| Read | 3 ms, 5.9 MiB | 150 ms, 95 MiB |
| Its slowest slide drawn | 74 ms, 31 MiB | 678 ms, 683 MiB |
| Its slowest slide's text and links placed | 0.6 ms, 0.2 MiB | 29 ms, 1.7 MiB |
| Every slide placed, in turn | 5 ms | 601 ms (127 slides); the 113-slide presentation, 61 ms; the 176-slide one, 54 ms |
| Its slowest slide's clicks counted | 0 ms | 0.1 ms |
| The measure's process (`/usr/bin/time -l`) | 122 MB | 1,085 MB |

None panicked, and deckcraft left out no slide and gave no warning. 21 of them have links, and 24
have clicks of animation. On the same day, under a load of about 50, the slowest slide took
891 ms and the slowest read 421 ms.

What the backend adds to the release binary: [`binary.patch`](0047-measure/binary.patch) is a
backend that links both readers, the renderer, the placement and the count of animations. Apply
it to clv as its header says, move ICU down as Decision 8 says, and build `--release` with and
without the `slides` feature. clv grows from 113,419,696 to 119,536,608 bytes: 6.12 MB, 5.4%.
Stripped, it grows by 5.36 MB. Built alone, the probe of 2026-11-30 was 11.9 MB. The build adds 56
crates to `Cargo.lock`, `fontique` 0.11.1 among them, beside the 0.12 that Blitz brings, and moves two of ICU down.

Linux without fontconfig: the release builds clv for Linux static, on musl. So the measure crate
was built the same way, in Alpine 3.24.4 under Docker, with no fontconfig and no fonts installed:

```sh
docker run --rm -m 8g -v "$PWD":/work alpine:3.24 sh -c 'apk add rust cargo && cd /work &&
  RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --target aarch64-alpine-linux-musl'
```

The binary was static (`static-pie linked`). It read and drew three presentations of `gen`
(`slides 3`, `table 30`, `text 256`). Their text was drawn in deckcraft's own fonts, and nothing
panicked. The read and the draw took the times that they take on macOS. A container with 1 GiB
of memory could not build the crate.

deckcraft finds the system's fonts in two ways. craft-libs scans the font folders itself
(`font_dirs`, with its own reader of `fonts.conf`), as fontdb does for the labels. fontique also
asks fontconfig, which it loads at run time (`dlopen`), and which a static binary can't load
([ADR-0026](0026-an-svgs-html-labels-in-a-worker-process-capped-on-cpu-time-and-heap.md)'s update). The same binary then drew `slides 3` with its theme's font changed to
DejaVu Serif, before and after `apk add fontconfig font-dejavu`. The slide's text covered 543
pixels before, as with deckcraft's own font, and 681 after. So the static binary uses the
system's fonts where they are installed, and deckcraft's own where none are.

## Alternatives considered

- **deckcraft in clv's own process, with a cap on the file and its XML:** no cap on the file
  bounds the heap or the time, above. An allocation that fails would abort the viewer, and a
  slow slide would hold a render thread for as long as it takes.
- **A worker for each presentation,** as the PDF's text has one for each search: a list of
  presentations would start a worker for each tile, against `MAX_WORKERS`, and each would hold up
  to 2 GiB.
- **Two workers, one to draw and one for the text and the links:** the worst total heap goes to
  4 GiB. A search's request waits behind a slide being drawn: at most 678 ms for a real slide.
- **A paragraph a chunk, counted when a presentation opens:** the count costs up to 601 ms of the
  worker's time, before the first page or behind it, for a search that the reader may never
  start.
- **Leave a package's video out before deckcraft reads it:** the read would cost the file's bytes
  once, not three times. It takes a zip written again in the worker. A presentation of video
  past 512 MiB is past deckcraft's own cap on a part anyway.
- **The PDF export, then the PDF backend:** it brings `craft-pdf` and deckcraft's patch of krilla,
  and the text and links would be the PDF's, not the slide's.

## Consequences

- **Positive:** no presentation costs the viewer more than the worker's caps. A slide that a cap
  stops costs that page alone. The worker holds the presentation, so a page needs no read, and
  a presentation laid out again with the same key needs none either.
- **Accepted:**
  - The first page of a presentation waits for a worker to start and to read it: a few
    milliseconds, and 150 ms for the slowest real read.
  - A presentation shown again after the worker went idle is read again.
  - A list of presentations reads each one in turn, in one worker.
  - A file past 512 MiB is refused.
  - A slide past a cap is a failed page, though PowerPoint may show it.
  - A match on WordArt that a warp bends tints the whole box the warp bends it within. deckcraft
    maps the glyphs through the warp in its renderer alone, from their outlines, and copying that
    is rejected ([A presentation's text](../architecture.md#a-presentations-text-deckcraftrs)).
- **Follow-ups:** a fallible render in deckcraft (a `try_render_slide`) would replace the read of
  its counter of panics. Leaving video out before the read would let a larger file open. A public
  mapping of a text's characters through its warp would let a match on bent text be its own.
- **Revisit when:** deckcraft's pin moves (measure again with `0047-measure/`), a presentation of
  the owner's takes more than half of a cap, or Spec-0020's requests need more than one
  presentation held at once.

## Update 2026-12-04: the steps of animations, and their cap

[Spec-0020](../specs/0020-show-a-decks-animation-steps-and-speaker-notes.md) shows each click of a
slide's animations as a page of its own. The worker counts the clicks of every slide for it
(`STEPS_OF`), and draws a page at a step. Both stay in this worker, under its caps. Measured on
2026-12-04 on the same machine, under a load of about 8, with deckcraft at the same pin.

`measure` counts every slide's clicks as `STEPS_OF` does, and draws the slide with the most clicks
at its last step as the worker does. `measure gen clicks <n>` writes `n` slides of 1,000 clicks each:

| What (`gen` kind and `n`) | File | Cost |
|---|---|---|
| 10 slides of 1,000 clicks (`clicks 10`) | 235 KiB | read: 109 ms and 81 MiB; all counted: 1.5 ms; the last step drawn: 0 ms |
| 100 slides of 1,000 clicks (`clicks 100`) | 2.1 MiB | read: 1.07 s and 791 MiB; all counted: 14 ms |
| 100,000 clicks on one slide (`anims 100000`) | 214 KiB | deckcraft keeps 10,000 of them; all counted: 1.6 ms, 4.2 MiB; the last step drawn: 1 ms, 4.7 MiB |

The count costs 14 ms for 100,000 clicks, and the read costs about 8 KiB of heap for each click. So
the worker's heap bounds the clicks of a presentation it can read to about 250,000, and their count
to well under its CPU time.

What the pages cost the viewer, measured with `clv` built for the tests (`dev`, optimized), on
`clicks 100` in the pager on a pseudo-terminal, quit after 15 s (`/usr/bin/time -l`, the viewer's
own peak memory footprint, without the worker's):

| Steps | Pages | The viewer's peak | CPU time |
|---|---|---|---|
| Off | 100 | 19.0 MB | 1.14 s user |
| On, at the cap of 10,000 | 10,100 | 16.8 MB | 1.16 s user |
| On, the cap lifted for the measure | 100,100 | 21.3 MB | 1.11 s user |

A page costs the viewer about 50 bytes, so the cap doesn't guard the viewer's memory. It guards
what a page costs elsewhere: a search asks the worker for each page's text, and a reader goes through
the pages one by one. `MAX_STEP_PAGES` is 10,000, as many as the slides that deckcraft takes
(`MAX_SLIDES`): a presentation's steps never more than double the pages it may have, and a step
fits in the 16 bits that a place packs it in (`Slides::anchor`). The owner's real presentations
were not measured again for the steps: 24 of the 148 have clicks (Evidence).

