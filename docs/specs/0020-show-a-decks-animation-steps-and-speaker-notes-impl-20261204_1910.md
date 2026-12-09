# Spec-0020: implementation notes (2026-12-04)

Notes made while implementing [Spec-0020](0020-show-a-decks-animation-steps-and-speaker-notes.md): decisions, changes from its plan,
surprises, and what a later reader would want.

## `Source::label` and the status line

- The pager asks a source for its labels once, when it makes a level (`labels_of`), and keeps them
  in `Nav::labels`, made printable and cut to 40 characters (`MAX_LABEL`). `Nav` holds no source,
  so `Nav::place` can't ask it. A source that names no page keeps no vector at all, so a PDF of
  many pages costs nothing more.
- The place's width counts the longest label of the document, so the right side of the status line
  stays put from page to page, whether a page has a label or not.
- The label is cut in its middle by the viewer's `cut`, as a long name is.
- Seen failing: with `Nav::place` writing `page 1/4` alone, the test fails on `page 1/4 · slide 1`.

## Steps as pages

- **The request's name.** The constant is `STEPS_OF`, its answer `STEPPED`: `STEPS` is the
  setting's.
- **The warning of clicks is worded by the viewer.** `DRAWN` carries the clicks as the show runs
  them (`clicks`, a number after the size), and `slide_warnings` says only that a slide is hidden.
  `paged` words the count as the layout has it: with `off`, `…, --steps-as-pages shows each` (plain
  on a PowerPoint 97-2003 file, which has no steps); past the cap, the count of `STEPS_OF`, `…, past
  the cap on steps`; at a step, nothing. So a page past the cap says the clicks that didn't fit, not
  the show's count.
- **The anchor keeps how far down the page.** The spec planned the slide and the step as two halves
  of 32 bits. That loses the place on the page, which `show-notes` must keep. So the slide and the
  step take 16 bits each (`u16::MAX` at rest), and `y` the high 32 bits as an `f32`. A const assert
  holds `MAX_SLIDES` and `MAX_STEP_PAGES` below `u16::MAX`.
- **Steps that can't be counted.** Opened with `--steps-as-pages on`, a presentation whose clicks the
  worker can't count opens at rest, and its first page says `steps not shown: <why>`; its layout is
  then `off`, so the pager tries again once and says why. A turn whose count fails is a failed
  relayout, said, and the layout stays.
- **A tile.** `open_tile` opens the `Deck` at rest and says it is a tile. Gone into, the relayout's
  job keeps the `Deck`: a tile is never read twice.
- **A PowerPoint 97-2003 file** declares no setting in this task (`BINARY_SETTINGS` is empty), so `a`
  says that the format doesn't show animation steps. `show-notes` comes with Task 4.
- **The pager's tests** are in `tests/it/deckcraft.rs`, as Spec-0019's are, so the filters are
  `deckcraft::steps`, `deckcraft::pager_steps` and so on: the spec's names are revised (Changelog).
- **A surprise in the test:** a one-page `.pps` is printed, not paged, so its test passes `--pager`.
  And a status line said earlier in the session matches a later wait, so each wait looks only at
  what came after its key.
- **The measurement of `MAX_STEP_PAGES`.** `measure` (ADR-0047's crate) gained `gen clicks <n>`,
  and times the count of every slide's clicks and a draw at the last step. Counting 100,000 clicks
  took 14 ms; reading them took 791 MiB, so the worker's heap bounds a presentation's clicks to about
  250,000. In the pager, the viewer's peak was 19.0 MB with steps off (100 pages), 16.8 MB at the cap
  (10,100 pages) and 21.3 MB with the cap lifted (100,100 pages): about 50 bytes a page. So the cap
  guards a search's requests to the worker, not the viewer's memory. It stays 10,000, as many as
  `MAX_SLIDES`. Recorded in ADR-0047's update of 2026-12-04. The binary was `dev` (optimized), not
  `--release`: the `release` build of clv takes the whole PDF backend again.
- **Seen failing**, each by reverting its fix, the file copied back after and checked with `cmp`:
  - every page drawn at rest (`state` `None`): `deckcraft::steps_a_slide_is_a_page_for_each_click`,
    Alpha shown on every page;
  - the clicks counted as the show runs them: `deckcraft::steps_a_show_without_animation_has_them_too`,
    3 pages for 9;
  - no cap: `deckcraft::steps_cap_a_slide_past_it_and_those_after_are_at_rest`, no warnings;
  - a slide at rest found at its first step: `deckcraft::pager_steps_a_turns_them_and_keeps_the_slide`,
    never on `page 8/9`;
  - the `off` warning as before: `deckcraft::a_slides_page_says_how_many_clicks_its_animations_wait_for`;
  - a 97-2003 show with the setting: `deckcraft::pager_steps_…`, `a` not refused.
  The unit tests `steps_table_pages_names_and_places` and
  `steps_a_place_is_found_on_the_same_slide_in_another_layout` check the table and the anchor.
- **Files beyond the task's.** A new setting reaches the viewer's tests, so the gates failed in
  five places, each fixed here:
  - `src/view/pager.rs`: `Nav::laid_width` padded the right side of the status line to the widest
    value any relayout setting says, and counted for every setting the form of a number past its
    most (`width 200 (window)`). For `steps-as-pages`, which has no numbers, that made 21 characters,
    and a message at 100 columns no longer fitted (`view_pager::a_count_whose_layout_fails_…`). A
    setting without numbers now counts its named values alone. The unit test
    `a_setting_without_numbers_pads_the_status_line_to_its_named_values` fails without it (33 for 9).
  - `tests/it/view.rs`: `--help` has a heading for presentations now (`help_and_version`); and
    the template's check that it sets no `pages` matched `steps-as-pages =` (`generate_config_…`).
  - `tests/it/view_pager.rs`: `a` is faint in `?` on a PDF and on Markdown
    (`the_keys_at_80_columns_…`). The setting's help is short, `a slide's clicks as pages, or at
    rest`, so that `?` still fits 80 × 40 without a line cut.

## What a step shows, searched and linked

- **The slide is placed once.** `Laid` keeps the placement, the walk (`owners`, made at the first
  step asked) and what the step asked last draws (`Drawn`, one a text; and a move for each action).
  A request at another step of the same slide computes only what that step draws, not the
  placement again.
- **No kurbo.** The moves are affine maps written as their six coefficients (`times`, `inverse`,
  `translated`), since only `svg/html.rs` may name kurbo. `xfrm.affine().as_coeffs()` reads
  deckcraft's own maps without naming the type. A group's children are mapped as craft-libs'
  `group_child_affine` maps them, its child box scaled to its own box; the unit test checks a
  shape in a group lands where it is.
- **A paragraph's own offset** (a build that moves it) moves its rectangles in the text's space, as
  the renderer translates its glyphs by `ParaState::offset`.
- **An action whose shape the walk didn't find** stays as deckcraft placed it. With the pairing
  checked, that doesn't happen at the pin.
- **The test's expectations, corrected while writing them:** `Zebra moves` is drawn on every page,
  so its search finds six matches, not one; and a link to the last slide goes to that slide's first
  step, as the spec says, so the text link of the test leads to the next slide instead.
- **Seen failing**, each fix reverted and the file copied back (`cmp`):
  - a hidden shape walked: `the_texts_of_a_slide_are_paired_with_their_shapes`, 5 texts and 6;
  - every text drawn whatever its shape's state: both `deckcraft::pager_steps_search_…` (the count)
    and `deckcraft::pager_steps_links_…` (two labels);
  - a build's paragraphs all drawn: `deckcraft::pager_steps_search_…`, the count;
  - no move: `deckcraft::pager_steps_search_…`, no tint where the moved word is drawn;
  - a link to a slide to its page as at rest: `deckcraft::pager_steps_links_…`, page 2 for 3.

## Notes beside the slide

- **The request names.** `NOTES_DRAW` (answered `NOTED`), `NOTES_TEXT` and `NOTES_RECTS`: `NOTES` is
  the setting's. `NOTED` carries a byte that says whether a line of the notes goes past the column's
  bottom, which the worker reads from the notes' placement.
- **The notes' colours.** The presentation made for the notes maps the theme's dark text onto its
  light paper (`bg1` to `lt1`, `tx1` to `dk1`, and the second pair), whatever the master maps: on a
  dark master, text that inherits its colour would be light on the white column.
- **The search** reads two chunks a page with the notes, the slide's text then the notes', so notes
  that fail cost their chunk alone, and the search says that chunk wasn't read.
- **No new fixture.** `tests/data/old-talk.pps` holds notes already (`Say hello`, `Then wave`): the
  builders that made it always add their `notes()` record, and deckcraft's own test reads them. So
  the `.ppt` test copies it as `noted-talk.ppt`. The spec is revised (Changelog).
- **Unit tests, not integration tests,** for a page past the limits and notes the worker dies on: a
  print chooses its own scale, and only a fake worker dies on a request of our choice. A fake that
  draws a slide of 9,600 × 5,400 pixels took over 200 MB, so the limits' test asks a worker that
  dies on any slide instead: the page with notes fails before the worker is asked, and the slide
  alone is asked.
- **The settings combined** (`deckcraft::pager_steps_and_notes_…`): the Done item says the label is
  `slide 1, step 3 of 3`, `then slide 1`. With the steps off, no page has a label at all (the spec's
  "The backend gives a label only with steps-as-pages on"), so the test checks the same slide, page
  1 of 2, and no label.
- **A wait in the pager's tests** looks for an image of the new shape, not the last image: a
  neighbour of the old layout can still arrive after the key.
- **`?` at 80 × 40 no longer fits.** With every backend built, `?` at 80 columns needed every row of
  a 40-row window before this spec: `a` takes one row and `m` two, since `(PowerPoint and PowerPoint
  97-2003)` doesn't fit on one row after the notes' words. Past its rows, `?` cuts each line to one
  row (`…`). The two tests that read `?` at 80 columns
  (`view_pager::the_keys_at_80_columns_…`, `view_pager::what_has_no_dark_form_…`) now use 44 rows:
  they are about lines cut at 80 columns. The faint test checks which keys are faint, `T`, `a` and
  `m` on Markdown, rather than counting the escape codes, since a wrapped faint line is faint on
  each row. A reader with a terminal of 80 × 40 now sees `?` with each line cut to a row: raised as
  a discovery.
- **Seen failing**, each fix reverted and the file copied back (`cmp`):
  - no column joined: `deckcraft::notes_beside_…` (no `notes cut short`) and
    `deckcraft::pager_steps_and_notes_…` (the page never wider);
  - never cut short: `deckcraft::notes_beside_…`;
  - the notes not searched (one chunk a page): `deckcraft::pager_notes_…`, never `/zebra 1/2`;
  - the page's limits not checked: `notes_a_page_past_the_limits_…`, the worker asked;
  - notes that fail failing the page: `notes_the_worker_dies_on_…`;
  - a 97-2003 file without the setting: `deckcraft::notes_ppt_…`, the page not wider.

## The Done checklist

- Checked: the gates (fmt, clippy, 757 unit tests, 13 of the docs, 412 integration tests, after the
  last task's commit), every test seen failing (above), the settings combined, a `.ppt`'s notes, the
  cap, and the docs: `CHANGELOG.md`, `docs/usage.md` (options, keys, the config's settings, the
  commands, the status line, Presentations, Limits), `docs/architecture.md` (`Source::label`, the
  steps, the notes, a step's text and links), ADR-0047's update and the ADR index. The spec delivers
  none of README's Plans.
- Open: the two manual checks in kitty, which are the owner's: a real presentation with builds and
  notes, and a real `.ppt` with notes.
- The Open questions: the cost of the steps is measured (ADR-0047's update). The cost of notes on
  the heaviest real slides, and the look of the notes on real presentations, need the owner's
  presentations, which are private: neither was measured here. A notes' draw is one request under
  the worker's caps, as a slide's is, and a slide's notes past them cost the column alone.

## Codex review fixes (Tasks 1 and 2)

The lead relayed four findings from a Codex review of `main...9a5f32d`:

1. **A width zoom broke for every PPTX.** The core took a source with a relayout setting as laid out
   for the room (`Nav::reflows`, `view::reflows`), so `--per-row width` became one page to a row and
   `.` stopped at one. Fixed without a change to the contract: `Source::laid_at` already says the room
   a source was laid out for, and the slides say none. `Nav::roomless` holds it, from `Level::new`;
   `view::reflows` asks it too; `laid_at`'s doc says what values without a room mean. Tests:
   `a_document_laid_out_for_no_room_zooms_as_any_page` (unit; fails with `reflows` ignoring it) and
   `deckcraft::pager_steps_keep_a_zoom_to_the_windows_width` (fails with `roomless` always false).
2. **Links past the cap** to a slide index: already fixed in Task 3 (`03535f1`), where `page_links`
   sends every link to a slide through `Table::find(slide, 0)`, at a step or at rest.
3. **A tile gone into landed on the last step.** A tile's anchor is now its slide's first step
   (`Slides::anchor`); a turn's, at rest, still the last. Test:
   `deckcraft::pager_steps_a_presentation_gone_into_from_a_list_starts_on_its_first_page`.
4. **A piped PPTX in a list** was opened at the settings, since `Opener::file` opened a file that can't
   be come back to with `open_at`. It opens it with `open_tile` in a list now, as `Later` does: the
   contract's call for a list's tile. The epub's tile keeps a pipe's bytes, so it is opened whole
   when gone into, as before. Test: `deckcraft::steps_a_piped_presentation_in_a_list_is_a_tile_at_rest`.

Each test failed with its fix reverted, the file copied back after and checked with `cmp`.

## Codex review fixes, round 2 (the branch at `bc45096`)

1. **The master's and the layout's shapes took the slide's states.** deckcraft's renderer draws them
   with no state (`backdrop`), since their ids may be the slide's shapes'. At a step their texts and
   actions are now as placed (`Owner::slide`), and actions pair with their shapes in placement order,
   not by id; `paired` checks their count. The spec's Approach said otherwise, and is corrected.
   Test: `steps_the_masters_shapes_take_no_state_whatever_their_ids`.
2. **A grouped text box scaled by an animation** is laid out again, as the renderer does, from public
   API: `deckcraft_render::shape_geometry`, `deckcraft_text::layout` with `NoFields` over the placed
   body (its fields already written out), and deckcraft's `text_space` and `text_transform` written
   again as coefficients (kurbo is named only in `svg/html.rs`; `deckcraft_model::Rect` is a re-export
   of deckcraft's). A table's cell in such a group stays as placed. Test:
   `steps_a_grouped_text_that_an_animation_scales_is_laid_out_again`.
3. **An action's box at a step** is its shape's own box mapped by the step, cut to the slide, not
   `place_slide_with`'s bounds turned again (`Acted::Moved`). Test:
   `steps_an_actions_box_is_its_shapes_own_box_as_the_step_places_it`.
4. **Notes that failed to draw** are kept by the `Deck` (`unnoted`) until they draw; a search of that
   page reads the slide's text and says the notes weren't read. Test:
   `notes_that_didnt_draw_arent_searched`.
5. **Notes anchored at the bottom**: the notes' text box is anchored at the top, so overflowing notes
   are cut at the bottom and said. Test: `notes_anchored_at_the_bottom_are_cut_at_the_bottom_and_said`.
6. **WordArt in a paragraph that a build moves**: its box moves with the paragraph, in `boxes` and in
   `text_of`'s check. Test: `steps_warped_text_moves_with_its_paragraph`.
7. **A narrow status line**: forms without the page's name, which keep half the line for a message,
   a search, the links' labels, a filter or a warning before the name is kept (`Nav::place_with`).
   Test: `a_narrow_status_line_drops_the_pages_name_before_a_message`.
8. **The measure** picks the slide with the most clicks from the count it makes, not from `steps()`,
   which counts an automatic first step. Built and run again; no test, as it is a benchmark.

Each test failed with its fix reverted (the file copied back and checked).

## Codex review fixes, round 3 (the branch at `970e2bc`)

The owner chose to fix two findings and to record two as known limits.

- **Fixed: turned notes.** The overflow check reads each line's bottom alone, so a line turned 90°
  could run past the column's bottom unsaid. The notes' text box is now upright, straight and
  wrapped as well as anchored at the top (`vert`, `rot`, `wrap`, `warp` set in `notes_of`), so the
  check holds. Test: `notes_turned_are_set_across_and_cut_at_the_bottom`; with the fix reverted, a
  single turned line not wrapped is not said cut.
- **Fixed: the status line keeping the step's name over a message that would then fit.** Before
  the half-line rule, the line now tries the forms that leave the left side's text whole (the
  message, the search, the warning): with the name, then without it. Test:
  `a_status_line_drops_the_pages_name_for_a_message_that_then_fits`, at 80 columns with
  `page 1: notes not shown: deckcraft failed on slide 1's notes`.
- **Known limit: a search reads ahead of the drawing.** Notes searched before their drawing fails,
  or marked unread and later drawn at another scale, can disagree with the page. It happens only
  when the notes' text lays out but their drawing runs out of room.
- **Known limit: grouped text that an animation scales and that has a PowerPoint 3-D rotation**
  (`camera_turn`) is laid out again without that turn, so it can wrap otherwise than drawn.

## Codex review fixes, round 4 (the branch at `ea3c526`)

- **The status line's budget comes from what it writes.** `Nav::said_in` is the left side's text,
  as the line writes it, links' instructions included; a form is taken first when that text, the
  warning and their separators fit beside it whole, as the line is then written. The count of
  round 3 left out `Hints::status()` and counted two spaces too many for a message alone. Test:
  `the_status_line_counts_what_its_left_side_says`, both halves seen failing with round 3's count.
- **The notes' insets** are no less than nothing, so notes are set within their column. Test:
  `notes_with_an_inset_below_nothing_are_set_within_their_column`, seen failing without the clamp.

## A gap between the slide and its notes (the owner, 2026-12-07)

- **The gap** is a 48th of the slide's width (`GAP`), about 0.2 in on a slide 10 in wide, rounded in
  pixels as the column is (`page_size`, `drawn_size`), so at least a pixel. The page is the slide,
  the gap and the column (`noted_width`), and the limits check the three together. A match in the
  notes moves right by the slide and the gap.
- **Clear, not gray.** Every path keeps alpha, so the terminal's own colour shows, as between pages:
  - kitty's PNG (`encode_png`) writes RGBA once any pixel is translucent;
  - the raw path (`f=32`, `files.rs`) writes straight RGBA;
  - tmux wraps the escape codes and changes no pixel;
  - text cells (`cells.rs`, `sample`) leave a box that is mostly clear as the terminal's
    background, since it can't know that colour;
  - a print through a pipe goes through the same encoders;
  - a search's tint (`search::tinted`) leaves a pixel of no alpha alone;
  - the theme's dark paper is the documents' and diagrams' setting, never a presentation's, and no
    document shows a presentation as a picture.
- **Tests:** `deckcraft::notes_beside_…` checks the page 1,460 points wide for a slide of 960, and
  the gap's alpha 0 from top to bottom with the slide and the column opaque on each side; the
  `.ppt`'s and the pager's tests check the new width (`NOTED`); the unit tests of the column check
  the gap's clear pixel and its share of `page_size`. Seen failing: with the backend as before, the
  page's width (pages of 800 × 300 pixels, 1,440 to 540, where 1,460 to 540 was expected); with the gap filled white, its alpha.

## A title on the notes' column (the owner, 2026-12-07)

- **What deckcraft sets.** A second text box of the notes' presentation, first on each of its
  slides (`titled`): `Presentation notes`, in a run of 9 points with a gray fill (128, 128, 128),
  in a paragraph aligned right, its body at the top, across, not turned and not wrapped. The font is
  what the slide master gives a text box, the presentation's. A fixed size rather than 60% of the
  notes': the notes' size is what they inherit, often unset in the body, and 9 points reads as small
  at the column's usual zoom. deckcraft sets all of it as asked.
- **The notes start below it** (`TITLE_HEIGHT`: a line of 9 points and the box's insets, 18 points),
  their text box as tall as what is left. The top anchor, the clamped insets and the overflow check
  stay; the check reads the texts after the title.
- **Never searched.** The title is the first text placed, so `Held::noted` takes its `Drawn` out:
  the notes' text and rectangles are the notes' alone, and line up as before.
- **Tests:** `deckcraft::notes_beside_…` checks the title's pixels at the column's top right on
  every page, nothing under it in an empty column, and the notes' first ink below it;
  `notes_their_title_is_not_searched` checks the notes' text without the title and a word's
  rectangle below its box. Seen failing: with the backend as before, no title; with the title
  searched, `Presentation notes\nShort notes`; with the notes set from the column's top, their ink
  under the title.

## The gap narrowed (the owner, 2026-12-07)

- **A 400th of the slide's width**, rounded as the column is (`drawn_size`, at least a pixel): 2 at
  a slide drawn 600 or 800 pixels wide, 3 at 1,000 (2.5 rounded) and at 1,200, 4 at 1,600.
- **No floor of 2 pixels.** The viewer never checks a frame's size against `Source::size`: it fits
  the image into cells, and maps a match's place in points into the frame's pixels by the frame's
  width over the page's width in points (`search::tint`). A floor in pixels where the share gives
  less would move the column off that proportion, a match in the notes off by up to a pixel or two
  at small zooms. The share alone keeps the column where the points say; `drawn_size` already gives
  every part at least a pixel.
- **Tests:** `deckcraft::notes_beside_…` now finds the gap as the one run of clear pixel columns,
  1 to 4 pixels wide, right after the slide, with opaque columns on each side above the bottom row
  (which deckcraft covers in part where the slide's height rounds up, before this change too); the
  widths are `NOTED` = 1.5 + 1/400. Seen failing with the gap a 48th wide again: the page's shape,
  and `page_size`'s 180 pixels where 22 are expected.

## The notes' title laid over the notes (the owner, 2026-12-08)

- **No room of its own.** The notes' text box is the whole column again, from its top. The title's box
  comes after it, so it is drawn over the notes and is the last text placed: the overflow check reads
  the texts but the last, and `Held::noted` takes the last `Drawn` out of the search.
- **The backing.** deckcraft fills a text box with a solid fill whose colour keeps its alpha
  (`paint.rs` paints a solid fill's colour with its own alpha), so the title's box has a white fill
  at 204 of 255, four fifths opaque, and padding of 3 points all round. Its box is as wide as its
  line: `titled_width` lays the title out once with `deckcraft_text::layout`, in the font the notes'
  first slide gives a text box, and takes its spans' extent.
- **The type.** `PRESENTATION NOTES`, 8 points: the top of the owner's 7 to 8, as a column at a
  typical zoom (a slide drawn some 1,000 pixels wide, a point a pixel) leaves capitals of 7 points
  hard to read. Gray, one line, aligned right, as before.
- **Tests:** `deckcraft::notes_beside_…`: the title's pixels at the top right, the notes' first ink
  at the column's top (under 12 points), and the notes' first line darker under the title than an
  empty column's title alone. `notes_show_faintly_under_their_titles_backing`: in the strip of the
  title's padding, notes in large type show light gray, neither white nor black.
  `notes_their_title_is_not_searched_and_lies_over_them`: the notes' text is theirs alone, and a
  word of their first line is at the column's top. Seen failing: with the title of `4a0d668`, the
  notes' first ink at 27 points and the word at 21.6; with an opaque backing, the notes wiped (both
  tests); with no backing, black under it; with the title searched, `Short notes\nPRESENTATION NOTES`;
  with the first text taken as the title, `PRESENTATION NOTES` alone.
- **On the page's test**, at the small scale of a print, the backing's region had to be inside it
  (some 99 points in) and over the end of the notes' line (some 57 points in): a region straddling
  its edge let an opaque backing pass, so the white and the clear backings are checked at scale 3
  by the unit test.
