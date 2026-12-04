# Spec-0021: implementation notes (2026-12-04)

Notes made while implementing [Spec-0021](0021-go-to-the-next-file-of-a-list.md): decisions,
changes from its plan, surprises, and what a later reader would want.

## Task 1: `next-file` and `previous-file`

As planned, with these choices and changes:

- **The methods' names.** Clippy refuses a method called `to_…` that takes `&mut self`, and one
  called `into_…` that doesn't take `self`. So the pager's are `Pager::go_to_file`,
  `Pager::go_to_file_from` and `Pager::go_into_file`. The field is `Pager::to_file`.
- **The wait.** `ToFile` holds the `Later` waited for, its place among the list's tiles, which way
  it goes, and the files passed over so far (`Skipped`). `Pager::file_on` polls it each `POLL`.
  It says `opening x…` once, not on every poll, as `go_on_into` does.
- **The messages.** A name on the status line is the list's name and the item's
  (`trip/notes.pdf`), as Enter says it. A copy's message from the left file and the files skipped
  are both said, joined by ` · `, where both come.
- **The reminder.** `LISTED_HINTS` has five forms, not four. At 80 columns, with the form that the
  spec planned, the third form (`esc back · n p · L H file · q quit`) did not fit beside a short
  name, and the reminder fell to `esc back · q quit`, which says less than it did before.
  A fourth form, `esc back · L H file · q quit`, fits there. The shortest still leaves `L H` out.
- **Room in `?` (the open question).** At 80 × 40, a file from a list needed 39 rows for 38. The
  zoom's line said `zoom in, as far as the window's width; out, to rows of pages`, 60 characters
  for 59. It now says `zoom in, up to the window's width; out, to rows of pages`, one row.
- **The commands' catalog test.** `the_default_keymaps_bind_each_key_once_and_every_command_where_it_applies`
  counted a command as listed in a list if any line of `BACK_LINES` named it. The two commands are
  in `BACK_LINES` and don't apply in a list, so the test now counts a line only where all its
  commands apply.

**Tests seen failing**, each with the fix copied aside, reverted, and copied back (`cmp`):

- `next_file_and_previous_file_go_to_the_list_only_from_a_file_opened_from_it`: without the arm
  of `Nav::run_command` that returns `Step::File`, `L` gave `Continue`.
- `next_file_is_listed_among_the_ways_back_idle_where_no_list_opened_the_file`: with the line
  never idle, the file that a link led to had `L H` not faint.
- `next_file_says_the_files_it_skipped_the_last_with_why`: without the form for one file, one
  skipped was said as `skipped 1 files`.
- `next_file_and_previous_file_go_through_a_lists_files_past_its_folders`: without
  `Nav::select` in `go_into_file`, the second `L` went from `a.png` again, never to `d.png`; and
  with a folder stopping the walk, `d.png` never showed.
- `next_file_passes_over_files_that_did_not_open_and_waits_for_those_opening`: with a file that
  did not open stopping the walk, `a.pdf` was never said skipped; and with a file waited for that
  did not open stopping the wait, `e.pdf` never showed.
- `next_file_is_listed_in_the_keys_of_a_file_from_a_list_and_faint_in_one_a_link_led_to`: with the
  zoom's line as it was, `?` cut every line (`a line cut`).

**Not tested through the pager:** Esc during a wait. Every file that the tests can write opens in
milliseconds, so a key can't be timed into the wait. It is the code of `Pager::stop_reading`,
which a tar being read already tests (`a_tar_being_read_says_how_far_it_has_got_and_esc_stops_it`).
The manual check covers it.

`several_files_are_a_list_and_enter_opens_one` reads the reminder of a file from a list whole: it
now says `L H file`.

**Gates:** `cargo fmt --check`, `cargo clippy --all-targets -j 2 -- -D warnings` and
`cargo test -j 2` pass. **Manual check left for the owner** (Task 1's *Verify*, in kitty).

## Task 2: The file's place in its list

As planned. `Nav::file_place` pads `file 5/12` to the widest that the list's count makes, so the
zoom and `? help` stay put from one file to the next. The forms of the right side, longest first:
`auto` with the file's place, the file's place with what the document is laid out at and the zoom,
then the forms there were.

- The place takes room from the reminder. At 80 columns, a file from a list now shows `esc back ·
  q quit`, and at 100 columns `esc back · n p · L H file · q quit`. So the 80-column `?` test no
  longer reads the reminder: the unit tests of the reminders do.
- **A surprise:** `a_document_gone_into_after_a_change_is_laid_out_at_the_new_width_and_its_tile_is_not`
  waited for the list by ` 1/2 ·`, which the file's own status line now says too
  (`file 1/2 · width 40`). It waits for ` 1/2 · 2 per row` now. `several_files_are_a_list_and_enter_opens_one`
  reads the file's whole status line, which now has the file's place.
- `file_place_is_said_after_the_page_and_kept_through_a_reload` failed without the copy of
  `Nav::in_list` in `Pager::replace_with` already at Enter: a PDF from a list opens for its tile
  alone, and then whole, through `replace_with`. So that copy is tested by Enter, `L` and `r`.

**Tests seen failing:** `file_place_follows_the_page_and_goes_right_after_auto` and
`file_place_is_said_after_the_page_and_kept_through_a_reload`, with `Nav::file_place` left out of
the status line; the second also with the copy in `replace_with` taken out.

**Gates:** pass. **Manual check left for the owner** (Task 2's *Verify*, in kitty).
