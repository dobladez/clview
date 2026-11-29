# ADR-0045: A list's tiles as a width, and the count from it

- **Status:** Accepted
- **Date:** 2026-11-29

## Context

A list's zoom was a count of tiles to a row, as a file's pages are. A count is a share of the
window, so a wider window shows the same tiles bigger. [Spec-0017](../specs/0017-save-pager-settings-to-an-autosave-file.md)
saves a list's zoom from the pager to a file that the next run reads. A count saved at 120 columns
would give tiles twice as wide in a window of 240 columns. The reader zoomed for a size of tile,
not for a share of a window that may change.

So a list's tiles need a size that holds across windows. The size must also give back the count
that the reader saw, at the window it was saved in, or a saved zoom would change the list that the
reader left.

## Decision

- **A width in columns.** `--tile-width` (`tile-width` in the config) takes `auto` or a number of
  columns, 8 to 65535. With a number, a list shows as many tiles to a row as fit at that width or
  more, from 1 to 8 (`fit::tiles_per_row`). clv works the count out again at every draw, so a resize
  changes the count and keeps the size. `auto` is the list's layout as it was: up to four to a row.
- **The count from a width** is the most `n`, from 1 to `fit::max_per_row(cols)`, whose share of the
  window (`fit::per_row_cols(cols, n)`) is at least the width. It is 1 when no count gives that much.
- **The keys keep a width.** In a list, `+`, `-`, `,` and `.` change the count as before. The next
  draw keeps the width of the tiles it drew (`Nav::keep_tiles`, `Zoom::Tiles`), at 8 columns at the
  least. A resize after that keeps the width. A list gone into from it starts at that width. `0.` goes
  back to `auto`.
- **`--per-row` stays a count.** In a list, `--per-row` and `--tile-width` both say how the tiles go.
  Typed together, `--tile-width` wins, with a warning, as a width wins over a count on a document
  ([ADR-0024](0024-pages-to-a-row-of-markdown-and-html-are-columns-and-the-last-key-wins.md)). One
  typed wins over the config. From the config, the one set later wins. `--per-row` still sets a file's
  pages.

## Evidence

No measurement of a terminal: arithmetic, checked by tests.

- `cargo test -j 2 --bin clv fit::` runs `a_tile_width_gives_back_the_count_it_was_drawn_at`. It
  draws every count that a window takes, for every window from 1 to 4000 columns, keeps the width
  drawn, and draws again at that width: the count is the same. The property test
  `a_tile_width_gives_back_its_count_in_any_window` does the same for windows drawn from the rest of
  `u16`.
- A rounding does not give back the count. At 81 columns, seven tiles to a row are 9 columns wide.
  The window and a gap by a tile and a gap, 83 / 11, rounds to 8.
- `cargo test -j 2 --test it tile_width` widens a list from 120 to 240 columns on a pseudo-terminal,
  through `stty`. Three tiles to a row after `.` become six of the same width. `--tile-width 30`
  gives three, then seven. `--per-row 3` stays three.

## Alternatives considered

- **A count, saved as it is.** A wider window next time shows bigger tiles, which is not what the
  reader chose.
- **The window's columns rounded by the width** (`(cols + gap) / (width + gap)`, rounded). It does not
  give back the count saved, as the Evidence shows.
- **A mode option for how the count follows the window** (a count, or a size). One more option to
  explain, for a choice that a width and `auto` already make.
- **`--per-row` taking a width too** (`--per-row 30c`). `--per-row` also sets a file's pages, which
  keep a count ([Spec-0017](../specs/0017-save-pager-settings-to-an-autosave-file.md)'s Out of
  scope). A saved width would then set a file's pages too.

## Consequences

- **Positive:** a list's zoom has a size that holds across windows and across runs. Saved, it gives
  back what the reader saw.
- **Accepted:** two options say how a list's tiles go, and the rule between them has four cases.
  The tiles of a list zoomed by a key no longer grow with the window.
- **Revisit when:** a file's pages keep a size too (Spec-0017's open question). Then one rule could
  serve both.
