# Spec-0021: Go from a file to the next or the previous file of its list

- **Status:** Done
- **Date:** 2026-12-03
- **Related:** [Several files](../usage.md#several-files), [Keys](../usage.md#keys),
  [The status line](../usage.md#the-status-line) and [Filtering a list](../usage.md#filtering-a-list)
  in the manual; [Lists and levels](../architecture.md#lists-and-levels),
  [Relayout](../architecture.md#relayout),
  [Files opened when their tiles are wanted](../architecture.md#files-opened-when-their-tiles-are-wanted),
  [What is kept in the terminal](../architecture.md#what-is-kept-in-the-terminal-pagerrs) and
  [Commands and keymaps](../architecture.md#commands-and-keymaps-commandsrs-pagerrs) in the
  architecture; [ADR-0036](../adr/0036-keys-are-bound-to-named-commands.md) (keys bound to named
  commands), [ADR-0019](../adr/0019-a-list-opens-its-files-when-their-tiles-are-wanted.md) (a list
  opens its files when their tiles are wanted),
  [ADR-0029](../adr/0029-the-pager-keeps-256-mib-of-pages-in-the-terminal.md) (the pages kept in the
  terminal); [Spec-0013](0013-bind-keys-to-named-commands.md) (the commands and keymaps) and
  [Spec-0016](0016-watch-lists-on-disk-and-refresh-by-themselves.md) (lists made again). It
  delivers none of README's Plans.

## Summary

A list (`clv *.png`, a directory, a zip) opens a file with Enter, and Esc goes back to the list. To
see the next file, the reader goes back, moves to the next tile, and presses Enter again. With
pictures of one page each, that is three keys for each picture. This spec adds two commands,
`next-file` and `previous-file`, on `L` and `H`: the list's `l` and `h` with Shift. In a file
opened from a list, they show the next or the previous file of that list at once, from any page.
The keys that turn a page go on into the next file too, so Space pages through a list's files one
after another. They stop once at the end of a file that the reader had to page through. So a long
PDF never runs into the next file unseen. `--at-file-end stay` turns that off. The status line
shows the file's place in the list after its page (`page 1/3 · file 5/12`). So the reader knows
that a list is behind the file. Esc goes back to the list, on the file now shown.

## Requirements

### `next-file` and `previous-file`

- Two commands of the viewer's, in a file's pages: `next-file`, bound to `L`, and
  `previous-file`, bound to `H`. A config can bind them again, as it can any command
  ([Keys in the config](../usage.md#keys-in-the-config)). In a list, no key binds them.
- They apply in a file opened from a list: the level under the file is a list. That includes a
  folder or an archive gone into, and a directory that a link led to.
- `next-file` shows the file after the tile that the file on screen was opened from.
  `previous-file` shows the file before it. Each file opens as Enter opens it: on its first page,
  at the `auto` zoom, and opened again first if it changed on disk.
- They move among the tiles that the list shows. With a filter kept, those are the matches. With
  `--pages`, they are the tiles picked.
- The list is not made again while a file is on screen
  ([Spec-0016](0016-watch-lists-on-disk-and-refresh-by-themselves.md)). So they go through the list
  as the reader left it.
- They pass over these tiles:
  - A folder: a directory, or an archive shown as a folder. They never go into one.
  - A file that was opened when its tile was wanted, and that did not open (`! notes.pdf`). The
    status line of the file shown next says `skipped notes.pdf: <why>`.
- When they pass over two or more files that did not open, the status line names the last, with
  the count: `skipped 3 files, the last notes.pdf: <why>`.
- A tile whose picture failed to render is not passed over, since Enter still opens it.
- They wait for a file that is still opening
  ([ADR-0019](../adr/0019-a-list-opens-its-files-when-their-tiles-are-wanted.md)):
  - The file on screen stays, and the status line says `opening notes.md…`, as Enter does in a
    list.
  - Meanwhile, only `quit`, `back` and `leave` do something, as while a folder is read. So a second
    `L` does nothing.
  - Esc or Backspace stops the wait, stays on the file on screen, and says
    `stopped opening notes.md`.
  - A file that does not open is passed over as above, and the one after it is tried.
- At the last file, `next-file` stays and says `last file`. At the first file, `previous-file`
  stays and says `first file`. Neither goes round to the other end of the list.
- When the files passed over run to the end of the list, the reader stays on the file on screen. The
  status line says what was skipped, then `last file` (or `first file`):
  `skipped notes.pdf: <why> · last file`.
- In a file not opened from a list, they say `not opened from a list`: a file given alone, or a
  file that a link led to.
- The list follows once the next file shows. Its chosen tile becomes that file, and its screen
  moves to keep the tile on it. Esc goes back to the list on that tile.
- A number typed before `L` or `H` is dropped.
- The file left goes as Esc makes it go: its search, the links followed in it, and its pages in the
  terminal. A copy still running for it stops, and the next file's status line says so.
- The next file does not show the reminder of the keys again, since the reader has pressed keys. A
  book still offers its contents (`Contents: T`), as it does when Enter opens it.

### The file's place in the list

- The status line of a file opened from a list shows the tile's place after the page's place:
  `page 1/3 · file 5/12`. The number is the tile's number in the whole list, as the list's status
  line gives it, without a filter's count.
- A narrow window drops it right after `auto`, before the width and the zoom.
- A file given alone, or a file that a link led to, shows its page alone, as it does now.

### `?` and the reminder

- `?` lists `L` and `H` on a line of their own, among the keys that go back, in a file gone into.
  It writes the line faint in a file that a link led to, as it writes `T` faint where there are no
  contents. A file given alone has no such line, as it has no line for `back`.
- In a file opened from a list, the status line's reminder names them (`L H file`) in every form
  but the shortest. A file that a link led to keeps the reminder it has now.

### No blank screen between files

- The file on screen stays until the next file's first screen is ready. Then one draw puts the
  next file in its place, as a list stays on screen until a file opened with Enter is ready.
- Meanwhile, the status line names the next file, with `…` while its pages render.
- In text cells, and inside tmux, the same holds as far as the output does when Enter opens a file.

### The keys that turn a page go on into the next file

- The option `--at-file-end` takes `next` or `stay`, and a config can set it
  (`at-file-end = "stay"`). It is `next` by default. It is the viewer's option, in `--help` and in
  the config's template, as `--compression` is.
- While it is `next`, in a file opened from a list:
  - These keys go on into the next file at the file's end: `screen-down`, `next-page`, and `next`.
    For `screen-down`, the end is the bottom of the last screen of pages, with nothing left to
    scroll. For `next-page` and `next`, which do not scroll, the end is the last screen of pages.
  - These keys go back into the previous file at the file's start: `screen-up`, `previous-page`,
    and `previous`. The previous file shows its last screen, scrolled to the bottom.
  - The keys that scroll never leave a file: `scroll-down` and `scroll-up` (`j`, `k`, `enter`,
    `↓`, `↑`). Neither do `go-to` and `last`.
  - With a search kept, no key leaves a file this way: `→` and `←` included. Esc clears the search
    first, as it does before it leaves a file.
  - The file they go to is the one that `next-file` or `previous-file` goes to. The same tiles are
    passed over, the same wait applies, and the same `last file` and `first file` are said.
- A file whose pages all fit on one screen, with nothing to scroll, is left at once: a picture, or
  two pages side by side. So a held Space shows the pictures of a list one after another.
- A file that the reader had to move through has a stop at its end:
  - The first key at the end does not leave the file. The status line says
    `end of report.pdf · space: notes.pdf (5/12)`: the key pressed, the file that it leads to, and
    that file's place. At the start, it says `start of report.pdf · b: a.png (3/12)`.
  - A key at the stop goes on only when no key came in the `PAUSE` (400 ms) before it. A held key
    repeats faster than that. So it stays at the stop until the reader lets the key go and presses
    it again.
  - The terminal's answers are not keys for the pause: a clipboard's answer, or one cut short.
  - Each key that stays at the stop says the stop again. Any other key ends the stop, and the next
    key at the end stops again.
- A key leaves a file only from a screen that was drawn whole: the screen that the last draw drew
  with all its pages ready, in this file, at this place. A key that comes before that does nothing
  past the file's end. So a held key shows each picture before it goes on. Keys typed ahead never
  pass a file unseen.
- A document is never left while its layout is not yet the one for the window. Enter shows a
  document's first layout, then lays it out again for the window:
  - A PDF or an epub opens for its tile alone (`Source::tile`). An epub's tile is its first page
    alone.
  - A Markdown, HTML, Word or Org document is laid out whole for the list's preview, 60 × 40 cells.
  - That first layout could look like a file on one screen, or end where the document does not.
- A document gone into from its end, by `screen-up`, shows its last screen once it is laid out for
  the window, not the end of its first layout.
- With `--at-file-end stay`, the keys at a file's end and start do what they do now: nothing.

### Kept as they are

- A list's keys, and the Enter, Esc and Backspace that go into a file and back.
- Printing (`--no-pager`), which has no keys.
- The same behavior in text cells and inside tmux.
- Never a panic: a tile is found with `get()`, and every name on the status line goes through
  `printable`.
- No new dependency.

## Out of scope

- **Out of a folder into the next one.** At a folder's last file, `next-file` says `last file`. It
  does not go up to the list above, nor into the next folder.
- **The other files beside a file given alone.** A file given alone has no list. So `clv a.jpg`
  does not reach `b.jpg` in its directory
  ([backlog](../backlog.md#the-files-beside-a-file-given-alone)).
- **Round from the last file to the first**, and back.
- **The next file opened or rendered ahead**, so that it shows at once. A picture is opened as the
  list is listed, but a PDF or a document is opened when it is wanted.
- **Files let go of once they are left.** Each file that a list opens when its tile is wanted stays
  open until the reader leaves the list
  ([ADR-0019](../adr/0019-a-list-opens-its-files-when-their-tiles-are-wanted.md)). `L` through many
  PDFs holds each of them. README's Plans has "a list letting go of its files".
- **A key for `--at-file-end`** in the pager, and its autosave
  ([Spec-0017](0017-save-pager-settings-to-an-autosave-file.md)). A config sets it.
- **The kitty keyboard protocol's key events**, which tell a press from a repeat, in place of the
  pause ([backlog](../backlog.md#a-key-pressed-told-from-a-key-held)).
- **One file's zoom kept for the next.** Each file starts at `auto`, as with Enter.
- **A file that a link led to**, from a file opened from a list. There, `L` says
  `not opened from a list`.

## Approach

**Files:**

- `src/view/commands.rs` — the catalog and the keymaps.
  - `Command::NextFile` and `Command::PreviousFile`: in `VIEWER`, named in `Command::name`,
    `Count::Dropped` in `Command::count`, `Mode::Pages` in `Command::applies`, and `L` and `H` in
    `PAGES`.
  - A `pair` line for them in `BACK_LINES`, which `?` shows only in a file gone into (`nested`).
    The template writes only the commands that have a line (`commands::groups`), so the line is
    required. A list gone into shows `BACK_LINES` too, but no key binds the two there, so
    `Nav::help_rows` leaves their line out.
  - The reminders: `OPENED_HINTS` serves a file that a link led to as well. So a file from a list
    gets reminders of its own, chosen in `Nav::status_warned`.
- `src/view/pager.rs` — the pager.
  - `Step`: a new step for the two commands. `Nav::run_command` returns it in a file from a list.
    Elsewhere it sets the message, which
    `a_key_does_what_it_is_bound_to_and_nothing_otherwise` requires of a key that is bound.
  - `Nav`: a field for the list's place, set by `Pager::enter` from the parent's `Nav` when the
    parent is a list (`nav.list`). `Nav::nested` can't tell: it is true for a link's file too
    (`Pager::follow_file`). Copy the field in `Pager::replace_with`, which makes a new `Level` after
    a relayout or `r`. `Nav::place` and `Nav::status_warned` show it.
  - `Pager`: the step.
    - Find the tile in the parent list, `self.parents.last()`. Go from its `nav.at` through
      `nav.pages`, with `get()`. Take the first tile whose item is not `Item::Container`, and that
      is not an `Item::Later` whose `Later::outcome` is `Some(Err)`.
    - Do not use `Pager::failed` for that. It holds only renders that failed, at this window's
      size. A resize, `r` or a redraw setting clears it, and it holds 16 at most (`MAX_FAILED`).
    - Choose the path after `opener.again`, as `Pager::open` does: a file changed on disk can come
      back as an `Item::Later`.
    - An `Item::File`: `Pager::back`, then `Pager::open`, in one pass, with no draw between.
    - An `Item::Later` not yet open: a wait like `GoingInto` and `Pager::go_on_into`, polled each
      `POLL`, over the file on screen and not the list. `go_on_into` enters the file it waited for
      from the level on screen, so this wait goes back to the list first. Add the wait to the main
      loop's checks beside `going_into`: its `POLL`, and the keys that stop it. Pass over a file
      that does not open, and try the next.
    - Select the tile in the parent (`Nav::select`) only when the next file is entered, and before
      `Pager::enter` reads the parent's place. A wait stopped by Esc leaves the parent as it was.
    - `Pager::back` gives the message of `copier.left` to the list's `Nav` (`Pager::let_go`). Hand
      it on to the next file's.
    - The new level starts with `hint` false.
  - No blank screen (Task 3). No code does this today:
    - `Pager::back` calls `Pager::let_go`, which deletes the left file's pages at once. Then `draw`
      places the next file's pages before they are ready (`ready || self.placed.is_empty()`).
    - `Pager::replace_with` also ends in `let_go`, so a relayout blanks too. And `held_back` and
      `replaced` in `draw` are the tinted copy of one page
      ([ADR-0028](../adr/0028-matches-tinted-into-the-pages-pixels.md)), not this.
    - So the left level's deletes wait. Keep its pages in `sent` and in `placed`, and delete them in
      the first ready draw of the next file, in that draw's synchronized output.
    - In `sent`, they count against
      [ADR-0029](../adr/0029-the-pager-keeps-256-mib-of-pages-in-the-terminal.md)'s budget, and
      `make_room` may evict them meanwhile. The wait holds one screen of pages at most. Nothing
      asks for them again, since their level is gone: check that `Pager::missing` and
      `Pager::receive` pass over a page of a level gone.
  - The keys that go on into the next file (Task 4):
    - `Nav::forward` and `Nav::back` say when they moved nothing, and so does `Nav::go` for
      `next`, `next-page` and their pairs.
    - The end, for `screen-down`, is `scroll >= max_scroll && first() + per_screen() >= pages.len()`.
      It is `>=` because `back` sets `scroll` to `u16::MAX` until a draw clamps it. The start is
      `scroll == 0 && first() == 0`.
    - One screen is `part_shown()` giving `None`, with the first page first.
    - Those values come from the last draw. So note the level and the place that the last ready
      draw drew. A key leaves only where they are the level and the place now. `Pager::ready`
      alone is not enough: it is the last draw's, whichever level that was.
    - A document: never leave while its layout is not the one for the window. That is while
      `relayout::wanted` gives a layout that `Relayout::refused` does not refuse, or while
      `Relayout::is_under_way`. `wanted` covers `Source::tile`, and the room of a document laid
      out for `PREVIEW`. `tile()` alone misses Markdown, HTML, Word and Org, for which it is false.
      `is_under_way` alone misses a key read in the same batch: the loop starts a relayout
      (`Pager::relayout`) only after the keys.
    - A level gone into from its end carries that through `replace_with`. That function places the
      reader again by an anchor, which on the end of a first layout is not the document's end. Go
      to the last screen instead, scrolled to the bottom.
    - `Nav` has no clock. So the stop and the pause are `Pager`'s, decided by a function of
      `now`, as `Moment` is. A unit test passes the time in.
    - Note the time of each key where the keys are read, but not of `Key::Missing`,
      `Key::Clipboard` or `Key::Copied`.
- `src/view/mod.rs` — the option.
  - An `OptionSpec` for `--at-file-end` beside `AUTO_RELOAD`'s:
    `Shape::Value { named: &["next", "stay"], numbers: None }`, `Settable::Yes`.
  - The template writes an option's first named value as its default (`Entry::default`,
    `src/args.rs`). So `next` goes first.
  - Read it in `asked`, into `Asked`, as `--compression` is. So a run and `--print-config` refuse
    the same values. `asked`'s `named` gives `auto` for an option not given: there, that is
    `next`.
  - `wrong_template` destructures `Asked` to compare the template with no config: add the field
    there too.
  - Hand it to `pager::run` as `auto_reload` is, into the pager's `Settings`.
- `tests/it/view_pager.rs`, and the unit tests in `src/view/pager.rs` and `src/view/commands.rs`.
- `docs/usage.md`, `docs/architecture.md`, `docs/adr/`, `CHANGELOG.md`, and `CONTRIBUTING.md`'s
  Tests.

**Patterns to follow:**

- On a pseudo-terminal, in `tests/it/view_pager.rs`:
  - A file opened from a list and gone back from: `several_files_are_a_list_and_enter_opens_one`.
  - A tile opened on demand: `a_tile_opened_on_demand_is_sent_at_its_true_size`.
  - A tile that does not open: `a_file_that_turns_out_broken_keeps_its_tile_and_says_why`.
  - A folder: `a_directorys_subdirectories_are_folders_to_go_into`.
  - A filter: `a_list_filters_by_name_as_you_type`.
  - The keys at 80 columns: `the_keys_at_80_columns_are_whole_and_those_that_do_nothing_here_are_faint`.
    It opens a file given alone, which has no `BACK_LINES`. So add a test of its kind for a file
    opened from a list.
- `Nav` alone, in the unit tests of `src/view/pager.rs`: `press`, `reader` and `tiles`;
  `Nav { nested: true, ..reader(0, 3, 40, 40) }` for a file gone into. A file's end:
  `space_turns_pages_that_fit_and_stops_at_the_last` and `a_tall_page_scrolls_before_the_next_one`.
  The time passed in: `a_message_on_the_whole_line_has_it_for_a_moment`.
- The golden lists that a new command changes: `the_keys_listed_and_the_reminders_are_read_from_the_keymap`
  (`commands.rs`), `OPENED_KEYS` and `KEYS` (`pager.rs`'s tests), and the reminder that
  `several_files_are_a_list_and_enter_opens_one` reads.
- `drawn()` in `tests/it/view_pager.rs` finds `  page 1/3 `, with two spaces before it. The file's
  place goes after the page's place, so that check still holds.
- A message names a key through the keymap (`Keymap::fill`), never as text written in.

**Decided:**

- `L` and `H`, free in both keymaps: the list's `l` and `h` (the next and the previous tile) with
  Shift. In a file's pages, `l` and `h` are bound to nothing, so a Shift missed or held does no
  harm. Ranger and Vimium go forward and back with them. In vi, they are the bottom and the top of
  the screen, which clv does not bind.
- `>` and `<` were the first choice. They look like arrows, and mpv goes through its playlist with
  them. But in `less` they are the first and the last line, as `g` and `G` are, and the pages'
  keymap follows `less` and vi (`commands.rs`'s `PAGES`). They are also Shift with `,` and `.`, the
  keys of the count to a row: a slipped Shift would leave the file, its place and its search.
  `less` goes to the next file with `:n`, two keys, which a keymap can't bind.
- The other choices:
  - `J` and `K` read as a bigger `j` and `k`, which scroll. In a list, `j` and `k` move a row,
    not a tile.
  - `)` and `(` have nothing to recall.
  - `Alt-n` and `Alt-p` don't reach kitty on macOS by default (`macos_option_as_alt no`).
  - Shift with `→` and `←`, and Tab, need the key decoder to read them first (`keys.rs`).
- The commands go through the levels that the pager already has: back to the list, then into the
  next file, a level of its own as with Enter. There is no new kind of level.
- The file's place goes after the page's, without a filter's count. Before it, it would change the
  place that the tests and the reader find first.
- The keys that turn a page go on into the next file by default: that makes the feature whole. The
  stop and the pause keep a long file from running into the next. `--at-file-end stay` gives back
  the keys as they were. Task 4 writes the ADR for this choice, with what was tried.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **`PAUSE`, 400 ms.** macOS's default key repeat is faster than that. A slow repeat, set in
  System Settings, may not be. Try it in kitty on macOS, and inside tmux, where keys can come in
  one read. Keys tapped faster than the pause look like a held key, so they stay at the stop too.
- 🟡 **A held key through pictures.** A file is left only once drawn whole, so a held Space goes as
  fast as pictures render: for small ones, many a second. A least time on screen may be wanted
  once it is tried.
- 🟡 **Task 3 may not be needed.** Measure the blank first, in kitty: from `L` to the next file's
  first placement, for a picture and for a PDF's page. If no one can see it, drop the task and say
  so in the implementation notes.
- 🟡 **Room in `?`.** At 80 × 40, a file opened from a list may need one row more than the window
  has. If the new test cuts a line, make another line's words fit on one row. Do not leave the new
  line out.
- 🟡 **Space at a file's end with `stay`.** It could say `L: next file` once, to show the key. It
  is left out, so that `stay` changes nothing.

## Tasks

One checkbox each: a session's work, and a commit that builds and passes on its own.

- [x] **`next-file` and `previous-file`** — the two commands on `L` and `H`, with their `?` line
  and the reminder of a file from a list. The tile found in the parent list: folders and files that
  did not open passed over, a file still opening waited for over the file on screen (Esc stops it),
  `last file`, `first file` and `not opened from a list`. The list's chosen tile follows. A copy's
  message handed on. The manual's keys and commands tables and
  [Several files](../usage.md#several-files); the architecture's Lists and levels and Commands and
  keymaps; `CONTRIBUTING.md`'s Tests; a line in the changelog. *Files:* `src/view/commands.rs`,
  `src/view/pager.rs`, `tests/it/view_pager.rs`, `docs/usage.md`, `docs/architecture.md`,
  `CONTRIBUTING.md`, `CHANGELOG.md`. *Verify:* `cargo test -j 2 --bin clv next_file`, and
  `cargo test -j 2 --test it next_file`. Manual: in kitty, `clv` on a directory of `a.png`, `b.pdf`
  (3 pages), a folder `c/` and `d.png`. Enter on `a.png`, then `L`: `b.pdf`, page 1. `n`, then
  `L`: `d.png`, the folder passed over. `L`: `last file`. Esc: the list, `d.png` chosen.
- [x] **The file's place in its list** — `page 1/3 · file 5/12` on the status line of a file from a
  list, carried through a relayout and `r`, dropped right after `auto`. The tests that read a
  whole status line of a file from a list. The manual's status line, and the changelog's line.
  *Files:* `src/view/pager.rs`, `tests/it/view_pager.rs`, `docs/usage.md`, `CHANGELOG.md`.
  *Verify:* `cargo test -j 2 --bin clv file_place`, `cargo test -j 2 --test it`. Manual: in kitty,
  on the directory above, Enter on `b.pdf`: `page 1/3 · file 2/4`. Narrow the window: the file's
  place goes before the zoom does.
- [x] **No blank screen between files** — the left file's pages stay placed until the next file's
  first screen is ready, and go in the draw that places it. Measure first (Open questions).
  *Files:* `src/view/pager.rs`, `tests/it/view_pager.rs`, `docs/architecture.md`. *Verify:*
  `cargo test -j 2 --test it next_file_keeps`: after `L`, the output deletes none of the left
  file's images before the first placement of the next file's. Manual: in kitty, `L` between two
  PDFs of large pages: no blank frame between them.
- [x] **The page keys on into the next file, and `--at-file-end`** — the option, `next` by default;
  `Nav::forward`, `Nav::back` and `Nav::go` saying when they moved nothing; a file on one screen
  left at once; the stop, with `PAUSE`; no file left from a screen not drawn whole; no document
  left before it is laid out for the window. The tests on a pseudo-terminal that press a page key
  at the end of a file from a list now go into the next file: give them `--at-file-end stay` where
  they test something else. The manual's options table, its keys, and the options that a config
  may set; `PAUSE` and the stop in the architecture; an ADR for the stop, the pause and the
  default; `CONTRIBUTING.md`'s Tests; a line in the changelog. *Files:* `src/view/mod.rs`,
  `src/view/pager.rs`, `tests/it/view_pager.rs`, `docs/usage.md`, `docs/architecture.md`,
  `docs/adr/`, `CONTRIBUTING.md`, `CHANGELOG.md`. *Verify:*
  `cargo test -j 2 --bin clv at_file_end`, and `cargo test -j 2 --test it at_file_end`. Manual: in
  kitty, `clv` on the directory above, with a Markdown file `e.md` of three pages added. Hold Space
  on `a.png`: `b.pdf` shows, its pages turn to page 3, then the stop. Let go and press Space:
  `d.png`, then `e.md`, which stops at its end and not at the end of its preview's layout. With
  `--at-file-end stay`, Space on page 3 of `b.pdf` does nothing.

## Done

- [x] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [x] Tests added, each seen failing without the change: the `next_file_…`, `file_place_…` and
  `at_file_end_…` tests in `tests/it/view_pager.rs` and in `src/view/pager.rs`, and the test of
  `?` at 80 columns in a file from a list.
- [x] Manual: each task's check in kitty. Task 1's check again in a pane of a private tmux server
  (`tmux -L`), and in kitty with `--protocol ascii`, in text cells. Task 4's check on pictures,
  on PDFs, on Markdown files and on a mix.
- [x] The ADR for the stop, the pause and the default, with what was tried.
- [x] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

## Changelog

- 2026-12-03 — Draft (spec-new-auto, for review).
- 2026-12-04 — Ready (spec-update). The keys are `L` and `H`, not `>` and `<`, which `less` uses for
  the first and the last line. The page keys going on into the next file are part of the feature,
  on by default, with `--at-file-end stay` to turn them off: Task 4 is no longer an experiment, and
  its open question on the default went. Set straight with the code: a document's first layout,
  the left pages kept in `sent`, the wait that goes back to the list first, the option read in
  `asked`. Said: Backspace stops a wait, several files skipped, skips that reach the end.
- 2026-12-04 — Implementing ([notes](0021-go-to-the-next-file-of-a-list-impl-20261204_1909.md)).
- 2026-12-06 — Done.
