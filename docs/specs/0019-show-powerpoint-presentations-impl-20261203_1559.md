# Spec-0019: implementation notes (2026-12-03)

Notes made while implementing [Spec-0019](0019-show-powerpoint-presentations.md): decisions,
changes from its plan, surprises, and what a later reader would want.

## Tasks and Done, written here

The spec left `## Tasks` and `## Done` as the template has them. They were written when the spec
was claimed: five tasks, the ADR's measurements first, then the pages, a slide's warnings, the
search and the links, each a commit.

## deckcraft at the pin, read against the spec

deckcraft at `7c5bbeda349105b332b4174e7177c07a95f97796` has every function the spec names:
`deckcraft_pptx::is_encrypted`, `import_report` and `export`; `deckcraft_ppt::import_checked`;
`deckcraft_render::render_slide`, `panics_caught` and `place_slide_with`; `RenderOpts { edit }`;
and `deckcraft_text::TextLayout::selection_rects`.

- `render_slide` catches a panic itself, and gives an opaque white image the size of the output.
  `place_slide_with` catches none: the backend catches its panics.
- `place_slide_with` leaves out hidden shapes, charts and ink, and places nothing more than 32
  groups deep.
- `Action` has a variant the spec doesn't name, `PlayMedia`: a shape that plays its media when it
  is clicked.
- deckcraft-render builds vello_cpu 0.2 with its `multithreading` feature; `RenderOpts::threads`
  at 0 draws on the caller's thread.

## Task 1: Measure deckcraft, and its ADR

As planned, with three changes from the team lead's review of the measurements:

- The cap on a file went from 128 MiB to 512 MiB, deckcraft's own cap on a part. A presentation
  with video reaches it. Its read costs about three times the file, and deckcraft then holds
  0.7 MiB of a presentation of 256 MiB of video.
- One worker serves every presentation, so presentations take at most 2 GiB of heap in all.
- A slide's text is one chunk of the search. A count of each slide's paragraphs took 601 ms on
  the costliest real presentation, and the first page would wait for it.

The key of a presentation is a number that the viewer gives, not a hash of the file.

Surprises: the measure crate didn't build in a container with 1 GiB of memory, and built with
8 GiB. The static musl binary uses the system's fonts where they are installed.

These notes were written in Task 2's commit, since Task 1's commit left them out.

## Task 2: A presentation as pages, drawn in a worker

- The service knows the key of the presentation that its worker holds, so a request names no
  presentation. A worker that holds none answers `NOT_HELD`, and gets the bytes again.
- A tile needs no `open_tile`, since the worker reads a presentation whole either way.
- The tests on a pseudo-terminal are in `tests/it/deckcraft.rs`, not in `tests/it/view_pager.rs`.
  Only that file may name deckcraft, and it writes the presentations. `view_pager.rs` gives them
  `Session::pid`. The spec's Verify lines now say so.
- A file not in the task's list: `src/source/head.rs`, whose doc comment now names presentations.
- The unit tests share six places for their workers. A service's worker stayed 10 s after its
  test, and other modules' tests then found no place. Each test now lets go of its worker
  (`Service::end`).
- The shape of a page's PNG didn't test `Source::size`, since the worker draws a slide at its own
  size. The test now checks the cells that a page is placed in too.
- Without `deferred`, a presentation that deckcraft refuses loses its tile in a list.
- Four tests of other parts failed once deckcraft was in the build, and changed with it. Files not
  in the task's list: `tests/it/view.rs`, `tests/it/wordcraft.rs`, `tests/it/gridcraft.rs`,
  `tests/it/resvg.rs`, `tests/it/fixtures.rs`, and ADR-0026.
  - `view.rs`'s list of what clv shows now has presentations.
  - wordcraft and gridcraft patch `emath`, `ecolor` and `epaint_default_fonts` too, which deckcraft
    builds from crates.io. Their pin tests now look only at what their own crates are built with
    (`fixtures::built_with`, moved there from `deckcraft.rs`). `CONTRIBUTING.md` says so.
  - deckcraft's fonts bring fontconfig's bindings back to `Cargo.lock`, with `dlopen`, so nothing
    links fontconfig. `resvg.rs`'s test now checks that Blitz's crates reach none of them, and that
    the bindings, where built, have `dlopen`. ADR-0047's Decision 9 and an update to ADR-0026 say
    so.
  - A surprise: the static musl binary found DejaVu through craft-libs' own scan of the font
    folders, not through fontconfig, which a static binary can't load. ADR-0047 now says so.
- The narrowed pin tests of wordcraft and gridcraft weren't seen failing after the change. A crate
  that their workspaces patch can't be brought into their own crates' graph from clv. They share
  `built_with` with the font test and deckcraft's pin test, which were seen failing.

Each test, with what was reverted and how it failed:

| Test | Reverted | How it failed |
|---|---|---|
| `three_workers_killed_in_a_row_on_a_presentation_end_what_is_asked_of_it` | the check of `MAX_KILLS` | the fourth request went to a worker again |
| `a_worker_that_holds_no_presentation_is_given_it_again` | the handling of `NOT_HELD` | the slide wasn't drawn |
| `a_presentation_whose_file_changed_since_it_opened_fails_its_requests` | the check of the length and the hash | the changed file was given to the worker |
| `an_answer_cut_anywhere_is_refused` | `split_at_checked`, as `split_at` | a panic, `mid > len` |
| `a_slides_size_in_pixels_is_held_to_the_caps` | the cap on a slide's pixels | 15,360 pixels square was allowed |
| `a_package_is_a_zip_with_ppt_files_first_or_named_so` | a package known by its name | `talk.pptx` wasn't a package |
| `a_zip_another_backend_knows_is_not_one_whatever_its_name` | the check for another backend's zip | an epub named `.pptx` was a package |
| `a_compound_file_is_a_presentation_only_when_named_so` | the 97-2003 names | `old.ppt` wasn't a presentation |
| `the_worker_reads_a_presentation_and_draws_its_slides` | the worker's answer to a compound file named as a package | the 97-2003 reader's message came instead |
| `a_presentation_is_a_page_for_each_slide_at_its_size` | `Source::size`, as the width twice | both pages had cells of the same shape |
| `a_slides_text_is_drawn` | the pixels made white after the render | 0 dark pixels |
| `a_presentation_is_known_by_what_it_holds_and_others_named_so_are_not` | the backend asked after the Word backend | a pptx named `.docx` wasn't shown |
| `a_presentation_whose_first_part_is_a_pdf_is_still_one` | a package known by its name | the file wasn't two slides |
| `a_powerpoint_97_2003_presentation_is_one_by_its_name` | the 97-2003 names | the file wasn't shown |
| `a_compound_file_named_as_a_package_is_protected_or_not_a_presentation` | the kind for a compound file named as a package | `not a file clv shows` |
| `a_presentation_deckcraft_refuses_costs_that_file_alone` | the check for no slides; then `deferred` | `no pages to show`; then the refused file lost its tile |
| `in_a_list_a_presentation_is_its_first_slide` | the 97-2003 names | `d.pps` was left out |
| `a_presentation_shows_through_a_pipe_in_an_archive_and_as_text_cells` | a pipe's bytes kept; then an archive's way to read again | `not a file`; then `none of the 1 files can be shown` |
| `a_presentation_past_512_mib_is_refused` | the cap on the file | deckcraft was given the file |
| `past_the_workers_heap_or_its_cpu_time_a_presentation_or_a_slide_fails` | the heap at 16 GiB; then the CPU time at 60 s | the crowded presentation was shown; then the slow slide was drawn |
| `a_worker_draws_the_slides_and_goes_once_idle` | `IDLE` at 120 s | the worker outlived its idle time |
| `a_lists_presentations_share_one_worker` | a service for each presentation | six workers at once |
| `every_deckcraft_crate_is_from_the_pinned_commit_and_of_what_it_patches_only_egui_fonts_and_maths_are_built` | `emath` patched to a copy on disk | `emath` wasn't from crates.io |
| `nothing_but_this_backend_names_deckcraft` | `deckcraft` in a comment of `src/source/zip.rs` | named there |
| `the_labels_fonts_come_without_fontconfig` (`resvg.rs`) | Blitz's `system-fonts` on; then fontique 0.11 patched to a copy whose `fontconfig-dlopen` leaves `dlopen` off | fontconfig in Blitz's build; then fontconfig linked |

## Task 3: A slide's warnings

- deckcraft's list of the slides that it left out names each by its part (`ppt/slides/slide2.xml`)
  or its number (`slide 257`). The worker words each: `a slide that deckcraft couldn't read is
  left out: …`. What deckcraft cut at its limits is already in words.
- A presentation set to show without animation (`show.without_animation`) has no clicks, as
  PowerPoint plays none. The spec doesn't say so: it is here, in usage, and in a test.
- deckcraft refuses a presentation of more than 10,000 slides (`import_report`'s check), and
  doesn't cut it. Usage's Limits said that it cut it, and now says that it refuses it.
- The count of clicks runs under its own `catch_unwind`: a panic there costs the warning, not
  the slide.
- A file not in the task's list: `docs/architecture.md`, whose item for a presentation now names
  `slide_warnings` and `panicked`.
- The words of the warnings are the spec's drafts, `hidden slide` and `3 clicks of animation`
  (`1 click of animation` for one). The open question stays for the owner.

Each test, with what was reverted and how it failed:

| Test | Reverted | How it failed |
|---|---|---|
| `a_hidden_slide_keeps_its_place_and_says_so` | the check of `hidden` | no warning |
| `a_slides_page_says_how_many_clicks_its_animations_wait_for` | every step counted; then the check of a show without animation | `3 clicks` and a third page's `1 click`; then the clicks said in a show without animation |
| `what_deckcraft_says_on_reading_comes_with_the_first_page` | the read's warnings put on page 0 | no warning |
| `a_render_that_panicked_is_told_from_a_white_slide` | the count's rise, as `>=` | a white slide without a panic read as one |

## Task 4: Search a presentation's text

- The worker takes two new requests, `TEXT` (5) and `RECTS` (6), answered `TEXT_READ` (5) and
  `PLACED` (6). The numbers of the earlier kinds stay. Each request has the same 5 s CPU cap as a
  draw.
- The worker keeps the slide that it placed last (`Held::placed`), with where each paragraph
  starts in the slide's text. A search asks for a slide's text and then for its matches, so the
  matches of one slide cost one placement. The placement is dropped when another presentation is
  read.
- `selection_rects` is asked for each paragraph alone. Across a paragraph's end, deckcraft adds a
  box 6 points wide for the break, which no text shows.
- The reader's words for a slide's text follow the PDF's: `slide 2's text took too long to read`,
  `… took too much memory to read`, `deckcraft failed on slide 2's text`. `said` now takes what a
  request is for (`For`), so a worker that can't start for a search says `read`, not `draw`.
- The hostile slide for the test: the 3 MiB slide of words of the draw test is placed in 5.8 s, at
  the cap, and its text is past 1 MiB anyway. The search said `slide 2 has more text than a search
  keeps of one slide`. Measured in the unit test build on this Mac, each placement alone:

  | Slide | Read | Placed | Text |
  |---|---|---|---|
  | 3 MiB of words | | 5.8 s | 3.1 MB |
  | 900 KiB of words, with and without shrink on overflow | | 0.6 to 0.9 s | 0.9 MB |
  | 90,000 paragraphs | | 1.6 s | 0.9 MB |
  | a table of 300 × 300 cells | | 2.3 s | 0.18 MB |
  | four tables of 300 × 300 cells | 5.0 s | 11.0 s | 0.72 MB |
  | 50,000 runs, each its own size or font | 66 to 71 ms | 0.2 to 0.6 s | 0.06 MB |
  | mixed scripts (Latin, Hebrew, Arabic, CJK, Devanagari, emoji) | 2.5 ms | 11.2 s | 0.81 MB |
  | CJK alone | 2.5 ms | 0.7 s | 0.96 MB |

  A table's cells are capped at 100,000 by craft-libs, and four tables read at the open's own cap.
  Mixed scripts are read in 2.5 ms and placed in 11.2 s, so the test uses them, 19,000 times over,
  some 1 MB.
- Not done: a total time for a presentation's search, as a PDF has (120 s). The spec doesn't ask
  for it, and `Esc` ends the search. A search over a presentation whose every slide takes 4.9 s
  would read on for that long, taking turns with the renders for the worker.
- `Texts::fingerprint` stays `None`: nothing lays a presentation out again yet (Spec-0020).
- Files not in the task's list: `src/source.rs` (`mod texts` and `Got`'s `cfg` take the `slides`
  feature), `docs/architecture.md`, `CONTRIBUTING.md`, `CHANGELOG.md`.

Each test, with what was reverted and how it failed:

| Test | Reverted | How it failed |
|---|---|---|
| `the_worker_reads_a_slides_text_and_places_its_matches` | the `PlacedText`'s transform | the rectangles in the text's own space, at the slide's top left |
| same | the cut at the slide's edge | the rectangle to 1112 points on a slide 960 wide |
| same | the line break between paragraphs counted | the rectangles one character off, and on the next paragraph |
| `what_the_worker_answers_of_a_slides_text_is_checked_and_a_slide_it_dies_on_costs_that_slide` | the check that the text is UTF-8 | `Ok("��")` |
| same | the check that a rectangle's sides are numbers | `Ok([(2, [1.0, 2.0, NaN, 4.0])])` |
| same | the check that the rectangles aren't cut short | `Ok([(0, [0.0, 0.0, 0.0, 0.0])])` |
| `slash_searches_a_presentations_text_and_tints_each_match_where_it_is` | `Slides::texts` | no search: the matches never counted |
| same | the `PlacedText`'s transform | `tinted where no Zebra is` |
| `a_slide_past_the_workers_caps_costs_the_search_that_slide` | the CPU cap of `TEXT`, to 60 s | the slide read whole: `/after 1/1`, no page unread |


## Task 5: Follow a presentation's links

- The worker answers a new request, `LINKS` (7), with a new answer, `LINKED` (7). The kinds before
  them keep their numbers. It places the slide through `Held::placed`, so a search and the links
  share one placement of the slide.
- `place_slide_with` gives a `PlacedLink` for each line of a linked run (`text: true`), and one for
  each shape that a click acts on (`text: false`). clv joins the boxes that follow each other with
  the same shape and an equal `Hyperlink`, which deckcraft derives `PartialEq` for. A shape's
  action stays one link, its box.
- Where a link leads is decided in the worker, since only it holds the slides' ids. Each kind of
  `Action` at the pin:
  - `Slide`: the page of the slide whose `id` it names, or said, if the presentation has none.
  - `NextSlide`, `PreviousSlide`, `FirstSlide`, `LastSlide`: that page; past the ends, said.
  - `Url`: a `Web` where it starts with a scheme, whatever the scheme, as the Word backend does. The
    viewer opens only `http`, `https` and `mailto`. Else a `File`, its path and its name
    percent-decoded where that gives UTF-8.
  - `EndShow`, `LastViewed`, `CustomShow` (its name cut to 64 bytes), `Program`, `PlayMedia`: an
    `Other`, said. The spec names the first four; `PlayMedia` is said the same way.
- deckcraft's reader drops a macro and an action it doesn't know. A link's sound is never played:
  clv reads no sound field of a `Hyperlink`.
- `Ask::Name` is answered with no place (`Ok(None)`): a presentation has no named places within
  it. Another presentation's link with a `#name` opens that file at its first page, and the viewer
  says that the name isn't there.
- The percent-decoder is a private `decoded` in `deckcraft.rs`. The Word and epub backends each
  have their own, and a backend never uses another's code.
- `rects_of` (a search's matches) and the links share `on_slide`, the cut of a rectangle to the
  slide.
- A 97-2003 presentation gives no links, since deckcraft's reader of them reads none. The worker
  answers an empty list for its slides.
- Files not in the task's list: `src/source.rs` (`Told`'s and `Target`'s `cfg` take the `slides`
  feature), `docs/architecture.md`, `CONTRIBUTING.md`, `CHANGELOG.md`.

Each test, with what was reverted and how it failed:

| Test | Reverted | How it failed |
|---|---|---|
| `a_slides_links_are_its_text_links_joined_and_its_shapes_actions` | the boxes of one hyperlink joined | 4 links, not 3: the hyperlink that wraps as two |
| same | the cut at the slide's edge | 4 links, not 3: the shape off the slide kept |
| `a_slides_links_and_a_links_rectangles_are_held_to_the_contracts_limits` | the cap of `MAX_LINKS` | 1,031 links, none counted as more |
| same | the cap of `MAX_LINK_RECTS` | the answer refused by the reader: a link of more than 64 rectangles |
| `each_action_leads_where_it_says_and_the_shows_own_are_said` | the check that a page is a slide | the next slide after the last went to page 4 of 3 |
| same | the path percent-decoded | `../a%20talk.pptx`, not `../a talk.pptx` |
| same | the cut of a custom show's name | the name whole, 128 bytes |
| `links_written_read_back_and_an_answer_cut_anywhere_is_refused` | the check that a rectangle's sides are numbers | a `NaN` rectangle read |
| `f_follows_a_slides_links_to_slides_and_files_and_says_the_shows_own` | `Slides::links` | no labels |
| same | the boxes of one hyperlink joined | never 7 labels: the hyperlink that wraps is two links |

## Done, checked

- The gates passed before the last task's commit, each under a `timeout`: `cargo fmt --check`,
  `cargo clippy --all-targets -j 2 -- -D warnings`, and `cargo test -j 2` (734 unit tests, 13 of
  the docs, 398 of `tests/it`).
- The branch adds 37 tests. Each is in a table above, with what was reverted and how it failed.
- The manual check in kitty is the owner's, and stays open. So the spec stays `Implementing`.
- The docs: `CHANGELOG.md` has one line for presentations, and `docs/usage.md` says what clv does
  with them (Presentations, the search, the links, which files, Limits). `docs/architecture.md`
  names the code, and ADR-0047 is in the ADR index. README's Plans had no bullet for
  presentations, so none comes out.
- Not done, for a later spec or the backlog: a total time for a presentation's search, as a
  PDF's search has (Task 4).

## Codex review, round 1

Codex reviewed Tasks 1 and 2, and found 11 things to fix. They are one commit, made after Task 5,
since the review reached the implementer after Task 5's commit. Each fix holds for the requests of
Tasks 3 to 5 too (`TEXT`, `RECTS`, `LINKS`): those go through the same `Service::ask`.

1. Several tiles could each read a file of 512 MiB before the service's lock. `Service::open` now
   reads the bytes in the turn, so the viewer holds one presentation's bytes at a time. ADR-0047's
   Decision 3 says so, and adds the bytes of a presentation through a pipe, which the viewer keeps.
2. The viewer narrowed a slide's size to `f32` before it counted the pixels, and the worker counts
   them from `f64`. `Deck` now keeps the worker's `f64` size (`Summary`), and narrows it only for
   `Source::size`.
3. `/dev/stdin` redirected from a file was read again by its path, which on macOS goes on from
   where the head was read. `Input::is_a_file` is now `Input::on_disk().is_ok()`, which refuses
   paths under `/dev` and `/proc`. It fixes the Org backend too, which read its document without
   its first 1,024 bytes: `CHANGELOG.md` has a line under `Fixed`.
4. The worker read a new presentation's bytes while it held the old one. `Session::coming` tells a
   session a request's kind before its payload is read, and `Held` lets go of what it holds there.
5. A worker that couldn't be started counted as a kill on the presentation. `Failed` now tells a
   worker lost on a request (`Lost`) from one never asked (`Unasked`), and only `Lost` counts. A
   worker gone between requests (`Link::gone`) is started again, and not counted either.
6. Answers changed the state before they were checked. `Service::ask` now takes a `take` that reads
   the answer within the turn. An answer `take` refuses lets the worker go, holds nothing, and
   counts against the presentation. A read again must say what the first read said, and a
   `NOT_HELD` must be empty. A worker that says `NOT_HELD` again after it was given the
   presentation is let go of too.
7. `Session::pid` in `tests/it/view_pager.rs` is now `cfg(feature = "slides")`, as its only caller
   is. It was not built locally: CONTRIBUTING says not to build other feature sets, so CI's
   nightly run (or `gh workflow run CI`) checks it.
8. Without an idle timer, `answered` let the worker go within the turn, between the read again and
   the request. `answered` is now called once, at the end of each turn.
9. A zip whose only `ppt/` names were directories' entries was claimed. A name that ends with `/`
   no longer counts.
10. An empty zip starts with the end of its directory (`PK\5\6`), not `PK\3\4`. Named as a
    presentation, it is now deckcraft's, which says `missing or unreadable ppt/presentation.xml`.
11. The check of fontconfig's bindings found them by their id's spelling. It now finds the packages
    by name, then their resolve nodes by exact id (`nodes_named`).

A change to the tests that the fixes needed: an answer that isn't one now costs a worker, so the
test of a slide's text that `Mangles` answers reads slide 3 again before its links, to keep the
kills under three. The unit tests that start workers now take turns (`serial`): with the new tests,
they took more than the six places the unit tests' workers share.

Each test, with what was reverted and how it failed:

| Test | Reverted | How it failed |
|---|---|---|
| `a_presentations_bytes_are_read_in_the_services_turn` | the bytes read before the turn | one read of two outside the turn |
| `a_slides_pixels_are_counted_as_the_worker_counts_them` | the size narrowed to `f32` | `deckcraft failed on this slide`, where it draws 800 × 423 |
| `a_worker_told_a_presentation_comes_lets_go_of_the_one_it_holds` | `Held::coming` | the presentation still held |
| `a_session_is_told_of_a_request_before_its_payload_is_read` | `coming` called after the payload | told after 41 and 82 bytes, not 1 and 42 |
| `a_worker_that_cant_be_started_or_is_gone_between_requests_is_no_kill` | an unasked request counted | `deckcraft was stopped 3 times in a row` |
| same | `Link::gone` not asked | `deckcraft failed on this slide`, where it draws |
| `an_answer_that_isnt_one_lets_the_worker_go_and_counts_against_the_presentation` | a read cut short, held and refused | the worker kept, the presentation held |
| same | an answer `take` refuses, refused | the worker kept |
| same | a read again not compared with the first | the slide drawn |
| same | a `NOT_HELD` with something in it taken | the presentation read 3 times, not 2 |
| `without_an_idle_timer_a_slide_is_drawn_by_the_worker_given_its_presentation` | `answered` in the read | `deckcraft failed on this slide` |
| `a_package_is_a_zip_with_ppt_files_first_or_named_so` | directories' entries counted | `talk.zip` of folders claimed |
| `an_empty_zip_named_as_a_presentation_says_why_it_shows_nothing` | the empty zip's signature | `nothing in it that clv shows` |
| `a_presentation_through_dev_stdin_from_a_file_is_read_whole` | `is_a_file` as before | `invalid Zip archive` |
| `an_org_file_through_dev_stdin_from_a_file_is_read_whole` | `is_a_file` as before | nothing of the document shown |
| `a_packages_nodes_are_found_by_its_name_whatever_its_id_says` | the id's spelling | the bindings from a path not found |

## Codex review, round 2

Ten findings, each fixed in this commit:

1. A hyperlink on a word that wraps where it has no break got a box on its first line alone:
   deckcraft finds a linked run's line by the run's first character, with the line's end counted
   in. `links_of` no longer takes deckcraft's boxes for text. A link's rectangles are now the spans
   of its characters on each line of its paragraph (`boxes`), as a search's are.
2. Two hyperlinks alike in one box, with text between them, were one link, since boxes were
   joined by shape and link. `linked` now finds a paragraph's links in its runs: runs side by side
   under equal links are one, and a character under none between them makes two.
3. `on_slide` cut a rectangle to the slide before it checked its sides, and `f64::max` makes a
   number of a NaN, so a shape past any size gave the whole slide. It now checks the sides first.
   `mapped`, which maps a line's bounds onto the slide, checks each corner too.
4. The text of a search held paragraphs wholly off the slide, whose matches had no rectangle. A
   line that meets the slide is now read whole, and a line wholly off it is left out. The lines on
   the slide, one after another, make a piece of a paragraph (`Line`, with its first character in
   the paragraph), so a range still maps to the right characters.
5. A deck's path put back as a FIFO made `File::open` wait for good, with the service's lock held.
   `Kept::bytes` now checks that the path is still a regular file first. A FIFO put in its place
   between that check and the open still blocks; the lock is left as it is, as asked.
6. The worker set a request's CPU budget after `Session::coming`, so the previous deck was let go
   of under the last request's budget. `serve_on` now sets the budget as soon as it reads the
   kind, then tells the session. It takes the limit as a function, so a unit test sees the order.
7. The worker read the clock at each `OPEN`, so a date field could change on a read again, and a
   search's rectangles tint other characters. The viewer now reads the clock once, when a `Deck` is
   first read (`Deck::now`), and sends that moment after the bytes of every open request
   (`MOMENT`, `moment`, `timed`; `Link::request_shared_with` writes bytes of the viewer's own after
   the shared ones). Spec-0020's requests can use the same moment.
8. `head::mimetype` had no caller in a build with `slides` and no `word` or `sheet`. It is now
   `cfg_attr(not(any(feature = "word", feature = "sheet", test)), expect(dead_code))`.
9. `Link::gone` had no caller without `slides`, in a build with `pdf` and another worker. It is now
   `cfg_attr(not(feature = "slides"), expect(dead_code))`. Inside `worker.rs`'s own
   `allow(dead_code)`, which builds without `pdf` take, an `expect` on an item still holds: a
   scratch file checked that with `rustc`.
10. The changelog said that presentations open through a pipe and that `f` follows their links,
    which a PowerPoint 97-2003 one doesn't. The entry now says so.

8 and 9 were made by reading the code. CONTRIBUTING says not to build other feature sets here, so
CI's nightly run (or `gh workflow run CI`) checks them.

Usage now says that a date field shows the moment clv opened the presentation, and that a search
leaves out a line wholly off the slide. ADR-0047's Decision 5 has the moment, the FIFO and the
budget's order. The links come in a new order, the text's first and then the shapes', which the
contract's limits keep; the viewer sorts them by where they are.

Each test, with what was reverted and how it failed:

| Test | Reverted | How it failed |
|---|---|---|
| `a_link_on_a_word_that_wraps_has_a_rectangle_on_each_line` | `links_of` as it was | 1 rectangle of the 8 the search has |
| `two_links_alike_with_text_between_them_are_two` | `links_of` as it was | one link of two rectangles, not two of one |
| same | `linked` joining equal links whatever is between them | one link across both words |
| `a_rectangle_with_a_side_that_isnt_a_number_is_none` | `on_slide` cutting before it checks | a NaN side made 0 |
| `a_shape_past_any_size_on_the_slide_is_no_link` | the same | the whole slide a link (`[0, 0, 960, 540]`) |
| `a_slides_text_off_the_slide_is_left_out_and_each_word_read_is_on_it` | every line read | `Gone` and the lines above and below the slide read |
| same | a piece's first character in its paragraph not counted | no rectangle for `the`, the first word of a piece that starts on a paragraph's third line |
| `a_presentation_whose_file_turned_into_a_fifo_is_not_opened_again` | the check of a regular file | no answer in 10 s (`Timeout`) |
| `a_session_is_told_of_a_request_after_its_cpu_budget_and_before_its_payload` | the budget set after `coming` | told with 0 and 1 budgets set, not 1 and 2 |
| `a_presentations_date_fields_show_the_moment_it_was_first_read_each_time_it_is_read_again` | the worker reading the clock | `12/4/2026`, not `2/3/2001` |
| same | the viewer reading the clock at each read | the same |

The test `a_session_is_told_of_a_request_before_its_payload_is_read` of round 1 is now
`a_session_is_told_of_a_request_after_its_cpu_budget_and_before_its_payload`, and checks both.

Gates: `cargo fmt --check` and `cargo clippy --all-targets -j 2 -- -D warnings` pass. `cargo test
-j 2` passes: 748 unit tests (1 ignored, Org's measure), 13 of the docs, and 402 in `tests/it`.

## Codex review, round 3

Two findings, both in the text's geometry, each fixed in this commit:

1. A turned line can lie wholly past a corner of the slide while its square bounds meet the
   slide: the search read it and tinted a rectangle, and a link on it had a label. `mapped` now
   cuts the quadrilateral that the transform makes of a line to the slide's four edges (`clipped`,
   Sutherland and Hodgman's cut), and takes the bounds of what is left. Nothing left is no
   rectangle. The text, its matches and its links all go through `mapped`. A shape's action is
   still its bounds, which deckcraft gives already squared: a turned shape past a corner keeps its
   link. The finding named text only.
2. WordArt that a warp bends (`prstTxWarp`) was tinted where its unbent lines would be. The lead
   gave an order of preference:
   - (a) map the spans through the warp, if deckcraft exposes how. It doesn't, in a form clv can use.
     `deckcraft_render::text_warp` is public and gives the `Warp`, but its `mapper` takes each
     line's ink, read from the glyphs' outlines, and a reference height from a private function
     (`ref_offset`, in `render/src/warp.rs`). Building them would copy the renderer.
   - (b) was taken: a match or a link on bent text is one box, the text's box grown on each side
     by its tallest line (`bent`). The worker asks `text_warp` whether the renderer bends a text,
     through a stand-in shape that has the text's own body properties. So `textNoShape`, which
     deckcraft draws straight, isn't bent. A warp that a placeholder inherits isn't seen, since
     `PlacedText` doesn't say which shape it came from. Bent text is on the slide or off it whole,
     as its box is.

   The growth by the tallest line rests on the tests: at 36 points, in a box of 360 × 200, the ink
   of seven presets (`textArchUp`, `textArchDown`, `textCircle`, `textInflate`, `textWave1`,
   `textSlantUp`, `textTriangle`) was within it by 18 points at the least. `textArchUp` and
   `textCircle` draw 18 points past the shape's top and left. In a box of 120 × 60, where the text
   wraps, all seven were within it too (tried, not kept as a test).

Usage's Presentations section says that a match and a link on bent text cover the whole box.
Architecture says how (`mapped`, `clipped`, `bent`). The spec's search rule and its Changelog say
so too.
ADR-0047's Consequences accept the box, and its Follow-ups name what would let it go: a public
mapping through the warp in deckcraft.

Each test, with what was reverted and how it failed:

| Test | Reverted | How it failed |
|---|---|---|
| `a_turned_line_past_a_corner_of_the_slide_is_off_it` | the cut to the slide's edges (the bounds of the four corners, as before) | `Outside Corner` read |
| `text_a_warp_bends_is_found_where_it_is_drawn` | no text bent | `textArchUp`'s match at `[307, 154, 433, 197]`, the ink at `[282, 132, 523, 251]` |
| same | a text bent by its warp's name alone, not by `text_warp` | `textNoShape`'s word the whole box |

Gates: `cargo fmt --check` and `cargo clippy --all-targets -j 2 -- -D warnings` pass. `cargo test
-j 2` passes: 750 unit tests (1 ignored, Org's measure), 13 of the docs, and 402 in `tests/it`.
