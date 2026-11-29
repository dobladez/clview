# Spec-0017: implementation notes (2026-11-29)

Notes made while implementing [Spec-0017](0017-save-pager-settings-to-an-autosave-file.md): decisions, changes from its plan,
surprises, and what a later reader would want.

## `tile-width`

- A list's width is `fit::Zoom::Tiles(u16)`, a variant of the zoom that a file's pages have too, not a
  type of the list's own: `fit::grid` takes it as the same count (`fit::tiles_per_row`), so every
  match stays total, and `Nav`'s `zoom` keeps one field.
- A zoom key in a list still sets a count (`Zoom::PerRow`), and marks it (`Nav::retile`, set in
  `Nav::zoom_to`). `Pager::grid` hands the width it drew to `Nav::keep_tiles`, which turns the count
  into `Zoom::tiles(cols)`. So the width kept is the one drawn after the key, as the spec says, and
  `--per-row` from the command line or the config stays a count: it pins a count.
- `Parsed::configure` now puts a config's option before the config's options set until then, so that
  of a config's, the one set last wins. Task 2 needs this for `import`; task 1 needs it already for
  `per-row` against `tile-width` from one config (`Parsed::first_of`). Within one file no key is set
  twice, so `Parsed::value` gives what it gave.
- The warning for both typed is said only when the top level is a list, in the words of the one for
  `--width` and `--per-row`.
- The ADR's alternatives leave out "the count rounded down": within 8 to a row and 8 columns at the
  least, `(cols + 2) / (w + 2)` floored gives the same count, so it is no real alternative, only
  another formula to keep in step with `per_row_cols`.
- `--print-config` writes the options in the order of the catalog, `tile-width` after `per-row`. A
  config with `per-row` below `tile-width` prints them the other way round, so read back the tile
  width wins. Task 2 orders the pair, with the rest of `--print-config`'s placement.
- Seen failing: `a_tile_width_gives_back_the_count_it_was_drawn_at`, with `fit::tiles_per_row` a
  rounding of the window by the width (`81 columns, 7 to a row: 9 columns each give back 8`);
  `tile_width_holds_a_lists_tiles_through_a_resize`, with `Pager::grid` no longer calling
  `Nav::keep_tiles` (`six of the same width never happened`); and
  `a_list_printed_goes_by_tile_width_which_wins_over_per_row`, with `tiles_given` always giving
  `--per-row`'s zoom.
- `commands.rs`'s line for `,` and `.` in a list ("3. sets 3, 0. auto") still says what they do, so
  it is unchanged.
- The gates: the toolchain here is Homebrew's rustc 1.100.1, whose lints refuse code on `main` that
  this spec doesn't touch (`fetch_update` deprecated in `worker.rs` and `svg/html.rs`,
  `clippy::chunks_exact_to_as_chunks` in `mermaid.rs` and `search.rs`). Clippy ran with `-A deprecated
  -A clippy::chunks_exact_to_as_chunks` besides `-D warnings`, and found nothing else. Raised with the
  team lead.
- Manual check pending, for the user at the end: in kitty, `clv --tile-width 30` on a directory of
  pictures, widen the window: more tiles to a row, each as wide as before. The task's box stays open
  until then.
