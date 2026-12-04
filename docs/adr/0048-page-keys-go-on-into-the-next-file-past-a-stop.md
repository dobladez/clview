# ADR-0048: Page keys go on into a list's next file, past a stop and a pause

- **Status:** Accepted
- **Date:** 2026-12-04

## Context

A list of files is read one after another: photos, the chapters of a report, a folder of notes.
`L` and `H` go to the list's next file and its previous one from anywhere in a file
([Spec-0021](../specs/0021-go-to-the-next-file-of-a-list.md)). But a reader who pages with Space
comes to the end of a file and has to know another key to go on. Image viewers and slide tools go
on with the key that turns a page.

Going on with the same key has two risks. A held Space would run through a long file and into
the next one without a pause. And keys typed ahead, or a key that repeats faster than files render,
could pass a file that the reader never saw. The keys that turn pages follow `less` and vi
([`commands.rs`](../../src/view/commands.rs)'s `PAGES`), where a key at a file's end does nothing,
and some readers want that back.

## Decision

In a file opened from a list, the keys that turn a screen or a page go on into the list's next file
at the file's end, and back into its previous one at its start
([Several files](../usage.md#several-files)). It is the default. `--at-file-end stay`, or
`at-file-end = "stay"` in the config, keeps the keys as they were.

- A file all on one screen is left at once: a held Space shows a list's pictures one after another.
- A file that the reader moved through stops at its end first. The status line says where the key
  leads: `end of report.pdf · space: notes.pdf (5/12)`.
- At the stop, a key goes on only when no key came in the `PAUSE` before it: 400 ms. A held key
  repeats faster, so it stays at the stop until the reader lets it go and presses it again.
- A key leaves a file only from a screen that the last draw drew whole, and only once a document is
  laid out for the window. So keys typed ahead never pass a file unseen.

`docs/architecture.md`'s [Lists and levels](../architecture.md#lists-and-levels) has how the
pager does it.

## Evidence

- The unit test `at_file_end_a_key_goes_on_from_one_screen_at_once_and_from_another_after_the_stop_and_a_pause`
  in `src/view/pager.rs` sends a key every 30 ms at the stop, 50 times: it stays. A key 400 ms
  after the last goes on.
- `at_file_end_space_goes_on_into_the_next_file_past_a_stop` in `tests/it/view_pager.rs` sends
  three spaces in one write at the stop, as a terminal sends a held key's repeats: `clv` stays.
  One space after 500 ms goes on.
- On the Mac where this was written (macOS 26.7.3), `defaults read -g KeyRepeat` gives `2` and
  `defaults read -g InitialKeyRepeat` gives `15`. In units of 15 ms, that is a repeat every 30 ms,
  after 225 ms. Both are well under 400 ms.
- Not yet tried by hand: a held key in kitty, and inside tmux, where keys can come in one read.
  The spec's manual checks list them.

## Alternatives considered

- **`stay` by default, `next` to opt in**: no surprise for a reader of `less`, but the feature
  stays hidden, and `L` and `H` already go between files. A reader who pages to a file's end wants
  the next file more often than nothing.
- **No stop: go on at once**: a held Space runs from one long file into the next, and the reader
  loses the end of the file.
- **A stop with no pause: the next key goes on**: a held key repeats, and the repeat is the next
  key. So the stop holds a held key for one repeat, 30 ms here.
- **A least time on screen for each file**: it slows a held Space through small pictures, which
  render fast. The spec keeps it as an open question until the feature is tried.
- **A key of its own only (`L`, `H`)**: it is there too. The page keys add to it.

## Consequences

- **Positive:** Space reads a list from end to end. A held key shows each picture, and never passes
  a file that was not drawn.
- **Accepted:** keys tapped faster than 400 ms look like a held key, so they stay at the stop too. A
  key held from the stop itself goes on after the terminal's first repeat delay, when that delay is
  longer than 400 ms. macOS lets a user set a delay that long.
- **Follow-ups:** the manual checks in kitty and tmux; a least time on screen, if a held Space
  through pictures is too fast.
- **Revisit when:** readers find the stop in the way, or not enough; or a terminal's key repeat is
  slower than `PAUSE`.
