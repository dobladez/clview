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
